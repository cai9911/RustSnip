use crate::capture::{PhysRect, ScreenCapture, WindowRect};
use image::RgbaImage;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::{mpsc, Arc, Mutex};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS,
    GENERIC_READ, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, POINT, RECT, WAIT_OBJECT_0,
};
use windows_sys::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HDC, HMONITOR, MONITORINFO, SRCCOPY,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetFileSizeEx, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, OPEN_EXISTING,
};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, SAFEARRAY,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, GetProcessHeap, HeapCompact, MapViewOfFile, FILE_MAP_READ, PAGE_READONLY,
};
use windows_sys::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElement,
    SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, GetCurrentProcess, GetCurrentProcessId, OpenEventW, OpenProcess,
    SetEvent, SetProcessWorkingSetSize, WaitForSingleObject, EVENT_MODIFY_STATE,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::System::Variant::{VariantClear, VARIANT, VT_ARRAY, VT_BOOL, VT_R8};
use windows_sys::Win32::UI::Accessibility::{
    AutomationElementMode_None, ConditionType_True, TreeScope_Element,
    UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId, UiaCacheRequest, UiaCondition,
    UiaFind, UiaFindParams, UiaNodeFromHandle, UiaNodeRelease, HUIANODE,
};
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, FindWindowW, GetClassNameW, GetCursorPos,
    GetLayeredWindowAttributes, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, SetCursorPos, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE,
    GWL_STYLE, HWND_TOPMOST, LWA_ALPHA, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SW_HIDE, WS_CHILD, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT,
};

pub fn init_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn virtual_screen_rect() -> PhysRect {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        PhysRect::new(vx, vy, vw.max(1), vh.max(1))
    }
}

pub fn get_cursor_pos() -> (i32, i32) {
    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut pt) != 0 {
            (pt.x, pt.y)
        } else {
            (0, 0)
        }
    }
}

pub fn move_cursor_by(dx: i32, dy: i32) {
    let (x, y) = get_cursor_pos();
    unsafe {
        let _ = SetCursorPos(x + dx, y + dy);
    }
}

pub fn capture_virtual_screen(detect_windows: bool) -> Result<ScreenCapture, String> {
    let vrect = virtual_screen_rect();
    let (vx, vy, vw, vh) = (vrect.x, vrect.y, vrect.width, vrect.height);
    if vw <= 0 || vh <= 0 {
        return Err("无法获取有效的虚拟屏幕尺寸".to_owned());
    }

    let windows = if detect_windows {
        enumerate_visible_windows(vx, vy, vw, vh)
    } else {
        Vec::new()
    };

    let rgba_bytes = unsafe {
        let screen_dc = GetDC(std::ptr::null_mut());
        if screen_dc.is_null() {
            return Err("GetDC(NULL) 失败".to_owned());
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            return Err("CreateCompatibleDC 失败".to_owned());
        }
        let bitmap = CreateCompatibleBitmap(screen_dc, vw, vh);
        if bitmap.is_null() {
            DeleteDC(mem_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            return Err("CreateCompatibleBitmap 失败".to_owned());
        }

        let old_obj = SelectObject(mem_dc, bitmap);
        let ok = BitBlt(mem_dc, 0, 0, vw, vh, screen_dc, vx, vy, SRCCOPY | CAPTUREBLT);
        if ok == 0 {
            SelectObject(mem_dc, old_obj);
            DeleteObject(bitmap);
            DeleteDC(mem_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            return Err("BitBlt 抓屏失败".to_owned());
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: vw,
                biHeight: -vh, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed()],
        };

        let mut buf = vec![0u8; (vw as usize) * (vh as usize) * 4];
        let scanlines = GetDIBits(
            mem_dc,
            bitmap,
            0,
            vh as u32,
            buf.as_mut_ptr() as *mut _,
            &mut bmi,
            DIB_RGB_COLORS,
        );

        SelectObject(mem_dc, old_obj);
        DeleteObject(bitmap);
        DeleteDC(mem_dc);
        ReleaseDC(std::ptr::null_mut(), screen_dc);

        if scanlines == 0 {
            return Err("GetDIBits 读取像素失败".to_owned());
        }

        // Convert BGRA -> RGBA and force opaque alpha = 255
        for px in buf.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        buf
    };

    let image = RgbaImage::from_raw(vw as u32, vh as u32, rgba_bytes)
        .ok_or_else(|| "构造 RGBA 图像失败".to_owned())?;

    Ok(ScreenCapture {
        image: Arc::new(image),
        origin_x: vx,
        origin_y: vy,
        width: vw as u32,
        height: vh as u32,
        windows,
    })
}

struct EnumState {
    vx: i32,
    vy: i32,
    bounds: PhysRect,
    own_pid: u32,
    monitors: Vec<PhysRect>,
    windows: Vec<WindowRect>,
}

fn enumerate_visible_windows(vx: i32, vy: i32, vw: i32, vh: i32) -> Vec<WindowRect> {
    let mut state = EnumState {
        vx,
        vy,
        bounds: PhysRect::new(0, 0, vw, vh),
        own_pid: unsafe { GetCurrentProcessId() },
        monitors: Vec::with_capacity(4),
        windows: Vec::with_capacity(64),
    };

    unsafe {
        // Gather monitor rectangles first so we can detect invisible fullscreen overlay shells
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(enum_monitor_proc),
            &mut state as *mut EnumState as LPARAM,
        );
        EnumWindows(
            Some(enum_window_proc),
            &mut state as *mut EnumState as LPARAM,
        );
    }

    // Append monitor bounds at the very end as bare-desktop fallback
    for (idx, mrect) in state.monitors.into_iter().enumerate() {
        let title = if idx == 0 {
            "显示器全屏".to_owned()
        } else {
            format!("显示器 {} 全屏", idx + 1)
        };
        state.windows.push(WindowRect {
            hwnd: 0,
            title,
            rect: mrect,
            children: Vec::new(),
            is_monitor: true,
        });
    }

    state.windows
}

