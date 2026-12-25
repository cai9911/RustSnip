pub mod icons;
pub mod overlay;
pub mod panel;
pub mod pin;

use crate::annotation::{Annotation, AnnotationKind};
use crate::render::arrow_polygon;
use egui::{
    Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2,
    Rect, Shape, Stroke, StrokeKind, Vec2,
};
use image::RgbaImage;
use std::sync::Arc;

pub const ACCENT_CYAN: Color32 = Color32::from_rgb(14, 165, 233);
pub const TOOLBAR_BG: Color32 = Color32::from_rgba_premultiplied(24, 26, 32, 242);
pub const TOOLBAR_BORDER: Color32 = Color32::from_rgba_premultiplied(70, 76, 90, 220);

pub fn configure_fonts_and_style(ctx: &egui::Context, cjk_font_bytes: Option<&[u8]>) {
    if let Some(bytes) = cjk_font_bytes {
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert(
            "system_cjk".to_owned(),
            Arc::new(FontData::from_owned(bytes.to_vec())),
        );
        if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
            prop.insert(0, "system_cjk".to_owned());
        }
        if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
            mono.push("system_cjk".to_owned());
        }
        ctx.set_fonts(fonts);
    }

    let mut visuals = egui::Visuals::dark();
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(5);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(5);
    visuals.widgets.active.corner_radius = CornerRadius::same(5);
    visuals.selection.bg_fill = ACCENT_CYAN;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    ctx.set_visuals(visuals);
}

pub fn rgba_to_color_image(img: &RgbaImage) -> egui::ColorImage {
    let size = [img.width() as usize, img.height() as usize];
    egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw())
}

