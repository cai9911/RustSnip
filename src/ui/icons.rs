use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind,
    Ui, Vec2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolIcon {
    Rectangle,
    Ellipse,
    Line,
    Arrow,
    Pencil,
    Marker,
    Mosaic,
    Blur,
    Text,
    NumberBadge,
    Move,
    Eraser,
    Undo,
    Redo,
    Save,
    Pin,
    Cancel,
    Confirm,
}

/// Crisp vector-icon button with hover / active / disabled states.
pub fn tool_icon_button(
    ui: &mut Ui,
    icon: ToolIcon,
    selected: bool,
    enabled: bool,
    accent_bg: Option<Color32>,
    icon_color_override: Option<Color32>,
    tooltip: &str,
) -> Response {
    let size = Vec2::new(30.0, 28.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);

    let bg = if !enabled {
        Color32::TRANSPARENT
    } else if selected {
        Color32::from_rgb(14, 165, 233)
    } else if let Some(bg_col) = accent_bg {
        if resp.hovered() {
            lighten(bg_col, 18)
        } else {
            bg_col
        }
    } else if resp.hovered() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 26)
    } else {
        Color32::TRANSPARENT
    };

    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    }

    let fg = if !enabled {
        Color32::from_rgba_unmultiplied(150, 158, 172, 90)
    } else if selected || accent_bg.is_some() {
        icon_color_override.unwrap_or(Color32::WHITE)
    } else if let Some(ov) = icon_color_override {
        if resp.hovered() {
            lighten(ov, 20)
        } else {
            ov
        }
    } else if resp.hovered() {
        Color32::WHITE
    } else {
        Color32::from_rgb(216, 224, 236)
    };

    paint_icon(ui.painter(), rect.shrink2(Vec2::new(6.0, 5.0)), icon, fg);
    resp.on_hover_text(tooltip)
}

/// Draw a sleek vertical 1px toolbar divider.
pub fn toolbar_divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(7.0, 22.0), Sense::hover());
    let x = rect.center().x;
    ui.painter().line_segment(
        [Pos2::new(x, rect.min.y + 2.0), Pos2::new(x, rect.max.y - 2.0)],
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(120, 130, 150, 85)),
    );
}

fn lighten(c: Color32, delta: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(
        c.r().saturating_add(delta),
        c.g().saturating_add(delta),
        c.b().saturating_add(delta),
        c.a(),
    )
}