unsafe extern "system" fn enum_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = &mut *(lparam as *mut EnumState);

    if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 || IsWindowEnabled(hwnd) == 0 {
        return 1;
    }

    // Never track our own RustSnip windows
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == state.own_pid {
        return 1;
    }

    // Skip cloaked UWP / virtual desktop background windows
    let mut cloaked: u32 = 0;
    let hr = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED as u32,
        &mut cloaked as *mut u32 as *mut _,
        std::mem::size_of::<u32>() as u32,
    );
    if hr == 0 && cloaked != 0 {
        return 1;
    }

    let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
    if (style & WS_CHILD) != 0 {
        return 1;
    }

    let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    // Skip click-through transparent overlays (NVIDIA GeForce Overlay, Game Bar, OSD, etc.)
    if (ex_style & WS_EX_TRANSPARENT) != 0 {
        return 1;
    }

    // Skip fully/nearly invisible layered windows
    if (ex_style & WS_EX_LAYERED) != 0 {
        let mut alpha: u8 = 255;
        let mut flags: u32 = 0;
        if GetLayeredWindowAttributes(hwnd, std::ptr::null_mut(), &mut alpha, &mut flags) != 0
            && (flags & LWA_ALPHA) != 0
            && alpha < 16
        {
            return 1;
        }
    }

    let class_name = get_window_class(hwnd);
    let is_taskbar =
        class_name == "Shell_TrayWnd" || class_name == "Shell_SecondaryTrayWnd";

    // Allow taskbar (which has WS_EX_TOOLWINDOW), skip all other tool windows
    if !is_taskbar && (ex_style & WS_EX_TOOLWINDOW) != 0 {
        return 1;
    }

    if is_ignored_window_class(&class_name) {
        return 1;
    }

    let mut title = get_window_title(hwnd);
    if is_ignored_window_title(&title) {
        return 1;
    }

    if is_taskbar && title.is_empty() {
        title = "任务栏".to_owned();
    }

    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let dwm_ok = DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS as u32,
        &mut rect as *mut RECT as *mut _,
        std::mem::size_of::<RECT>() as u32,
    );
    if dwm_ok != 0 && GetWindowRect(hwnd, &mut rect) == 0 {
        return 1;
    }

    let local = PhysRect::from_ltrb(
        rect.left - state.vx,
        rect.top - state.vy,
        rect.right - state.vx,
        rect.bottom - state.vy,
    )
    .clamp_to(state.bounds);

    if local.width < 24 || local.height < 24 {
        return 1;
    }

    // Guard against unknown invisible fullscreen helper/overlay windows (untitled + layered/noactivate or covering >=85% of a monitor)
    if !is_taskbar && title.is_empty() {
        let covers_monitor = state.monitors.iter().any(|m| {
            let m_area = m.area().max(1);
            local.area() * 100 / m_area >= 85
        });
        if covers_monitor || (ex_style & (WS_EX_NOACTIVATE | WS_EX_LAYERED)) != 0 {
            return 1;
        }
    }

    // Enumerate visible Win32 child controls inside this window
    let children = enumerate_child_rects(hwnd, state.vx, state.vy, local);

    state.windows.push(WindowRect {
        hwnd: hwnd as isize,
        title,
        rect: local,
        children,
        is_monitor: false,
    });

    1
}

