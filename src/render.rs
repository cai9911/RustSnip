use crate::annotation::{Annotation, AnnotationKind};
use crate::config::ImageFormatPref;
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{ImageBuffer, Rgba, RgbaImage};
use std::path::Path;
use tiny_skia::{
    Color, FillRule, IntSize, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

/// Render all annotations onto a base RGBA image (borrowing variant).
/// `offset` is subtracted from every annotation coordinate (e.g. selection top-left `[sel.x, sel.y]`).
pub fn composite_annotations(
    base: &RgbaImage,
    offset: [f32; 2],
    annotations: &[Annotation],
    font: Option<&FontRef<'_>>,
) -> RgbaImage {
    if base.width() == 0 || base.height() == 0 || annotations.is_empty() {
        return base.clone();
    }
    composite_annotations_owned(base.clone(), offset, annotations, font)
}

/// Zero-extra-copy in-place annotation rasterizer.
/// Consecutive vector annotations share a single `tiny_skia::Pixmap` wrapped directly around
/// the owned `RgbaImage` pixel buffer via `Pixmap::from_vec` / `Pixmap::take`, avoiding N× full-image churn.
pub fn composite_annotations_owned(
    base: RgbaImage,
    offset: [f32; 2],
    annotations: &[Annotation],
    font: Option<&FontRef<'_>>,
) -> RgbaImage {
    let (w, h) = base.dimensions();
    if w == 0 || h == 0 || annotations.is_empty() {
        return base;
    }

    let mut out = base;
    let mut active_pixmap: Option<Pixmap> = None;

    for ann in annotations {
        match &ann.kind {
            AnnotationKind::MosaicRect {
                start,
                end,
                block_size,
            } => {
                if let Some(pm) = active_pixmap.take() {
                    out = pixmap_into_rgba_inplace(pm);
                }
                let x0 = (start[0].min(end[0]) - offset[0]).floor() as i32;
                let y0 = (start[1].min(end[1]) - offset[1]).floor() as i32;
                let x1 = (start[0].max(end[0]) - offset[0]).ceil() as i32;
                let y1 = (start[1].max(end[1]) - offset[1]).ceil() as i32;
                apply_mosaic(&mut out, x0, y0, x1, y1, (*block_size).max(4));
            }
            AnnotationKind::BlurRect { start, end, radius } => {
                if let Some(pm) = active_pixmap.take() {
                    out = pixmap_into_rgba_inplace(pm);
                }
                let x0 = (start[0].min(end[0]) - offset[0]).floor() as i32;
                let y0 = (start[1].min(end[1]) - offset[1]).floor() as i32;
                let x1 = (start[0].max(end[0]) - offset[0]).ceil() as i32;
                let y1 = (start[1].max(end[1]) - offset[1]).ceil() as i32;
                apply_gaussian_blur(&mut out, x0, y0, x1, y1, (*radius).clamp(2, 32));
            }
            _ => {
                if active_pixmap.is_none() {
                    let placeholder = RgbaImage::new(0, 0);
                    let owned = std::mem::replace(&mut out, placeholder);
                    active_pixmap = rgba_into_pixmap_inplace(owned);
                }
                if let Some(pm) = active_pixmap.as_mut() {
                    draw_vector_annotation(pm, ann, offset, font);
                }
            }
        }
    }

    if let Some(pm) = active_pixmap.take() {
        out = pixmap_into_rgba_inplace(pm);
    }

    out
}

fn rgba_into_pixmap_inplace(img: RgbaImage) -> Option<Pixmap> {
    let (w, h) = img.dimensions();
    let size = IntSize::from_wh(w, h)?;
    let mut raw = img.into_raw();
    // Premultiply alpha in-place (fast-path skips fully opaque pixels common in screenshots)
    for px in raw.chunks_exact_mut(4) {
        let a = px[3];
        if a != 255 {
            let a16 = a as u16;
            px[0] = ((px[0] as u16 * a16 + 127) / 255) as u8;
            px[1] = ((px[1] as u16 * a16 + 127) / 255) as u8;
            px[2] = ((px[2] as u16 * a16 + 127) / 255) as u8;
        }
    }
    Pixmap::from_vec(raw, size)
}

fn pixmap_into_rgba_inplace(pixmap: Pixmap) -> RgbaImage {
    let w = pixmap.width();
    let h = pixmap.height();
    let mut raw = pixmap.take();
    // Un-premultiply alpha in-place (fast-path skips fully opaque pixels)
    for px in raw.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a != 255 {
            let inv = 255.0 / (a as f32);
            px[0] = ((px[0] as f32 * inv).min(255.0)) as u8;
            px[1] = ((px[1] as f32 * inv).min(255.0)) as u8;
            px[2] = ((px[2] as f32 * inv).min(255.0)) as u8;
        }
    }
    RgbaImage::from_raw(w, h, raw).unwrap_or_else(|| RgbaImage::new(w, h))
}

