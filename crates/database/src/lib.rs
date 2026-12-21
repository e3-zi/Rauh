use bauh_core::{CoreError, Result};
use bauh_domain::{BackendKind, HistoryEntry, OperationKind};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};
use std::path::Path;
use std::sync::Mutex;

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)
            .map_err(|e| CoreError::Other(format!("SQLite open failed: {e}")))?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.migrate()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()
            .map_err(|e| CoreError::Other(format!("SQLite open_in_memory failed: {e}")))?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                backend TEXT NOT NULL,
                operation TEXT NOT NULL,
                package_id TEXT NOT NULL,
                command_preview TEXT NOT NULL,
                success INTEGER NOT NULL,
                exit_code INTEGER,
                message TEXT
            );
            CREATE TABLE IF NOT EXISTS ignored_packages (
                backend TEXT NOT NULL,
                package_id TEXT NOT NULL,
                PRIMARY KEY (backend, package_id)
            );
            CREATE TABLE IF NOT EXISTS downloads (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL,
                dest_path TEXT NOT NULL,
                sha256 TEXT,
                status TEXT NOT NULL,
                bytes_downloaded INTEGER NOT NULL DEFAULT 0,
                total_bytes INTEGER,
                updated_at TEXT NOT NULL
            );",
        )
        .map_err(|e| CoreError::Other(format!("SQLite migrate failed: {e}")))?;
        Ok(())
    }

    pub fn record_history(&self, entry: &HistoryEntry) -> Result<i64> {
        let conn = self.conn.lock().unwrap();
        let backend_json =
            serde_json::to_string(&entry.backend).map_err(|e| CoreError::Other(e.to_string()))?;
        let op_json =
            serde_json::to_string(&entry.operation).map_err(|e| CoreError::Other(e.to_string()))?;
        conn.execute(
            "INSERT INTO history (timestamp, backend, operation, package_id, command_preview, success, exit_code, message)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                entry.timestamp.to_rfc3339(),
                backend_json,
                op_json,
                entry.package_id,
                entry.command_preview,
                if entry.success { 1 } else { 0 },
                entry.exit_code,
                entry.message,
            ],
        )
        .map_err(|e| CoreError::Other(format!("SQLite insert history failed: {e}")))?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_history(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, timestamp, backend, operation, package_id, command_preview, success, exit_code, message
                 FROM history ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| CoreError::Other(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit as i64], |row| {
                let ts_str: String = row.get(1)?;
                let b_str: String = row.get(2)?;
                let op_str: String = row.get(3)?;
                let ts = DateTime::parse_from_rfc3339(&ts_str)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let backend: BackendKind =
                    serde_json::from_str(&b_str).unwrap_or(BackendKind::Arch);
                let operation: OperationKind =
                    serde_json::from_str(&op_str).unwrap_or(OperationKind::Install);
                Ok(HistoryEntry {
                    id: Some(row.get(0)?),
                    timestamp: ts,
                    backend,
                    operation,
                    package_id: row.get(4)?,
                    command_preview: row.get(5)?,
                    success: row.get::<_, i64>(6)? != 0,
                    exit_code: row.get(7)?,
                    message: row.get(8)?,
                })
            })
            .map_err(|e| CoreError::Other(e.to_string()))?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| CoreError::Other(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn set_ignored(&self, backend: BackendKind, package_id: &str, ignored: bool) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        if ignored {
            conn.execute(
                "INSERT OR IGNORE INTO ignored_packages (backend, package_id) VALUES (?1, ?2)",
                params![backend.as_str(), package_id],
            )
            .map_err(|e| CoreError::Other(e.to_string()))?;
        } else {
            conn.execute(
                "DELETE FROM ignored_packages WHERE backend = ?1 AND package_id = ?2",
                params![backend.as_str(), package_id],
            )
            .map_err(|e| CoreError::Other(e.to_string()))?;
        }
        Ok(())
    }

    pub fn list_ignored(&self, backend: BackendKind) -> Result<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT package_id FROM ignored_packages WHERE backend = ?1 ORDER BY package_id",
            )
            .map_err(|e| CoreError::Other(e.to_string()))?;
        let rows = stmt
            .query_map(params![backend.as_str()], |row| row.get::<_, String>(0))
            .map_err(|e| CoreError::Other(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| CoreError::Other(e.to_string()))?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_and_ignored_roundtrip() {
        let db = Database::open_in_memory().unwrap();
        let entry = HistoryEntry {
            id: None,
            timestamp: Utc::now(),
            backend: BackendKind::Arch,
            operation: OperationKind::Install,
            package_id: "htop".to_string(),
            command_preview: "pkexec pacman -S --noconfirm htop".to_string(),
            success: true,
            exit_code: Some(0),
            message: Some("ok".to_string()),
        };
        let id = db.record_history(&entry).unwrap();
        assert!(id > 0);
        let list = db.list_history(10).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].package_id, "htop");

        db.set_ignored(BackendKind::Arch, "linux", true).unwrap();
        assert_eq!(db.list_ignored(BackendKind::Arch).unwrap(), vec!["linux"]);
        db.set_ignored(BackendKind::Arch, "linux", false).unwrap();
        assert!(db.list_ignored(BackendKind::Arch).unwrap().is_empty());
    }
}
