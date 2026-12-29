use crate::capture::{PhysRect, ScreenCapture, WindowRect};
use image::RgbaImage;
use std::ffi::{c_char, c_void, CStr};
use std::fs::{File, OpenOptions};
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Apple CoreGraphics & CoreFoundation FFI bindings
// ---------------------------------------------------------------------------

type CGDirectDisplayID = u32;
type CGWindowID = u32;
type CGWindowListOption = u32;
type CGError = i32;
type CGImageRef = *mut c_void;
type CGContextRef = *mut c_void;
type CGColorSpaceRef = *mut c_void;
type CGEventRef = *mut c_void;
type CFTypeRef = *const c_void;
type CFArrayRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFStringRef = *const c_void;
type CFNumberRef = *const c_void;
type CFIndex = isize;

const K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY: CGWindowListOption = 1 << 0;
const K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS: CGWindowListOption = 1 << 4;
const K_CG_NULL_WINDOW_ID: CGWindowID = 0;

// kCGImageAlphaPremultipliedLast (1) | kCGBitmapByteOrder32Big (4 << 12) => RGBA8888
const K_CG_IMAGE_ALPHA_PREMULTIPLIED_LAST: u32 = 1;
const K_CG_BITMAP_BYTE_ORDER_32_BIG: u32 = 4 << 12;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CF_NUMBER_SINT32_TYPE: i32 = 3;
const K_CF_NUMBER_FLOAT64_TYPE: i32 = 6;

const LOCK_EX: i32 = 2;
const LOCK_NB: i32 = 4;
const PROT_READ: i32 = 1;
const MAP_SHARED: i32 = 1;
const MAP_FAILED: *mut c_void = !0usize as *mut c_void;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGMainDisplayID() -> CGDirectDisplayID;
    fn CGGetActiveDisplayList(
        max_displays: u32,
        active_displays: *mut CGDirectDisplayID,
        display_count: *mut u32,
    ) -> CGError;
    fn CGDisplayBounds(display: CGDirectDisplayID) -> CGRect;
    fn CGDisplayPixelsWide(display: CGDirectDisplayID) -> usize;
    fn CGDisplayCreateImage(display: CGDirectDisplayID) -> CGImageRef;

    fn CGImageGetWidth(image: CGImageRef) -> usize;
    fn CGImageGetHeight(image: CGImageRef) -> usize;
    fn CGImageRelease(image: CGImageRef);

    fn CGColorSpaceCreateDeviceRGB() -> CGColorSpaceRef;
    fn CGColorSpaceRelease(space: CGColorSpaceRef);

    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CGColorSpaceRef,
        bitmap_info: u32,
    ) -> CGContextRef;
    fn CGContextDrawImage(ctx: CGContextRef, rect: CGRect, image: CGImageRef);
    fn CGContextRelease(ctx: CGContextRef);

    fn CGWindowListCopyWindowInfo(
        option: CGWindowListOption,
        relative_to_window: CGWindowID,
    ) -> CFArrayRef;
    fn CGRectMakeWithDictionaryRepresentation(dict: CFDictionaryRef, rect: *mut CGRect) -> bool;

    fn CGEventCreate(source: *const c_void) -> CGEventRef;
    fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
    fn CGWarpMouseCursorPosition(new_cursor_position: CGPoint) -> CGError;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: CFTypeRef);
    fn CFArrayGetCount(the_array: CFArrayRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(the_array: CFArrayRef, idx: CFIndex) -> *const c_void;
    fn CFDictionaryGetValue(the_dict: CFDictionaryRef, key: *const c_void) -> *const c_void;
    fn CFStringCreateWithBytes(
        alloc: *const c_void,
        bytes: *const u8,
        num_bytes: CFIndex,
        encoding: u32,
        is_external_representation: bool,
    ) -> CFStringRef;
    fn CFStringGetCString(
        the_string: CFStringRef,
        buffer: *mut c_char,
        buffer_size: CFIndex,
        encoding: u32,
    ) -> bool;
    fn CFNumberGetValue(number: CFNumberRef, the_type: i32, value_ptr: *mut c_void) -> bool;
}

extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut c_void;
    fn kill(pid: i32, sig: i32) -> i32;
    fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
}

/// Active backing scale factor (stored as `f32::to_bits()`) used to map between Quartz points
/// and physical capture pixels.
static BACKING_SCALE_BITS: AtomicU32 = AtomicU32::new(0);

fn current_backing_scale() -> f64 {
    let bits = BACKING_SCALE_BITS.load(Ordering::Relaxed);
    if bits != 0 {
        return f32::from_bits(bits) as f64;
    }
    unsafe {
        let main_id = CGMainDisplayID();
        let bounds = CGDisplayBounds(main_id);
        let px_w = CGDisplayPixelsWide(main_id) as f64;
        if bounds.size.width > 0.0 && px_w > 0.0 {
            let s = (px_w / bounds.size.width).clamp(1.0, 4.0);
            BACKING_SCALE_BITS.store((s as f32).to_bits(), Ordering::Relaxed);
            return s;
        }
    }
    2.0
}

pub fn init_dpi_awareness() {
    let _ = current_backing_scale();
}

pub fn get_cursor_pos() -> (i32, i32) {
    let scale = current_backing_scale();
    unsafe {
        let ev = CGEventCreate(std::ptr::null());
        if ev.is_null() {
            return (0, 0);
        }
        let pt = CGEventGetLocation(ev);
        CFRelease(ev as CFTypeRef);
        ((pt.x * scale).round() as i32, (pt.y * scale).round() as i32)
    }
}

pub fn move_cursor_by(dx: i32, dy: i32) {
    let scale = current_backing_scale().max(1.0);
    unsafe {
        let ev = CGEventCreate(std::ptr::null());
        if ev.is_null() {
            return;
        }
        let mut pt = CGEventGetLocation(ev);
        CFRelease(ev as CFTypeRef);
        pt.x += dx as f64 / scale;
        pt.y += dy as f64 / scale;
        let _ = CGWarpMouseCursorPosition(pt);
    }
}