fn draw_vector_annotation(
    pixmap: &mut Pixmap,
    ann: &Annotation,
    offset: [f32; 2],
    font: Option<&FontRef<'_>>,
) {
    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color(Color::from_rgba8(
        ann.color[0],
        ann.color[1],
        ann.color[2],
        ann.color[3],
    ));

    let stroke = Stroke {
        width: ann.stroke_width.max(1.0),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    let t = Transform::identity();
    let ox = offset[0];
    let oy = offset[1];

    match &ann.kind {
        AnnotationKind::Rect { start, end } => {
            let x = start[0].min(end[0]) - ox;
            let y = start[1].min(end[1]) - oy;
            let w = (end[0] - start[0]).abs();
            let h = (end[1] - start[1]).abs();
            if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w.max(0.5), h.max(0.5)) {
                let path = PathBuilder::from_rect(rect);
                if ann.filled {
                    pixmap.fill_path(&path, &paint, FillRule::Winding, t, None);
                } else {
                    pixmap.stroke_path(&path, &paint, &stroke, t, None);
                }
            }
        }
        AnnotationKind::Ellipse { start, end } => {
            let x = start[0].min(end[0]) - ox;
            let y = start[1].min(end[1]) - oy;
            let w = (end[0] - start[0]).abs();
            let h = (end[1] - start[1]).abs();
            if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w.max(0.5), h.max(0.5)) {
                if let Some(path) = PathBuilder::from_oval(rect) {
                    if ann.filled {
                        pixmap.fill_path(&path, &paint, FillRule::Winding, t, None);
                    } else {
                        pixmap.stroke_path(&path, &paint, &stroke, t, None);
                    }
                }
            }
        }
        AnnotationKind::Line { start, end } => {
            let mut pb = PathBuilder::new();
            pb.move_to(start[0] - ox, start[1] - oy);
            pb.line_to(end[0] - ox, end[1] - oy);
            if let Some(path) = pb.finish() {
                pixmap.stroke_path(&path, &paint, &stroke, t, None);
            }
        }
        AnnotationKind::Arrow { start, end } => {
            let sx = start[0] - ox;
            let sy = start[1] - oy;
            let ex = end[0] - ox;
            let ey = end[1] - oy;
            let poly = arrow_polygon([sx, sy], [ex, ey], ann.stroke_width);
            if poly.len() >= 3 {
                let mut pb = PathBuilder::new();
                pb.move_to(poly[0][0], poly[0][1]);
                for p in &poly[1..] {
                    pb.line_to(p[0], p[1]);
                }
                pb.close();
                if let Some(path) = pb.finish() {
                    pixmap.fill_path(&path, &paint, FillRule::Winding, t, None);
                }
            }
        }
        AnnotationKind::Freehand { points, is_marker } => {
            if points.is_empty() {
                return;
            }
            let mut stroke_use = stroke;
            if *is_marker {
                paint.set_color(Color::from_rgba8(
                    ann.color[0],
                    ann.color[1],
                    ann.color[2],
                    110,
                ));
                stroke_use.width = (ann.stroke_width * 4.2).max(12.0);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(points[0][0] - ox, points[0][1] - oy);
            if points.len() == 1 {
                pb.line_to(points[0][0] - ox + 0.1, points[0][1] - oy + 0.1);
            } else {
                for p in &points[1..] {
                    pb.line_to(p[0] - ox, p[1] - oy);
                }
            }
            if let Some(path) = pb.finish() {
                pixmap.stroke_path(&path, &paint, &stroke_use, t, None);
            }
        }
        AnnotationKind::NumberBadge {
            center,
            number,
            radius,
        } => {
            let cx = center[0] - ox;
            let cy = center[1] - oy;
            let r = radius.max(10.0);
            // White outer halo for contrast
            if let Some(path) = PathBuilder::from_circle(cx, cy, r + 2.0) {
                let mut halo = Paint::default();
                halo.anti_alias = true;
                halo.set_color(Color::from_rgba8(255, 255, 255, 235));
                pixmap.fill_path(&path, &halo, FillRule::Winding, t, None);
            }
            // Filled colored badge
            if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
                pixmap.fill_path(&path, &paint, FillRule::Winding, t, None);
            }
            // Centered white number text
            if let Some(font) = font {
                let text = number.to_string();
                let font_size = r * 1.25;
                let (tw, th) = measure_text(font, &text, font_size);
                draw_text_on_pixmap(
                    pixmap,
                    font,
                    &text,
                    cx - tw * 0.5,
                    cy - th * 0.5,
                    font_size,
                    [255, 255, 255, 255],
                );
            }
        }
        AnnotationKind::Text {
            pos,
            text,
            font_size,
            with_bg,
        } => {
            let tx = pos[0] - ox;
            let ty = pos[1] - oy;
            if let Some(font) = font {
                if *with_bg {
                    let (tw, th) = measure_multiline_text(font, text, *font_size);
                    if let Some(rect) =
                        tiny_skia::Rect::from_xywh(tx - 6.0, ty - 4.0, tw + 12.0, th + 8.0)
                    {
                        let mut bg = Paint::default();
                        bg.anti_alias = true;
                        let lum = 0.299 * ann.color[0] as f32
                            + 0.587 * ann.color[1] as f32
                            + 0.114 * ann.color[2] as f32;
                        if lum > 140.0 {
                            bg.set_color(Color::from_rgba8(20, 20, 24, 190));
                        } else {
                            bg.set_color(Color::from_rgba8(255, 255, 255, 215));
                        }
                        let path = PathBuilder::from_rect(rect);
                        pixmap.fill_path(&path, &bg, FillRule::Winding, t, None);
                    }
                }
                draw_multiline_text_on_pixmap(pixmap, font, text, tx, ty, *font_size, ann.color);
            }
        }
        AnnotationKind::MosaicRect { .. } | AnnotationKind::BlurRect { .. } => {}
    }
}