fn is_ignored_window_class(cls: &str) -> bool {
    matches!(
        cls,
        "Progman"
            | "WorkerW"
            | "SysShadow"
            | "IME"
            | "MSCTFIME UI"
            | "DummyDWMListenerWindow"
            | "EdgeUiInputTopWndClass"
            | "EdgeUiInputWndClass"
            | "ForegroundStaging"
            | "MultitaskingViewFrame"
            | "ApplicationManager_DesktopShellWindow"
            | "CEF-OSC-WIDGET"
            | "Shell_Dim"
            | "NarratorHelperWindow"
            | "TaskListThumbnailWnd"
            | "Windows.UI.Core.CoreWindow"
            | "Shell_InputSwitchTopLevelWindow"
    )
}

fn is_ignored_window_title(title: &str) -> bool {
    title.starts_with("RustSnip")
        || matches!(
            title,
            "Program Manager"
                | "Windows Input Experience"
                | "NVIDIA GeForce Overlay"
                | "Default IME"
                | "MSCTFIME UI"
                | "GDI+ Window"
        )
}

struct ChildEnumState {
    vx: i32,
    vy: i32,
    parent_rect: PhysRect,
    children: Vec<PhysRect>,
}

unsafe fn enumerate_child_rects(
    parent: HWND,
    vx: i32,
    vy: i32,
    parent_rect: PhysRect,
) -> Vec<PhysRect> {
    let mut cs = ChildEnumState {
        vx,
        vy,
        parent_rect,
        children: Vec::new(),
    };
    EnumChildWindows(
        parent,
        Some(enum_child_proc),
        &mut cs as *mut ChildEnumState as LPARAM,
    );
    cs.children
}

unsafe extern "system" fn enum_child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let cs = &mut *(lparam as *mut ChildEnumState);
    if cs.children.len() >= 256 {
        return 0;
    }
    if IsWindowVisible(hwnd) == 0 {
        return 1;
    }
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if GetWindowRect(hwnd, &mut rect) == 0 {
        return 1;
    }
    let local = PhysRect::from_ltrb(
        rect.left - cs.vx,
        rect.top - cs.vy,
        rect.right - cs.vx,
        rect.bottom - cs.vy,
    )
    .clamp_to(cs.parent_rect);

    if local.width >= 12 && local.height >= 12 && local.area() < cs.parent_rect.area() {
        cs.children.push(local);
    }
    1
}

unsafe extern "system" fn enum_monitor_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _rc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let state = &mut *(lparam as *mut EnumState);
    let mut info: MONITORINFO = std::mem::zeroed();
    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(hmon, &mut info) != 0 {
        let r = info.rcMonitor;
        let local = PhysRect::from_ltrb(
            r.left - state.vx,
            r.top - state.vy,
            r.right - state.vx,
            r.bottom - state.vy,
        )
        .clamp_to(state.bounds);
        if local.is_valid() {
            state.monitors.push(local);
        }
    }
    1
}

unsafe fn get_window_title(hwnd: HWND) -> String {
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    if copied <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..copied as usize])
}

unsafe fn get_window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub fn position_overlay_window_physical(title: &str, rect: PhysRect) -> bool {
    let wide = to_wide(title);
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            SWP_SHOWWINDOW,
        ) != 0
    }
}

pub fn hide_window_by_title(title: &str) {
    let wide = to_wide(title);
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide.as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn set_window_click_through_by_title(title: &str, enabled: bool) {
    let wide = to_wide(title);
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide.as_ptr());
        if hwnd.is_null() {
            return;
        }
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as usize;
        let new_style = if enabled {
            ex_style | (WS_EX_LAYERED as usize) | (WS_EX_TRANSPARENT as usize)
        } else {
            ex_style & !(WS_EX_TRANSPARENT as usize)
        };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_style as isize);
        let _ = SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Asynchronous Windows UI Automation element scanner.
