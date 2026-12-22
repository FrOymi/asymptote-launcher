//! Окно со страницей входа Microsoft.
//!
//! Страница чужая, поэтому окну не даны никакие права: в `capabilities` записано только главное окно, команды лаунчера
//! отсюда не вызвать. Окно без памяти (`incognito`): после «Выйти» на компьютере не остаётся вошедшего аккаунта.

use std::sync::atomic::{AtomicU32, Ordering};

use asymptote_core::{BrowserLogin, CancellationToken, CoreError};
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::mpsc;

use crate::config;
use crate::error::{AppError, AppResult};
use crate::folders;
use crate::settings::Language;
use crate::state::AppState;

/// Показывает страницу и ждёт, пока Microsoft вернёт ответ. К моменту возврата окно уже закрыто.
pub async fn ask(app: &AppHandle, login: &BrowserLogin, cancel: &CancellationToken) -> AppResult<Url> {
    let title = match app.state::<AppState>().settings().language() {
        Language::Ru => "Вход в аккаунт Microsoft",
        Language::En => "Microsoft account sign-in",
    };
    // `Some` — ответ Microsoft, `None` — пользователь закрыл окно.
    let (sender, mut answers) = mpsc::unbounded_channel::<Option<Url>>();
    // Прежнее окно может ещё закрываться, поэтому имя каждый раз новое.
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let label = format!("login-{}", NUMBER.fetch_add(1, Ordering::Relaxed));

    let (finished, on_answer) = (login.clone(), sender.clone());
    let browser = app.clone();
    let mut window = WebviewWindowBuilder::new(app, label, WebviewUrl::External(login.url.clone()))
        .title(title)
        .inner_size(500.0, 680.0)
        .min_inner_size(400.0, 520.0)
        .maximizable(false)
        .incognito(true)
        .data_directory(folders::window_cache(app.state::<AppState>().home()))
        .on_navigation(move |url| {
            if finished.is_finished_by(url) {
                let _ = on_answer.send(Some(url.clone()));
                return false; // сама страница возврата пустая, показывать её незачем
            }
            // `about:` нужен страницам Microsoft для внутренних рамок.
            url.scheme() == "https" || url.scheme() == "about" || config::dev_server().is_some()
        })
        // Справка и условия откроются в обычном браузере, а не заменят собой вход.
        .on_new_window(move |url, _| {
            if url.scheme() == "https" {
                let _ = browser.opener().open_url(url, None::<&str>);
            }
            NewWindowResponse::Deny
        })
        // Адресной строки нет, поэтому сайт, которому вводят пароль, виден в заголовке.
        .on_page_load(move |window, page| {
            if page.event() == PageLoadEvent::Started {
                if let Some(host) = page.url().host_str() {
                    let _ = window.set_title(&format!("{title} · {host}"));
                }
            }
        });
    let main = app.get_webview_window("main");
    if let Some(main) = &main {
        window = window.parent(main).map_err(window_error)?;
        // По центру лаунчера, а не экрана: мониторов может быть несколько.
        if let (Ok(at), Ok(size), Ok(scale)) = (main.outer_position(), main.outer_size(), main.scale_factor()) {
            let (at, size) = (at.to_logical::<f64>(scale), size.to_logical::<f64>(scale));
            window = window.position(at.x + (size.width - 500.0) / 2.0, (at.y + (size.height - 710.0) / 2.0).max(0.0));
        }
    }
    let window = window.build().map_err(window_error)?;
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            let _ = sender.send(None);
        }
    });

    let answer = tokio::select! {
        answer = answers.recv() => answer.flatten(),
        _ = cancel.cancelled() => None,
    };
    let _ = window.destroy();
    if let Some(main) = main {
        let _ = main.set_focus();
    }
    answer.ok_or_else(|| CoreError::Cancelled.into())
}

fn window_error(err: tauri::Error) -> AppError {
    AppError::new("login_window", err.to_string())
}
