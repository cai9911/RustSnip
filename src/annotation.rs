#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotationTool {
    None,
    Select,
    Rectangle,
    Ellipse,
    Line,
    Arrow,
    Pencil,
    Marker,
    Mosaic,
    Blur,
    Text,
    Number,
    Eraser,
}

impl AnnotationTool {
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "框选",
            Self::Select => "移动标注",
            Self::Rectangle => "矩形",
            Self::Ellipse => "椭圆",
            Self::Line => "直线",
            Self::Arrow => "箭头",
            Self::Pencil => "画笔",
            Self::Marker => "马克笔",
            Self::Mosaic => "马赛克",
            Self::Blur => "高斯模糊",
            Self::Text => "文字",
            Self::Number => "序号",
            Self::Eraser => "橡皮擦",
        }
    }

    pub fn is_drawing(self) -> bool {
        !matches!(self, Self::None | Self::Select)
    }
}

#[derive(Debug, Clone)]
pub enum AnnotationKind {
    Rect {
        start: [f32; 2],
        end: [f32; 2],
    },
    Ellipse {
        start: [f32; 2],
        end: [f32; 2],
    },
    Line {
        start: [f32; 2],
        end: [f32; 2],
    },
    Arrow {
        start: [f32; 2],
        end: [f32; 2],
    },
    Freehand {
        points: Vec<[f32; 2]>,
        is_marker: bool,
    },
    MosaicRect {
        start: [f32; 2],
        end: [f32; 2],
        block_size: u32,
    },
    BlurRect {
        start: [f32; 2],
        end: [f32; 2],
        radius: u32,
    },
    Text {
        pos: [f32; 2],
        text: String,
        font_size: f32,
        with_bg: bool,
    },
    NumberBadge {
        center: [f32; 2],
        number: u32,
        radius: f32,
    },
}

#[derive(Debug, Clone)]
pub struct Annotation {
    pub id: u64,
    pub kind: AnnotationKind,
    pub color: [u8; 4],
    pub stroke_width: f32,
    pub filled: bool,
}

impl Annotation {
    pub fn translate(&mut self, dx: f32, dy: f32) {
        match &mut self.kind {
            AnnotationKind::Rect { start, end }
            | AnnotationKind::Ellipse { start, end }
            | AnnotationKind::Line { start, end }
            | AnnotationKind::Arrow { start, end }
            | AnnotationKind::MosaicRect { start, end, .. }
            | AnnotationKind::BlurRect { start, end, .. } => {
                start[0] += dx;
                start[1] += dy;
                end[0] += dx;
                end[1] += dy;
            }
            AnnotationKind::Freehand { points, .. } => {
                for p in points {
                    p[0] += dx;
                    p[1] += dy;
                }
            }
            AnnotationKind::Text { pos, .. } => {
                pos[0] += dx;
                pos[1] += dy;
            }
            AnnotationKind::NumberBadge { center, .. } => {
                center[0] += dx;
                center[1] += dy;
            }
        }
    }

    pub fn bounding_box(&self) -> ([f32; 2], [f32; 2]) {
        match &self.kind {
            AnnotationKind::Rect { start, end }
            | AnnotationKind::Ellipse { start, end }
            | AnnotationKind::Line { start, end }
            | AnnotationKind::Arrow { start, end }
            | AnnotationKind::MosaicRect { start, end, .. }
            | AnnotationKind::BlurRect { start, end, .. } => (
                [start[0].min(end[0]), start[1].min(end[1])],
                [start[0].max(end[0]), start[1].max(end[1])],
            ),
            AnnotationKind::Freehand { points, .. } => {
                let mut min_x = f32::MAX;
                let mut min_y = f32::MAX;
                let mut max_x = f32::MIN;
                let mut max_y = f32::MIN;
                for p in points {
                    min_x = min_x.min(p[0]);
                    min_y = min_y.min(p[1]);
                    max_x = max_x.max(p[0]);
                    max_y = max_y.max(p[1]);
                }
                if min_x > max_x {
                    ([0.0, 0.0], [0.0, 0.0])
                } else {
                    ([min_x, min_y], [max_x, max_y])
                }
            }
            AnnotationKind::Text {
                pos,
                text,
                font_size,
                ..
            } => {
                let lines: Vec<&str> = text.lines().collect();
                let max_chars = lines
                    .iter()
                    .map(|l| l.chars().count())
                    .max()
                    .unwrap_or(1)
                    .max(1) as f32;
                let line_count = lines.len().max(1) as f32;
                let w = max_chars * (*font_size) * 0.72 + 12.0;
                let h = line_count * (*font_size) * 1.35 + 8.0;
                (*pos, [pos[0] + w, pos[1] + h])
            }
            AnnotationKind::NumberBadge { center, radius, .. } => (
                [center[0] - radius, center[1] - radius],
                [center[0] + radius, center[1] + radius],
            ),
        }
    }