/// Paint vector annotations on an `egui::Painter`.
/// `img_to_ui` converts a physical image coordinate `[x, y]` into `egui::Pos2`,
/// and `scale` is `ui_points_per_image_pixel`.
pub fn paint_annotations_on_canvas(
    painter: &Painter,
    annotations: &[Annotation],
    base_img: Option<&RgbaImage>,
    selected_idx: Option<usize>,
    img_to_ui: impl Fn([f32; 2]) -> Pos2,
    scale: f32,
) {
    for (idx, ann) in annotations.iter().enumerate() {
        let c = Color32::from_rgba_unmultiplied(
            ann.color[0],
            ann.color[1],
            ann.color[2],
            ann.color[3],
        );
        let sw = (ann.stroke_width * scale).max(1.0);

        match &ann.kind {
            AnnotationKind::Rect { start, end } => {
                let p1 = img_to_ui(*start);
                let p2 = img_to_ui(*end);
                let rect = Rect::from_two_pos(p1, p2);
                if ann.filled {
                    painter.rect_filled(rect, 0.0, c);
                } else {
                    painter.rect_stroke(rect, 0.0, Stroke::new(sw, c), StrokeKind::Middle);
                }
            }
            AnnotationKind::Ellipse { start, end } => {
                let p1 = img_to_ui(*start);
                let p2 = img_to_ui(*end);
                let rect = Rect::from_two_pos(p1, p2);
                let center = rect.center();
                let rx = rect.width() * 0.5;
                let ry = rect.height() * 0.5;
                let steps = 48;
                let pts: Vec<Pos2> = (0..steps)
                    .map(|i| {
                        let a = (i as f32 / steps as f32) * std::f32::consts::TAU;
                        Pos2::new(center.x + rx * a.cos(), center.y + ry * a.sin())
                    })
                    .collect();
                if ann.filled {
                    painter.add(Shape::convex_polygon(pts, c, Stroke::NONE));
                } else {
                    painter.add(Shape::closed_line(pts, Stroke::new(sw, c)));
                }
            }
            AnnotationKind::Line { start, end } => {
                painter.line_segment([img_to_ui(*start), img_to_ui(*end)], Stroke::new(sw, c));
            }
            AnnotationKind::Arrow { start, end } => {
                let poly = arrow_polygon(*start, *end, ann.stroke_width);
                if poly.len() >= 3 {
                    // Split into tail quad + triangle head for convex rendering in egui
                    let pts: Vec<Pos2> = poly.into_iter().map(&img_to_ui).collect();
                    if pts.len() == 7 {
                        // Shaft quad: 0, 1, 5, 6
                        painter.add(Shape::convex_polygon(
                            vec![pts[0], pts[1], pts[5], pts[6]],
                            c,
                            Stroke::NONE,
                        ));
                        // Head triangle: 2, 3, 4
                        painter.add(Shape::convex_polygon(
                            vec![pts[2], pts[3], pts[4]],
                            c,
                            Stroke::NONE,
                        ));
                    }
                }
            }
            AnnotationKind::Freehand { points, is_marker } => {
                if points.len() >= 2 {
                    let (col, width) = if *is_marker {
                        (
                            Color32::from_rgba_unmultiplied(
                                ann.color[0],
                                ann.color[1],
                                ann.color[2],
                                110,
                            ),
                            (ann.stroke_width * 4.2 * scale).max(8.0),
                        )
                    } else {
                        (c, sw)
                    };
                    let pts: Vec<Pos2> = points.iter().map(|p| img_to_ui(*p)).collect();
                    painter.add(Shape::line(pts, Stroke::new(width, col)));
                }
            }
            AnnotationKind::MosaicRect {
                start,
                end,
                block_size,
            } => {
                paint_live_mosaic_preview(painter, base_img, *start, *end, *block_size, &img_to_ui);
            }
            AnnotationKind::BlurRect {
                start,
                end,
                radius,
            } => {
                paint_live_blur_preview(painter, base_img, *start, *end, *radius, &img_to_ui);
            }
            AnnotationKind::Text {
                pos,
                text,
                font_size,
                with_bg,
            } => {
                let ui_pos = img_to_ui(*pos);
                let font_id = FontId::proportional((*font_size * scale).max(8.0));
                let galley = painter.layout_no_wrap(text.clone(), font_id, c);
                if *with_bg {
                    let bg_rect = Rect::from_min_size(ui_pos, galley.size()).expand2(Vec2::new(5.0, 3.0));
                    let lum = 0.299 * ann.color[0] as f32
                        + 0.587 * ann.color[1] as f32
                        + 0.114 * ann.color[2] as f32;
                    let bg_col = if lum > 140.0 {
                        Color32::from_rgba_unmultiplied(20, 20, 24, 190)
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 215)
                    };
                    painter.rect_filled(bg_rect, 3.0, bg_col);
                }
                painter.galley(ui_pos, galley, c);
            }
            AnnotationKind::NumberBadge {
                center,
                number,
                radius,
            } => {
                let ui_c = img_to_ui(*center);
                let r = (*radius * scale).max(8.0);
                painter.circle_filled(ui_c, r + 1.5, Color32::from_rgba_unmultiplied(255, 255, 255, 235));
                painter.circle_filled(ui_c, r, c);
                painter.text(
                    ui_c,
                    Align2::CENTER_CENTER,
                    number.to_string(),
                    FontId::proportional(r * 1.25),
                    Color32::WHITE,
                );
            }
        }

        if selected_idx == Some(idx) {
            let (mn, mx) = ann.bounding_box();
            let rect = Rect::from_two_pos(img_to_ui(mn), img_to_ui(mx)).expand(4.0);
            painter.rect_stroke(
                rect,
                2.0,
                Stroke::new(1.5_f32, ACCENT_CYAN),
                StrokeKind::Outside,
            );
        }
    }
}

