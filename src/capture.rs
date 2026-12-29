use crate::annotation::Annotation;
use crate::platform;
use chrono::{DateTime, Local};
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ImageEncoder, RgbaImage};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};

/// Physical pixel rectangle in virtual desktop coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PhysRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl PhysRect {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width: width.max(0),
            height: height.max(0),
        }
    }

    pub fn from_ltrb(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        let l = left.min(right);
        let t = top.min(bottom);
        let r = left.max(right);
        let b = top.max(bottom);
        Self {
            x: l,
            y: t,
            width: (r - l).max(0),
            height: (b - t).max(0),
        }
    }

    pub fn right(self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(self) -> i32 {
        self.y + self.height
    }

    pub fn is_valid(self) -> bool {
        self.width > 0 && self.height > 0
    }

    pub fn contains(self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }

    pub fn clamp_to(self, bounds: PhysRect) -> PhysRect {
        let l = self.x.clamp(bounds.x, bounds.right());
        let t = self.y.clamp(bounds.y, bounds.bottom());
        let r = self.right().clamp(bounds.x, bounds.right());
        let b = self.bottom().clamp(bounds.y, bounds.bottom());
        PhysRect::from_ltrb(l, t, r, b)
    }

    pub fn area(self) -> i64 {
        (self.width as i64) * (self.height as i64)
    }
}

/// Detected desktop window and its visible child controls (image-local physical coordinates).
#[derive(Debug, Clone)]
pub struct WindowRect {
    pub hwnd: isize,
    pub title: String,
    pub rect: PhysRect,
    pub children: Vec<PhysRect>,
    pub is_monitor: bool,
}

/// A single candidate highlight layer at the cursor position.
#[derive(Debug, Clone)]
pub struct DetectedTarget {
    pub rect: PhysRect,
    pub label: String,
}

/// Full virtual desktop screenshot captured when entering Snip mode.
#[derive(Clone)]
pub struct ScreenCapture {
    pub image: Arc<RgbaImage>,
    /// Virtual desktop top-left X in physical screen pixels (can be negative on multi-monitor).
    pub origin_x: i32,
    /// Virtual desktop top-left Y in physical screen pixels.
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    /// Top-to-bottom Z-ordered visible windows in image-local coordinates (0..width, 0..height).
    pub windows: Vec<WindowRect>,
}

impl ScreenCapture {
    pub fn pixel_rgba(&self, x: i32, y: i32) -> [u8; 4] {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return [0, 0, 0, 255];
        }
        self.image.get_pixel(x as u32, y as u32).0
    }

    pub fn crop(&self, rect: PhysRect) -> Option<RgbaImage> {
        let bounds = PhysRect::new(0, 0, self.width as i32, self.height as i32);
        let r = rect.clamp_to(bounds);
        if !r.is_valid() {
            return None;
        }
        let sub = image::imageops::crop_imm(
            self.image.as_ref(),
            r.x as u32,
            r.y as u32,
            r.width as u32,
            r.height as u32,
        );
        Some(sub.to_image())
    }

    /// Find the topmost visible window (respecting Z-order) under `(px, py)`.
    pub fn topmost_window_at(&self, px: i32, py: i32) -> Option<&WindowRect> {
        self.windows.iter().find(|w| w.rect.contains(px, py))
    }

    /// Build a smallest-to-largest hierarchy of detectable targets at `(px, py)`:
    /// `[innermost UIA/child element, ..., parent panels, topmost window, monitor]`,
    /// along with `default_idx` pointing to the whole top-level window so hovering & clicking
    /// selects the window by default (while mouse wheel dives into inner UI elements or expands to monitor).
    pub fn detect_targets_at(
        &self,
        px: i32,
        py: i32,
        extra_uia_rects: Option<&[PhysRect]>,
    ) -> (Vec<DetectedTarget>, usize) {
        let mut out: Vec<DetectedTarget> = Vec::new();
        let Some(top) = self.topmost_window_at(px, py) else {
            return (out, 0);
        };

        let title_short: String = top.title.chars().take(24).collect();

        // Collect all sub-elements belonging ONLY to the topmost window (so occluded windows never bleed through)
        if !top.is_monitor {
            let mut sub_rects: Vec<PhysRect> = top
                .children
                .iter()
                .copied()
                .filter(|r| r.contains(px, py) && r.area() < top.rect.area())
                .collect();

            if let Some(uia) = extra_uia_rects {
                for r in uia {
                    if r.contains(px, py) && r.area() < top.rect.area() {
                        sub_rects.push(*r);
                    }
                }
            }

            sub_rects.sort_by_key(|r| r.area());
            for r in sub_rects {
                if !out.iter().any(|existing| rect_nearly_equal(existing.rect, r)) {
                    let lbl = if title_short.is_empty() {
                        "界面元素".to_owned()
                    } else {
                        format!("{title_short} · 元素")
                    };
                    out.push(DetectedTarget {
                        rect: r,
                        label: lbl,
                    });
                }
            }
        }

        // Add the topmost window itself and remember its index as the default selection
        let default_idx = if let Some(pos) = out
            .iter()
            .position(|existing| rect_nearly_equal(existing.rect, top.rect))
        {
            pos
        } else {
            let lbl = if top.is_monitor {
                top.title.clone()
            } else if title_short.is_empty() {
                "窗口".to_owned()
            } else {
                format!("{title_short} · 窗口")
            };
            let idx = out.len();
            out.push(DetectedTarget {
                rect: top.rect,
                label: lbl,
            });
            idx
        };

        // Append containing monitor as the outermost fallback level
        if !top.is_monitor {
            if let Some(mon) = self
                .windows
                .iter()
                .find(|w| w.is_monitor && w.rect.contains(px, py))
            {
                if !out
                    .iter()
                    .any(|existing| rect_nearly_equal(existing.rect, mon.rect))
                {
                    out.push(DetectedTarget {
                        rect: mon.rect,
                        label: mon.title.clone(),
                    });
                }
            }
        }

        (out, default_idx)
    }
}