/// Paint an anti-aliased Lucide/Snipaste-style vector icon centered inside `bounds`.
pub fn paint_icon(painter: &egui::Painter, bounds: Rect, icon: ToolIcon, color: Color32) {
    let side = bounds.width().min(bounds.height());
    let r = Rect::from_center_size(bounds.center(), Vec2::splat(side));
    let c = r.center();
    let p = |nx: f32, ny: f32| -> Pos2 {
        Pos2::new(r.min.x + nx * side, r.min.y + ny * side)
    };
    let sw = (side * 0.095).clamp(1.4_f32, 2.0_f32);
    let stroke = Stroke::new(sw, color);

    match icon {
        ToolIcon::Rectangle => {
            let box_r = Rect::from_min_max(p(0.10, 0.18), p(0.90, 0.82));
            painter.rect_stroke(box_r, CornerRadius::same(2), stroke, StrokeKind::Middle);
        }

        ToolIcon::Ellipse => {
            let rx = side * 0.41;
            let ry = side * 0.34;
            let steps = 32;
            let pts: Vec<Pos2> = (0..steps)
                .map(|i| {
                    let a = (i as f32 / steps as f32) * std::f32::consts::TAU;
                    Pos2::new(c.x + rx * a.cos(), c.y + ry * a.sin())
                })
                .collect();
            painter.add(Shape::closed_line(pts, stroke));
        }

        ToolIcon::Line => {
            let a = p(0.16, 0.84);
            let b = p(0.84, 0.16);
            painter.line_segment([a, b], stroke);
            painter.circle_filled(a, sw * 1.15, color);
            painter.circle_filled(b, sw * 1.15, color);
        }

        ToolIcon::Arrow => {
            let start = p(0.16, 0.84);
            let tip = p(0.86, 0.14);
            let neck = p(0.68, 0.32);
            painter.line_segment([start, neck], Stroke::new(sw * 1.15, color));
            // Filled crisp arrowhead
            let head = vec![tip, p(0.46, 0.20), p(0.80, 0.54)];
            painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
        }

        ToolIcon::Pencil => {
            // Slanted pen body + tip
            let body = vec![
                p(0.24, 0.60),
                p(0.66, 0.18),
                p(0.82, 0.34),
                p(0.40, 0.76),
            ];
            painter.add(Shape::closed_line(body, stroke));
            // Tip triangle
            painter.add(Shape::line(
                vec![p(0.24, 0.60), p(0.14, 0.86), p(0.40, 0.76)],
                stroke,
            ));
            // Small graphite point
            painter.circle_filled(p(0.16, 0.84), sw * 0.75, color);
            // Collar line near top
            painter.line_segment([p(0.56, 0.28), p(0.72, 0.44)], Stroke::new(sw * 0.85, color));
        }

        ToolIcon::Marker => {
            // Translucent highlight band at bottom
            let band = Rect::from_min_max(p(0.12, 0.76), p(0.88, 0.92));
            painter.rect_filled(
                band,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 110),
            );
            // Chisel highlighter barrel
            let barrel = vec![
                p(0.28, 0.56),
                p(0.62, 0.14),
                p(0.84, 0.32),
                p(0.50, 0.74),
            ];
            painter.add(Shape::closed_line(barrel, stroke));
            // Chisel nib
            painter.add(Shape::convex_polygon(
                vec![p(0.28, 0.56), p(0.44, 0.69), p(0.28, 0.78), p(0.18, 0.70)],
                color,
                Stroke::NONE,
            ));
        }

        ToolIcon::Mosaic => {
            // Crisp 3x3 pixel checkerboard mosaic icon
            let cell = side * 0.25;
            let gap = side * 0.035;
            let total = cell * 3.0 + gap * 2.0;
            let ox = c.x - total * 0.5;
            let oy = c.y - total * 0.5;
            let soft = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 85);
            for row in 0..3 {
                for col in 0..3 {
                    let mr = Rect::from_min_size(
                        Pos2::new(ox + col as f32 * (cell + gap), oy + row as f32 * (cell + gap)),
                        Vec2::splat(cell),
                    );
                    let fill = if (row + col) % 2 == 0 { color } else { soft };
                    painter.rect_filled(mr, CornerRadius::same(1), fill);
                }
            }
        }

        ToolIcon::Blur => {
            // Iconic Gaussian blur waterdrop with soft gradient rings
            let outer_col = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 95);
            let mid_col = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 175);
            // Teardrop outline approximated cleanly
            let drop_pts = vec![
                p(0.50, 0.10),
                p(0.72, 0.38),
                p(0.81, 0.58),
                p(0.76, 0.76),
                p(0.63, 0.87),
                p(0.50, 0.90),
                p(0.37, 0.87),
                p(0.24, 0.76),
                p(0.19, 0.58),
                p(0.28, 0.38),
            ];
            painter.add(Shape::closed_line(drop_pts, stroke));
            // Inner soft blur circles
            painter.circle_filled(p(0.50, 0.62), side * 0.19, outer_col);
            painter.circle_filled(p(0.50, 0.62), side * 0.11, mid_col);
            painter.circle_filled(p(0.50, 0.62), side * 0.05, color);
        }

        ToolIcon::Text => {
            // Crisp serif-style T
            let s = Stroke::new(sw * 1.15, color);
            // Top bar
            painter.line_segment([p(0.16, 0.20), p(0.84, 0.20)], s);
            // Top serifs
            painter.line_segment([p(0.16, 0.20), p(0.16, 0.31)], stroke);
            painter.line_segment([p(0.84, 0.20), p(0.84, 0.31)], stroke);
            // Vertical stem
            painter.line_segment([p(0.50, 0.20), p(0.50, 0.84)], s);
            // Bottom foot serif
            painter.line_segment([p(0.36, 0.84), p(0.64, 0.84)], stroke);
        }

        ToolIcon::NumberBadge => {
            painter.circle_stroke(c, side * 0.42, stroke);
            painter.text(
                Pos2::new(c.x, c.y + 0.5),
                Align2::CENTER_CENTER,
                "1",
                FontId::proportional((side * 0.62).max(10.0)),
                color,
            );
        }

        ToolIcon::Move => {
            // 4-way move arrows
            let s = Stroke::new(sw * 0.95, color);
            painter.line_segment([p(0.50, 0.14), p(0.50, 0.86)], s);
            painter.line_segment([p(0.14, 0.50), p(0.86, 0.50)], s);
            // Arrow heads
            painter.add(Shape::line(vec![p(0.37, 0.26), p(0.50, 0.12), p(0.63, 0.26)], s));
            painter.add(Shape::line(vec![p(0.37, 0.74), p(0.50, 0.88), p(0.63, 0.74)], s));
            painter.add(Shape::line(vec![p(0.26, 0.37), p(0.12, 0.50), p(0.26, 0.63)], s));
            painter.add(Shape::line(vec![p(0.74, 0.37), p(0.88, 0.50), p(0.74, 0.63)], s));
        }

        ToolIcon::Eraser => {
            // Slanted eraser block + bottom wipe line
            let poly = vec![
                p(0.26, 0.80),
                p(0.14, 0.66),
                p(0.56, 0.20),
                p(0.84, 0.46),
                p(0.52, 0.80),
            ];
            painter.add(Shape::closed_line(poly, stroke));
            // Divider across eraser body
            painter.line_segment([p(0.38, 0.40), p(0.66, 0.65)], Stroke::new(sw * 0.9, color));
            // Bottom baseline
            painter.line_segment([p(0.20, 0.82), p(0.86, 0.82)], stroke);
        }

        ToolIcon::Undo => {
            // Sleek curved undo arrow
            let pts = vec![
                p(0.22, 0.42),
                p(0.62, 0.42),
                p(0.78, 0.48),
                p(0.84, 0.62),
                p(0.78, 0.76),
                p(0.62, 0.82),
                p(0.36, 0.82),
            ];
            painter.add(Shape::line(pts, stroke));
            painter.add(Shape::line(
                vec![p(0.38, 0.24), p(0.18, 0.42), p(0.38, 0.60)],
                stroke,
            ));
        }

        ToolIcon::Redo => {
            // Mirror of Undo
            let pts = vec![
                p(0.78, 0.42),
                p(0.38, 0.42),
                p(0.22, 0.48),
                p(0.16, 0.62),
                p(0.22, 0.76),
                p(0.38, 0.82),
                p(0.64, 0.82),
            ];
            painter.add(Shape::line(pts, stroke));
            painter.add(Shape::line(
                vec![p(0.62, 0.24), p(0.82, 0.42), p(0.62, 0.60)],
                stroke,
            ));
        }

        ToolIcon::Save => {
            // Floppy disk with top bevel + shutter + bottom label
            let outer = vec![
                p(0.16, 0.14),
                p(0.70, 0.14),
                p(0.86, 0.30),
                p(0.86, 0.86),
                p(0.16, 0.86),
            ];
            painter.add(Shape::closed_line(outer, stroke));
            // Top metal shutter
            let shutter = Rect::from_min_max(p(0.30, 0.14), p(0.64, 0.38));
            painter.rect_stroke(shutter, CornerRadius::ZERO, Stroke::new(sw * 0.85, color), StrokeKind::Middle);
            // Bottom label area
            let label = Rect::from_min_max(p(0.28, 0.56), p(0.74, 0.86));
            painter.rect_stroke(label, CornerRadius::ZERO, Stroke::new(sw * 0.85, color), StrokeKind::Middle);
        }

        ToolIcon::Pin => {
            // Iconic diagonal pushpin (Snipaste signature)
            // Pin cap
            painter.line_segment([p(0.56, 0.14), p(0.86, 0.44)], Stroke::new(sw * 1.25, color));
            // Pin body trapezoid
            let body = vec![
                p(0.62, 0.20),
                p(0.80, 0.38),
                p(0.62, 0.58),
                p(0.42, 0.38),
            ];
            painter.add(Shape::convex_polygon(body, color, Stroke::NONE));
            // Flange bar
            painter.line_segment([p(0.32, 0.36), p(0.64, 0.68)], Stroke::new(sw * 1.35, color));
            // Needle
            painter.line_segment([p(0.44, 0.56), p(0.16, 0.84)], Stroke::new(sw * 1.15, color));
        }

        ToolIcon::Cancel => {
            let s = Stroke::new(sw * 1.2, color);
            painter.line_segment([p(0.22, 0.22), p(0.78, 0.78)], s);
            painter.line_segment([p(0.78, 0.22), p(0.22, 0.78)], s);
        }

        ToolIcon::Confirm => {
            let s = Stroke::new(sw * 1.3, color);
            painter.add(Shape::line(
                vec![p(0.16, 0.52), p(0.40, 0.76), p(0.84, 0.26)],
                s,
            ));
        }
    }
}
