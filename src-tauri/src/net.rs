//! Shared HTTP client and verified downloads.

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path, time::Duration};

pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("Lumi/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .build()
        .expect("failed to build HTTP client")
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Downloads `url` into `dest` and keeps the file only if size and SHA-256 match.
pub async fn download_verified(
    url: &str,
    dest: &Path,
    size: u64,
    sha256: &str,
    mut on_progress: impl FnMut(u64),
) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("Адрес загрузки должен начинаться с https://".into());
    }
    let resp = client().get(url).send().await.map_err(|e| format!("Не удалось начать загрузку: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Сервер ответил {} на {url}", resp.status()));
    }
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let result = async {
        let mut file = fs::File::create(dest).map_err(|e| e.to_string())?;
        let mut hasher = Sha256::new();
        let (mut done, mut reported) = (0u64, 0u64);
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("Загрузка прервалась: {e}"))?;
            done += chunk.len() as u64;
            if done > size {
                return Err("Файл больше ожидаемого — загрузка остановлена".to_string());
            }
            file.write_all(&chunk).map_err(|e| e.to_string())?;
            hasher.update(&chunk);
            // About every 1%, so the UI stays smooth without flooding the channel.
            if done - reported >= size / 100 || done == size {
                reported = done;
                on_progress(done);
            }
        }
        file.flush().map_err(|e| e.to_string())?;
        let actual = hex(&hasher.finalize());
        if !actual.eq_ignore_ascii_case(sha256) {
            return Err(format!("Контрольная сумма не совпала (ожидалась {sha256}, получена {actual}). Файл удалён."));
        }
        Ok(())
    }
    .await;
    if result.is_err() {
        let _ = fs::remove_file(dest);
    }
    result
}
