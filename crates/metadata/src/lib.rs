use bauh_domain::format_category;

/// Resolves relative Flathub icon URLs against `https://flathub.org`.
pub fn resolve_flathub_icon_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if trimmed.starts_with('/') {
        format!("https://flathub.org{trimmed}")
    } else {
        format!("https://flathub.org/{trimmed}")
    }
}

/// Normalizes and deduplicates category lists.
pub fn normalize_categories(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in raw {
        let norm = format_category(item);
        if !norm.is_empty() && !out.contains(&norm) {
            out.push(norm);
        }
    }
    out
}