pub fn capture_virtual_screen(detect_windows: bool) -> Result<ScreenCapture, String> {
    unsafe {
        let mut displays = [0u32; 16];
        let mut count: u32 = 0;
        let err = CGGetActiveDisplayList(
            displays.len() as u32,
            displays.as_mut_ptr(),
            &mut count,
        );
        if err != 0 || count == 0 {
            return Err("无法获取 macOS 活动显示器列表".to_owned());
        }
        let active = &displays[..(count as usize).min(displays.len())];

        let mut min_x = f64::MAX;
        let mut min_y = f64::MAX;
        let mut max_x = f64::MIN;
        let mut max_y = f64::MIN;
        let mut max_scale = 1.0f64;

        let mut display_infos = Vec::with_capacity(active.len());
        for &disp in active {
            let bounds = CGDisplayBounds(disp);
            let px_w = CGDisplayPixelsWide(disp) as f64;
            let scale = if bounds.size.width > 0.0 && px_w > 0.0 {
                (px_w / bounds.size.width).clamp(1.0, 4.0)
            } else {
                1.0
            };
            max_scale = max_scale.max(scale);
            min_x = min_x.min(bounds.origin.x);
            min_y = min_y.min(bounds.origin.y);
            max_x = max_x.max(bounds.origin.x + bounds.size.width);
            max_y = max_y.max(bounds.origin.y + bounds.size.height);
            display_infos.push((disp, bounds));
        }

        BACKING_SCALE_BITS.store((max_scale as f32).to_bits(), Ordering::Relaxed);

        let total_w = (((max_x - min_x) * max_scale).round() as u32).max(1);
        let total_h = (((max_y - min_y) * max_scale).round() as u32).max(1);
        let origin_x = (min_x * max_scale).round() as i32;
        let origin_y = (min_y * max_scale).round() as i32;

        let mut canvas = RgbaImage::from_pixel(total_w, total_h, image::Rgba([0, 0, 0, 255]));
        let color_space = CGColorSpaceCreateDeviceRGB();
        if color_space.is_null() {
            return Err("CGColorSpaceCreateDeviceRGB 失败".to_owned());
        }

        let mut captured_any = false;
        let mut monitor_rects = Vec::with_capacity(display_infos.len());

        for (disp, bounds) in &display_infos {
            let dest_x = ((bounds.origin.x - min_x) * max_scale).round() as i32;
            let dest_y = ((bounds.origin.y - min_y) * max_scale).round() as i32;
            let dest_w = ((bounds.size.width * max_scale).round() as u32).max(1);
            let dest_h = ((bounds.size.height * max_scale).round() as u32).max(1);

            monitor_rects.push(PhysRect::new(dest_x, dest_y, dest_w as i32, dest_h as i32));

            let cg_img = CGDisplayCreateImage(*disp);
            if cg_img.is_null() {
                continue;
            }

            let iw = CGImageGetWidth(cg_img);
            let ih = CGImageGetHeight(cg_img);
            if iw > 0 && ih > 0 {
                let mut raw = vec![0u8; iw * ih * 4];
                let ctx = CGBitmapContextCreate(
                    raw.as_mut_ptr() as *mut c_void,
                    iw,
                    ih,
                    8,
                    iw * 4,
                    color_space,
                    K_CG_IMAGE_ALPHA_PREMULTIPLIED_LAST | K_CG_BITMAP_BYTE_ORDER_32_BIG,
                );
                if !ctx.is_null() {
                    let draw_rect = CGRect {
                        origin: CGPoint { x: 0.0, y: 0.0 },
                        size: CGSize {
                            width: iw as f64,
                            height: ih as f64,
                        },
                    };
                    CGContextDrawImage(ctx, draw_rect, cg_img);
                    CGContextRelease(ctx);

                    for px in raw.chunks_exact_mut(4) {
                        px[3] = 255;
                    }
                    if let Some(mut disp_img) = RgbaImage::from_raw(iw as u32, ih as u32, raw) {
                        if disp_img.width() != dest_w || disp_img.height() != dest_h {
                            disp_img = image::imageops::resize(
                                &disp_img,
                                dest_w,
                                dest_h,
                                image::imageops::FilterType::Triangle,
                            );
                        }
                        image::imageops::overlay(
                            &mut canvas,
                            &disp_img,
                            dest_x as i64,
                            dest_y as i64,
                        );
                        captured_any = true;
                    }
                }
            }
            CGImageRelease(cg_img);
        }

        CGColorSpaceRelease(color_space);

        if !captured_any {
            return Err(
                "截屏失败：请在「系统设置 → 隐私与安全性 → 录屏与系统录音」中允许 RustSnip 录屏权限"
                    .to_owned(),
            );
        }

        let windows = if detect_windows {
            enumerate_visible_windows(min_x, min_y, max_scale, total_w as i32, total_h as i32, &monitor_rects)
        } else {
            Vec::new()
        };

        Ok(ScreenCapture {
            image: Arc::new(canvas),
            origin_x,
            origin_y,
            width: total_w,
            height: total_h,
            windows,
        })
    }
}

unsafe fn make_cf_string(s: &str) -> CFStringRef {
    CFStringCreateWithBytes(
        std::ptr::null(),
        s.as_ptr(),
        s.len() as CFIndex,
        K_CF_STRING_ENCODING_UTF8,
        false,
    )
}

unsafe fn cf_string_to_rust(cf: CFStringRef) -> String {
    if cf.is_null() {
        return String::new();
    }
    let mut buf = [0u8; 512];
    if CFStringGetCString(
        cf,
        buf.as_mut_ptr() as *mut c_char,
        buf.len() as CFIndex,
        K_CF_STRING_ENCODING_UTF8,
    ) {
        CStr::from_ptr(buf.as_ptr() as *const c_char)
            .to_string_lossy()
            .into_owned()
    } else {
        String::new()
    }
}

