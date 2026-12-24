//! События прогресса для UI.
//!
//! Ядро ничего не знает про Tauri: оно просто вызывает колбэк. В Tauri-команде это выглядит так:
//! `Arc::new(move |event| { let _ = app.emit("install-progress", event); })`

use std::sync::Arc;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallStage {
    ResolvingVersion,
    /// Моды и настройки готовой сборки.
    Modpack,
    CoreFiles,
    Assets,
    Natives,
    JavaRuntime,
    /// Forge и NeoForge собирают свои файлы.
    ModLoader,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ProgressEvent {
    Stage { stage: InstallStage },
    Download { done_files: usize, total_files: usize, done_bytes: u64, total_bytes: u64 },
}

pub type ProgressCallback = Arc<dyn Fn(ProgressEvent) + Send + Sync>;

/// Колбэк-пустышка, если прогресс не нужен.
pub fn noop_progress() -> ProgressCallback {
    Arc::new(|_| {})
}
