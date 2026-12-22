//! Появилось ли окно игры. От запуска процесса до окна проходит от секунды до пары минут (модов много, диск медленный),
//! и всё это время игрок должен видеть лаунчер, а не пустой стол.

use std::time::Duration;

/// Как часто проверяем.
pub(crate) const CHECK_EVERY: Duration = Duration::from_millis(100);

/// Сразу после создания окна игра пишет в журнал версию LWJGL. Нужно там, где чужие окна не видны.
pub(crate) fn log_hints_at_window(line: &str) -> bool {
    line.contains("LWJGL")
}

/// Есть ли у процесса видимое окно. Мелкие служебные окна Java не считаются.
#[cfg(windows)]
pub(crate) fn is_shown(pid: Option<u32>, _waited: Duration, _hinted: bool) -> bool {
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible};

    const SMALLEST: i32 = 100;
    struct Search {
        pid: u32,
        found: bool,
    }

    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` — указатель на `Search` ниже, он жив, пока работает `EnumWindows`.
        let search = unsafe { &mut *(search as *mut Search) };
        let mut owner = 0;
        let mut area = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: обе ссылки указывают на живые переменные; закрывшееся окно функции просто не найдут.
        let visible = unsafe {
            GetWindowThreadProcessId(window, &mut owner);
            owner == search.pid && IsWindowVisible(window) != 0 && GetWindowRect(window, &mut area) != 0
        };
        search.found = visible && area.right - area.left >= SMALLEST && area.bottom - area.top >= SMALLEST;
        BOOL::from(!search.found) // ноль прекращает перебор
    }

    let Some(pid) = pid else { return false };
    let mut search = Search { pid, found: false };
    // SAFETY: `look` вызывается только до возврата из `EnumWindows`, `search` всё это время жив.
    unsafe { EnumWindows(Some(look), &mut search as *mut Search as LPARAM) };
    search.found
}

/// Чужие окна здесь не видны: судим по журналу, а если он молчит, через минуту считаем, что окно открылось.
#[cfg(not(windows))]
pub(crate) fn is_shown(_pid: Option<u32>, waited: Duration, hinted: bool) -> bool {
    hinted || waited > Duration::from_secs(60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_without_windows_is_not_shown() {
        assert!(!is_shown(Some(std::process::id()), Duration::ZERO, false));
        assert!(!is_shown(None, Duration::ZERO, false));
    }

    #[test]
    fn log_hint() {
        assert!(log_hints_at_window("[Render thread/INFO]: Backend library: LWJGL version 3.3.3"));
        assert!(log_hints_at_window("LWJGL Version: 2.9.4"));
        assert!(!log_hints_at_window("Setting user: Steve"));
    }
}