unsafe fn dict_get_i32(dict: CFDictionaryRef, key: CFStringRef) -> Option<i32> {
    let val = CFDictionaryGetValue(dict, key as *const c_void);
    if val.is_null() {
        return None;
    }
    let mut out = 0i32;
    if CFNumberGetValue(val as CFNumberRef, K_CF_NUMBER_SINT32_TYPE, &mut out as *mut i32 as *mut c_void) {
        Some(out)
    } else {
        None
    }
}

unsafe fn dict_get_f64(dict: CFDictionaryRef, key: CFStringRef) -> Option<f64> {
    let val = CFDictionaryGetValue(dict, key as *const c_void);
    if val.is_null() {
        return None;
    }
    let mut out = 0.0f64;
    if CFNumberGetValue(val as CFNumberRef, K_CF_NUMBER_FLOAT64_TYPE, &mut out as *mut f64 as *mut c_void) {
        Some(out)
    } else {
        None
    }
}

unsafe fn enumerate_visible_windows(
    min_x_pt: f64,
    min_y_pt: f64,
    scale: f64,
    total_w: i32,
    total_h: i32,
    monitor_rects: &[PhysRect],
) -> Vec<WindowRect> {
    let mut out = Vec::with_capacity(64);
    let bounds_all = PhysRect::new(0, 0, total_w, total_h);
    let own_pid = std::process::id() as i32;

    let arr = CGWindowListCopyWindowInfo(
        K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY | K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS,
        K_CG_NULL_WINDOW_ID,
    );

    if !arr.is_null() {
        let k_layer = make_cf_string("kCGWindowLayer");
        let k_pid = make_cf_string("kCGWindowOwnerPID");
        let k_alpha = make_cf_string("kCGWindowAlpha");
        let k_bounds = make_cf_string("kCGWindowBounds");
        let k_owner = make_cf_string("kCGWindowOwnerName");
        let k_name = make_cf_string("kCGWindowName");
        let k_number = make_cf_string("kCGWindowNumber");

        let count = CFArrayGetCount(arr);
        for i in 0..count {
            let dict = CFArrayGetValueAtIndex(arr, i) as CFDictionaryRef;
            if dict.is_null() {
                continue;
            }

            let pid = dict_get_i32(dict, k_pid).unwrap_or(0);
            if pid == own_pid {
                continue;
            }

            let layer = dict_get_i32(dict, k_layer).unwrap_or(-1);
            // Keep normal app windows (layer == 0); skip system overlays/screensavers/invisible layers
            if layer != 0 {
                continue;
            }

            let alpha = dict_get_f64(dict, k_alpha).unwrap_or(1.0);
            if alpha < 0.05 {
                continue;
            }

            let bounds_dict = CFDictionaryGetValue(dict, k_bounds as *const c_void) as CFDictionaryRef;
            if bounds_dict.is_null() {
                continue;
            }
            let mut cg_rect = CGRect::default();
            if !CGRectMakeWithDictionaryRepresentation(bounds_dict, &mut cg_rect) {
                continue;
            }

            let local = PhysRect::new(
                ((cg_rect.origin.x - min_x_pt) * scale).round() as i32,
                ((cg_rect.origin.y - min_y_pt) * scale).round() as i32,
                (cg_rect.size.width * scale).round() as i32,
                (cg_rect.size.height * scale).round() as i32,
            )
            .clamp_to(bounds_all);

            if local.width < 24 || local.height < 24 {
                continue;
            }

            let owner = cf_string_to_rust(CFDictionaryGetValue(dict, k_owner as *const c_void) as CFStringRef);
            let name = cf_string_to_rust(CFDictionaryGetValue(dict, k_name as *const c_void) as CFStringRef);

            if owner == "Window Server" || owner == "Control Center" && name.is_empty() {
                continue;
            }

            let title = match (owner.is_empty(), name.is_empty()) {
                (false, false) => format!("{owner} - {name}"),
                (false, true) => owner,
                (true, false) => name,
                (true, true) => String::new(),
            };

            let wid = dict_get_i32(dict, k_number).unwrap_or(0) as isize;
            out.push(WindowRect {
                hwnd: wid,
                title,
                rect: local,
                children: Vec::new(),
                is_monitor: false,
            });
        }

        CFRelease(k_layer as CFTypeRef);
        CFRelease(k_pid as CFTypeRef);
        CFRelease(k_alpha as CFTypeRef);
        CFRelease(k_bounds as CFTypeRef);
        CFRelease(k_owner as CFTypeRef);
        CFRelease(k_name as CFTypeRef);
        CFRelease(k_number as CFTypeRef);
        CFRelease(arr as CFTypeRef);
    }

    for (idx, mrect) in monitor_rects.iter().copied().enumerate() {
        let title = if idx == 0 {
            "显示器全屏".to_owned()
        } else {
            format!("显示器 {} 全屏", idx + 1)
        };
        out.push(WindowRect {
            hwnd: 0,
            title,
            rect: mrect,
            children: Vec::new(),
            is_monitor: true,
        });
    }

    out
}

