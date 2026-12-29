#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
mod macos;

use crate::capture::{PhysRect, ScreenCapture};

pub fn init_dpi_awareness() {
    #[cfg(windows)]
    windows::init_dpi_awareness();
    #[cfg(target_os = "macos")]
    macos::init_dpi_awareness();
}

pub fn capture_virtual_screen(detect_windows: bool) -> Result<ScreenCapture, String> {
    #[cfg(windows)]
    {
        windows::capture_virtual_screen(detect_windows)
    }
    #[cfg(target_os = "macos")]
    {
        macos::capture_virtual_screen(detect_windows)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = detect_windows;
        Err("当前平台暂未实现原生截屏后端".to_owned())
    }
}

pub fn get_cursor_pos() -> (i32, i32) {
    #[cfg(windows)]
    {
        windows::get_cursor_pos()
    }
    #[cfg(target_os = "macos")]
    {
        macos::get_cursor_pos()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        (0, 0)
    }
}

pub fn move_cursor_by(dx: i32, dy: i32) {
    #[cfg(windows)]
    windows::move_cursor_by(dx, dy);
    #[cfg(target_os = "macos")]
    macos::move_cursor_by(dx, dy);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (dx, dy);
    }
}

/// Ensure a window titled `title` spans exact physical virtual desktop bounds (multi-monitor + DPI).
pub fn position_overlay_window_physical(title: &str, rect: PhysRect) -> bool {
    #[cfg(windows)]
    {
        windows::position_overlay_window_physical(title, rect)
    }
    #[cfg(not(windows))]
    {
        let _ = (title, rect);
        false
    }
}

/// Immediately hide an overlay HWND so modal dialogs (e.g. Ctrl+S Save) are never covered.
pub fn hide_window_by_title(title: &str) {
    #[cfg(windows)]
    windows::hide_window_by_title(title);
    #[cfg(not(windows))]
    {
        let _ = title;
    }
}

/// Apply platform click-through style to a pin window if needed (egui MousePassthrough handles macOS).
pub fn set_window_click_through_by_title(title: &str, enabled: bool) {
    #[cfg(windows)]
    windows::set_window_click_through_by_title(title, enabled);
    #[cfg(not(windows))]
    {
        let _ = (title, enabled);
    }
}

pub fn is_auto_start_enabled() -> bool {
    #[cfg(windows)]
    {
        windows::is_auto_start_enabled()
    }
    #[cfg(target_os = "macos")]
    {
        macos::is_auto_start_enabled()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        false
    }
}

pub fn set_auto_start(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::set_auto_start(enabled)
    }
    #[cfg(target_os = "macos")]
    {
        macos::set_auto_start(enabled)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = enabled;
        Err("当前平台暂不支持开机自动启动配置".to_owned())
    }
}

pub struct SingleInstanceGuard {
    #[cfg(windows)]
    _inner: windows::SingleInstanceGuard,
    #[cfg(target_os = "macos")]
    _inner: macos::SingleInstanceGuard,
}

pub fn acquire_single_instance(signal_existing: bool) -> Option<SingleInstanceGuard> {
    #[cfg(windows)]
    {
        windows::acquire_single_instance(signal_existing)
            .map(|inner| SingleInstanceGuard { _inner: inner })
    }
    #[cfg(target_os = "macos")]
    {
        macos::acquire_single_instance(signal_existing)
            .map(|inner| SingleInstanceGuard { _inner: inner })
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = signal_existing;
        Some(SingleInstanceGuard {})
    }
}

#[cfg(all(test, windows))]
pub(crate) fn acquire_single_instance_for_test(
    mutex_name: &str,
    event_name: &str,
    signal_existing: bool,
) -> Option<SingleInstanceGuard> {
    windows::acquire_single_instance_with_names(mutex_name, event_name, signal_existing)
        .map(|inner| SingleInstanceGuard { _inner: inner })
}

pub fn poll_activate_signal() -> bool {
    #[cfg(windows)]
    {
        windows::poll_activate_signal()
    }
    #[cfg(target_os = "macos")]
    {
        macos::poll_activate_signal()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        false
    }
}

/// Cross-platform wrapper around the async UI Automation element scanner.
pub struct ElementScanner {
    #[cfg(windows)]
    inner: windows::UiaElementScanner,
}

impl ElementScanner {
    pub fn new(origin_x: i32, origin_y: i32) -> Self {
        #[cfg(windows)]
        {
            Self {
                inner: windows::UiaElementScanner::new(origin_x, origin_y),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (origin_x, origin_y);
            Self {}
        }
    }

    pub fn request_window(&mut self, hwnd: isize, parent_rect: PhysRect) {
        #[cfg(windows)]
        self.inner.request_window(hwnd, parent_rect);
        #[cfg(not(windows))]
        {
            let _ = (hwnd, parent_rect);
        }
    }

    pub fn get_rects(&self, hwnd: isize) -> Option<Vec<PhysRect>> {
        #[cfg(windows)]
        {
            self.inner.get_rects(hwnd)
        }
        #[cfg(not(windows))]
        {
            let _ = hwnd;
            None
        }
    }
}

/// Trim unused heap/working-set pages when returning to idle tray state.
pub fn trim_process_memory() {
    #[cfg(windows)]
    windows::trim_process_memory();
    #[cfg(target_os = "macos")]
    macos::trim_process_memory();
}

pub fn is_pid_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        windows::is_pid_alive(pid)
    }
    #[cfg(target_os = "macos")]
    {
        macos::is_pid_alive(pid)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = pid;
        false
    }
}

/// Memory-map a system CJK font read-only once for the process lifetime so both egui UI and
/// image export share the exact same OS file-backed pages with ~0 private heap overhead.
pub fn load_system_cjk_font_static() -> Option<&'static [u8]> {
    use std::sync::OnceLock;
    static FONT_SLICE: OnceLock<Option<&'static [u8]>> = OnceLock::new();

    *FONT_SLICE.get_or_init(|| {
        #[cfg(windows)]
        let candidates = [
            r"C:\Windows\Fonts\msyh.ttc",
            r"C:\Windows\Fonts\msyh.ttf",
            r"C:\Windows\Fonts\simhei.ttf",
            r"C:\Windows\Fonts\simsun.ttc",
            r"C:\Windows\Fonts\Deng.ttf",
            r"C:\Windows\Fonts\seguisb.ttf",
            r"C:\Windows\Fonts\arial.ttf",
        ];
        #[cfg(target_os = "macos")]
        let candidates = [
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/STHeiti Medium.ttc",
            "/System/Library/Fonts/Supplemental/Songti.ttc",
            "/System/Library/Fonts/Helvetica.ttc",
        ];
        #[cfg(all(unix, not(target_os = "macos")))]
        let candidates = [
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ];

        for path in candidates {
            #[cfg(windows)]
            if let Some(mapped) = windows::mmap_readonly_static(path) {
                return Some(mapped);
            }
            #[cfg(target_os = "macos")]
            if let Some(mapped) = macos::mmap_readonly_static(path) {
                return Some(mapped);
            }
            if let Ok(bytes) = std::fs::read(path) {
                if !bytes.is_empty() {
                    return Some(Box::leak(bytes.into_boxed_slice()));
                }
            }
        }
        None
    })
}