/// Compute a sleek Snipaste-style tapered arrow polygon (7 vertices).
pub fn arrow_polygon(start: [f32; 2], end: [f32; 2], stroke_width: f32) -> Vec<[f32; 2]> {
    let dx = end[0] - start[0];
    let dy = end[1] - start[1];
    let len = (dx * dx + dy * dy).sqrt();
    if len < 2.0 {
        return Vec::new();
    }
    let ux = dx / len;
    let uy = dy / len;
    let px = -uy;
    let py = ux;

    let head_len = (stroke_width * 4.5 + 10.0).min(len * 0.55).max(10.0);
    let head_half_w = (stroke_width * 2.1 + 4.0).min(head_len * 0.65);
    let neck_half_w = (stroke_width * 0.85).max(1.8);
    let tail_half_w = (stroke_width * 0.35).max(0.8);

    let neck_x = end[0] - ux * head_len;
    let neck_y = end[1] - uy * head_len;

    vec![
        [start[0] + px * tail_half_w, start[1] + py * tail_half_w],
        [neck_x + px * neck_half_w, neck_y + py * neck_half_w],
        [neck_x + px * head_half_w, neck_y + py * head_half_w],
        [end[0], end[1]],
        [neck_x - px * head_half_w, neck_y - py * head_half_w],
        [neck_x - px * neck_half_w, neck_y - py * neck_half_w],
        [start[0] - px * tail_half_w, start[1] - py * tail_half_w],
    ]
}

pub fn apply_mosaic(
    img: &mut RgbaImage,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    block_size: u32,
) {
    let (w, h) = img.dimensions();
    let rx0 = x0.clamp(0, w as i32) as u32;
    let ry0 = y0.clamp(0, h as i32) as u32;
    let rx1 = x1.clamp(0, w as i32) as u32;
    let ry1 = y1.clamp(0, h as i32) as u32;
    if rx1 <= rx0 || ry1 <= ry0 {
        return;
    }

    let bs = block_size.max(2);
    let mut by = ry0;
    while by < ry1 {
        let by_end = (by + bs).min(ry1);
        let mut bx = rx0;
        while bx < rx1 {
            let bx_end = (bx + bs).min(rx1);
            let mut sum = [0u64; 4];
            let mut count = 0u64;
            for y in by..by_end {
                for x in bx..bx_end {
                    let p = img.get_pixel(x, y).0;
                    sum[0] += p[0] as u64;
                    sum[1] += p[1] as u64;
                    sum[2] += p[2] as u64;
                    sum[3] += p[3] as u64;
                    count += 1;
                }
            }
            if count > 0 {
                let avg = Rgba([
                    (sum[0] / count) as u8,
                    (sum[1] / count) as u8,
                    (sum[2] / count) as u8,
                    (sum[3] / count) as u8,
                ]);
                for y in by..by_end {
                    for x in bx..bx_end {
                        img.put_pixel(x, y, avg);
                    }
                }
            }
            bx = bx_end;
        }
        by = by_end;
    }
}

