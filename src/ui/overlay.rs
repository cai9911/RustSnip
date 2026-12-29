use crate::annotation::{Annotation, AnnotationKind, AnnotationStack, AnnotationTool, PALETTE_COLORS};
use crate::capture::{DetectedTarget, HistoryEntry, PhysRect, ScreenCapture};
use crate::config::AppConfig;
use crate::platform::{self, ElementScanner};
use crate::ui::icons::{
    icon_label_button, tool_icon_button, toolbar_divider, PillButtonStyle, ToolIcon,
};
use crate::ui::theme::{apply_theme, ThemePalette};
use crate::ui::{paint_annotations_on_canvas, rgba_to_color_image, ACCENT_CYAN};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Order, Pos2, Rect, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Vec2, ViewportBuilder, ViewportCommand, ViewportId,
    WindowLevel,
};
use std::time::Duration;

pub const OVERLAY_WINDOW_TITLE: &str = "RustSnip_Overlay";

pub enum OverlayOutcome {
    None,
    Cancel,
    CopyColor(String),
    FinishCopy {
        capture: ScreenCapture,
        selection: PhysRect,
        annotations: Vec<Annotation>,
    },
    FinishSave {
        capture: ScreenCapture,
        selection: PhysRect,
        annotations: Vec<Annotation>,
        quick_save: bool,
    },
    FinishPin {
        capture: ScreenCapture,
        selection: PhysRect,
        annotations: Vec<Annotation>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum DragMode {
    None,
    /// Mouse pressed while hovering a detected window/element; becomes a click-to-select-window
    /// if released within 5px, or transitions into `Selecting` once dragged >= 5px.
    PendingClickOrDrag { anchor: [i32; 2], target_rect: Option<PhysRect> },
    Selecting { anchor: [i32; 2] },
    MovingSelection { start_mouse: [i32; 2], orig_sel: PhysRect },
    Resizing { handle: ResizeHandle, start_mouse: [i32; 2], orig_sel: PhysRect },
    DrawingAnnotation,
    MovingAnnotation { index: usize, last_img_pos: [f32; 2] },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResizeHandle {
    NW,
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
}

impl ResizeHandle {
    fn cursor(self) -> CursorIcon {
        match self {
            Self::NW | Self::SE => CursorIcon::ResizeNwSe,
            Self::NE | Self::SW => CursorIcon::ResizeNeSw,
            Self::N | Self::S => CursorIcon::ResizeVertical,
            Self::E | Self::W => CursorIcon::ResizeHorizontal,
        }
    }
}

struct InlineTextDraft {
    img_pos: [f32; 2],
    text: String,
    request_focus: bool,
}

pub struct SnipOverlay {
    pub capture: ScreenCapture,
    texture: Option<TextureHandle>,
    positioned_frames: u8,

    /// Current selection in capture-local physical pixels (`None` before user selects).
    pub selection: Option<PhysRect>,
    /// Auto-detected window / UI element hierarchy at cursor before selection starts.
    hovered_target: Option<DetectedTarget>,
    /// Offset relative to `default_idx` (0 = whole window, negative = dive into inner elements, positive = monitor).
    hovered_layer_offset: i32,
    hovered_layer_idx: usize,
    hovered_layer_total: usize,
    last_track_pos: [i32; 2],
    uia_scanner: ElementScanner,

    drag_mode: DragMode,
    pub tool: AnnotationTool,
    pub stack: AnnotationStack,
    draft_annotation: Option<Annotation>,
    selected_annotation: Option<usize>,
    text_draft: Option<InlineTextDraft>,

    pub active_color: [u8; 4],
    pub stroke_width: f32,
    pub font_size: f32,
    pub filled: bool,
    pub text_with_bg: bool,
    pub mosaic_block: u32,
    pub blur_radius: u32,

    pub color_hex_mode: bool,
    pub toast: Option<(String, f64)>,

    /// Index into history (`None` = live current capture; `Some(i)` = viewing `history[i]`).
    history_cursor: Option<usize>,
    live_backup: Option<(ScreenCapture, Option<PhysRect>, Vec<Annotation>)>,
}

impl SnipOverlay {
    pub fn new(capture: ScreenCapture, config: &AppConfig) -> Self {
        let mut uia_scanner = ElementScanner::new(capture.origin_x, capture.origin_y);
        // Pre-warm UI Automation for the top 3 real desktop windows right away in background
        if config.auto_detect_windows {
            for w in capture.windows.iter().filter(|w| !w.is_monitor && w.hwnd != 0).take(3) {
                uia_scanner.request_window(w.hwnd, w.rect);
            }
        }
        Self {
            capture,
            texture: None,
            positioned_frames: 0,
            selection: None,
            hovered_target: None,
            hovered_layer_offset: 0,
            hovered_layer_idx: 0,
            hovered_layer_total: 0,
            last_track_pos: [-1, -1],
            uia_scanner,
            drag_mode: DragMode::None,
            tool: AnnotationTool::None,
            stack: AnnotationStack::new(),
            draft_annotation: None,
            selected_annotation: None,
            text_draft: None,
            active_color: PALETTE_COLORS[0],
            stroke_width: config.default_stroke_width,
            font_size: config.default_font_size,
            filled: false,
            text_with_bg: false,
            mosaic_block: config.default_mosaic_block,
            blur_radius: config.default_blur_radius,
            color_hex_mode: config.color_hex_default,
            toast: None,
            history_cursor: None,
            live_backup: None,
        }
    }

    pub fn viewport_id() -> ViewportId {
        ViewportId::from_hash_of("rustsnip_overlay_viewport")
    }

    /// Commit any in-progress inline text annotation and return the active selection
    /// (or currently hovered window/element if no selection is locked yet) for `F3` pinning.
    pub fn take_pin_target(&mut self) -> Option<(ScreenCapture, PhysRect, Vec<Annotation>)> {
        if let Some(draft) = self.text_draft.take() {
            if !draft.text.trim().is_empty() {
                let id = self.stack.alloc_id();
                self.stack.push(Annotation {
                    id,
                    kind: AnnotationKind::Text {
                        pos: draft.img_pos,
                        text: draft.text,
                        font_size: self.font_size,
                        with_bg: self.text_with_bg,
                    },
                    color: self.active_color,
                    stroke_width: self.stroke_width,
                    filled: false,
                });
            }
        }

        let sel = self
            .selection
            .or_else(|| self.hovered_target.as_ref().map(|t| t.rect))?;
        Some((self.capture.clone(), sel, self.stack.items.clone()))
    }

    pub fn show(
        &mut self,
        root_ctx: &egui::Context,
        config: &AppConfig,
        history: &[HistoryEntry],
    ) -> OverlayOutcome {
        let mut outcome = OverlayOutcome::None;
        let ppp = root_ctx.pixels_per_point().max(1.0);
        let init_pos = Pos2::new(
            self.capture.origin_x as f32 / ppp,
            self.capture.origin_y as f32 / ppp,
        );
        let init_size = Vec2::new(
            self.capture.width as f32 / ppp,
            self.capture.height as f32 / ppp,
        );

        let builder = ViewportBuilder::default()
            .with_title(OVERLAY_WINDOW_TITLE)
            .with_decorations(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_position(init_pos)
            .with_inner_size(init_size)
            .with_window_level(WindowLevel::AlwaysOnTop);

        root_ctx.show_viewport_immediate(Self::viewport_id(), builder, |ctx, _class| {
            // Ensure exact physical multi-monitor placement on Windows on the first couple frames
            if self.positioned_frames < 3 {
                let target = PhysRect::new(
                    self.capture.origin_x,
                    self.capture.origin_y,
                    self.capture.width as i32,
                    self.capture.height as i32,
                );
                if platform::position_overlay_window_physical(OVERLAY_WINDOW_TITLE, target) {
                    self.positioned_frames += 1;
                }
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                ctx.request_repaint();
            }

            if ctx.input(|i| i.viewport().close_requested()) {
                self.texture = None;
                outcome = OverlayOutcome::Cancel;
                return;
            }

            outcome = self.ui_contents(ctx, config, history);
            if !matches!(outcome, OverlayOutcome::None) {
                self.texture = None;
                platform::hide_window_by_title(OVERLAY_WINDOW_TITLE);
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        });

        outcome
    }

    fn ui_contents(
        &mut self,
        ctx: &egui::Context,
        config: &AppConfig,
        history: &[HistoryEntry],
    ) -> OverlayOutcome {
        apply_theme(ctx, config.theme);
        let palette = ThemePalette::from_mode(config.theme);
        let mut outcome = OverlayOutcome::None;
        let now = ctx.input(|i| i.time);

        // Lazily upload full-desktop texture
        if self.texture.is_none() {
            let color_img = rgba_to_color_image(&self.capture.image);
            self.texture = Some(ctx.load_texture(
                "snip_desktop_bg",
                color_img,
                TextureOptions::NEAREST,
            ));
        }

        let screen_rect = ctx.screen_rect();
        if screen_rect.width() < 2.0 || screen_rect.height() < 2.0 {
            return outcome;
        }

        let cap_w = self.capture.width as f32;
        let cap_h = self.capture.height as f32;
        let sx = cap_w / screen_rect.width();
        let sy = cap_h / screen_rect.height();
        let ui_scale = (screen_rect.width() / cap_w).min(screen_rect.height() / cap_h);

        let ui_to_img = |p: Pos2| -> [f32; 2] {
            [
                ((p.x - screen_rect.min.x) * sx).clamp(0.0, cap_w),
                ((p.y - screen_rect.min.y) * sy).clamp(0.0, cap_h),
            ]
        };
        let img_to_ui = |p: [f32; 2]| -> Pos2 {
            Pos2::new(
                screen_rect.min.x + p[0] / sx,
                screen_rect.min.y + p[1] / sy,
            )
        };
        let phys_to_ui_rect = |r: PhysRect| -> Rect {
            Rect::from_min_max(
                img_to_ui([r.x as f32, r.y as f32]),
                img_to_ui([r.right() as f32, r.bottom() as f32]),
            )
        };

        // Live OS cursor position guarantees instant Frame-1 window tracking & multi-monitor DPI accuracy
        let (os_cx, os_cy) = platform::get_cursor_pos();
        let os_img_pos = [
            ((os_cx - self.capture.origin_x) as f32).clamp(0.0, cap_w),
            ((os_cy - self.capture.origin_y) as f32).clamp(0.0, cap_h),
        ];
        let pointer_pos = ctx
            .input(|i| i.pointer.hover_pos().or(i.pointer.latest_pos()))
            .or_else(|| Some(img_to_ui(os_img_pos)));
        let pointer_img = if self.selection.is_none() && matches!(self.drag_mode, DragMode::None) {
            Some(os_img_pos)
        } else {
            pointer_pos.map(ui_to_img)
        };

        // Handle keyboard shortcuts (unless typing in inline text box)
        let typing_text = self.text_draft.is_some();
        if !typing_text {
            outcome = self.handle_keyboard(ctx, config, history, pointer_img, now);
            if !matches!(outcome, OverlayOutcome::None) {
                return outcome;
            }
        } else if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.text_draft = None;
        }

        // Main full-screen canvas layer
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let response = ui.allocate_rect(screen_rect, Sense::click_and_drag());
                let painter = ui.painter_at(screen_rect);

                // 1. Draw full captured desktop background 1:1
                if let Some(tex) = &self.texture {
                    painter.image(
                        tex.id(),
                        screen_rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }

                // 2. Auto-detect window & UI element hierarchy when no selection exists yet
                if self.selection.is_none()
                    && config.auto_detect_windows
                    && !matches!(self.drag_mode, DragMode::PendingClickOrDrag { .. })
                {
                    // Keep smooth 60fps cursor tracking while hovering (also refreshes async UIA results & arrow-key nudges)
                    ctx.request_repaint_after(Duration::from_millis(20));

                    if let Some(p_img) = pointer_img {
                        let px = p_img[0] as i32;
                        let py = p_img[1] as i32;

                        // Reset layer offset back to whole window when cursor moves significantly
                        if (px - self.last_track_pos[0]).abs() > 6 || (py - self.last_track_pos[1]).abs() > 6 {
                            self.hovered_layer_offset = 0;
                            self.last_track_pos = [px, py];
                        }

                        // Mouse wheel cycles detection depth (scroll down -> inner UI elements, scroll up -> whole window -> monitor)
                        let wheel_y = ctx.input(|i| i.smooth_scroll_delta.y);
                        if wheel_y > 1.0 {
                            self.hovered_layer_offset = self.hovered_layer_offset.saturating_add(1);
                        } else if wheel_y < -1.0 {
                            self.hovered_layer_offset = self.hovered_layer_offset.saturating_sub(1);
                        }

                        let mut extra_uia: Option<Vec<PhysRect>> = None;
                        if let Some(top_win) = self.capture.topmost_window_at(px, py) {
                            if !top_win.is_monitor && top_win.hwnd != 0 {
                                self.uia_scanner.request_window(top_win.hwnd, top_win.rect);
                                extra_uia = self.uia_scanner.get_rects(top_win.hwnd);
                            }
                        }

                        let (targets, default_idx) =
                            self.capture.detect_targets_at(px, py, extra_uia.as_deref());
                        self.hovered_layer_total = targets.len();
                        if !targets.is_empty() {
                            let max_idx = (targets.len() - 1) as i32;
                            let desired = (default_idx as i32 + self.hovered_layer_offset).clamp(0, max_idx);
                            self.hovered_layer_offset = desired - default_idx as i32;
                            self.hovered_layer_idx = desired as usize;
                            self.hovered_target = Some(targets[self.hovered_layer_idx].clone());
                        } else {
                            self.hovered_target = None;
                        }
                    }
                } else if self.selection.is_some() {
                    self.hovered_target = None;
                    self.hovered_layer_total = 0;
                }

                let active_rect_phys = self.selection.or(self.hovered_target.as_ref().map(|t| t.rect));

                // 3. Draw dark dim mask outside the active/hovered selection
                let dim = Color32::from_rgba_unmultiplied(0, 0, 0, 128);
                if let Some(r_phys) = active_rect_phys {
                    let r = phys_to_ui_rect(r_phys);
                    // Top
                    painter.rect_filled(
                        Rect::from_min_max(screen_rect.min, Pos2::new(screen_rect.max.x, r.min.y)),
                        0.0,
                        dim,
                    );
                    // Bottom
                    painter.rect_filled(
                        Rect::from_min_max(Pos2::new(screen_rect.min.x, r.max.y), screen_rect.max),
                        0.0,
                        dim,
                    );
                    // Left
                    painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(screen_rect.min.x, r.min.y),
                            Pos2::new(r.min.x, r.max.y),
                        ),
                        0.0,
                        dim,
                    );
                    // Right
                    painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(r.max.x, r.min.y),
                            Pos2::new(screen_rect.max.x, r.max.y),
                        ),
                        0.0,
                        dim,
                    );
                } else {
                    painter.rect_filled(screen_rect, 0.0, dim);
                }

                // 4. Paint committed & draft annotations clipped inside the selection
                if let Some(sel) = self.selection {
                    let sel_ui = phys_to_ui_rect(sel);
                    let clipped_painter = painter.with_clip_rect(sel_ui);
                    paint_annotations_on_canvas(
                        &clipped_painter,
                        &self.stack.items,
                        Some(&self.capture.image),
                        self.selected_annotation,
                        img_to_ui,
                        ui_scale,
                    );
                    if let Some(draft) = &self.draft_annotation {
                        paint_annotations_on_canvas(
                            &clipped_painter,
                            std::slice::from_ref(draft),
                            Some(&self.capture.image),
                            None,
                            img_to_ui,
                            ui_scale,
                        );
                    }
                }

                // 5. Paint selection border, 8 handles, and dimension badge
                if let Some(r_phys) = active_rect_phys {
                    let r = phys_to_ui_rect(r_phys);
                    let is_confirmed = self.selection.is_some();
                    let border_col = if is_confirmed {
                        ACCENT_CYAN
                    } else {
                        Color32::from_rgb(56, 189, 248)
                    };
                    let border_w = if is_confirmed { 1.5_f32 } else { 2.5_f32 };
                    painter.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(border_w, border_col),
                        StrokeKind::Outside,
                    );

                    // 8 resize handles when confirmed
                    if is_confirmed {
                        for (_, pos) in handle_positions(r) {
                            let hrect = Rect::from_center_size(pos, Vec2::splat(7.0));
                            painter.rect_filled(hrect, 1.5, Color32::WHITE);
                            painter.rect_stroke(
                                hrect,
                                1.5,
                                Stroke::new(1.2_f32, ACCENT_CYAN),
                                StrokeKind::Outside,
                            );
                        }
                    }

                    // Dimension badge above top-left of selection
                    let mut badge = format!("{} × {}", r_phys.width, r_phys.height);
                    if !is_confirmed {
                        if let Some(target) = &self.hovered_target {
                            if !target.label.is_empty() {
                                badge = format!("{badge}  |  {}", target.label);
                            }
                            if self.hovered_layer_total > 1 {
                                badge = format!(
                                    "{badge}  ({}/{})",
                                    self.hovered_layer_idx + 1,
                                    self.hovered_layer_total
                                );
                            }
                        }
                    }
                    let galley = painter.layout_no_wrap(
                        badge,
                        FontId::proportional(12.0),
                        Color32::WHITE,
                    );
                    let badge_size = galley.size() + Vec2::new(12.0, 6.0);
                    let badge_pos = Pos2::new(
                        r.min
                            .x
                            .clamp(screen_rect.min.x + 6.0, (screen_rect.max.x - badge_size.x - 6.0).max(screen_rect.min.x + 6.0)),
                        if r.min.y - badge_size.y - 4.0 >= screen_rect.min.y + 4.0 {
                            r.min.y - badge_size.y - 4.0
                        } else {
                            r.min.y + 6.0
                        },
                    );
                    let badge_rect = Rect::from_min_size(badge_pos, badge_size);
                    painter.rect_filled(badge_rect, 4.0, Color32::from_rgba_unmultiplied(18, 20, 26, 220));
                    painter.galley(badge_pos + Vec2::new(6.0, 3.0), galley, Color32::WHITE);
                }

                // 6. Handle canvas pointer interactions (when not over floating toolbar / text box)
                if !typing_text {
                    if let Some(res) = self.handle_canvas_pointer(
                        ctx,
                        &response,
                        screen_rect,
                        ui_to_img,
                        phys_to_ui_rect,
                    ) {
                        outcome = res;
                    }
                }

                // 7. Paint Magnifier + Color Picker
                let show_mag = config.show_magnifier
                    && (self.selection.is_none()
                        || matches!(
                            self.drag_mode,
                            DragMode::Selecting { .. } | DragMode::Resizing { .. }
                        )
                        || ctx.input(|i| i.modifiers.alt));
                if show_mag {
                    if let Some(p_img) = pointer_img {
                        let p_ui = img_to_ui(p_img);
                        self.paint_magnifier(&painter, screen_rect, p_ui, p_img, config, &palette);
                    }
                }

                // 8. History indicator banner if replaying history
                if let Some(h_idx) = self.history_cursor {
                    let text = format!(
                        "历史记录回放  {}/{}   (, 上一条 / . 下一条)",
                        h_idx + 1,
                        history.len()
                    );
                    let galley = painter.layout_no_wrap(text, FontId::proportional(13.0), Color32::WHITE);
                    let rect = Rect::from_center_size(
                        Pos2::new(screen_rect.center().x, screen_rect.min.y + 24.0),
                        galley.size() + Vec2::new(20.0, 10.0),
                    );
                    painter.rect_filled(rect, 6.0, Color32::from_rgba_unmultiplied(14, 165, 233, 220));
                    painter.galley(rect.min + Vec2::new(10.0, 5.0), galley, Color32::WHITE);
                }

                // 9. Idle top helper bar
                if self.selection.is_none() && self.history_cursor.is_none() {
                    let hint = "悬停追踪窗口/元素 (滚轮切换层级)  |  单击选中或拖动框选  |  方向键 1px 微调  |  C 取色  |  右键/Esc 取消";
                    let galley = painter.layout_no_wrap(
                        hint.to_owned(),
                        FontId::proportional(12.5),
                        palette.text_primary,
                    );
                    let rect = Rect::from_center_size(
                        Pos2::new(screen_rect.center().x, screen_rect.min.y + 22.0),
                        galley.size() + Vec2::new(22.0, 10.0),
                    );
                    painter.rect_filled(rect, 7.0, palette.toolbar_bg);
                    painter.rect_stroke(rect, 7.0, Stroke::new(1.0_f32, palette.toolbar_border), StrokeKind::Outside);
                    painter.galley(rect.min + Vec2::new(11.0, 5.0), galley, palette.text_primary);
                }

                // 10. Toast notification
                if let Some((msg, expires)) = &self.toast {
                    if now < *expires {
                        let galley = painter.layout_no_wrap(
                            msg.clone(),
                            FontId::proportional(13.5),
                            Color32::WHITE,
                        );
                        let rect = Rect::from_center_size(
                            Pos2::new(screen_rect.center().x, screen_rect.min.y + 62.0),
                            galley.size() + Vec2::new(24.0, 12.0),
                        );
                        painter.rect_filled(rect, 6.0, Color32::from_rgba_unmultiplied(16, 185, 129, 230));
                        painter.galley(rect.min + Vec2::new(12.0, 6.0), galley, Color32::WHITE);
                        ctx.request_repaint();
                    } else {
                        self.toast = None;
                    }
                }
            });

        // 11. Inline text input popup
        self.show_inline_text_editor(ctx, img_to_ui, ui_scale, &palette);

        // 12. Floating Snipaste Toolbar when selection exists and not actively dragging selection
        if let Some(sel) = self.selection {
            if !matches!(
                self.drag_mode,
                DragMode::Selecting { .. } | DragMode::MovingSelection { .. } | DragMode::Resizing { .. }
            ) {
                let sel_ui = phys_to_ui_rect(sel);
                if let Some(tb_outcome) = self.show_floating_toolbar(ctx, screen_rect, sel_ui, &palette) {
                    outcome = tb_outcome;
                }
            }
        }

        outcome
    }

    fn handle_keyboard(
        &mut self,
        ctx: &egui::Context,
        config: &AppConfig,
        history: &[HistoryEntry],
        pointer_img: Option<[f32; 2]>,
        now: f64,
    ) -> OverlayOutcome {
        let mut outcome = OverlayOutcome::None;
        let bounds = PhysRect::new(0, 0, self.capture.width as i32, self.capture.height as i32);

        ctx.input(|i| {
            let ctrl = i.modifiers.ctrl || i.modifiers.command;
            let shift = i.modifiers.shift;

            if i.key_pressed(Key::Escape) {
                outcome = OverlayOutcome::Cancel;
                return;
            }

            // Undo / Redo
            if ctrl && i.key_pressed(Key::Z) {
                if shift {
                    self.stack.redo();
                } else {
                    self.stack.undo();
                }
                self.selected_annotation = None;
                return;
            }
            if ctrl && i.key_pressed(Key::Y) {
                self.stack.redo();
                self.selected_annotation = None;
                return;
            }

            // Copy / Finish
            if ctrl && i.key_pressed(Key::C) {
                if let Some(sel) = self.selection {
                    outcome = OverlayOutcome::FinishCopy {
                        capture: self.capture.clone(),
                        selection: sel,
                        annotations: self.stack.items.clone(),
                    };
                    return;
                }
            }
            if i.key_pressed(Key::Enter) {
                if let Some(sel) = self.selection {
                    outcome = OverlayOutcome::FinishCopy {
                        capture: self.capture.clone(),
                        selection: sel,
                        annotations: self.stack.items.clone(),
                    };
                    return;
                }
            }

            // Save (Ctrl+S dialog, Ctrl+Shift+S quick save)
            if ctrl && i.key_pressed(Key::S) {
                if let Some(sel) = self.selection {
                    outcome = OverlayOutcome::FinishSave {
                        capture: self.capture.clone(),
                        selection: sel,
                        annotations: self.stack.items.clone(),
                        quick_save: shift,
                    };
                    return;
                }
            }

            // Pin (F3 or Ctrl+T) — works on confirmed selection or hovered window/element
            if i.key_pressed(Key::F3) || (ctrl && i.key_pressed(Key::T)) {
                if let Some(sel) = self
                    .selection
                    .or_else(|| self.hovered_target.as_ref().map(|t| t.rect))
                {
                    outcome = OverlayOutcome::FinishPin {
                        capture: self.capture.clone(),
                        selection: sel,
                        annotations: self.stack.items.clone(),
                    };
                    return;
                }
            }

            // Select All (Ctrl+A) -> fullscreen selection
            if ctrl && i.key_pressed(Key::A) {
                self.selection = Some(bounds);
                return;
            }

            // Delete selected annotation
            if i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace) {
                if let Some(idx) = self.selected_annotation.take() {
                    if idx < self.stack.items.len() {
                        self.stack.snapshot_for_undo();
                        self.stack.items.remove(idx);
                    }
                }
                return;
            }

            // Color picker copy (`C` key without Ctrl)
            if !ctrl && i.key_pressed(Key::C) {
                if let Some(p) = pointer_img {
                    let rgba = self.capture.pixel_rgba(p[0] as i32, p[1] as i32);
                    let color_str = format_color(rgba, self.color_hex_mode, config.copy_color_uppercase);
                    if self.selection.is_none() {
                        outcome = OverlayOutcome::CopyColor(color_str);
                        return;
                    } else {
                        let _ = crate::clipboard::copy_text(&color_str);
                        self.toast = Some((format!("已复制颜色 {color_str}"), now + 1.8));
                    }
                }
            }

            // Toggle HEX/RGB format with Tab
            if i.key_pressed(Key::Tab) {
                self.color_hex_mode = !self.color_hex_mode;
                let mode = if self.color_hex_mode { "HEX" } else { "RGB" };
                self.toast = Some((format!("取色格式切换为 {mode}"), now + 1.4));
            }

            // History replay: `,` (previous) and `.` (next)
            if i.key_pressed(Key::Comma) && !history.is_empty() {
                self.step_history_prev(history);
                return;
            }
            if i.key_pressed(Key::Period) && !history.is_empty() {
                self.step_history_next(history);
                return;
            }

            // Pixel-precision Arrow Keys
            let mut dx = 0i32;
            let mut dy = 0i32;
            if i.key_pressed(Key::ArrowLeft) {
                dx = -1;
            }
            if i.key_pressed(Key::ArrowRight) {
                dx = 1;
            }
            if i.key_pressed(Key::ArrowUp) {
                dy = -1;
            }
            if i.key_pressed(Key::ArrowDown) {
                dy = 1;
            }
            if dx != 0 || dy != 0 {
                if let Some(sel) = &mut self.selection {
                    if shift {
                        // Resize bottom-right edge by 1px
                        let r = PhysRect::new(
                            sel.x,
                            sel.y,
                            (sel.width + dx).max(1),
                            (sel.height + dy).max(1),
                        )
                        .clamp_to(bounds);
                        *sel = r;
                    } else if ctrl {
                        // Resize top-left edge by 1px
                        let nl = (sel.x + dx).clamp(0, sel.right() - 1);
                        let nt = (sel.y + dy).clamp(0, sel.bottom() - 1);
                        *sel = PhysRect::from_ltrb(nl, nt, sel.right(), sel.bottom());
                    } else {
                        // Move selection by 1px
                        let nx = (sel.x + dx).clamp(0, bounds.width - sel.width);
                        let ny = (sel.y + dy).clamp(0, bounds.height - sel.height);
                        sel.x = nx;
                        sel.y = ny;
                    }
                } else {
                    // Move OS mouse cursor by 1 physical pixel!
                    platform::move_cursor_by(dx, dy);
                }
            }

            // Quick tool hotkeys when selection exists
            if self.selection.is_some() && !ctrl {
                let tool_key = [
                    (Key::V, AnnotationTool::Select),
                    (Key::Num1, AnnotationTool::Rectangle),
                    (Key::Num2, AnnotationTool::Ellipse),
                    (Key::Num3, AnnotationTool::Line),
                    (Key::Num4, AnnotationTool::Arrow),
                    (Key::Num5, AnnotationTool::Pencil),
                    (Key::Num6, AnnotationTool::Marker),
                    (Key::Num7, AnnotationTool::Mosaic),
                    (Key::Num8, AnnotationTool::Blur),
                    (Key::Num9, AnnotationTool::Text),
                    (Key::Num0, AnnotationTool::Number),
                    (Key::E, AnnotationTool::Eraser),
                ];
                for (k, t) in tool_key {
                    if i.key_pressed(k) {
                        self.tool = if self.tool == t { AnnotationTool::None } else { t };
                        self.selected_annotation = None;
                    }
                }
            }
        });

        outcome
    }

    fn step_history_prev(&mut self, history: &[HistoryEntry]) {
        if history.is_empty() {
            return;
        }
        let next_idx = match self.history_cursor {
            None => {
                self.live_backup = Some((
                    self.capture.clone(),
                    self.selection,
                    self.stack.items.clone(),
                ));
                history.len() - 1
            }
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.apply_history_entry(history, next_idx);
    }

    fn step_history_next(&mut self, history: &[HistoryEntry]) {
        let Some(curr) = self.history_cursor else {
            return;
        };
        if curr + 1 < history.len() {
            self.apply_history_entry(history, curr + 1);
        } else if let Some((cap, sel, anns)) = self.live_backup.take() {
            self.capture = cap;
            self.selection = sel;
            self.stack = AnnotationStack::from_items(anns);
            self.history_cursor = None;
            self.texture = None;
        }
    }

    fn apply_history_entry(&mut self, history: &[HistoryEntry], idx: usize) {
        if let Some(entry) = history.get(idx) {
            self.texture = None;
            if let Some(cap) = entry.load_capture() {
                self.capture = cap;
                self.selection = Some(entry.selection);
                self.stack = AnnotationStack::from_items(entry.annotations.clone());
                self.history_cursor = Some(idx);
                self.draft_annotation = None;
                self.selected_annotation = None;
            }
        }
    }

    fn handle_canvas_pointer(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        _screen_rect: Rect,
        ui_to_img: impl Fn(Pos2) -> [f32; 2],
        phys_to_ui_rect: impl Fn(PhysRect) -> Rect,
    ) -> Option<OverlayOutcome> {
        let bounds = PhysRect::new(0, 0, self.capture.width as i32, self.capture.height as i32);

        // Right-click behavior (authentic Snipaste UX)
        if response.secondary_clicked() {
            if self.tool != AnnotationTool::None {
                self.tool = AnnotationTool::None;
                self.selected_annotation = None;
            } else if self.selection.is_some() {
                self.selection = None;
                self.stack.clear();
                self.selected_annotation = None;
            } else {
                return Some(OverlayOutcome::Cancel);
            }
            return None;
        }

        // Double-click inside selection -> instant Copy & Close (when no drawing tool active)
        if response.double_clicked() && self.tool == AnnotationTool::None {
            if let (Some(sel), Some(pos)) = (self.selection, response.interact_pointer_pos()) {
                let p = ui_to_img(pos);
                if sel.contains(p[0] as i32, p[1] as i32) {
                    return Some(OverlayOutcome::FinishCopy {
                        capture: self.capture.clone(),
                        selection: sel,
                        annotations: self.stack.items.clone(),
                    });
                }
            }
        }

        // Hover cursor feedback
        if let Some(hover) = ctx.input(|i| i.pointer.hover_pos()) {
            if let Some(sel) = self.selection {
                let sel_ui = phys_to_ui_rect(sel);
                if let Some(h) = hit_test_handle(sel_ui, hover) {
                    ctx.set_cursor_icon(h.cursor());
                } else if sel_ui.contains(hover) {
                    let icon = match self.tool {
                        AnnotationTool::None => CursorIcon::Grab,
                        AnnotationTool::Select => CursorIcon::PointingHand,
                        AnnotationTool::Text => CursorIcon::Text,
                        _ => CursorIcon::Crosshair,
                    };
                    ctx.set_cursor_icon(icon);
                } else {
                    ctx.set_cursor_icon(CursorIcon::Crosshair);
                }
            } else {
                ctx.set_cursor_icon(CursorIcon::Crosshair);
            }
        }

        // Single click without drag
        if response.clicked() {
            let pending_rect = match self.drag_mode {
                DragMode::PendingClickOrDrag { target_rect, .. } => {
                    self.drag_mode = DragMode::None;
                    target_rect
                }
                _ => None,
            };

            if let Some(pos) = response.interact_pointer_pos() {
                let p_img = ui_to_img(pos);
                if self.selection.is_none() {
                    let chosen = pending_rect
                        .or_else(|| self.hovered_target.as_ref().map(|t| t.rect))
                        .or_else(|| {
                            self.capture
                                .topmost_window_at(p_img[0] as i32, p_img[1] as i32)
                                .map(|w| w.rect)
                        });
                    if let Some(rect) = chosen {
                        self.selection = Some(rect);
                    }
                    return None;
                }
                if let Some(sel) = self.selection {
                    if !sel.contains(p_img[0] as i32, p_img[1] as i32)
                        && self.tool == AnnotationTool::None
                    {
                        if let Some(rect) = pending_rect.or_else(|| {
                            self.capture
                                .topmost_window_at(p_img[0] as i32, p_img[1] as i32)
                                .map(|w| w.rect)
                        }) {
                            self.stack.clear();
                            self.selection = Some(rect);
                            return None;
                        }
                    }
                    if sel.contains(p_img[0] as i32, p_img[1] as i32) {
                        match self.tool {
                            AnnotationTool::Text => {
                                self.text_draft = Some(InlineTextDraft {
                                    img_pos: p_img,
                                    text: String::new(),
                                    request_focus: true,
                                });
                            }
                            AnnotationTool::Number => {
                                let num = self.stack.next_number();
                                let id = self.stack.alloc_id();
                                self.stack.push(Annotation {
                                    id,
                                    kind: AnnotationKind::NumberBadge {
                                        center: p_img,
                                        number: num,
                                        radius: (self.stroke_width * 2.5 + 10.0).clamp(12.0, 26.0),
                                    },
                                    color: self.active_color,
                                    stroke_width: self.stroke_width,
                                    filled: true,
                                });
                            }
                            AnnotationTool::Eraser => {
                                self.stack.erase_at(p_img, 14.0);
                            }
                            AnnotationTool::Select => {
                                self.selected_annotation = self.stack.hit_test_top(p_img, 12.0);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        // Drag start
        if response.drag_started_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let p_img = ui_to_img(pos);
                let p_i = [p_img[0] as i32, p_img[1] as i32];

                if let Some(sel) = self.selection {
                    let sel_ui = phys_to_ui_rect(sel);
                    if let Some(handle) = hit_test_handle(sel_ui, pos) {
                        self.drag_mode = DragMode::Resizing {
                            handle,
                            start_mouse: p_i,
                            orig_sel: sel,
                        };
                    } else if self.tool == AnnotationTool::None {
                        if sel.contains(p_i[0], p_i[1]) {
                            self.drag_mode = DragMode::MovingSelection {
                                start_mouse: p_i,
                                orig_sel: sel,
                            };
                        } else {
                            // Click outside: either snap to the clicked window on click, or start fresh custom drag
                            let clicked_win = self
                                .capture
                                .topmost_window_at(p_i[0], p_i[1])
                                .map(|w| w.rect);
                            self.drag_mode = DragMode::PendingClickOrDrag {
                                anchor: p_i,
                                target_rect: clicked_win,
                            };
                        }
                    } else if self.tool == AnnotationTool::Select {
                        if let Some(idx) = self.stack.hit_test_top(p_img, 12.0) {
                            self.selected_annotation = Some(idx);
                            self.stack.snapshot_for_undo();
                            self.drag_mode = DragMode::MovingAnnotation {
                                index: idx,
                                last_img_pos: p_img,
                            };
                        } else {
                            self.selected_annotation = None;
                        }
                    } else if self.tool == AnnotationTool::Eraser {
                        self.stack.erase_at(p_img, 14.0);
                        self.drag_mode = DragMode::DrawingAnnotation;
                    } else if self.tool.is_drawing()
                        && !matches!(self.tool, AnnotationTool::Text | AnnotationTool::Number)
                    {
                        let id = self.stack.alloc_id();
                        let kind = match self.tool {
                            AnnotationTool::Rectangle => AnnotationKind::Rect {
                                start: p_img,
                                end: p_img,
                            },
                            AnnotationTool::Ellipse => AnnotationKind::Ellipse {
                                start: p_img,
                                end: p_img,
                            },
                            AnnotationTool::Line => AnnotationKind::Line {
                                start: p_img,
                                end: p_img,
                            },
                            AnnotationTool::Arrow => AnnotationKind::Arrow {
                                start: p_img,
                                end: p_img,
                            },
                            AnnotationTool::Pencil => AnnotationKind::Freehand {
                                points: vec![p_img],
                                is_marker: false,
                            },
                            AnnotationTool::Marker => AnnotationKind::Freehand {
                                points: vec![p_img],
                                is_marker: true,
                            },
                            AnnotationTool::Mosaic => AnnotationKind::MosaicRect {
                                start: p_img,
                                end: p_img,
                                block_size: self.mosaic_block,
                            },
                            AnnotationTool::Blur => AnnotationKind::BlurRect {
                                start: p_img,
                                end: p_img,
                                radius: self.blur_radius,
                            },
                            _ => unreachable!(),
                        };
                        self.draft_annotation = Some(Annotation {
                            id,
                            kind,
                            color: self.active_color,
                            stroke_width: self.stroke_width,
                            filled: self.filled,
                        });
                        self.drag_mode = DragMode::DrawingAnnotation;
                    }
                } else {
                    // Snapshot the hovered window/element rect on press so a normal click confirms it cleanly!
                    let target_rect = self.hovered_target.as_ref().map(|t| t.rect).or_else(|| {
                        self.capture
                            .topmost_window_at(p_i[0], p_i[1])
                            .map(|w| w.rect)
                    });
                    self.drag_mode = DragMode::PendingClickOrDrag {
                        anchor: p_i,
                        target_rect,
                    };
                }
            }
        }

        // Drag update
        if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let mut p_img = ui_to_img(pos);
                let shift = ctx.input(|i| i.modifiers.shift);

                match self.drag_mode {
                    DragMode::PendingClickOrDrag { anchor, .. } => {
                        let ex = p_img[0] as i32;
                        let ey = p_img[1] as i32;
                        if (ex - anchor[0]).abs().max((ey - anchor[1]).abs()) >= 5 {
                            self.stack.clear();
                            self.drag_mode = DragMode::Selecting { anchor };
                            self.selection =
                                Some(PhysRect::from_ltrb(anchor[0], anchor[1], ex, ey).clamp_to(bounds));
                        }
                    }
                    DragMode::Selecting { anchor } => {
                        let mut ex = p_img[0] as i32;
                        let mut ey = p_img[1] as i32;
                        if shift {
                            let side = (ex - anchor[0]).abs().max((ey - anchor[1]).abs());
                            ex = anchor[0] + side * if ex >= anchor[0] { 1 } else { -1 };
                            ey = anchor[1] + side * if ey >= anchor[1] { 1 } else { -1 };
                        }
                        self.selection = Some(PhysRect::from_ltrb(anchor[0], anchor[1], ex, ey).clamp_to(bounds));
                    }
                    DragMode::MovingSelection {
                        start_mouse,
                        orig_sel,
                    } => {
                        let dx = p_img[0] as i32 - start_mouse[0];
                        let dy = p_img[1] as i32 - start_mouse[1];
                        let nx = (orig_sel.x + dx).clamp(0, (bounds.width - orig_sel.width).max(0));
                        let ny = (orig_sel.y + dy).clamp(0, (bounds.height - orig_sel.height).max(0));
                        self.selection = Some(PhysRect::new(nx, ny, orig_sel.width, orig_sel.height));
                    }
                    DragMode::Resizing {
                        handle,
                        start_mouse,
                        orig_sel,
                    } => {
                        let dx = p_img[0] as i32 - start_mouse[0];
                        let dy = p_img[1] as i32 - start_mouse[1];
                        let mut l = orig_sel.x;
                        let mut t = orig_sel.y;
                        let mut r = orig_sel.right();
                        let mut b = orig_sel.bottom();
                        match handle {
                            ResizeHandle::NW => { l += dx; t += dy; }
                            ResizeHandle::N => { t += dy; }
                            ResizeHandle::NE => { r += dx; t += dy; }
                            ResizeHandle::E => { r += dx; }
                            ResizeHandle::SE => { r += dx; b += dy; }
                            ResizeHandle::S => { b += dy; }
                            ResizeHandle::SW => { l += dx; b += dy; }
                            ResizeHandle::W => { l += dx; }
                        }
                        self.selection = Some(PhysRect::from_ltrb(l, t, r, b).clamp_to(bounds));
                    }
                    DragMode::MovingAnnotation {
                        index,
                        ref mut last_img_pos,
                    } => {
                        let dx = p_img[0] - last_img_pos[0];
                        let dy = p_img[1] - last_img_pos[1];
                        if let Some(ann) = self.stack.items.get_mut(index) {
                            ann.translate(dx, dy);
                        }
                        *last_img_pos = p_img;
                    }
                    DragMode::DrawingAnnotation => {
                        if self.tool == AnnotationTool::Eraser {
                            self.stack.erase_at(p_img, 14.0);
                        } else if let Some(draft) = &mut self.draft_annotation {
                            match &mut draft.kind {
                                AnnotationKind::Rect { start, end }
                                | AnnotationKind::Ellipse { start, end } => {
                                    if shift {
                                        let side = (p_img[0] - start[0])
                                            .abs()
                                            .max((p_img[1] - start[1]).abs());
                                        p_img[0] = start[0] + side * if p_img[0] >= start[0] { 1.0 } else { -1.0 };
                                        p_img[1] = start[1] + side * if p_img[1] >= start[1] { 1.0 } else { -1.0 };
                                    }
                                    *end = p_img;
                                }
                                AnnotationKind::Line { start, end }
                                | AnnotationKind::Arrow { start, end } => {
                                    if shift {
                                        let dx = p_img[0] - start[0];
                                        let dy = p_img[1] - start[1];
                                        let angle = dy.atan2(dx);
                                        let snapped = (angle / (std::f32::consts::FRAC_PI_4)).round()
                                            * std::f32::consts::FRAC_PI_4;
                                        let len = (dx * dx + dy * dy).sqrt();
                                        p_img = [
                                            start[0] + len * snapped.cos(),
                                            start[1] + len * snapped.sin(),
                                        ];
                                    }
                                    *end = p_img;
                                }
                                AnnotationKind::MosaicRect { end, .. }
                                | AnnotationKind::BlurRect { end, .. } => {
                                    *end = p_img;
                                }
                                AnnotationKind::Freehand { points, .. } => {
                                    let should_add = points
                                        .last()
                                        .map(|last| {
                                            let dx = p_img[0] - last[0];
                                            let dy = p_img[1] - last[1];
                                            dx * dx + dy * dy >= 4.0
                                        })
                                        .unwrap_or(true);
                                    if should_add {
                                        points.push(p_img);
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    DragMode::None => {}
                }
            }
        }

        // Drag end
        if response.drag_stopped() {
            match self.drag_mode {
                DragMode::PendingClickOrDrag { target_rect, .. } => {
                    if let Some(rect) = target_rect {
                        self.stack.clear();
                        self.selection = Some(rect);
                    }
                }
                DragMode::DrawingAnnotation => {
                    if let Some(draft) = self.draft_annotation.take() {
                        let (mn, mx) = draft.bounding_box();
                        let span = (mx[0] - mn[0]).max(mx[1] - mn[1]);
                        if span >= 3.0 || matches!(draft.kind, AnnotationKind::Freehand { .. }) {
                            self.stack.push(draft);
                        }
                    }
                }
                DragMode::Selecting { .. } => {
                    if let Some(sel) = self.selection {
                        if sel.width < 4 || sel.height < 4 {
                            self.selection = self.hovered_target.as_ref().map(|t| t.rect);
                        }
                    }
                }
                _ => {}
            }
            self.drag_mode = DragMode::None;
        }

        None
    }

    fn show_inline_text_editor(
        &mut self,
        ctx: &egui::Context,
        img_to_ui: impl Fn([f32; 2]) -> Pos2,
        ui_scale: f32,
        palette: &ThemePalette,
    ) {
        let mut commit = false;
        let mut cancel = false;

        if let Some(draft) = &mut self.text_draft {
            let ui_pos = img_to_ui(draft.img_pos);
            let font_px = (self.font_size * ui_scale).clamp(12.0, 52.0);
            let text_col = Color32::from_rgba_unmultiplied(
                self.active_color[0],
                self.active_color[1],
                self.active_color[2],
                255,
            );

            egui::Area::new(egui::Id::new("snip_inline_text_box"))
                .order(Order::Foreground)
                .fixed_pos(ui_pos)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(palette.toolbar_bg)
                        .stroke(Stroke::new(1.5_f32, palette.accent))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            let te = egui::TextEdit::multiline(&mut draft.text)
                                .font(FontId::proportional(font_px))
                                .text_color(text_col)
                                .desired_rows(1)
                                .desired_width(240.0)
                                .hint_text("输入标注文字...");
                            let resp = ui.add(te);
                            if draft.request_focus {
                                resp.request_focus();
                                draft.request_focus = false;
                            }

                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("Ctrl+Enter 确认 · Esc 取消")
                                        .size(11.0)
                                        .color(palette.text_muted),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        if icon_label_button(
                                            ui,
                                            palette,
                                            ToolIcon::Confirm,
                                            "确定",
                                            PillButtonStyle::Success,
                                        )
                                        .clicked()
                                            || ctx.input(|i| {
                                                i.key_pressed(Key::Enter)
                                                    && (i.modifiers.ctrl || i.modifiers.command)
                                            })
                                        {
                                            commit = true;
                                        }
                                        if icon_label_button(
                                            ui,
                                            palette,
                                            ToolIcon::Cancel,
                                            "取消",
                                            PillButtonStyle::DangerSubtle,
                                        )
                                        .clicked()
                                        {
                                            cancel = true;
                                        }
                                    },
                                );
                            });
                        });
                });
        }

        if commit {
            if let Some(draft) = self.text_draft.take() {
                if !draft.text.trim().is_empty() {
                    let id = self.stack.alloc_id();
                    self.stack.push(Annotation {
                        id,
                        kind: AnnotationKind::Text {
                            pos: draft.img_pos,
                            text: draft.text,
                            font_size: self.font_size,
                            with_bg: self.text_with_bg,
                        },
                        color: self.active_color,
                        stroke_width: self.stroke_width,
                        filled: false,
                    });
                }
            }
        } else if cancel {
            self.text_draft = None;
        }
    }

    fn show_floating_toolbar(
        &mut self,
        ctx: &egui::Context,
        screen_rect: Rect,
        sel_ui: Rect,
        palette: &ThemePalette,
    ) -> Option<OverlayOutcome> {
        let mut outcome = None;
        let show_subrow = self.tool.is_drawing() && self.tool != AnnotationTool::Eraser;
        let est_w = 640.0f32;
        let est_h = if show_subrow { 82.0 } else { 44.0 };

        // Position smartly below selection, or above if near bottom edge, or inside bottom-right
        let x = (sel_ui.max.x - est_w)
            .max(sel_ui.min.x)
            .clamp(screen_rect.min.x + 8.0, (screen_rect.max.x - est_w - 8.0).max(screen_rect.min.x + 8.0));
        let y = if sel_ui.max.y + 8.0 + est_h <= screen_rect.max.y - 6.0 {
            sel_ui.max.y + 8.0
        } else if sel_ui.min.y - 8.0 - est_h >= screen_rect.min.y + 6.0 {
            sel_ui.min.y - 8.0 - est_h
        } else {
            (sel_ui.max.y - est_h - 10.0).clamp(screen_rect.min.y + 8.0, screen_rect.max.y - est_h - 8.0)
        };

        egui::Area::new(egui::Id::new("snip_floating_toolbar"))
            .order(Order::Foreground)
            .fixed_pos(Pos2::new(x, y))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(palette.toolbar_bg)
                    .stroke(Stroke::new(1.0_f32, palette.toolbar_border))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(3.0, 6.0);

                        // Row 1: Crisp vector annotation tools + Undo/Redo + Action buttons
                        ui.horizontal(|ui| {
                            let shape_tools = [
                                (AnnotationTool::Rectangle, ToolIcon::Rectangle, "矩形 (1)"),
                                (AnnotationTool::Ellipse, ToolIcon::Ellipse, "椭圆 (2)"),
                                (AnnotationTool::Line, ToolIcon::Line, "直线 (3)"),
                                (AnnotationTool::Arrow, ToolIcon::Arrow, "箭头 (4)"),
                                (AnnotationTool::Pencil, ToolIcon::Pencil, "画笔 (5)"),
                                (AnnotationTool::Marker, ToolIcon::Marker, "马克笔 (6)"),
                            ];
                            for (t, icon, tip) in shape_tools {
                                let selected = self.tool == t;
                                if tool_icon_button(ui, palette, icon, selected, true, None, None, tip).clicked() {
                                    self.tool = if selected { AnnotationTool::None } else { t };
                                    self.selected_annotation = None;
                                }
                            }

                            toolbar_divider(ui, palette);

                            let effect_tools = [
                                (AnnotationTool::Mosaic, ToolIcon::Mosaic, "马赛克 (7)"),
                                (AnnotationTool::Blur, ToolIcon::Blur, "高斯模糊 (8)"),
                                (AnnotationTool::Text, ToolIcon::Text, "文字 (9)"),
                                (AnnotationTool::Number, ToolIcon::NumberBadge, "序号标注 (0)"),
                            ];
                            for (t, icon, tip) in effect_tools {
                                let selected = self.tool == t;
                                if tool_icon_button(ui, palette, icon, selected, true, None, None, tip).clicked() {
                                    self.tool = if selected { AnnotationTool::None } else { t };
                                    self.selected_annotation = None;
                                }
                            }

                            toolbar_divider(ui, palette);

                            let edit_tools = [
                                (AnnotationTool::Select, ToolIcon::Move, "选中并移动标注 (V)"),
                                (AnnotationTool::Eraser, ToolIcon::Eraser, "橡皮擦 (E)"),
                            ];
                            for (t, icon, tip) in edit_tools {
                                let selected = self.tool == t;
                                if tool_icon_button(ui, palette, icon, selected, true, None, None, tip).clicked() {
                                    self.tool = if selected { AnnotationTool::None } else { t };
                                    self.selected_annotation = None;
                                }
                            }

                            if tool_icon_button(
                                ui,
                                palette,
                                ToolIcon::Undo,
                                false,
                                self.stack.can_undo(),
                                None,
                                None,
                                "撤销 (Ctrl+Z)",
                            )
                            .clicked()
                            {
                                self.stack.undo();
                                self.selected_annotation = None;
                            }

                            if tool_icon_button(
                                ui,
                                palette,
                                ToolIcon::Redo,
                                false,
                                self.stack.can_redo(),
                                None,
                                None,
                                "重做 (Ctrl+Y)",
                            )
                            .clicked()
                            {
                                self.stack.redo();
                                self.selected_annotation = None;
                            }

                            toolbar_divider(ui, palette);

                            if tool_icon_button(
                                ui,
                                palette,
                                ToolIcon::Save,
                                false,
                                true,
                                None,
                                None,
                                "保存图片 (Ctrl+S / 按住Shift快速保存)",
                            )
                            .clicked()
                            {
                                if let Some(sel) = self.selection {
                                    let quick = ctx.input(|i| i.modifiers.shift);
                                    outcome = Some(OverlayOutcome::FinishSave {
                                        capture: self.capture.clone(),
                                        selection: sel,
                                        annotations: self.stack.items.clone(),
                                        quick_save: quick,
                                    });
                                }
                            }

                            if tool_icon_button(
                                ui,
                                palette,
                                ToolIcon::Pin,
                                false,
                                true,
                                Some(palette.accent),
                                Some(Color32::WHITE),
                                "贴图到屏幕置顶 (F3 / Ctrl+T)",
                            )
                            .clicked()
                            {
                                if let Some(sel) = self.selection {
                                    outcome = Some(OverlayOutcome::FinishPin {
                                        capture: self.capture.clone(),
                                        selection: sel,
                                        annotations: self.stack.items.clone(),
                                    });
                                }
                            }

                            if tool_icon_button(
                                ui,
                                palette,
                                ToolIcon::Cancel,
                                false,
                                true,
                                None,
                                Some(palette.danger),
                                "取消截屏 (Esc / 右键)",
                            )
                            .clicked()
                            {
                                outcome = Some(OverlayOutcome::Cancel);
                            }

                            if tool_icon_button(
                                ui,
                                palette,
                                ToolIcon::Confirm,
                                false,
                                true,
                                Some(palette.success),
                                Some(Color32::WHITE),
                                "完成并复制到剪贴板 (Enter / 双击 / Ctrl+C)",
                            )
                            .clicked()
                            {
                                if let Some(sel) = self.selection {
                                    outcome = Some(OverlayOutcome::FinishCopy {
                                        capture: self.capture.clone(),
                                        selection: sel,
                                        annotations: self.stack.items.clone(),
                                    });
                                }
                            }
                        });

                        // Row 2: Tool properties (stroke dot sizes, circular color palette, fill/strength)
                        if show_subrow {
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(self.tool.name())
                                        .size(12.0)
                                        .strong()
                                        .color(palette.accent),
                                );
                                ui.add_space(4.0);

                                match self.tool {
                                    AnnotationTool::Mosaic => {
                                        ui.label("马赛克粒度:");
                                        ui.add(egui::Slider::new(&mut self.mosaic_block, 4..=32).suffix("px"));
                                    }
                                    AnnotationTool::Blur => {
                                        ui.label("模糊强度:");
                                        ui.add(egui::Slider::new(&mut self.blur_radius, 3..=24));
                                    }
                                    _ => {
                                        if self.tool == AnnotationTool::Text {
                                            ui.label("字号:");
                                            ui.add(egui::Slider::new(&mut self.font_size, 12.0..=64.0).fixed_decimals(0));
                                            ui.checkbox(&mut self.text_with_bg, "底色");
                                        } else {
                                            for (tip, w, dot_r) in [
                                                ("细 (2px)", 2.0_f32, 2.5_f32),
                                                ("中 (4px)", 4.0_f32, 4.0_f32),
                                                ("粗 (7px)", 7.0_f32, 5.5_f32),
                                                ("特粗 (11px)", 11.0_f32, 7.0_f32),
                                            ] {
                                                let active = (self.stroke_width - w).abs() < 0.6;
                                                let (dot_rect, dot_resp) = ui.allocate_exact_size(
                                                    Vec2::splat(22.0),
                                                    Sense::click(),
                                                );
                                                if active {
                                                    ui.painter().rect_filled(
                                                        dot_rect,
                                                        CornerRadius::same(4),
                                                        palette.accent_soft,
                                                    );
                                                } else if dot_resp.hovered() {
                                                    ui.painter().rect_filled(
                                                        dot_rect,
                                                        CornerRadius::same(4),
                                                        palette.toolbar_hover_bg,
                                                    );
                                                }
                                                let dot_col = if active {
                                                    palette.accent
                                                } else {
                                                    palette.toolbar_icon
                                                };
                                                ui.painter().circle_filled(dot_rect.center(), dot_r, dot_col);
                                                if dot_resp.on_hover_text(tip).clicked() {
                                                    self.stroke_width = w;
                                                }
                                            }
                                            if matches!(
                                                self.tool,
                                                AnnotationTool::Rectangle | AnnotationTool::Ellipse
                                            ) {
                                                ui.add_space(4.0);
                                                ui.checkbox(&mut self.filled, "实心");
                                            }
                                        }

                                        toolbar_divider(ui, palette);

                                        // Circular Snipaste color swatches
                                        for col in PALETTE_COLORS {
                                            let c32 = Color32::from_rgb(col[0], col[1], col[2]);
                                            let is_sel = self.active_color == col;
                                            let (rect, resp) = ui.allocate_exact_size(
                                                Vec2::splat(20.0),
                                                Sense::click(),
                                            );
                                            let center = rect.center();
                                            ui.painter().circle_filled(center, 6.8, c32);
                                            if is_sel {
                                                let ring_col = if palette.is_dark {
                                                    Color32::WHITE
                                                } else {
                                                    palette.accent
                                                };
                                                ui.painter().circle_stroke(
                                                    center,
                                                    8.5,
                                                    Stroke::new(1.8_f32, ring_col),
                                                );
                                            } else {
                                                ui.painter().circle_stroke(
                                                    center,
                                                    6.8,
                                                    Stroke::new(1.0_f32, palette.toolbar_border),
                                                );
                                            }
                                            if resp.clicked() {
                                                self.active_color = col;
                                            }
                                        }
                                    }
                                }
                            });
                        }
                    });
            });

        outcome
    }

    fn paint_magnifier(
        &self,
        painter: &egui::Painter,
        screen_rect: Rect,
        cursor_ui: Pos2,
        cursor_img: [f32; 2],
        config: &AppConfig,
        palette: &ThemePalette,
    ) {
        let grid_n: i32 = 15; // 15x15 pixels
        let half = grid_n / 2;
        let cell_sz = 9.0f32;
        let grid_px = grid_n as f32 * cell_sz; // 135x135
        let info_h = 56.0f32;
        let box_w = grid_px + 2.0;
        let box_h = grid_px + info_h + 2.0;

        let mut origin = Pos2::new(cursor_ui.x + 18.0, cursor_ui.y + 18.0);
        if origin.x + box_w > screen_rect.max.x - 8.0 {
            origin.x = cursor_ui.x - box_w - 18.0;
        }
        if origin.y + box_h > screen_rect.max.y - 8.0 {
            origin.y = cursor_ui.y - box_h - 18.0;
        }
        origin.x = origin.x.clamp(screen_rect.min.x + 4.0, screen_rect.max.x - box_w - 4.0);
        origin.y = origin.y.clamp(screen_rect.min.y + 4.0, screen_rect.max.y - box_h - 4.0);

        let outer = Rect::from_min_size(origin, Vec2::new(box_w, box_h));
        painter.rect_filled(outer, 7.0, palette.toolbar_bg);
        painter.rect_stroke(outer, 7.0, Stroke::new(1.5_f32, palette.toolbar_border), StrokeKind::Outside);

        let cx = cursor_img[0].floor() as i32;
        let cy = cursor_img[1].floor() as i32;
        let grid_origin = Pos2::new(origin.x + 1.0, origin.y + 1.0);

        for gy in -half..=half {
            for gx in -half..=half {
                let rgba = self.capture.pixel_rgba(cx + gx, cy + gy);
                let px_rect = Rect::from_min_size(
                    Pos2::new(
                        grid_origin.x + (gx + half) as f32 * cell_sz,
                        grid_origin.y + (gy + half) as f32 * cell_sz,
                    ),
                    Vec2::splat(cell_sz),
                );
                painter.rect_filled(px_rect, 0.0, Color32::from_rgb(rgba[0], rgba[1], rgba[2]));
            }
        }

        // Crosshair lines through center pixel
        let center_x = grid_origin.x + half as f32 * cell_sz;
        let center_y = grid_origin.y + half as f32 * cell_sz;
        let cross_col = Color32::from_rgba_unmultiplied(14, 165, 233, 200);
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(grid_origin.x, center_y), Vec2::new(grid_px, cell_sz)),
            0.0,
            Color32::from_rgba_unmultiplied(14, 165, 233, 50),
        );
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(center_x, grid_origin.y), Vec2::new(cell_sz, grid_px)),
            0.0,
            Color32::from_rgba_unmultiplied(14, 165, 233, 50),
        );
        painter.rect_stroke(
            Rect::from_min_size(Pos2::new(center_x, center_y), Vec2::splat(cell_sz)),
            0.0,
            Stroke::new(1.5_f32, cross_col),
            StrokeKind::Outside,
        );

        // Info footer
        let center_rgba = self.capture.pixel_rgba(cx, cy);
        let color_str = format_color(center_rgba, self.color_hex_mode, config.copy_color_uppercase);
        let info_top = grid_origin.y + grid_px + 5.0;

        let swatch_rect = Rect::from_min_size(Pos2::new(origin.x + 8.0, info_top + 2.0), Vec2::splat(14.0));
        painter.rect_filled(
            swatch_rect,
            3.0,
            Color32::from_rgb(center_rgba[0], center_rgba[1], center_rgba[2]),
        );
        painter.rect_stroke(
            swatch_rect,
            3.0,
            Stroke::new(1.0_f32, palette.toolbar_border),
            StrokeKind::Outside,
        );

        painter.text(
            Pos2::new(origin.x + 28.0, info_top + 2.0),
            Align2::LEFT_TOP,
            color_str,
            FontId::monospace(11.5),
            palette.text_primary,
        );

        painter.text(
            Pos2::new(origin.x + 8.0, info_top + 20.0),
            Align2::LEFT_TOP,
            format!("POS: ({}, {})", cx + self.capture.origin_x, cy + self.capture.origin_y),
            FontId::monospace(10.5),
            palette.text_muted,
        );

        painter.text(
            Pos2::new(origin.x + 8.0, info_top + 35.0),
            Align2::LEFT_TOP,
            "C 复制色值  Tab 切换",
            FontId::proportional(10.5),
            palette.accent,
        );
    }
}