/// Runs on a dedicated COM STA thread so hovering modern apps (Chrome, VS Code, Explorer, WeChat,
/// Settings, Electron, WPF, Qt) discovers inner UI elements with zero overlay stutter.
pub struct UiaElementScanner {
    tx: mpsc::Sender<(isize, PhysRect)>,
    requested: HashSet<isize>,
    cache: Arc<Mutex<HashMap<isize, Vec<PhysRect>>>>,
}

impl UiaElementScanner {
    pub fn new(origin_x: i32, origin_y: i32) -> Self {
        let (tx, rx) = mpsc::channel::<(isize, PhysRect)>();
        let cache: Arc<Mutex<HashMap<isize, Vec<PhysRect>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let cache_bg = cache.clone();

        std::thread::spawn(move || unsafe {
            let hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
            let com_inited = hr >= 0;

            while let Ok((hwnd_raw, parent_rect)) = rx.recv() {
                if hwnd_raw == 0 {
                    continue;
                }
                let rects =
                    query_uia_rects_for_hwnd(hwnd_raw as HWND, origin_x, origin_y, parent_rect);
                if let Ok(mut map) = cache_bg.lock() {
                    map.insert(hwnd_raw, rects);
                }
            }

            if com_inited {
                CoUninitialize();
            }
        });

        Self {
            tx,
            requested: HashSet::new(),
            cache,
        }
    }

    pub fn request_window(&mut self, hwnd: isize, parent_rect: PhysRect) {
        if hwnd == 0 || self.requested.contains(&hwnd) {
            return;
        }
        self.requested.insert(hwnd);
        let _ = self.tx.send((hwnd, parent_rect));
    }

    pub fn get_rects(&self, hwnd: isize) -> Option<Vec<PhysRect>> {
        if hwnd == 0 {
            return None;
        }
        self.cache.lock().ok()?.get(&hwnd).cloned()
    }
}

/// Single-IPC UI Automation descendant rect query for a specific `HWND`.
unsafe fn query_uia_rects_for_hwnd(
    hwnd: HWND,
    vx: i32,
    vy: i32,
    parent_rect: PhysRect,
) -> Vec<PhysRect> {
    let mut result = Vec::new();
    let mut root_node: HUIANODE = std::ptr::null_mut();
    if UiaNodeFromHandle(hwnd, &mut root_node) < 0 || root_node.is_null() {
        return result;
    }

    let mut true_cond = UiaCondition {
        ConditionType: ConditionType_True,
    };
    let mut view_cond = UiaCondition {
        ConditionType: ConditionType_True,
    };
    let mut props = [UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId];

    let mut find_params = UiaFindParams {
        MaxDepth: 6,
        FindFirst: 0,
        ExcludeRoot: 1,
        pFindCondition: &mut true_cond,
    };
    let mut cache_req = UiaCacheRequest {
        pViewCondition: &mut view_cond,
        Scope: TreeScope_Element,
        pProperties: props.as_mut_ptr(),
        cProperties: props.len() as i32,
        pPatterns: std::ptr::null_mut(),
        cPatterns: 0,
        automationElementMode: AutomationElementMode_None,
    };

    let mut requested_data: *mut SAFEARRAY = std::ptr::null_mut();
    let mut offsets: *mut SAFEARRAY = std::ptr::null_mut();
    let mut tree_structures: *mut SAFEARRAY = std::ptr::null_mut();

    let hr = UiaFind(
        root_node,
        &mut find_params,
        &mut cache_req,
        &mut requested_data,
        &mut offsets,
        &mut tree_structures,
    );

    if hr >= 0 && !requested_data.is_null() && SafeArrayGetDim(requested_data) == 2 {
        let mut r_lb = 0i32;
        let mut r_ub = -1i32;
        let mut c_lb = 0i32;
        let mut c_ub = -1i32;
        if SafeArrayGetLBound(requested_data, 1, &mut r_lb) >= 0
            && SafeArrayGetUBound(requested_data, 1, &mut r_ub) >= 0
            && SafeArrayGetLBound(requested_data, 2, &mut c_lb) >= 0
            && SafeArrayGetUBound(requested_data, 2, &mut c_ub) >= 0
        {
            let max_rows = (r_lb + 600).min(r_ub + 1);
            for row in r_lb..max_rows {
                let mut found_rect: Option<PhysRect> = None;
                let mut is_offscreen = false;

                for col in c_lb..=c_ub {
                    let indices = [row, col];
                    let mut var: VARIANT = std::mem::zeroed();
                    if SafeArrayGetElement(
                        requested_data,
                        indices.as_ptr(),
                        &mut var as *mut VARIANT as *mut _,
                    ) >= 0
                    {
                        let vt = var.Anonymous.Anonymous.vt;
                        if vt == (VT_ARRAY | VT_R8) {
                            let inner = var.Anonymous.Anonymous.Anonymous.parray;
                            if let Some(r) = extract_uia_rect(inner, vx, vy, parent_rect) {
                                found_rect = Some(r);
                            }
                        } else if vt == VT_BOOL {
                            is_offscreen = var.Anonymous.Anonymous.Anonymous.boolVal != 0;
                        }
                        let _ = VariantClear(&mut var);
                    }
                }

                if !is_offscreen {
                    if let Some(r) = found_rect {
                        result.push(r);
                    }
                }
            }
        }
    }

    if !requested_data.is_null() {
        let _ = SafeArrayDestroy(requested_data);
    }
    if !offsets.is_null() {
        let _ = SafeArrayDestroy(offsets);
    }
    if !tree_structures.is_null() {
        let _ = SafeArrayDestroy(tree_structures);
    }
    let _ = UiaNodeRelease(root_node);

    result
}