/// Fast 3-pass separable box blur approximating a true Gaussian blur within a region.
pub fn apply_gaussian_blur(
    img: &mut RgbaImage,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    radius: u32,
) {
    let (w, h) = img.dimensions();
    let rx0 = x0.clamp(0, w as i32) as u32;
    let ry0 = y0.clamp(0, h as i32) as u32;
    let rx1 = x1.clamp(0, w as i32) as u32;
    let ry1 = y1.clamp(0, h as i32) as u32;
    let rw = rx1.saturating_sub(rx0) as usize;
    let rh = ry1.saturating_sub(ry0) as usize;
    if rw < 2 || rh < 2 {
        return;
    }

    let r = (radius as usize).max(1);
    let mut buf = vec![[0u8; 4]; rw * rh];
    for y in 0..rh {
        for x in 0..rw {
            buf[y * rw + x] = img.get_pixel(rx0 + x as u32, ry0 + y as u32).0;
        }
    }

    let mut tmp = vec![[0u8; 4]; rw * rh];
    for _pass in 0..3 {
        // Horizontal pass with sliding sum
        for y in 0..rh {
            let row = y * rw;
            for x in 0..rw {
                let mut sum = [0u32; 4];
                let mut cnt = 0u32;
                let left = x.saturating_sub(r);
                let right = (x + r).min(rw - 1);
                for sx in left..=right {
                    let p = buf[row + sx];
                    sum[0] += p[0] as u32;
                    sum[1] += p[1] as u32;
                    sum[2] += p[2] as u32;
                    sum[3] += p[3] as u32;
                    cnt += 1;
                }
                tmp[row + x] = [
                    (sum[0] / cnt) as u8,
                    (sum[1] / cnt) as u8,
                    (sum[2] / cnt) as u8,
                    (sum[3] / cnt) as u8,
                ];
            }
        }
        // Vertical pass
        for x in 0..rw {
            for y in 0..rh {
                let mut sum = [0u32; 4];
                let mut cnt = 0u32;
                let top = y.saturating_sub(r);
                let bot = (y + r).min(rh - 1);
                for sy in top..=bot {
                    let p = tmp[sy * rw + x];
                    sum[0] += p[0] as u32;
                    sum[1] += p[1] as u32;
                    sum[2] += p[2] as u32;
                    sum[3] += p[3] as u32;
                    cnt += 1;
                }
                buf[y * rw + x] = [
                    (sum[0] / cnt) as u8,
                    (sum[1] / cnt) as u8,
                    (sum[2] / cnt) as u8,
                    (sum[3] / cnt) as u8,
                ];
            }
        }
    }

    for y in 0..rh {
        for x in 0..rw {
            img.put_pixel(rx0 + x as u32, ry0 + y as u32, Rgba(buf[y * rw + x]));
        }
    }
}

fn measure_text(font: &FontRef<'_>, text: &str, font_size: f32) -> (f32, f32) {
    let scale = PxScale::from(font_size);
    let scaled = font.as_scaled(scale);
    let mut x = 0.0f32;
    let mut prev = None;
    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            x += scaled.kern(p, gid);
        }
        x += scaled.h_advance(gid);
        prev = Some(gid);
    }
    let h = scaled.ascent() - scaled.descent();
    (x, h)
}

fn measure_multiline_text(font: &FontRef<'_>, text: &str, font_size: f32) -> (f32, f32) {
    let scale = PxScale::from(font_size);
    let scaled = font.as_scaled(scale);
    let line_h = (scaled.ascent() - scaled.descent() + scaled.line_gap()).max(font_size * 1.25);
    let mut max_w = 0.0f32;
    let lines: Vec<&str> = if text.is_empty() {
        vec![""]
    } else {
        text.split('\n').collect()
    };
    for line in &lines {
        let (lw, _) = measure_text(font, line, font_size);
        max_w = max_w.max(lw);
    }
    (max_w, line_h * lines.len() as f32)
}

fn draw_multiline_text_on_pixmap(
    pixmap: &mut Pixmap,
    font: &FontRef<'_>,
    text: &str,
    x: f32,
    y: f32,
    font_size: f32,
    color: [u8; 4],
) {
    let scale = PxScale::from(font_size);
    let scaled = font.as_scaled(scale);
    let line_h = (scaled.ascent() - scaled.descent() + scaled.line_gap()).max(font_size * 1.25);
    for (idx, line) in text.split('\n').enumerate() {
        draw_text_on_pixmap(
            pixmap,
            font,
            line,
            x,
            y + idx as f32 * line_h,
            font_size,
            color,
        );
    }
}