fn paint_live_mosaic_preview(
    painter: &Painter,
    base_img: Option<&RgbaImage>,
    start: [f32; 2],
    end: [f32; 2],
    block_size: u32,
    img_to_ui: &impl Fn([f32; 2]) -> Pos2,
) {
    let x0 = start[0].min(end[0]).floor() as i32;
    let y0 = start[1].min(end[1]).floor() as i32;
    let x1 = start[0].max(end[0]).ceil() as i32;
    let y1 = start[1].max(end[1]).ceil() as i32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let Some(img) = base_img else {
        let rect = Rect::from_two_pos(img_to_ui(start), img_to_ui(end));
        painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(128, 128, 128, 180));
        return;
    };

    let (w, h) = (img.width() as i32, img.height() as i32);
    let rx0 = x0.clamp(0, w);
    let ry0 = y0.clamp(0, h);
    let rx1 = x1.clamp(0, w);
    let ry1 = y1.clamp(0, h);
    if rx1 <= rx0 || ry1 <= ry0 {
        return;
    }

    // Keep preview snappy even on very large regions by capping grid density
    let mut bs = block_size.max(4) as i32;
    while ((rx1 - rx0) / bs + 1) * ((ry1 - ry0) / bs + 1) > 1600 {
        bs += 2;
    }

    let mut by = ry0;
    while by < ry1 {
        let by_end = (by + bs).min(ry1);
        let mut bx = rx0;
        while bx < rx1 {
            let bx_end = (bx + bs).min(rx1);
            let cx = ((bx + bx_end) / 2).clamp(0, w - 1) as u32;
            let cy = ((by + by_end) / 2).clamp(0, h - 1) as u32;
            let p = img.get_pixel(cx, cy).0;
            let r = Rect::from_two_pos(
                img_to_ui([bx as f32, by as f32]),
                img_to_ui([bx_end as f32, by_end as f32]),
            );
            painter.rect_filled(r, 0.0, Color32::from_rgb(p[0], p[1], p[2]));
            bx = bx_end;
        }
        by = by_end;
    }
}

fn paint_live_blur_preview(
    painter: &Painter,
    base_img: Option<&RgbaImage>,
    start: [f32; 2],
    end: [f32; 2],
    radius: u32,
    img_to_ui: &impl Fn([f32; 2]) -> Pos2,
) {
    let x0 = start[0].min(end[0]).floor() as i32;
    let y0 = start[1].min(end[1]).floor() as i32;
    let x1 = start[0].max(end[0]).ceil() as i32;
    let y1 = start[1].max(end[1]).ceil() as i32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let Some(img) = base_img else {
        let rect = Rect::from_two_pos(img_to_ui(start), img_to_ui(end));
        painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(180, 200, 220, 150));
        return;
    };

    let (w, h) = (img.width() as i32, img.height() as i32);
    let rx0 = x0.clamp(0, w);
    let ry0 = y0.clamp(0, h);
    let rx1 = x1.clamp(0, w);
    let ry1 = y1.clamp(0, h);
    if rx1 <= rx0 || ry1 <= ry0 {
        return;
    }

    // Soft averaged grid preview (real 3-pass Gaussian blur is applied pixel-accurately on export/pin)
    let mut step = (radius.max(4) as i32).min(18);
    while ((rx1 - rx0) / step + 1) * ((ry1 - ry0) / step + 1) > 1200 {
        step += 2;
    }
    let sample_r = (radius as i32).max(2);

    let mut by = ry0;
    while by < ry1 {
        let by_end = (by + step).min(ry1);
        let mut bx = rx0;
        while bx < rx1 {
            let bx_end = (bx + step).min(rx1);
            let cx = (bx + bx_end) / 2;
            let cy = (by + by_end) / 2;
            // Average 5 cross points around (cx, cy) for soft blur preview
            let offsets = [
                (0, 0),
                (-sample_r, 0),
                (sample_r, 0),
                (0, -sample_r),
                (0, sample_r),
            ];
            let mut sum = [0u32; 3];
            for (ox, oy) in offsets {
                let sx = (cx + ox).clamp(0, w - 1) as u32;
                let sy = (cy + oy).clamp(0, h - 1) as u32;
                let p = img.get_pixel(sx, sy).0;
                sum[0] += p[0] as u32;
                sum[1] += p[1] as u32;
                sum[2] += p[2] as u32;
            }
            let col = Color32::from_rgba_unmultiplied(
                (sum[0] / 5) as u8,
                (sum[1] / 5) as u8,
                (sum[2] / 5) as u8,
                238,
            );
            let r = Rect::from_two_pos(
                img_to_ui([bx as f32, by as f32]),
                img_to_ui([bx_end as f32, by_end as f32]),
            );
            painter.rect_filled(r, 0.0, col);
            bx = bx_end;
        }
        by = by_end;
    }

    // Subtle frosted border so user can clearly tell Blur vs Mosaic while editing
    let outline = Rect::from_two_pos(img_to_ui(start), img_to_ui(end));
    painter.rect_stroke(
        outline,
        0.0,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 95)),
        StrokeKind::Inside,
    );
}