unsafe fn extract_uia_rect(
    psa: *const SAFEARRAY,
    vx: i32,
    vy: i32,
    parent_rect: PhysRect,
) -> Option<PhysRect> {
    if psa.is_null() || SafeArrayGetDim(psa) != 1 {
        return None;
    }
    let mut lb = 0i32;
    let mut ub = -1i32;
    if SafeArrayGetLBound(psa, 1, &mut lb) < 0 || SafeArrayGetUBound(psa, 1, &mut ub) < 0 {
        return None;
    }
    if ub - lb + 1 != 4 {
        return None;
    }
    let mut data_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    if SafeArrayAccessData(psa, &mut data_ptr) < 0 || data_ptr.is_null() {
        return None;
    }
    let vals = std::slice::from_raw_parts(data_ptr as *const f64, 4);
    let (l, t, w, h) = (vals[0], vals[1], vals[2], vals[3]);
    let _ = SafeArrayUnaccessData(psa);

    if !l.is_finite() || !t.is_finite() || !w.is_finite() || !h.is_finite() {
        return None;
    }
    if w < 10.0 || h < 10.0 || w > 16000.0 || h > 16000.0 {
        return None;
    }

    let local = PhysRect::new(
        (l.round() as i32) - vx,
        (t.round() as i32) - vy,
        w.round() as i32,
        h.round() as i32,
    )
    .clamp_to(parent_rect);

    if local.width >= 10 && local.height >= 10 && local.area() < parent_rect.area() {
        Some(local)
    } else {
        None
    }
}

const RUN_REG_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE_NAME: &str = "RustSnip";

pub fn is_auto_start_enabled() -> bool {
    let subkey = to_wide(RUN_REG_SUBKEY);
    let val_name = to_wide(RUN_VALUE_NAME);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let mut reg_type = 0u32;
        let mut cb_data = 0u32;
        let status = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            std::ptr::null(),
            &mut reg_type,
            std::ptr::null_mut(),
            &mut cb_data,
        );
        RegCloseKey(hkey);
        status == ERROR_SUCCESS && reg_type == REG_SZ && cb_data > 2
    }
}

pub fn set_auto_start(enabled: bool) -> Result<(), String> {
    let subkey = to_wide(RUN_REG_SUBKEY);
    let val_name = to_wide(RUN_VALUE_NAME);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let open_err = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        );
        if open_err != ERROR_SUCCESS {
            return Err(format!("打开开机启动注册表项失败 (错误码 {open_err})"));
        }

        let res = if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("获取当前程序路径失败: {e}"))?;
            let cmd = format!("\"{}\" --minimized", exe.display());
            let wide_cmd = to_wide(&cmd);
            let byte_len = (wide_cmd.len() * std::mem::size_of::<u16>()) as u32;
            let err = RegSetValueExW(
                hkey,
                val_name.as_ptr(),
                0,
                REG_SZ,
                wide_cmd.as_ptr() as *const u8,
                byte_len,
            );
            if err == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(format!("写入开机启动注册表失败 (错误码 {err})"))
            }
        } else {
            let err = RegDeleteValueW(hkey, val_name.as_ptr());
            if err == ERROR_SUCCESS || err == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!("删除开机启动项失败 (错误码 {err})"))
            }
        };

        RegCloseKey(hkey);
        res
    }
}

