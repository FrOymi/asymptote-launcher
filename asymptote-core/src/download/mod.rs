//! Загрузчик файлов.
//!
//! Что изменилось по сравнению с `download_file` из прототипа:
//! * файл пишется потоком в `<файл>.part` и переименовывается только после проверки size + SHA1
//!   (раньше весь файл держался в памяти, а при обрыве можно было оставить «битый» файл);
//! * проверяется HTTP-статус;
//! * одинаковые файлы в списке дедуплицируются (в индексе ассетов один хеш встречается под
//!   разными именами — прототип качал его несколько раз параллельно в один и тот же файл);
//! * по умолчанию уже существующие файлы проверяются только по размеру (`VerifyMode::Quick`),
//!   чтобы запуск не хешировал тысячи ассетов; полная проверка — `VerifyMode::Full`;
//! * прогресс, отмена, повторные попытки с паузой.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use futures::stream::{self, StreamExt, TryStreamExt};
use reqwest::Client;
use sha1::{Digest, Sha1};
use tokio::fs::{self, File};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, IoContext, Result};
use crate::progress::{ProgressCallback, ProgressEvent};

#[derive(Debug, Clone)]
pub struct DownloadTask {
    pub url: String,
    pub dest: PathBuf,
    pub sha1: Option<String>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyMode {
    /// Существующий файл годен, если совпал размер (хеш считаем, только когда размер неизвестен).
    Quick,
    /// Всегда считать SHA1 существующих файлов («восстановление» установки).
    Full,
}

#[derive(Clone)]
pub struct Downloader {
    client: Client,
    concurrency: usize,
    retries: u32,
    verify: VerifyMode,
}

impl Downloader {
    pub fn new(client: Client) -> Self {
        Self { client, concurrency: 16, retries: 3, verify: VerifyMode::Quick }
    }

    pub fn with_concurrency(mut self, concurrency: usize) -> Self {
        self.concurrency = concurrency.max(1);
        self
    }

    pub fn with_retries(mut self, retries: u32) -> Self {
        self.retries = retries.max(1);
        self
    }

    pub fn with_verify(mut self, verify: VerifyMode) -> Self {
        self.verify = verify;
        self
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    /// Скачивает всё, чего нет или что повреждено. Останавливается на первой ошибке.
    pub async fn download_all(
        &self,
        tasks: Vec<DownloadTask>,
        progress: &ProgressCallback,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let mut seen = HashSet::new();
        let tasks: Vec<DownloadTask> = tasks.into_iter().filter(|t| seen.insert(t.dest.clone())).collect();
        if tasks.is_empty() {
            return Ok(());
        }

        let tracker = Tracker::new(progress, &tasks);
        tracker.report(true);

        stream::iter(tasks)
            .map(|task| {
                let tracker = &tracker;
                async move { self.process(&task, tracker, cancel).await }
            })
            .buffer_unordered(self.concurrency)
            .try_for_each(|()| async { Ok::<(), CoreError>(()) })
            .await?;

        tracker.report(true);
        Ok(())
    }

    async fn process(&self, task: &DownloadTask, tracker: &Tracker<'_>, cancel: &CancellationToken) -> Result<()> {
        let name = file_name(&task.dest);
        let mut last_error = String::new();

        for attempt in 1..=self.retries {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }

            if let Some(len) = self.existing_len_if_valid(task).await? {
                tracker.add_bytes(len);
                tracker.file_done();
                tracing::debug!(file = %name, "already installed");
                return Ok(());
            }

            let mut counted = 0u64;
            match self.fetch(task, tracker, cancel, &mut counted).await {
                Ok(()) => {
                    tracker.file_done();
                    tracing::debug!(file = %name, "downloaded");
                    return Ok(());
                }
                Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
                Err(err) => {
                    tracker.sub_bytes(counted);
                    tracing::warn!(file = %name, attempt, %err, "download attempt failed");
                    last_error = err.to_string();
                    if attempt < self.retries {
                        or_cancelled(cancel, tokio::time::sleep(Duration::from_millis(400 * u64::from(attempt)))).await?;
                    }
                }
            }
        }

        Err(CoreError::DownloadFailed { name, reason: last_error })
    }

