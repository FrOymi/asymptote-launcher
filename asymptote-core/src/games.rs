//! Менеджер запущенных игр.
//!
//! Для UI мало просто «запустить процесс»: нужно знать, какие игры сейчас идут, уметь остановить
//! конкретную и получать события — запуск, строки лога, выход. Всё это делает `GameManager`;
//! события приходят в один колбэк и сериализуются в JSON для фронтенда.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use tokio::sync::oneshot;


use crate::auth::Account;
use crate::error::Result;
use crate::launch::{window, GameLogLine, LaunchSettings, LogCallback, LogStream};
use crate::mojang::resolve::ResolvedVersion;
use crate::Core;

/// Идентификатор запущенной игры в рамках работы лаунчера (1, 2, 3, ...).
pub type GameId = u64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum GameEvent {
    /// Процесс создан.
    Started { game_id: GameId, pid: Option<u32>, version: String },
    /// Окно игры появилось на экране. Не приходит, если игра закрылась раньше.
    WindowShown { game_id: GameId },
    /// Строка вывода игры.
    Log { game_id: GameId, stream: LogStream, line: String },
    /// Процесс завершился. `killed` — его остановили через `GameManager::kill`;
    /// `exit_code` бывает `None`, если процесс убит сигналом.
    Exited { game_id: GameId, exit_code: Option<i32>, killed: bool },
}

pub type GameEventCallback = Arc<dyn Fn(GameEvent) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningGameInfo {
    pub game_id: GameId,
    pub version: String,
    pub pid: Option<u32>,
}

/// Пока игра не зарегистрирована и событие `Started` не отправлено, строки лога копятся здесь:
/// интерфейс никогда не получит `Log` для игры, о которой ещё не слышал.
#[derive(Default)]
struct StartGate {
    started: bool,
    queued: Vec<GameEvent>,
}

struct RunningGame {
    version: String,
    pid: Option<u32>,
    kill: Option<oneshot::Sender<()>>,
}

#[derive(Default)]
struct Inner {
    next_id: AtomicU64,
    running: Mutex<HashMap<GameId, RunningGame>>,
}

/// Дёшево клонируется (внутри `Arc`): один экземпляр кладётся в состояние приложения.
#[derive(Clone, Default)]
pub struct GameManager {
    inner: Arc<Inner>,
}

impl GameManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Запускает игру и сразу возвращает её id; дальнейшее (лог, выход) приходит событиями в `on_event`.
    pub async fn start(
        &self,
        core: &Core,
        version: &ResolvedVersion,
        account: &Account,
        game_dir: &Path,
        settings: &LaunchSettings,
        on_event: GameEventCallback,
    ) -> Result<GameId> {
        let game_id = self.inner.next_id.fetch_add(1, Ordering::SeqCst) + 1;

        let gate: Arc<Mutex<StartGate>> = Arc::default();
        let window_hint: Arc<AtomicBool> = Arc::default();
        let on_log: LogCallback = {
            let (gate, sink, hint) = (Arc::clone(&gate), Arc::clone(&on_event), Arc::clone(&window_hint));
            Arc::new(move |l: GameLogLine| {
                if window::log_hints_at_window(&l.line) {
                    hint.store(true, Ordering::Relaxed);
                }
                let event = GameEvent::Log { game_id, stream: l.stream, line: l.line };
                let mut gate = gate.lock().unwrap_or_else(|e| e.into_inner());
                if gate.started {
                    sink(event);
                } else {
                    gate.queued.push(event);
                }
            })
        };
        let mut process = core.launch(version, account, game_dir, settings, on_log).await?;

        let (kill_tx, kill_rx) = oneshot::channel();
        let pid = process.id();
        self.lock().insert(game_id, RunningGame { version: version.id.clone(), pid, kill: Some(kill_tx) });
        {
            // Сначала `Started`, затем накопленные строки; замок не даёт новым строкам обогнать их.
            let mut gate = gate.lock().unwrap_or_else(|e| e.into_inner());
            on_event(GameEvent::Started { game_id, pid, version: version.id.clone() });
            gate.started = true;
            for event in gate.queued.drain(..) {
                on_event(event);
            }
        }

        // Фоновая задача ждёт окна и выхода игры, убирает её из списка и сообщает об этом.
        let manager = self.clone();
        tokio::spawn(async move {
            let started = Instant::now();
            let mut check = tokio::time::interval(window::CHECK_EVERY);
            let mut shown = false;
            let exit = process.wait_or_kill(kill_rx);
            tokio::pin!(exit);
            let result = loop {
                tokio::select! {
                    result = &mut exit => break result,
                    _ = check.tick(), if !shown => {
                        shown = window::is_shown(pid, started.elapsed(), window_hint.load(Ordering::Relaxed));
                        if shown {
                            on_event(GameEvent::WindowShown { game_id });
                        }
                    }
                }
            };
            let (exit_code, killed) = result.unwrap_or_else(|err| {
                tracing::warn!(%err, game_id, "waiting for the game failed");
                (None, false)
            });
            // `wait_or_kill` вернулся только после того, как все строки вывода доставлены, поэтому
            // `Exited` всегда приходит последним.
            manager.lock().remove(&game_id);
            on_event(GameEvent::Exited { game_id, exit_code, killed });
        });

        Ok(game_id)
    }

    /// Запущенные сейчас игры (по возрастанию id).
    pub fn running(&self) -> Vec<RunningGameInfo> {
        let mut list: Vec<_> = self
            .lock()
            .iter()
            .map(|(id, g)| RunningGameInfo { game_id: *id, version: g.version.clone(), pid: g.pid })
            .collect();
        list.sort_by_key(|g| g.game_id);
        list
    }

    /// Просит остановить игру. `false`, если такой игры нет (уже завершилась) или остановка уже запрошена.
    /// О результате сообщит событие `Exited` с `killed: true`.
    pub fn kill(&self, game_id: GameId) -> bool {
        let sender = self.lock().get_mut(&game_id).and_then(|g| g.kill.take());
        sender.is_some_and(|tx| tx.send(()).is_ok())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<GameId, RunningGame>> {
        self.inner.running.lock().unwrap_or_else(|e| e.into_inner())
    }
}