const SINGLE_INSTANCE_MUTEX: &str = r"Local\RustSnip_SingleInstance_Mutex_v1";
const ACTIVATE_EVENT_NAME: &str = r"Local\RustSnip_Activate_Event_v1";

static ACTIVATE_EVENT_HANDLE: std::sync::atomic::AtomicIsize =
    std::sync::atomic::AtomicIsize::new(0);

pub struct SingleInstanceGuard {
    mutex: HANDLE,
    event: HANDLE,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        ACTIVATE_EVENT_HANDLE.store(0, std::sync::atomic::Ordering::SeqCst);
        unsafe {
            if !self.event.is_null() {
                CloseHandle(self.event);
            }
            if !self.mutex.is_null() {
                CloseHandle(self.mutex);
            }
        }
    }
}

/// Acquire a process-wide single-instance mutex.
/// Returns `None` if another RustSnip instance is already running (and optionally wakes it up).
pub fn acquire_single_instance(signal_existing: bool) -> Option<SingleInstanceGuard> {
    acquire_single_instance_with_names(SINGLE_INSTANCE_MUTEX, ACTIVATE_EVENT_NAME, signal_existing)
}

pub(crate) fn acquire_single_instance_with_names(
    mutex_str: &str,
    event_str: &str,
    signal_existing: bool,
) -> Option<SingleInstanceGuard> {
    let mutex_name = to_wide(mutex_str);
    let event_name = to_wide(event_str);

    unsafe {
        let mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if mutex.is_null() {
            return None;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(mutex);
            if signal_existing {
                let ev = OpenEventW(EVENT_MODIFY_STATE, 0, event_name.as_ptr());
                if !ev.is_null() {
                    let _ = SetEvent(ev);
                    CloseHandle(ev);
                }
            }
            return None;
        }

        let event = CreateEventW(std::ptr::null(), 0, 0, event_name.as_ptr());
        ACTIVATE_EVENT_HANDLE.store(event as isize, std::sync::atomic::Ordering::SeqCst);
        Some(SingleInstanceGuard { mutex, event })
    }
}

/// Non-blocking check whether a second launch attempt signaled this instance to show its panel.
pub fn poll_activate_signal() -> bool {
    let raw = ACTIVATE_EVENT_HANDLE.load(std::sync::atomic::Ordering::SeqCst);
    if raw == 0 {
        return false;
    }
    unsafe { WaitForSingleObject(raw as HANDLE, 0) == WAIT_OBJECT_0 }
}

/// Map a read-only system font file directly into shared OS file-backed pages (0 Private Commit bytes).
/// The view stays valid for the lifetime of the process.
pub fn mmap_readonly_static(path: &str) -> Option<&'static [u8]> {
    let wide = to_wide(path);
    unsafe {
        let file = CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        );
        if file == INVALID_HANDLE_VALUE || file.is_null() {
            return None;
        }
        let mut size_i64: i64 = 0;
        if GetFileSizeEx(file, &mut size_i64) == 0 || size_i64 <= 0 || size_i64 > 256 * 1024 * 1024
        {
            CloseHandle(file);
            return None;
        }
        let mapping = CreateFileMappingW(
            file,
            std::ptr::null(),
            PAGE_READONLY,
            0,
            0,
            std::ptr::null(),
        );
        CloseHandle(file);
        if mapping.is_null() {
            return None;
        }
        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, size_i64 as usize);
        // Safe to close mapping handle immediately; OS keeps the section alive while the view is mapped.
        CloseHandle(mapping);
        if view.Value.is_null() {
            return None;
        }
        Some(std::slice::from_raw_parts(
            view.Value as *const u8,
            size_i64 as usize,
        ))
    }
}

/// Compact the process heap and ask Windows Memory Manager to trim unused working-set pages.
pub fn trim_process_memory() {
    unsafe {
        let heap = GetProcessHeap();
        if !heap.is_null() {
            HeapCompact(heap, 0);
        }
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Check whether a process with `pid` is currently alive (used to sweep stale temp history dirs).
pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            false
        } else {
            CloseHandle(h);
            true
        }
    }
}