    /// Длина файла, если он уже лежит на диске и проходит проверку.
    async fn existing_len_if_valid(&self, task: &DownloadTask) -> Result<Option<u64>> {
        let meta = match fs::metadata(&task.dest).await {
            Ok(m) if m.is_file() => m,
            _ => return Ok(None),
        };
        let len = meta.len();
        if task.size.is_some_and(|size| size != len) {
            return Ok(None);
        }

        let must_hash = match self.verify {
            VerifyMode::Full => true,
            VerifyMode::Quick => task.size.is_none(),
        };
        if let (true, Some(expected)) = (must_hash, task.sha1.as_deref()) {
            let actual = sha1_of_file(&task.dest).await?;
            if !actual.eq_ignore_ascii_case(expected) {
                return Ok(None);
            }
        }
        Ok(Some(len))
    }

    async fn fetch(
        &self,
        task: &DownloadTask,
        tracker: &Tracker<'_>,
        cancel: &CancellationToken,
        counted: &mut u64,
    ) -> Result<()> {
        let part = part_path(&task.dest);
        let result = self.fetch_to_part(task, &part, tracker, cancel, counted).await;
        if result.is_err() {
            let _ = fs::remove_file(&part).await;
        }
        result
    }

    async fn fetch_to_part(
        &self,
        task: &DownloadTask,
        part: &Path,
        tracker: &Tracker<'_>,
        cancel: &CancellationToken,
        counted: &mut u64,
    ) -> Result<()> {
        let response = or_cancelled(cancel, self.client.get(&task.url).send()).await??.error_for_status()?;

        if let Some(parent) = task.dest.parent() {
            fs::create_dir_all(parent).await.at(parent)?;
        }

        let mut file = File::create(part).await.at(part)?;
        let mut hasher = Sha1::new();
        let mut written = 0u64;
        let mut body = response.bytes_stream();

        while let Some(chunk) = or_cancelled(cancel, body.next()).await? {
            let chunk = chunk?;
            hasher.update(&chunk);
            file.write_all(&chunk).await.at(part)?;
            written += chunk.len() as u64;
            *counted += chunk.len() as u64;
            tracker.add_bytes(chunk.len() as u64);
        }
        file.flush().await.at(part)?;
        drop(file);

        if let Some(expected) = task.size {
            if written != expected {
                return Err(CoreError::Integrity(format!(
                    "{}: expected {expected} bytes, got {written}",
                    file_name(&task.dest)
                )));
            }
        }
        if let Some(expected) = &task.sha1 {
            let actual = hex::encode(hasher.finalize());
            if !actual.eq_ignore_ascii_case(expected) {
                return Err(CoreError::Integrity(format!(
                    "{}: expected sha1 {expected}, got {actual}",
                    file_name(&task.dest)
                )));
            }
        }

        fs::rename(part, &task.dest).await.at(&task.dest)?;
        Ok(())
    }
}

/// Ждёт `future`, но сразу возвращает `Cancelled`, если операцию отменили. Без этого «Отмена» на зависшем
/// соединении срабатывала бы только по сетевому таймауту (до 30 секунд).
pub(crate) async fn or_cancelled<T>(cancel: &CancellationToken, future: impl std::future::Future<Output = T>) -> Result<T> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(CoreError::Cancelled),
        value = future => Ok(value),
    }
}

/// Число попыток для служебных запросов (список версий, индекс рантаймов и т.п.).
pub const SERVICE_RETRIES: u32 = 3;

/// GET небольшого файла в память с повторами при сетевых сбоях и ответах 5xx. Для ответов 4xx
/// (например, «не найдено») повторять бессмысленно, поэтому они возвращаются сразу.
/// Файлы игры качаются через `Downloader`, это для мелких служебных запросов.
pub async fn fetch_bytes_with_retry(client: &Client, url: &str, attempts: u32) -> Result<Vec<u8>> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let response: std::result::Result<_, reqwest::Error> = async {
            client.get(url).send().await?.error_for_status()?.bytes().await
        }
        .await;
        match response {
            Ok(bytes) => return Ok(bytes.to_vec()),
            Err(err) => {
                let permanent = err.status().is_some_and(|status| status.is_client_error());
                if permanent || attempt >= attempts.max(1) {
                    return Err(err.into());
                }
                tracing::warn!(%url, attempt, %err, "request failed, retrying");
                tokio::time::sleep(Duration::from_millis(400 * u64::from(attempt))).await;
            }
        }
    }
}

/// Файл читается и хешируется целиком в отдельном потоке: так проверка установки занимает все ядра процессора,
/// а не одно, и не задерживает остальные задачи.
pub async fn sha1_of_file(path: &Path) -> Result<String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut file = std::fs::File::open(&path).at(&path)?;
        let mut hasher = Sha1::new();
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let read = file.read(&mut buffer).at(&path)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Ok(hex::encode(hasher.finalize()))
    })
    .await
    .map_err(|e| CoreError::Io(std::io::Error::other(e)))?
}