    pub fn hit_test(&self, pt: [f32; 2], tolerance: f32) -> bool {
        let pad = tolerance.max(self.stroke_width * 0.8 + 6.0);
        match &self.kind {
            AnnotationKind::Rect { start, end } => {
                let min_x = start[0].min(end[0]);
                let max_x = start[0].max(end[0]);
                let min_y = start[1].min(end[1]);
                let max_y = start[1].max(end[1]);
                if self.filled {
                    pt[0] >= min_x - pad
                        && pt[0] <= max_x + pad
                        && pt[1] >= min_y - pad
                        && pt[1] <= max_y + pad
                } else {
                    let in_outer = pt[0] >= min_x - pad
                        && pt[0] <= max_x + pad
                        && pt[1] >= min_y - pad
                        && pt[1] <= max_y + pad;
                    let in_inner = pt[0] >= min_x + pad
                        && pt[0] <= max_x - pad
                        && pt[1] >= min_y + pad
                        && pt[1] <= max_y - pad;
                    in_outer && !in_inner
                }
            }
            AnnotationKind::Ellipse { start, end } => {
                let cx = (start[0] + end[0]) * 0.5;
                let cy = (start[1] + end[1]) * 0.5;
                let rx = ((end[0] - start[0]).abs() * 0.5).max(1.0);
                let ry = ((end[1] - start[1]).abs() * 0.5).max(1.0);
                let nx = (pt[0] - cx) / rx;
                let ny = (pt[1] - cy) / ry;
                let d = (nx * nx + ny * ny).sqrt();
                if self.filled {
                    d <= 1.0 + pad / rx.min(ry)
                } else {
                    let tol = (pad / rx.min(ry)).min(0.45);
                    (d - 1.0).abs() <= tol
                }
            }
            AnnotationKind::Line { start, end } | AnnotationKind::Arrow { start, end } => {
                point_to_segment_dist(pt, *start, *end) <= pad
            }
            AnnotationKind::Freehand { points, is_marker } => {
                let extra = if *is_marker { self.stroke_width * 2.2 } else { 0.0 };
                let thr = pad + extra;
                if points.len() == 1 {
                    return dist(pt, points[0]) <= thr;
                }
                points
                    .windows(2)
                    .any(|w| point_to_segment_dist(pt, w[0], w[1]) <= thr)
            }
            AnnotationKind::MosaicRect { .. }
            | AnnotationKind::BlurRect { .. }
            | AnnotationKind::Text { .. } => {
                let (mn, mx) = self.bounding_box();
                pt[0] >= mn[0] - pad
                    && pt[0] <= mx[0] + pad
                    && pt[1] >= mn[1] - pad
                    && pt[1] <= mx[1] + pad
            }
            AnnotationKind::NumberBadge { center, radius, .. } => {
                dist(pt, *center) <= radius + tolerance
            }
        }
    }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn point_to_segment_dist(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let len_sq = abx * abx + aby * aby;
    if len_sq < 1e-4 {
        return dist(p, a);
    }
    let t = (((p[0] - a[0]) * abx + (p[1] - a[1]) * aby) / len_sq).clamp(0.0, 1.0);
    let proj = [a[0] + t * abx, a[1] + t * aby];
    dist(p, proj)
}

#[derive(Debug, Clone, Default)]
pub struct AnnotationStack {
    pub items: Vec<Annotation>,
    undo_snapshots: Vec<Vec<Annotation>>,
    redo_snapshots: Vec<Vec<Annotation>>,
    next_id: u64,
}

impl AnnotationStack {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            undo_snapshots: Vec::new(),
            redo_snapshots: Vec::new(),
            next_id: 1,
        }
    }

    pub fn from_items(items: Vec<Annotation>) -> Self {
        let next_id = items.iter().map(|a| a.id).max().unwrap_or(0) + 1;
        Self {
            items,
            undo_snapshots: Vec::new(),
            redo_snapshots: Vec::new(),
            next_id,
        }
    }

    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn snapshot_for_undo(&mut self) {
        self.undo_snapshots.push(self.items.clone());
        if self.undo_snapshots.len() > 30 {
            self.undo_snapshots.remove(0);
        }
        self.redo_snapshots.clear();
    }

    pub fn push(&mut self, ann: Annotation) {
        self.snapshot_for_undo();
        self.items.push(ann);
    }

    pub fn erase_at(&mut self, pt: [f32; 2], tolerance: f32) -> bool {
        if let Some(idx) = self.items.iter().rposition(|a| a.hit_test(pt, tolerance)) {
            self.snapshot_for_undo();
            self.items.remove(idx);
            true
        } else {
            false
        }
    }

    pub fn hit_test_top(&self, pt: [f32; 2], tolerance: f32) -> Option<usize> {
        self.items.iter().rposition(|a| a.hit_test(pt, tolerance))
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_snapshots.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_snapshots.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.undo_snapshots.pop() {
            self.redo_snapshots.push(std::mem::replace(&mut self.items, prev));
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(next) = self.redo_snapshots.pop() {
            self.undo_snapshots.push(std::mem::replace(&mut self.items, next));
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        if !self.items.is_empty() {
            self.snapshot_for_undo();
            self.items.clear();
            self.items.shrink_to_fit();
        }
    }

    pub fn next_number(&self) -> u32 {
        self.items
            .iter()
            .filter_map(|a| match a.kind {
                AnnotationKind::NumberBadge { number, .. } => Some(number),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            + 1
    }
}

pub const PALETTE_COLORS: [[u8; 4]; 8] = [
    [255, 59, 48, 255],  // Red (Snipaste default)
    [255, 149, 0, 255],  // Orange
    [255, 204, 0, 255],  // Yellow
    [52, 199, 89, 255],  // Green
    [0, 174, 255, 255],  // Cyan / Snipaste Blue
    [88, 86, 214, 255],  // Indigo
    [255, 255, 255, 255],// White
    [28, 28, 30, 255],   // Dark / Black
];