fn rect_nearly_equal(a: PhysRect, b: PhysRect) -> bool {
    (a.x - b.x).abs() <= 3
        && (a.y - b.y).abs() <= 3
        && (a.width - b.width).abs() <= 6
        && (a.height - b.height).abs() <= 6
}

// ---------------------------------------------------------------------------
// Low-memory disk-backed history storage
// ---------------------------------------------------------------------------

enum HistoryImageSlot {
    /// Held in RAM briefly (~30ms) while background thread fast-encodes it to disk.
    InMemory(Arc<RgbaImage>),
    /// Compressed fast-PNG stored in per-session temp directory (~0 bytes RAM).
    OnDisk(PathBuf),
    /// Entry was evicted or dropped.
    Dropped,
}

struct ArchiveJob {
    slot: Arc<Mutex<HistoryImageSlot>>,
    path: PathBuf,
}

/// Manages a per-process temp cache folder and a single background PNG compressor so
/// screenshot history uses near-zero RAM instead of holding 20×15–33MB raw RGBA desktops.
pub struct HistoryStore {
    dir: PathBuf,
    tx: mpsc::Sender<ArchiveJob>,
}

const CACHE_DIR_PREFIX: &str = "rustsnip_hist_";

impl HistoryStore {
    pub fn new() -> Self {
        sweep_stale_cache_dirs();

        let dir = std::env::temp_dir().join(format!("{CACHE_DIR_PREFIX}{}", std::process::id()));
        let (tx, rx) = mpsc::channel::<ArchiveJob>();

        std::thread::spawn(move || {
            while let Ok(job) = rx.recv() {
                archive_one_job(job);
                // When caught up, ask OS to compact freed multi-MB RGBA buffers right away
                if rx.try_recv().is_err() {
                    platform::trim_process_memory();
                }
            }
        });

        Self { dir, tx }
    }

    pub fn create_entry(
        &self,
        id: u64,
        capture: ScreenCapture,
        selection: PhysRect,
        annotations: Vec<Annotation>,
        rendered: &RgbaImage,
    ) -> HistoryEntry {
        let thumb_img = make_thumbnail(rendered, 220);
        let thumbnail_png = encode_fast_png_bytes(&thumb_img);

        let slot = Arc::new(Mutex::new(HistoryImageSlot::InMemory(capture.image)));
        let path = self.dir.join(format!("h_{id}.png"));
        let _ = self.tx.send(ArchiveJob {
            slot: slot.clone(),
            path,
        });

        HistoryEntry {
            id,
            origin_x: capture.origin_x,
            origin_y: capture.origin_y,
            width: capture.width,
            height: capture.height,
            image_slot: slot,
            selection,
            annotations,
            thumbnail_png,
            timestamp: Local::now(),
        }
    }
}