// ---------------------------------------------------------------------------
// macOS LaunchAgent auto-start (`~/Library/LaunchAgents/com.rustsnip.app.plist`)
// ---------------------------------------------------------------------------

fn launch_agent_plist_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join("Library")
            .join("LaunchAgents")
            .join("com.rustsnip.app.plist"),
    )
}

pub fn is_auto_start_enabled() -> bool {
    launch_agent_plist_path().map(|p| p.exists()).unwrap_or(false)
}

pub fn set_auto_start(enabled: bool) -> Result<(), String> {
    let path = launch_agent_plist_path()
        .ok_or_else(|| "无法定位 ~/Library/LaunchAgents 目录".to_owned())?;

    if enabled {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建 LaunchAgents 目录失败: {e}"))?;
        }
        let exe = std::env::current_exe()
            .map_err(|e| format!("获取当前可执行文件路径失败: {e}"))?;
        let exe_escaped = exe
            .display()
            .to_string()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");

        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.rustsnip.app</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe_escaped}</string>
        <string>--minimized</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
</dict>
</plist>
"#
        );
        std::fs::write(&path, plist).map_err(|e| format!("写入开机启动 plist 失败: {e}"))
    } else if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("删除开机启动 plist 失败: {e}"))
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Single-instance lock (`flock`) + wake-up flag file
// ---------------------------------------------------------------------------

fn lock_file_path() -> PathBuf {
    std::env::temp_dir().join("rustsnip_single_instance.lock")
}

fn activate_flag_path() -> PathBuf {
    std::env::temp_dir().join("rustsnip_activate.flag")
}

pub struct SingleInstanceGuard {
    _file: File,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(activate_flag_path());
    }
}

pub fn acquire_single_instance(signal_existing: bool) -> Option<SingleInstanceGuard> {
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(lock_file_path())
        .ok()?;

    let rc = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
    if rc != 0 {
        if signal_existing {
            let _ = std::fs::write(activate_flag_path(), b"1");
        }
        return None;
    }

    let _ = std::fs::remove_file(activate_flag_path());
    Some(SingleInstanceGuard { _file: file })
}

pub fn poll_activate_signal() -> bool {
    let path = activate_flag_path();
    if path.exists() {
        let _ = std::fs::remove_file(&path);
        true
    } else {
        false
    }
}

/// Map a read-only system font file directly into shared OS file-backed pages (0 Private RAM).
pub fn mmap_readonly_static(path: &str) -> Option<&'static [u8]> {
    let file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len == 0 || len > 256 * 1024 * 1024 {
        return None;
    }
    let ptr = unsafe {
        mmap(
            std::ptr::null_mut(),
            len as usize,
            PROT_READ,
            MAP_SHARED,
            file.as_raw_fd(),
            0,
        )
    };
    // Closing `file` after `mmap` keeps the read-only mapping valid on POSIX/macOS.
    if ptr.is_null() || ptr == MAP_FAILED {
        return None;
    }
    unsafe { Some(std::slice::from_raw_parts(ptr as *const u8, len as usize)) }
}

pub fn trim_process_memory() {
    unsafe {
        let _ = malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe { kill(pid as i32, 0) == 0 }
}