fn draw_text_on_pixmap(
    pixmap: &mut Pixmap,
    font: &FontRef<'_>,
    text: &str,
    x: f32,
    y: f32,
    font_size: f32,
    color: [u8; 4],
) {
    let scale = PxScale::from(font_size);
    let scaled = font.as_scaled(scale);
    let baseline = y + scaled.ascent();
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let data = pixmap.data_mut();

    let mut caret_x = x;
    let mut prev = None;

    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            caret_x += scaled.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(scale, ab_glyph::point(caret_x, baseline));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px < 0 || py < 0 || px >= pw || py >= ph {
                    return;
                }
                let src_a = (cov.clamp(0.0, 1.0) * (color[3] as f32 / 255.0)).clamp(0.0, 1.0);
                if src_a <= 0.001 {
                    return;
                }
                let idx = ((py as usize) * (pw as usize) + (px as usize)) * 4;
                // Premultiplied alpha-over blend
                let inv = 1.0 - src_a;
                let sr = color[0] as f32 * src_a;
                let sg = color[1] as f32 * src_a;
                let sb = color[2] as f32 * src_a;
                data[idx] = (sr + data[idx] as f32 * inv).min(255.0) as u8;
                data[idx + 1] = (sg + data[idx + 1] as f32 * inv).min(255.0) as u8;
                data[idx + 2] = (sb + data[idx + 2] as f32 * inv).min(255.0) as u8;
                data[idx + 3] = (src_a * 255.0 + data[idx + 3] as f32 * inv).min(255.0) as u8;
            });
        }
        caret_x += scaled.h_advance(gid);
        prev = Some(gid);
    }
}

/// Render clipboard plain text into a clean Snipaste-style pin card image.
pub fn render_text_pin_card(text: &str, font: Option<&FontRef<'_>>) -> RgbaImage {
    let font_size = 20.0;
    let padding = 18.0;
    let max_width = 560.0f32;

    let wrapped_lines = if let Some(font) = font {
        wrap_text(font, text, font_size, max_width)
    } else {
        text.lines().map(|s| s.to_owned()).collect()
    };
    let wrapped = wrapped_lines.join("\n");

    let (tw, th) = if let Some(font) = font {
        measure_multiline_text(font, &wrapped, font_size)
    } else {
        (320.0, 80.0)
    };

    let w = ((tw + padding * 2.0).ceil() as u32).clamp(120, 640);
    let h = ((th + padding * 2.0).ceil() as u32).clamp(64, 900);

    let mut pixmap = Pixmap::new(w, h).unwrap();
    pixmap.fill(Color::from_rgba8(252, 252, 253, 255));

    // Subtle left accent bar
    let mut accent = Paint::default();
    accent.set_color(Color::from_rgba8(0, 174, 255, 255));
    if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, 5.0, h as f32) {
        let path = PathBuilder::from_rect(rect);
        pixmap.fill_path(&path, &accent, FillRule::Winding, Transform::identity(), None);
    }

    if let Some(font) = font {
        draw_multiline_text_on_pixmap(
            &mut pixmap,
            font,
            &wrapped,
            padding + 4.0,
            padding,
            font_size,
            [30, 32, 38, 255],
        );
    }

    pixmap_into_rgba_inplace(pixmap)
}

