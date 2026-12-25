use crate::annotation::Annotation;
use chrono::{DateTime, Local};
use image::RgbaImage;
use std::sync::Arc;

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

/// A saved snip history entry so the user can press `,` and `.` to replay previous captures
/// along with their selection rectangle and annotations (just like Snipaste).
#[derive(Clone)]
pub struct HistoryEntry {
    pub id: u64,
    pub capture: ScreenCapture,
    pub selection: PhysRect,
    pub annotations: Vec<Annotation>,
    pub thumbnail: Arc<RgbaImage>,
    pub timestamp: DateTime<Local>,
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
