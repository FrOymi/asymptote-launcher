//! Запуск процесса игры и перехват его вывода.

use std::process::Stdio;
use std::sync::Arc;

use std::time::Duration;

use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;

use super::log4j::Log4jDecoder;
use super::{redact, LaunchCommand};
use crate::error::{IoContext, Result};
use crate::platform::hide_console_tokio;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LogStream {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, Serialize)]
pub struct GameLogLine {
    pub stream: LogStream,
    pub line: String,
}

/// Колбэк для строк вывода игры (в Tauri — `app.emit("game-log", line)`).
pub type LogCallback = Arc<dyn Fn(GameLogLine) + Send + Sync>;

/// Сколько ждём, пока фоновые читатели вывода закончат после выхода игры. Они завершаются сами, когда
/// закрываются каналы stdout/stderr; лимит нужен на случай, если игра оставила после себя дочерний процесс,
/// который держит канал открытым.
const OUTPUT_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

pub struct GameProcess {
    child: Child,
    readers: Vec<JoinHandle<()>>,
}

impl GameProcess {
    pub fn id(&self) -> Option<u32> {
        self.child.id()
    }

    /// Ждёт завершения игры и возвращает код выхода (`None`, если процесс убит сигналом).
    /// К моменту возврата все строки вывода игры уже переданы в колбэк.
    pub async fn wait(&mut self) -> Result<Option<i32>> {
        let code = self.child.wait().await?.code();
        self.drain_output().await;
        Ok(code)
    }

    pub async fn kill(&mut self) -> Result<()> {
        self.child.kill().await?;
        self.drain_output().await;
        Ok(())
    }

    /// Дожидается, пока читатели stdout/stderr доставят последние строки (не дольше `OUTPUT_DRAIN_TIMEOUT`).
    async fn drain_output(&mut self) {
        let readers: Vec<_> = self.readers.drain(..).collect();
        let _ = tokio::time::timeout(OUTPUT_DRAIN_TIMEOUT, futures::future::join_all(readers)).await;
    }

    /// Ждёт завершения игры, но если по `kill_request` пришёл сигнал — завершает её принудительно.
    /// Возвращает код выхода и признак «игру убили мы».
    ///
    /// Если отправитель сигнала удалён (никто больше не сможет остановить игру), просто ждёт выхода.
    pub async fn wait_or_kill(&mut self, kill_request: tokio::sync::oneshot::Receiver<()>) -> Result<(Option<i32>, bool)> {
        let (code, killed) = tokio::select! {
            status = self.child.wait() => (status?.code(), false),
            request = kill_request => {
                if request.is_ok() {
                    self.child.start_kill()?;
                    (self.child.wait().await?.code(), true)
                } else {
                    // отправитель удалён: остановить игру уже некому, просто ждём её выхода
                    (self.child.wait().await?.code(), false)
                }
            }
        };
        self.drain_output().await;
        Ok((code, killed))
    }
}

/// Запускает игру. Нужен работающий tokio runtime (вывод читают фоновые задачи).
pub fn spawn_game(command: &LaunchCommand, on_log: LogCallback) -> Result<GameProcess> {
    let mut cmd = Command::new(&command.program);
    cmd.args(&command.args)
        .current_dir(&command.working_dir)
        .envs(command.env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console_tokio(&mut cmd);

    tracing::info!(command = %command.display_masked(), "launching game");
    let mut child = cmd.spawn().at(&command.program)?;

    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(forward_lines(stdout, LogStream::Stdout, command.secrets.clone(), Arc::clone(&on_log)));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(forward_lines(stderr, LogStream::Stderr, command.secrets.clone(), on_log));
    }
    Ok(GameProcess { child, readers })
}

fn forward_lines<R>(reader: R, stream: LogStream, secrets: Vec<String>, on_log: LogCallback) -> JoinHandle<()>
where
    R: AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut reader = BufReader::new(reader);
        let mut buffer = Vec::new();
        let mut decoder = Log4jDecoder::default();
        let emit = |line: String| on_log(GameLogLine { stream, line: redact(&line, &secrets) });
        loop {
            buffer.clear();
            match reader.read_until(b'\n', &mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            // lossy: вывод может быть не в UTF-8 (например, кодовая страница Windows)
            let line = String::from_utf8_lossy(&buffer).trim_end_matches(['\r', '\n']).to_string();
            decoder.push(&line).into_iter().for_each(&emit);
        }
        decoder.finish().into_iter().for_each(&emit); // недописанное событие упавшей игры тоже нужно показать
    })
}