fn wrap_text(font: &FontRef<'_>, text: &str, font_size: f32, max_w: f32) -> Vec<String> {
    let mut out = Vec::new();
    for raw_line in text.replace("\r\n", "\n").split('\n') {
        if raw_line.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut current = String::new();
        for ch in raw_line.chars() {
            let mut candidate = current.clone();
            candidate.push(ch);
            let (cw, _) = measure_text(font, &candidate, font_size);
            if cw > max_w && !current.is_empty() {
                out.push(current);
                current = ch.to_string();
            } else {
                current = candidate;
            }
        }
        if !current.is_empty() {
            out.push(current);
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// Render a clipboard color string (`#RRGGBB` / `rgb(...)`) into a clean swatch card.
pub fn render_color_pin_card(hex: &str, rgba: [u8; 4], font: Option<&FontRef<'_>>) -> RgbaImage {
    let w = 240u32;
    let h = 150u32;
    let mut pixmap = Pixmap::new(w, h).unwrap();
    pixmap.fill(Color::from_rgba8(248, 249, 251, 255));

    // Top color swatch block
    let mut swatch = Paint::default();
    swatch.set_color(Color::from_rgba8(rgba[0], rgba[1], rgba[2], 255));
    if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, w as f32, 92.0) {
        let path = PathBuilder::from_rect(rect);
        pixmap.fill_path(&path, &swatch, FillRule::Winding, Transform::identity(), None);
    }

    if let Some(font) = font {
        draw_text_on_pixmap(&mut pixmap, font, hex, 14.0, 100.0, 20.0, [26, 28, 34, 255]);
        let rgb_str = format!("RGB({}, {}, {})", rgba[0], rgba[1], rgba[2]);
        draw_text_on_pixmap(
            &mut pixmap,
            font,
            &rgb_str,
            14.0,
            124.0,
            15.0,
            [95, 102, 114, 255],
        );
    }

    pixmap_into_rgba_inplace(pixmap)
}

/// Lossless 90° rotation (`rot_quarters` in 0..4 clockwise) and horizontal/vertical flip for tests/helpers.
#[cfg(test)]
pub fn transform_image(img: &RgbaImage, rot_quarters: u8, flip_h: bool, flip_v: bool) -> RgbaImage {
    let mut out = match rot_quarters % 4 {
        1 => image::imageops::rotate90(img),
        2 => image::imageops::rotate180(img),
        3 => image::imageops::rotate270(img),
        _ => img.clone(),
    };
    if flip_h {
        out = image::imageops::flip_horizontal(&out);
    }
    if flip_v {
        out = image::imageops::flip_vertical(&out);
    }
    out
}

pub fn save_image_to_path(
    img: &RgbaImage,
    path: &Path,
    fmt: ImageFormatPref,
    jpeg_quality: u8,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());

    let use_jpeg = matches!(ext.as_deref(), Some("jpg" | "jpeg"))
        || (ext.is_none() && fmt == ImageFormatPref::Jpeg);
    let use_bmp = matches!(ext.as_deref(), Some("bmp"))
        || (ext.is_none() && fmt == ImageFormatPref::Bmp);

    if use_jpeg {
        let mut rgb = ImageBuffer::new(img.width(), img.height());
        for (x, y, px) in img.enumerate_pixels() {
            rgb.put_pixel(x, y, image::Rgb([px[0], px[1], px[2]]));
        }
        let mut file =
            std::fs::File::create(path).map_err(|e| format!("创建文件失败: {e}"))?;
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, jpeg_quality);
        enc.encode_image(&rgb)
            .map_err(|e| format!("编码 JPEG 失败: {e}"))
    } else if use_bmp {
        img.save_with_format(path, image::ImageFormat::Bmp)
            .map_err(|e| format!("保存 BMP 失败: {e}"))
    } else {
        img.save_with_format(path, image::ImageFormat::Png)
            .map_err(|e| format!("保存 PNG 失败: {e}"))
    }
}

