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
mod uninstall;
mod update;

use asymptote_core::LauncherPaths;
use tauri::{Manager, WebviewWindowBuilder};

fn main() {
    tracing_subscriber::fmt::init();
    let args: Vec<String> = std::env::args_os().skip(1).map(|arg| arg.to_string_lossy().into_owned()).collect();
    if let Some(code) = uninstall::from_args(&args, std::env::current_exe().ok()) {
        std::process::exit(code);
    }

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
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let home = match config::test_home() {
                Some(home) => home,
                None => {
                    let usual = LauncherPaths::default_location()?.root().to_path_buf();
                    let home = folders::installed_dir(std::env::current_exe().ok()).unwrap_or_else(|| usual.clone());
                    let old_places = match config::test_old_home() {
                        Some(old) => vec![old],
                        // Прежние места: сначала последнее из них. Обычная папка — на случай, если программу
                        // поставили в другую, а миры остались здесь.
                        None => vec![
                            usual,
                            app.path().data_dir()?.join("AsymptoteLauncher"),
                            app.path().app_data_dir()?,
                            app.path().app_config_dir()?,
                        ],
                    };
                    folders::gather(home, &old_places)
                }
            };
            let cache = folders::window_cache(&home);
            update::clean(&home);
            app.manage(state::AppState::load(home)?);

            // Окно создаём сами, а не по настройкам Tauri: его кэш должен лежать в папке лаунчера.
            let window = app.config().app.windows[0].clone();
            WebviewWindowBuilder::from_config(app.handle(), &window)?.data_directory(cache).build()?;
            #[cfg(windows)]
            {
                // Кэш окна прежних версий. Больше ничего в этой папке нет; непустую она не удалит.
                let old_cache = app.path().app_local_data_dir()?;
                std::thread::spawn(move || {
                    let _ = std::fs::remove_dir_all(old_cache.join("EBWebView"));
                    let _ = std::fs::remove_dir(old_cache);
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::refresh_versions,
            commands::library,
            commands::loader_choices,
            commands::save_settings,
            commands::play,
            commands::install,
            commands::cancel_job,
            commands::kill_game,
            commands::delete_version,
            commands::create_build,
            commands::update_build,
            commands::delete_build,
            commands::content,
            commands::add_content,
            commands::enable_mod,
            commands::remove_content,
            commands::search_content,
            commands::installed_projects,
            commands::install_content,
            commands::install_needed,
            commands::shader_mod,
            commands::open_project,
            commands::search_packs,
            commands::pack_versions,
            commands::create_pack,
            commands::open_pack,
            commands::repair_launcher,
            commands::check_update,
            commands::install_update,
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
