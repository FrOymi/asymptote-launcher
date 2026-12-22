// В готовой программе на Windows не открываем чёрное окно консоли.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod account;
mod commands;
mod config;
mod error;
mod folders;
mod login_window;
mod settings;
mod state;

use asymptote_core::LauncherPaths;
use tauri::Manager;

fn main() {
    tracing_subscriber::fmt::init();

    let mut builder = tauri::Builder::default();
    // Второй запуск не открывает второе окно (два лаунчера писали бы в одни файлы), а показывает первое.
    // У проверочного лаунчера своя папка, поэтому он может работать рядом с настоящим.
    if config::test_home().is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }));
    }
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let home = match config::test_home() {
                Some(home) => home,
                None => {
                    let new = LauncherPaths::default_location()?.root().to_path_buf();
                    folders::launcher_home(new, &app.path().app_config_dir()?, &app.path().app_data_dir()?)
                }
            };
            let state = state::AppState::load(home)?;
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::refresh_versions,
            commands::library,
            commands::save_settings,
            commands::play,
            commands::install,
            commands::cancel_job,
            commands::kill_game,
            commands::delete_version,
            commands::create_build,
            commands::update_build,
            commands::delete_build,
            commands::repair_launcher,
            commands::open_folder,
            commands::pick_data_dir,
            commands::reset_data_dir,
            commands::pick_java,
            commands::check_session,
            commands::login_window,
            commands::login_start,
            commands::login_open_page,
            commands::login_wait,
            commands::login_cancel,
            commands::logout,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the application");
}