/// Generate a crisp 32x32 RGBA icon for the system tray & window titlebar.
pub fn generate_app_icon_rgba() -> (Vec<u8>, u32, u32) {
    let size = 32u32;
    let mut pixmap = Pixmap::new(size, size).unwrap();

    // Rounded background badge in Snipaste cyan-blue
    let mut bg = Paint::default();
    bg.anti_alias = true;
    bg.set_color(Color::from_rgba8(14, 165, 233, 255));
    if let Some(path) = rounded_rect_path(2.0, 2.0, 28.0, 28.0, 7.0) {
        pixmap.fill_path(&path, &bg, FillRule::Winding, Transform::identity(), None);
    }

    // Inner dashed/corner crop frame in white
    let mut white = Paint::default();
    white.anti_alias = true;
    white.set_color(Color::from_rgba8(255, 255, 255, 255));
    let stroke = Stroke {
        width: 2.6,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    let mut pb = PathBuilder::new();
    // Top-left L
    pb.move_to(8.0, 13.0);
    pb.line_to(8.0, 8.0);
    pb.line_to(13.0, 8.0);
    // Top-right L
    pb.move_to(19.0, 8.0);
    pb.line_to(24.0, 8.0);
    pb.line_to(24.0, 13.0);
    // Bottom-right L
    pb.move_to(24.0, 19.0);
    pb.line_to(24.0, 24.0);
    pb.line_to(19.0, 24.0);
    // Bottom-left L
    pb.move_to(13.0, 24.0);
    pb.line_to(8.0, 24.0);
    pb.line_to(8.0, 19.0);
    if let Some(path) = pb.finish() {
        pixmap.stroke_path(&path, &white, &stroke, Transform::identity(), None);
    }

    // Center pin dot
    if let Some(dot) = PathBuilder::from_circle(16.0, 16.0, 3.2) {
        let mut amber = Paint::default();
        amber.anti_alias = true;
        amber.set_color(Color::from_rgba8(254, 240, 138, 255));
        pixmap.fill_path(&dot, &amber, FillRule::Winding, Transform::identity(), None);
    }

    let rgba = pixmap_into_rgba_inplace(pixmap);
    (rgba.into_raw(), size, size)
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w * 0.5).min(h * 0.5);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::{Annotation, AnnotationKind, AnnotationStack};
    use crate::capture::PhysRect;
    use crate::clipboard::parse_color_string;

    #[test]
    fn test_color_parsing() {
        assert_eq!(parse_color_string("#0EA5E9"), Some([14, 165, 233, 255]));
        assert_eq!(parse_color_string("#f0a"), Some([255, 0, 170, 255]));
        assert_eq!(parse_color_string("rgb(10, 20, 30)"), Some([10, 20, 30, 255]));
        assert_eq!(parse_color_string("not a color"), None);
    }

    #[test]
    fn test_annotation_stack_undo_redo_and_hit_test() {
        let mut stack = AnnotationStack::new();
        let id = stack.alloc_id();
        stack.push(Annotation {
            id,
            kind: AnnotationKind::Rect {
                start: [10.0, 10.0],
                end: [110.0, 60.0],
            },
            color: [255, 0, 0, 255],
            stroke_width: 3.0,
            filled: false,
        });
        assert_eq!(stack.items.len(), 1);
        assert!(stack.hit_test_top([10.0, 30.0], 8.0).is_some());
        assert!(stack.hit_test_top([60.0, 35.0], 4.0).is_none()); // hollow interior

        assert!(stack.undo());
        assert!(stack.items.is_empty());
        assert!(stack.redo());
        assert_eq!(stack.items.len(), 1);

        assert!(stack.erase_at([10.0, 30.0], 8.0));
        assert!(stack.items.is_empty());
    }

    #[test]
    fn test_composite_mosaic_blur_and_shapes() {
        let mut img = RgbaImage::from_fn(80, 60, |x, y| {
            Rgba([(x * 3) as u8, (y * 4) as u8, 128, 255])
        });
        let anns = vec![
            Annotation {
                id: 1,
                kind: AnnotationKind::MosaicRect {
                    start: [5.0, 5.0],
                    end: [35.0, 35.0],
                    block_size: 8,
                },
                color: [255, 0, 0, 255],
                stroke_width: 3.0,
                filled: false,
            },
            Annotation {
                id: 2,
                kind: AnnotationKind::BlurRect {
                    start: [40.0, 5.0],
                    end: [75.0, 35.0],
                    radius: 4,
                },
                color: [255, 0, 0, 255],
                stroke_width: 3.0,
                filled: false,
            },
            Annotation {
                id: 3,
                kind: AnnotationKind::Arrow {
                    start: [10.0, 45.0],
                    end: [70.0, 45.0],
                },
                color: [255, 59, 48, 255],
                stroke_width: 4.0,
                filled: true,
            },
        ];

        let out = composite_annotations(&img, [0.0, 0.0], &anns, None);
        assert_eq!(out.dimensions(), (80, 60));
        // Arrow tip area should be colored red
        let p = out.get_pixel(65, 45).0;
        assert!(p[0] > 200 && p[1] < 100);

        // Test rotation & flip
        let rot = transform_image(&img, 1, false, false);
        assert_eq!(rot.dimensions(), (60, 80));

        // Test PhysRect clamping
        let r = PhysRect::from_ltrb(-10, -5, 50, 40).clamp_to(PhysRect::new(0, 0, 80, 60));
        assert_eq!(r, PhysRect::new(0, 0, 50, 40));

        // Test color swatch card generation
        let card = render_color_pin_card("#0EA5E9", [14, 165, 233, 255], None);
        assert_eq!(card.get_pixel(10, 10).0, [14, 165, 233, 255]);
        let _ = &mut img;
    }

    #[test]
    fn test_cjk_font_and_text_pin_card() {
        let font = crate::platform::load_system_cjk_font_static()
            .and_then(|b| FontRef::try_from_slice(b).ok());
        let card = render_text_pin_card("RustSnip 截图贴图测试\n支持中文自动换行", font.as_ref());
        assert!(card.width() >= 120 && card.height() >= 64);
    }

    #[test]
    fn test_history_store_offload_and_reload() {
        use crate::capture::{HistoryStore, ScreenCapture};
        use std::sync::Arc;

        let store = HistoryStore::new();
        let img = RgbaImage::from_fn(96, 64, |x, y| Rgba([x as u8, y as u8, 200, 255]));
        let cap = ScreenCapture {
            image: Arc::new(img.clone()),
            origin_x: 10,
            origin_y: 20,
            width: 96,
            height: 64,
            windows: Vec::new(),
        };
        let entry = store.create_entry(1, cap, PhysRect::new(0, 0, 96, 64), Vec::new(), &img);
        // Wait briefly for background PNG offload
        std::thread::sleep(std::time::Duration::from_millis(80));
        let reloaded = entry.load_capture().expect("History entry should reload");
        assert_eq!(reloaded.width, 96);
        assert_eq!(reloaded.height, 64);
        assert_eq!(reloaded.pixel_rgba(12, 34), [12, 34, 200, 255]);
        let thumb = entry.decode_thumbnail().expect("Thumbnail PNG should decode");
        assert_eq!(thumb.dimensions(), (96, 64));
    }

    #[cfg(windows)]
    #[test]
    fn test_windows_capture_smoke() {
        let cap = crate::platform::capture_virtual_screen(true)
            .expect("Windows virtual desktop capture should succeed");
        assert!(cap.width > 0 && cap.height > 0);
        assert_eq!(cap.image.dimensions(), (cap.width, cap.height));
        assert!(!cap.windows.is_empty());
    }

    #[test]
    fn test_window_hierarchy_z_order_and_elements() {
        use crate::capture::{ScreenCapture, WindowRect};
        use std::sync::Arc;

        let cap = ScreenCapture {
            image: Arc::new(RgbaImage::new(1920, 1080)),
            origin_x: 0,
            origin_y: 0,
            width: 1920,
            height: 1080,
            windows: vec![
                // Topmost window A
                WindowRect {
                    hwnd: 101,
                    title: "TopApp".to_owned(),
                    rect: PhysRect::new(100, 100, 600, 400),
                    children: vec![PhysRect::new(120, 120, 200, 50)],
                    is_monitor: false,
                },
                // Background window B behind A (its child must NOT bleed through A!)
                WindowRect {
                    hwnd: 102,
                    title: "BackApp".to_owned(),
                    rect: PhysRect::new(50, 50, 1000, 800),
                    children: vec![PhysRect::new(130, 130, 40, 20)],
                    is_monitor: false,
                },
                // Monitor fallback
                WindowRect {
                    hwnd: 0,
                    title: "显示器全屏".to_owned(),
                    rect: PhysRect::new(0, 0, 1920, 1080),
                    children: vec![],
                    is_monitor: true,
                },
            ],
        };

        let uia_extra = vec![PhysRect::new(125, 125, 80, 30)];
        let (targets, default_idx) = cap.detect_targets_at(140, 135, Some(&uia_extra));
        // Expected order: UIA button (80x30) -> Child panel (200x50) -> TopApp (600x400, default!) -> Monitor (1920x1080)
        assert_eq!(targets.len(), 4);
        assert_eq!(default_idx, 2);
        assert_eq!(targets[default_idx].rect, PhysRect::new(100, 100, 600, 400));
        assert_eq!(targets[0].rect, PhysRect::new(125, 125, 80, 30));
        assert_eq!(targets[1].rect, PhysRect::new(120, 120, 200, 50));
        assert_eq!(targets[2].rect, PhysRect::new(100, 100, 600, 400));
        assert_eq!(targets[3].rect, PhysRect::new(0, 0, 1920, 1080));
    }

    #[cfg(windows)]
    #[test]
    fn test_single_instance_lock_and_wakeup() {
        let pid = std::process::id();
        let m = format!(r"Local\RustSnip_TestMutex_{pid}");
        let e = format!(r"Local\RustSnip_TestEvent_{pid}");

        let g1 = crate::platform::acquire_single_instance_for_test(&m, &e, false);
        assert!(g1.is_some(), "First instance lock should succeed");
        assert!(!crate::platform::poll_activate_signal());

        // Second acquisition should fail and signal the first instance
        let g2 = crate::platform::acquire_single_instance_for_test(&m, &e, true);
        assert!(g2.is_none(), "Second instance lock must be rejected");
        assert!(
            crate::platform::poll_activate_signal(),
            "Existing instance should receive wake-up signal"
        );
        // Auto-reset event should now be cleared
        assert!(!crate::platform::poll_activate_signal());

        drop(g1);
        // After dropping first guard, acquiring again should succeed
        let g3 = crate::platform::acquire_single_instance_for_test(&m, &e, false);
        assert!(g3.is_some());
    }
}

