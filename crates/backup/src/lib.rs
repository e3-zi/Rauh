use bauh_core::{binary_exists, ProcessRunner, Result};

/// Checks if Timeshift is installed for pre-upgrade snapshots.
pub fn is_timeshift_available() -> bool {
    binary_exists("timeshift")
}

/// Creates a Timeshift snapshot via Polkit (`pkexec`) with an explicit comment.
pub async fn create_snapshot(comment: &str, on_line: impl FnMut(String)) -> Result<bool> {
    if !is_timeshift_available() {
        return Err(bauh_core::CoreError::BackendUnavailable {
            backend: "timeshift".to_string(),
            reason: "timeshift binary not found".to_string(),
        });
    }
    let args = vec![
        "--create".to_string(),
        "--comments".to_string(),
        comment.replace('\n', " "),
    ];
    let out = ProcessRunner::run_privileged("timeshift", &args, &[], on_line).await?;
    Ok(out.success())
}
