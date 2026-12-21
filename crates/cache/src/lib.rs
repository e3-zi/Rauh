use bauh_core::{sanitize_filename, write_file_atomic, Result};
use serde::{de::DeserializeOwned, Serialize};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Disk JSON cache with TTL expiration and atomic writes.
#[derive(Debug, Clone)]
pub struct DiskCache {
    root: PathBuf,
}

impl DiskCache {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn entry_path(&self, namespace: &str, key: &str) -> Result<PathBuf> {
        let ns = sanitize_filename(namespace)?;
        let safe_key = sanitize_filename(&key.replace(['/', ':'], "_"))?;
        Ok(self.root.join(ns).join(format!("{safe_key}.json")))
    }

    pub fn get<T: DeserializeOwned>(&self, namespace: &str, key: &str, ttl: Duration) -> Option<T> {
        let path = self.entry_path(namespace, key).ok()?;
        let meta = std::fs::metadata(&path).ok()?;
        let modified = meta.modified().ok()?;
        let age = SystemTime::now().duration_since(modified).ok()?;
        if age > ttl {
            return None;
        }
        let raw = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&raw).ok()
    }

    pub fn set<T: Serialize>(&self, namespace: &str, key: &str, value: &T) -> Result<()> {
        let path = self.entry_path(namespace, key)?;
        let bytes = serde_json::to_vec(value)
            .map_err(|e| bauh_core::CoreError::Other(format!("cache encode failed: {e}")))?;
        write_file_atomic(&path, &bytes)
    }

    pub fn clear_all(&self) -> Result<()> {
        if self.root.exists() {
            std::fs::remove_dir_all(&self.root)?;
        }
        Ok(())
    }

    pub fn now_unix_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_cache_roundtrip_and_ttl() {
        let dir = std::env::temp_dir().join(format!("bauh_rs_cache_{}", std::process::id()));
        let cache = DiskCache::new(dir.clone());
        cache
            .set("flatpak", "org.example.App", &vec!["one", "two"])
            .unwrap();
        let hit: Option<Vec<String>> =
            cache.get("flatpak", "org.example.App", Duration::from_secs(60));
        assert_eq!(hit.unwrap(), vec!["one", "two"]);
        let miss: Option<Vec<String>> =
            cache.get("flatpak", "org.example.App", Duration::from_secs(0));
        assert!(miss.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
