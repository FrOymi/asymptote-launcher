//! Окно установщика Asymptote для Windows. Собирается командой `npm run setup` в папке `app`.
#![cfg_attr(not(test), windows_subsystem = "windows")]

#[cfg(windows)]
mod install;
#[cfg(windows)]
mod paint;
#[cfg(windows)]
mod texts;
#[cfg(windows)]
mod window;

#[cfg(windows)]
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    // Запуск с ключами (`/S` — установка без окна) понимает стандартный установщик.
    // Он же работает с программами экранного чтения: нарисованное окно они не прочитают.
    // С ключом `--update` установщик запускает сам лаунчер: окно всё делает без нажатий и открывает лаунчер снова.
    let update = args.first().is_some_and(|arg| arg == "--update");
    if update {
        texts::choose(args.get(1).and_then(|language| language.to_str()));
    }
    let code = if (!args.is_empty() && !update) || screen_reader() || window::run(update).is_err() {
        install::standard(if update { ["/P", "/UPDATE", "/R"].map(Into::into).to_vec() } else { args }.into_iter())
    } else {
        0
    };
    std::process::exit(code);
}

#[cfg(windows)]
fn screen_reader() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETSCREENREADER};
    let mut on = windows::core::BOOL(0);
    let asked = unsafe { SystemParametersInfoW(SPI_GETSCREENREADER, 0, Some((&raw mut on).cast()), Default::default()) };
    asked.is_ok() && on.as_bool()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Установщик собирается только для Windows");
}
