//! Консольный запуск ядра — замена `run()` из прототипа.
//!
//!   cargo run --example launch -- [версия] [ник]
//!
//! Без аргументов ставит и запускает последний релиз под ником `Player`.

use std::sync::Arc;

use asymptote_core::{Account, CancellationToken, Core, LaunchSettings, LauncherPaths, ProgressEvent};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();

    let mut args = std::env::args().skip(1);
    let version_arg = args.next();
    let username = args.next().unwrap_or_else(|| "Player".to_string());

    let core = Core::new(LauncherPaths::default_location()?)?;
    println!("Data directory: {}", core.paths().root().display());

    let version_id = match version_arg {
        Some(id) => id,
        None => core.fetch_version_list().await?.latest.release,
    };
    println!("Version: {version_id}");

    let progress = Arc::new(|event: ProgressEvent| match event {
        ProgressEvent::Stage { stage } => println!("== {stage:?}"),
        ProgressEvent::Download { done_files, total_files, done_bytes, total_bytes } => {
            println!("   {done_files}/{total_files} files, {:.1}/{:.1} MB", mb(done_bytes), mb(total_bytes));
        }
    });
    // Установлена — загрузится с диска без сети; нет — установится.
    let version = core.ensure_installed(&version_id, progress, CancellationToken::new()).await?;

    let account = Account::offline(username);
    let game_dir = core.paths().instance_dir("default");
    let settings = LaunchSettings::default();

    let command = core.prepare_launch(&version, &account, &game_dir, &settings).await?;
    println!("Command: {}", command.display_masked());

    let on_log = Arc::new(|line: asymptote_core::GameLogLine| println!("[game] {}", line.line));
    let mut game = core.launch(&version, &account, &game_dir, &settings, on_log).await?;
    let code = game.wait().await?;
    println!("Minecraft exited with code {code:?}");
    Ok(())
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1024.0 / 1024.0
}