impl Drop for HistoryStore {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn archive_one_job(job: ArchiveJob) {
    let img_opt = {
        let Ok(guard) = job.slot.lock() else {
            return;
        };
        match &*guard {
            HistoryImageSlot::InMemory(arc) => Some(arc.clone()),
            _ => None,
        }
    };
    let Some(img) = img_opt else {
        return;
    };

    if let Some(parent) = job.path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    if write_fast_png_file(&img, &job.path).is_ok() {
        drop(img);
        if let Ok(mut guard) = job.slot.lock() {
            match &*guard {
                HistoryImageSlot::InMemory(_) => {
                    *guard = HistoryImageSlot::OnDisk(job.path);
                }
                HistoryImageSlot::Dropped => {
                    let _ = std::fs::remove_file(&job.path);
                }
                HistoryImageSlot::OnDisk(_) => {}
            }
        }
    }
}

fn sweep_stale_cache_dirs() {
    let temp = std::env::temp_dir();
    let Ok(entries) = std::fs::read_dir(temp) else {
        return;
    };
    let my_pid = std::process::id();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if let Some(pid_str) = name_str.strip_prefix(CACHE_DIR_PREFIX) {
            if let Ok(pid) = pid_str.parse::<u32>() {
                if pid != my_pid && !platform::is_pid_alive(pid) {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
    }
}

fn write_fast_png_file(img: &RgbaImage, path: &Path) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let writer = BufWriter::new(file);
    let encoder = PngEncoder::new_with_quality(writer, CompressionType::Fast, FilterType::Sub);
    encoder
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| e.to_string())
}

fn encode_fast_png_bytes(img: &RgbaImage) -> Vec<u8> {
    let mut buf = Vec::with_capacity(8192);
    let encoder = PngEncoder::new_with_quality(&mut buf, CompressionType::Fast, FilterType::Sub);
    if encoder
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        )
        .is_ok()
    {
        buf
    } else {
        Vec::new()
    }
}

/// A saved snip history entry so the user can press `,` and `.` to replay previous captures
/// along with their selection rectangle and annotations — backed by fast temp PNG on disk
/// so resting RAM is only a few kilobytes per entry.
pub struct HistoryEntry {
    pub id: u64,
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    image_slot: Arc<Mutex<HistoryImageSlot>>,
    pub selection: PhysRect,
    pub annotations: Vec<Annotation>,
    pub thumbnail_png: Vec<u8>,
    pub timestamp: DateTime<Local>,
}

impl HistoryEntry {
    /// Load the full-desktop capture on demand (instant from RAM if pending, or fast PNG decode from disk).
    pub fn load_capture(&self) -> Option<ScreenCapture> {
        let state = {
            let guard = self.image_slot.lock().ok()?;
            match &*guard {
                HistoryImageSlot::InMemory(arc) => Ok(arc.clone()),
                HistoryImageSlot::OnDisk(path) => Err(path.clone()),
                HistoryImageSlot::Dropped => return None,
            }
        };

        let image = match state {
            Ok(arc) => arc,
            Err(path) => {
                let dyn_img = image::open(&path).ok()?;
                Arc::new(dyn_img.to_rgba8())
            }
        };

        Some(ScreenCapture {
            image,
            origin_x: self.origin_x,
            origin_y: self.origin_y,
            width: self.width,
            height: self.height,
            windows: Vec::new(),
        })
    }

    /// Decode the compact thumbnail only when the History UI actually renders it.
    pub fn decode_thumbnail(&self) -> Option<RgbaImage> {
        if self.thumbnail_png.is_empty() {
            return None;
        }
        image::load_from_memory(&self.thumbnail_png)
            .ok()
            .map(|d| d.to_rgba8())
    }
}

impl Drop for HistoryEntry {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.image_slot.lock() {
            let prev = std::mem::replace(&mut *guard, HistoryImageSlot::Dropped);
            if let HistoryImageSlot::OnDisk(path) = prev {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

pub fn make_thumbnail(img: &RgbaImage, max_side: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return RgbaImage::new(1, 1);
    }
    let scale = (max_side as f32 / w.max(h) as f32).min(1.0);
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    image::imageops::resize(img, nw, nh, image::imageops::FilterType::Triangle)
}