fn format_color(rgba: [u8; 4], hex_mode: bool, uppercase: bool) -> String {
    if hex_mode {
        if uppercase {
            format!("#{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2])
        } else {
            format!("#{:02x}{:02x}{:02x}", rgba[0], rgba[1], rgba[2])
        }
    } else {
        format!("RGB({},{},{})", rgba[0], rgba[1], rgba[2])
    }
}

fn handle_positions(r: Rect) -> [(ResizeHandle, Pos2); 8] {
    [
        (ResizeHandle::NW, r.left_top()),
        (ResizeHandle::N, Pos2::new(r.center().x, r.top())),
        (ResizeHandle::NE, r.right_top()),
        (ResizeHandle::E, Pos2::new(r.right(), r.center().y)),
        (ResizeHandle::SE, r.right_bottom()),
        (ResizeHandle::S, Pos2::new(r.center().x, r.bottom())),
        (ResizeHandle::SW, r.left_bottom()),
        (ResizeHandle::W, Pos2::new(r.left(), r.center().y)),
    ]
}

fn hit_test_handle(r: Rect, p: Pos2) -> Option<ResizeHandle> {
    for (h, pos) in handle_positions(r) {
        if (p - pos).length() <= 8.5 {
            return Some(h);
        }
    }
    None
}