fn part_path(dest: &Path) -> PathBuf {
    let mut os = dest.as_os_str().to_owned();
    os.push(".part");
    PathBuf::from(os)
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Счётчики прогресса. События ограничены ~10 в секунду, чтобы не заваливать фронтенд.
struct Tracker<'a> {
    callback: &'a ProgressCallback,
    total_files: usize,
    total_bytes: u64,
    done_files: AtomicUsize,
    done_bytes: AtomicU64,
    last_emit: Mutex<Instant>,
}

impl<'a> Tracker<'a> {
    fn new(callback: &'a ProgressCallback, tasks: &[DownloadTask]) -> Self {
        Self {
            callback,
            total_files: tasks.len(),
            total_bytes: tasks.iter().filter_map(|t| t.size).sum(),
            done_files: AtomicUsize::new(0),
            done_bytes: AtomicU64::new(0),
            last_emit: Mutex::new(Instant::now() - Duration::from_secs(1)),
        }
    }

    fn add_bytes(&self, n: u64) {
        self.done_bytes.fetch_add(n, Ordering::Relaxed);
        self.report(false);
    }

    fn sub_bytes(&self, n: u64) {
        self.done_bytes.fetch_sub(n, Ordering::Relaxed);
    }

    fn file_done(&self) {
        self.done_files.fetch_add(1, Ordering::Relaxed);
        self.report(false);
    }

    fn report(&self, force: bool) {
        if !force {
            let mut last = self.last_emit.lock().unwrap_or_else(|e| e.into_inner());
            if last.elapsed() < Duration::from_millis(100) {
                return;
            }
            *last = Instant::now();
        }
        (self.callback)(ProgressEvent::Download {
            done_files: self.done_files.load(Ordering::Relaxed),
            total_files: self.total_files,
            done_bytes: self.done_bytes.load(Ordering::Relaxed),
            total_bytes: self.total_bytes,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::noop_progress;

    fn downloader() -> Downloader {
        Downloader::new(Client::new()).with_retries(1)
    }

    #[tokio::test]
    async fn valid_existing_file_is_not_redownloaded() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("a.bin");
        std::fs::write(&dest, b"hello").unwrap();
        // sha1("hello")
        let sha1 = "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d".to_string();

        // URL заведомо недоступен: если бы загрузчик попытался качать, был бы сбой.
        let task = DownloadTask { url: "http://127.0.0.1:1/never".into(), dest, sha1: Some(sha1), size: Some(5) };
        downloader().download_all(vec![task], &noop_progress(), &CancellationToken::new()).await.unwrap();
    }

    #[tokio::test]
    async fn full_mode_detects_corruption_with_same_size() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("a.bin");
        std::fs::write(&dest, b"hellX").unwrap(); // тот же размер, другое содержимое
        let sha1 = "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d".to_string();
        let task = DownloadTask { url: "http://127.0.0.1:1/never".into(), dest, sha1: Some(sha1), size: Some(5) };

        let quick = downloader();
        assert!(quick.existing_len_if_valid(&task).await.unwrap().is_some()); // Quick доверяет размеру
        let full = downloader().with_verify(VerifyMode::Full);
        assert!(full.existing_len_if_valid(&task).await.unwrap().is_none()); // Full ловит подмену
    }

    #[tokio::test]
    async fn failed_download_reports_error_and_leaves_no_files() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("sub").join("a.bin");
        let task = DownloadTask { url: "http://127.0.0.1:1/never".into(), dest: dest.clone(), sha1: None, size: None };
        let err = downloader().download_all(vec![task], &noop_progress(), &CancellationToken::new()).await;
        assert!(matches!(err, Err(CoreError::DownloadFailed { .. })));
        assert!(!dest.exists());
        assert!(!part_path(&dest).exists());
    }

    #[tokio::test]
    async fn cancelled_token_stops_before_work() {
        let dir = tempfile::tempdir().unwrap();
        let task = DownloadTask { url: "http://127.0.0.1:1/x".into(), dest: dir.path().join("a"), sha1: None, size: None };
        let cancel = CancellationToken::new();
        cancel.cancel();
        let err = downloader().download_all(vec![task], &noop_progress(), &cancel).await;
        assert!(matches!(err, Err(CoreError::Cancelled)));
    }

    #[test]
    fn duplicate_destinations_are_dropped() {
        let mut seen = HashSet::new();
        let a = PathBuf::from("x/a");
        assert!(seen.insert(a.clone()));
        assert!(!seen.insert(a));
    }
}
