use bauh_core::{CoreError, Result};
use futures_util::StreamExt;
use reqwest::Client;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone)]
pub struct DownloadProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

pub struct Downloader {
    client: Client,
}

impl Downloader {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .user_agent(concat!("bauh-rs/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .map_err(|e| CoreError::Other(format!("HTTP client init failed: {e}")))?;
        Ok(Self { client })
    }

    /// Streams a URL to a sibling `.part` file, optionally verifies SHA-256, and renames atomically.
    pub async fn download_file(
        &self,
        url: &str,
        dest: &Path,
        expected_sha256: Option<&str>,
        cancel: Option<Arc<AtomicBool>>,
        mut on_progress: impl FnMut(DownloadProgress),
    ) -> Result<String> {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(CoreError::Other(format!("unsupported URL scheme: {url}")));
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let part_path = dest.with_extension("part");

        let resp = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| CoreError::Other(format!("download request failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(CoreError::Other(format!(
                "download HTTP {} for {url}",
                resp.status()
            )));
        }

        let total = resp.content_length();
        let mut file = tokio::fs::File::create(&part_path).await?;
        let mut hasher = Sha256::new();
        let mut downloaded: u64 = 0;
        let mut stream = resp.bytes_stream();

        while let Some(chunk) = stream.next().await {
            if cancel
                .as_ref()
                .map(|c| c.load(Ordering::Relaxed))
                .unwrap_or(false)
            {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(CoreError::Cancelled);
            }
            let bytes = chunk.map_err(|e| CoreError::Other(format!("stream read error: {e}")))?;
            file.write_all(&bytes).await?;
            hasher.update(&bytes);
            downloaded += bytes.len() as u64;
            on_progress(DownloadProgress { downloaded, total });
        }

        file.flush().await?;
        drop(file);

        let digest = format!("{:x}", hasher.finalize());
        if let Some(expected) = expected_sha256 {
            let norm = expected.trim().to_lowercase();
            if digest != norm {
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(CoreError::Other(format!(
                    "SHA-256 mismatch: expected {norm}, got {digest}"
                )));
            }
        }

        tokio::fs::rename(&part_path, dest).await?;
        Ok(digest)
    }
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vector() {
        assert_eq!(
            sha256_bytes(b"hello"),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }
}
