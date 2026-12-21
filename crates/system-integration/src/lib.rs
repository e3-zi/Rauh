use bauh_core::{binary_exists, sanitize_filename, write_file_atomic, Result};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct DesktopEntrySpec {
    pub id: String,
    pub name: String,
    pub comment: String,
    pub exec: String,
    pub icon: String,
    pub categories: Vec<String>,
    pub terminal: bool,
}

impl DesktopEntrySpec {
    pub fn render(&self) -> String {
        let cats = if self.categories.is_empty() {
            "Utility;".to_string()
        } else {
            let mut s = self.categories.join(";");
            if !s.ends_with(';') {
                s.push(';');
            }
            s
        };
        format!(
            "[Desktop Entry]\nType=Application\nName={}\nComment={}\nExec={}\nIcon={}\nTerminal={}\nCategories={}\n",
            self.name.replace('\n', " "),
            self.comment.replace('\n', " "),
            self.exec.replace('\n', " "),
            self.icon.replace('\n', " "),
            if self.terminal { "true" } else { "false" },
            cats
        )
    }

    pub fn write_to(&self, desktop_dir: &Path) -> Result<PathBuf> {
        let filename = sanitize_filename(&format!("{}.desktop", self.id))?;
        let path = desktop_dir.join(filename);
        write_file_atomic(&path, self.render().as_bytes())?;
        Ok(path)
    }
}

/// Detects installed Chromium/Firefox-family browsers for Web app mode.
pub fn detect_browsers() -> Vec<String> {
    let candidates = [
        "chromium",
        "chromium-browser",
        "google-chrome",
        "google-chrome-stable",
        "brave",
        "brave-browser",
        "vivaldi",
        "microsoft-edge",
        "firefox",
        "librewolf",
    ];
    candidates
        .iter()
        .filter(|b| binary_exists(b))
        .map(|s| s.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_render_and_safety() {
        let spec = DesktopEntrySpec {
            id: "bauh-rs-demo".to_string(),
            name: "Demo".to_string(),
            comment: "Test app".to_string(),
            exec: "/usr/bin/true".to_string(),
            icon: "utilities-terminal".to_string(),
            categories: vec!["Utility".to_string()],
            terminal: false,
        };
        let rendered = spec.render();
        assert!(rendered.contains("Name=Demo"));
        assert!(rendered.contains("Categories=Utility;"));
    }
}
