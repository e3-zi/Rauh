use bauh_core::{binary_exists, ProcessRunner, Result};
use std::time::Duration;

/// Sends a desktop notification using `notify-send` if present on the host.
pub async fn send_notification(summary: &str, body: &str) -> Result<bool> {
    if !binary_exists("notify-send") {
        return Ok(false);
    }
    let out = ProcessRunner::run(
        "notify-send",
        &["--app-name=bauh-rs", summary, body],
        &[],
        Some(Duration::from_secs(5)),
    )
    .await?;
    Ok(out.success())
}
