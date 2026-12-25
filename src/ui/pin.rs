use crate::annotation::{Annotation, AnnotationKind, AnnotationStack, AnnotationTool, PALETTE_COLORS};
use crate::config::AppConfig;
use crate::platform;
use crate::render::{composite_annotations, transform_image};
use crate::ui::icons::{tool_icon_button, toolbar_divider, ToolIcon};
use crate::ui::theme::{apply_theme, ThemePalette};
use crate::ui::{paint_annotations_on_canvas, rgba_to_color_image};
use ab_glyph::FontVec;
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Order, Pos2, Rect, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Vec2, ViewportBuilder, ViewportCommand, ViewportId,
    WindowLevel,
};
use image::RgbaImage;

pub enum PinAction {
    None,
    Close,
    CopyImage(RgbaImage),
    SaveImage(RgbaImage),
}

pub struct PinWindow {
    pub id: u64,
    pub base_image: RgbaImage,
    pub display_image: RgbaImage,
    texture: Option<TextureHandle>,
    texture_dirty: bool,

    pub init_pos: Pos2,
    pub scale: f32,
    pub opacity: f32,
    pub rot_quarters: u8,
    pub flip_h: bool,
    pub flip_v: bool,
    pub click_through: bool,
    pub thumbnail_mode: bool,

    // Inline annotation mode directly on the pinned image
    pub annotating: bool,
    pub tool: AnnotationTool,
    pub stack: AnnotationStack,
    draft: Option<Annotation>,
    pub active_color: [u8; 4],
    pub stroke_width: f32,
    pub mosaic_block: u32,
    pub blur_radius: u32,

    hud_message: Option<(String, f64)>,
    pending_resize: Option<Vec2>,
    last_click_through_applied: bool,
}

impl PinWindow {
    pub fn new(id: u64, image: RgbaImage, init_pos: Pos2, config: &AppConfig) -> Self {
        Self {
            id,
            display_image: image.clone(),
            base_image: image,
            texture: None,
            texture_dirty: true,
            init_pos,
            scale: 1.0,
            opacity: config.pin_default_opacity.clamp(0.15, 1.0),
            rot_quarters: 0,
            flip_h: false,
            flip_v: false,
            click_through: false,
            thumbnail_mode: false,
            annotating: false,
            tool: AnnotationTool::Arrow,
            stack: AnnotationStack::new(),
            draft: None,
            active_color: PALETTE_COLORS[0],
            stroke_width: config.default_stroke_width,
            mosaic_block: config.default_mosaic_block,
            blur_radius: config.default_blur_radius,
            hud_message: None,
            pending_resize: None,
            last_click_through_applied: false,
        }
    }

    pub fn viewport_id(&self) -> ViewportId {
        ViewportId::from_hash_of(("rustsnip_pin_window", self.id))
    }

    pub fn window_title(&self) -> String {
        format!("RustSnip_Pin_{}", self.id)
    }

    fn desired_logical_size(&self, ppp: f32) -> Vec2 {
        if self.thumbnail_mode {
            return Vec2::splat(76.0);
        }
        let w = (self.display_image.width() as f32 / ppp * self.scale).clamp(48.0, 2600.0);
        let h = (self.display_image.height() as f32 / ppp * self.scale).clamp(48.0, 1800.0);
        let extra_h = if self.annotating { 42.0 } else { 0.0 };
        Vec2::new(w.max(if self.annotating { 440.0 } else { 48.0 }), h + extra_h)
    }

    fn rebuild_transformed_image(&mut self) {
        self.display_image =
            transform_image(&self.base_image, self.rot_quarters, self.flip_h, self.flip_v);
        self.texture_dirty = true;
    }

    fn bake_annotations(&mut self, font: Option<&FontVec>) {
        if self.stack.items.is_empty() {
            return;
        }
        let baked = composite_annotations(&self.display_image, [0.0, 0.0], &self.stack.items, font);
        self.base_image = baked.clone();
        self.display_image = baked;
        self.rot_quarters = 0;
        self.flip_h = false;
        self.flip_v = false;
        self.stack = AnnotationStack::new();
        self.texture_dirty = true;
    }

    pub fn current_export_image(&self, font: Option<&FontVec>) -> RgbaImage {
        if self.stack.items.is_empty() {
            self.display_image.clone()
        } else {
            composite_annotations(&self.display_image, [0.0, 0.0], &self.stack.items, font)
        }
    }

    pub fn set_click_through(&mut self, enabled: bool) {
        self.click_through = enabled;
        platform::set_window_click_through_by_title(&self.window_title(), enabled);
    }

    pub fn show(
        &mut self,
        root_ctx: &egui::Context,
        config: &AppConfig,
        font: Option<&FontVec>,
    ) -> PinAction {
        let mut action = PinAction::None;
        let ppp = root_ctx.pixels_per_point().max(1.0);
        let init_size = self.desired_logical_size(ppp);
        let title = self.window_title();

        let builder = ViewportBuilder::default()
            .with_title(title.clone())
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_position(self.init_pos)
            .with_inner_size(init_size)
            .with_mouse_passthrough(self.click_through)
            .with_window_level(WindowLevel::AlwaysOnTop);

        root_ctx.show_viewport_immediate(self.viewport_id(), builder, |ctx, _class| {
            if ctx.input(|i| i.viewport().close_requested()) {
                action = PinAction::Close;
                return;
            }

            // Sync click-through state changes
            if self.last_click_through_applied != self.click_through {
                ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(self.click_through));
                platform::set_window_click_through_by_title(&title, self.click_through);
                self.last_click_through_applied = self.click_through;
            }

            if let Some(sz) = self.pending_resize.take() {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(sz));
            }

            action = self.ui_contents(ctx, config, font, ppp);
        });

        action
    }

    fn ui_contents(
        &mut self,
        ctx: &egui::Context,
        config: &AppConfig,
        font: Option<&FontVec>,
        ppp: f32,
    ) -> PinAction {
        apply_theme(ctx, config.theme);
        let palette = ThemePalette::from_mode(config.theme);
        let mut action = PinAction::None;
        let now = ctx.input(|i| i.time);

        if self.texture_dirty || self.texture.is_none() {
            let ci = rgba_to_color_image(&self.display_image);
            self.texture = Some(ctx.load_texture(
                format!("pin_tex_{}", self.id),
                ci,
                TextureOptions::LINEAR,
            ));
            self.texture_dirty = false;
        }

        // Keyboard shortcuts when pin window is focused
        ctx.input(|i| {
            let ctrl = i.modifiers.ctrl || i.modifiers.command;
            let shift = i.modifiers.shift;

            if i.key_pressed(Key::Escape) {
                if self.annotating {
                    self.bake_annotations(font);
                    self.annotating = false;
                    self.pending_resize = Some(self.desired_logical_size(ppp));
                } else {
                    action = PinAction::Close;
                }
                return;
            }

            if ctrl && i.key_pressed(Key::C) {
                action = PinAction::CopyImage(self.current_export_image(font));
                self.hud_message = Some(("已复制到剪贴板".to_owned(), now + 1.4));
                return;
            }

            if ctrl && i.key_pressed(Key::S) {
                action = PinAction::SaveImage(self.current_export_image(font));
                return;
            }

            if self.annotating {
                if ctrl && i.key_pressed(Key::Z) {
                    if shift {
                        self.stack.redo();
                    } else {
                        self.stack.undo();
                    }
                } else if ctrl && i.key_pressed(Key::Y) {
                    self.stack.redo();
                }
            } else {
                // Snipaste Pin Transform hotkeys: 1/2 rotate, 3/4 flip, +/-/0 scale
                if i.key_pressed(Key::Num1) {
                    self.rot_quarters = (self.rot_quarters + 3) % 4;
                    self.rebuild_transformed_image();
                    self.pending_resize = Some(self.desired_logical_size(ppp));
                    self.hud_message = Some(("逆时针旋转 90°".to_owned(), now + 1.2));
                } else if i.key_pressed(Key::Num2) {
                    self.rot_quarters = (self.rot_quarters + 1) % 4;
                    self.rebuild_transformed_image();
                    self.pending_resize = Some(self.desired_logical_size(ppp));
                    self.hud_message = Some(("顺时针旋转 90°".to_owned(), now + 1.2));
                } else if i.key_pressed(Key::Num3) {
                    self.flip_h = !self.flip_h;
                    self.rebuild_transformed_image();
                    self.hud_message = Some(("水平翻转".to_owned(), now + 1.2));
                } else if i.key_pressed(Key::Num4) {
                    self.flip_v = !self.flip_v;
                    self.rebuild_transformed_image();
                    self.pending_resize = Some(self.desired_logical_size(ppp));
                    self.hud_message = Some(("垂直翻转".to_owned(), now + 1.2));
                } else if i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals) {
                    self.scale = (self.scale * 1.1).clamp(0.15, 5.0);
                    self.pending_resize = Some(self.desired_logical_size(ppp));
                    self.hud_message = Some((format!("缩放 {}%", (self.scale * 100.0).round() as i32), now + 1.1));
                } else if i.key_pressed(Key::Minus) {
                    self.scale = (self.scale / 1.1).clamp(0.15, 5.0);
                    self.pending_resize = Some(self.desired_logical_size(ppp));
                    self.hud_message = Some((format!("缩放 {}%", (self.scale * 100.0).round() as i32), now + 1.1));
                } else if i.key_pressed(Key::Num0) {
                    self.scale = 1.0;
                    self.pending_resize = Some(self.desired_logical_size(ppp));
                    self.hud_message = Some(("缩放 100%".to_owned(), now + 1.1));
                }
            }

            if i.key_pressed(Key::Space) && !self.thumbnail_mode {
                if self.annotating {
                    self.bake_annotations(font);
                    self.annotating = false;
                } else {
                    self.annotating = true;
                }
                self.pending_resize = Some(self.desired_logical_size(ppp));
            }

            if i.key_pressed(Key::F4) || (ctrl && shift && i.key_pressed(Key::T)) {
                self.click_through = !self.click_through;
                self.hud_message = Some((
                    if self.click_through {
                        "已开启鼠标穿透 (托盘/Ctrl+Shift+F4 恢复)".to_owned()
                    } else {
                        "已取消鼠标穿透".to_owned()
                    },
                    now + 2.0,
                ));
            }

            // Mouse wheel: Zoom or Ctrl+Wheel Opacity
            let scroll_y = i.smooth_scroll_delta.y;
            if scroll_y.abs() > 0.5 && !self.thumbnail_mode {
                if ctrl {
                    let delta = if scroll_y > 0.0 { 0.07 } else { -0.07 };
                    self.opacity = (self.opacity + delta).clamp(0.15, 1.0);
                    self.hud_message = Some((
                        format!("透明度 {}%", (self.opacity * 100.0).round() as i32),
                        now + 1.1,
                    ));
                } else if !self.annotating {
                    let factor = if scroll_y > 0.0 { 1.08 } else { 1.0 / 1.08 };
                    self.scale = (self.scale * factor).clamp(0.15, 5.0);
                    self.pending_resize = Some(self.desired_logical_size(ppp));
                    self.hud_message = Some((
                        format!("缩放 {}%", (self.scale * 100.0).round() as i32),
                        now + 1.1,
                    ));
                }
            }
        });

        // Bottom inline annotation toolbar (when annotating is toggled on)
        if self.annotating {
            egui::TopBottomPanel::bottom(format!("pin_toolbar_{}", self.id))
                .exact_height(40.0)
                .frame(
                    egui::Frame::new()
                        .fill(palette.toolbar_bg)
                        .stroke(Stroke::new(1.0_f32, palette.toolbar_border))
                        .inner_margin(egui::Margin::symmetric(6, 5)),
                )
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(2.0, 4.0);
                    ui.horizontal(|ui| {
                        let tools = [
                            (AnnotationTool::Rectangle, ToolIcon::Rectangle, "矩形"),
                            (AnnotationTool::Ellipse, ToolIcon::Ellipse, "椭圆"),
                            (AnnotationTool::Arrow, ToolIcon::Arrow, "箭头"),
                            (AnnotationTool::Pencil, ToolIcon::Pencil, "画笔"),
                            (AnnotationTool::Marker, ToolIcon::Marker, "马克笔"),
                            (AnnotationTool::Mosaic, ToolIcon::Mosaic, "马赛克"),
                            (AnnotationTool::Blur, ToolIcon::Blur, "模糊"),
                            (AnnotationTool::Number, ToolIcon::NumberBadge, "序号"),
                            (AnnotationTool::Eraser, ToolIcon::Eraser, "橡皮擦"),
                        ];
                        for (t, icon, tip) in tools {
                            let active = self.tool == t;
                            if tool_icon_button(ui, &palette, icon, active, true, None, None, tip).clicked() {
                                self.tool = t;
                            }
                        }

                        toolbar_divider(ui, &palette);
                        for col in [PALETTE_COLORS[0], PALETTE_COLORS[2], PALETTE_COLORS[3], PALETTE_COLORS[4]] {
                            let c32 = Color32::from_rgb(col[0], col[1], col[2]);
                            let (r, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                            ui.painter().circle_filled(r.center(), 6.0, c32);
                            if self.active_color == col {
                                let ring = if palette.is_dark { Color32::WHITE } else { palette.accent };
                                ui.painter().circle_stroke(r.center(), 7.5, Stroke::new(1.6_f32, ring));
                            }
                            if resp.clicked() {
                                self.active_color = col;
                            }
                        }

                        toolbar_divider(ui, &palette);
                        if tool_icon_button(ui, &palette, ToolIcon::Undo, false, self.stack.can_undo(), None, None, "撤销 (Ctrl+Z)").clicked() {
                            self.stack.undo();
                        }
                        if tool_icon_button(
                            ui,
                            &palette,
                            ToolIcon::Confirm,
                            false,
                            true,
                            Some(palette.success),
                            Some(Color32::WHITE),
                            "完成并应用标注 (Space)",
                        )
                        .clicked()
                        {
                            self.bake_annotations(font);
                            self.annotating = false;
                            self.pending_resize = Some(self.desired_logical_size(ppp));
                        }
                    });
                });
        }

        // Main image panel
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let resp = ui.allocate_rect(rect, Sense::click_and_drag());
                let painter = ui.painter_at(rect);

                let alpha = (self.opacity * 255.0).round() as u8;
                let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);

                if let Some(tex) = &self.texture {
                    painter.image(
                        tex.id(),
                        rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        tint,
                    );
                }

                // Coordinate converters between display_image physical pixels and pin UI rect
                let img_w = self.display_image.width().max(1) as f32;
                let img_h = self.display_image.height().max(1) as f32;
                let img_to_ui = |p: [f32; 2]| -> Pos2 {
                    Pos2::new(
                        rect.min.x + (p[0] / img_w) * rect.width(),
                        rect.min.y + (p[1] / img_h) * rect.height(),
                    )
                };
                let ui_to_img = |p: Pos2| -> [f32; 2] {
                    [
                        ((p.x - rect.min.x) / rect.width().max(1.0) * img_w).clamp(0.0, img_w),
                        ((p.y - rect.min.y) / rect.height().max(1.0) * img_h).clamp(0.0, img_h),
                    ]
                };
                let ui_scale = (rect.width() / img_w).min(rect.height() / img_h);

                // Draw inline annotations if any
                if !self.stack.items.is_empty() || self.draft.is_some() {
                    paint_annotations_on_canvas(
                        &painter,
                        &self.stack.items,
                        Some(&self.display_image),
                        None,
                        img_to_ui,
                        ui_scale,
                    );
                    if let Some(d) = &self.draft {
                        paint_annotations_on_canvas(
                            &painter,
                            std::slice::from_ref(d),
                            Some(&self.display_image),
                            None,
                            img_to_ui,
                            ui_scale,
                        );
                    }
                }

                // Crisp border around pin
                let border_rgb = config.pin_border_color;
                let border_col = if self.click_through {
                    Color32::from_rgba_unmultiplied(245, 158, 11, alpha)
                } else if resp.hovered() || ctx.input(|i| i.focused) {
                    Color32::from_rgba_unmultiplied(border_rgb[0], border_rgb[1], border_rgb[2], alpha)
                } else {
                    Color32::from_rgba_unmultiplied(110, 118, 132, (alpha as f32 * 0.7) as u8)
                };
                painter.rect_stroke(
                    rect,
                    CornerRadius::ZERO,
                    Stroke::new(if self.click_through { 2.5_f32 } else { 1.5_f32 }, border_col),
                    StrokeKind::Inside,
                );

                // Interactions
                if self.annotating {
                    ctx.set_cursor_icon(CursorIcon::Crosshair);
                    self.handle_pin_annotation_pointer(&resp, ui_to_img);
                } else {
                    if resp.hovered() {
                        ctx.set_cursor_icon(CursorIcon::Grab);
                    }
                    // Drag to move floating window smoothly via OS
                    if resp.drag_started_by(egui::PointerButton::Primary) {
                        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                    // Double-click: Shift+DblClick toggles thumbnail, plain DblClick closes (or restores thumbnail)
                    if resp.double_clicked() {
                        let shift = ctx.input(|i| i.modifiers.shift);
                        if shift {
                            self.thumbnail_mode = !self.thumbnail_mode;
                            self.pending_resize = Some(self.desired_logical_size(ppp));
                        } else if self.thumbnail_mode {
                            self.thumbnail_mode = false;
                            self.pending_resize = Some(self.desired_logical_size(ppp));
                        } else {
                            action = PinAction::Close;
                        }
                    }
                }

                // Context menu (right-click) — clean labels + right-aligned shortcuts (zero emoji tofu boxes)
                resp.context_menu(|ui| {
                    ui.set_min_width(210.0);
                    if pin_menu_item(ui, &palette, "复制图片", "Ctrl+C", false).clicked() {
                        action = PinAction::CopyImage(self.current_export_image(font));
                        ui.close_menu();
                    }
                    if pin_menu_item(ui, &palette, "保存图片", "Ctrl+S", false).clicked() {
                        action = PinAction::SaveImage(self.current_export_image(font));
                        ui.close_menu();
                    }
                    ui.separator();
                    let ann_label = if self.annotating { "完成标注" } else { "贴图标注" };
                    if pin_menu_item(ui, &palette, ann_label, "Space", false).clicked() {
                        if self.annotating {
                            self.bake_annotations(font);
                            self.annotating = false;
                        } else {
                            self.thumbnail_mode = false;
                            self.annotating = true;
                        }
                        self.pending_resize = Some(self.desired_logical_size(ppp));
                        ui.close_menu();
                    }
                    ui.separator();
                    if pin_menu_item(ui, &palette, "逆时针旋转 90°", "1", false).clicked() {
                        self.rot_quarters = (self.rot_quarters + 3) % 4;
                        self.rebuild_transformed_image();
                        self.pending_resize = Some(self.desired_logical_size(ppp));
                        ui.close_menu();
                    }
                    if pin_menu_item(ui, &palette, "顺时针旋转 90°", "2", false).clicked() {
                        self.rot_quarters = (self.rot_quarters + 1) % 4;
                        self.rebuild_transformed_image();
                        self.pending_resize = Some(self.desired_logical_size(ppp));
                        ui.close_menu();
                    }
                    if pin_menu_item(ui, &palette, "水平翻转", "3", false).clicked() {
                        self.flip_h = !self.flip_h;
                        self.rebuild_transformed_image();
                        ui.close_menu();
                    }
                    if pin_menu_item(ui, &palette, "垂直翻转", "4", false).clicked() {
                        self.flip_v = !self.flip_v;
                        self.rebuild_transformed_image();
                        ui.close_menu();
                    }
                    if pin_menu_item(ui, &palette, "重置缩放与透明度", "0", false).clicked() {
                        self.scale = 1.0;
                        self.opacity = 1.0;
                        self.pending_resize = Some(self.desired_logical_size(ppp));
                        ui.close_menu();
                    }
                    ui.separator();
                    let thumb_label = if self.thumbnail_mode {
                        "还原贴图尺寸"
                    } else {
                        "缩略图模式"
                    };
                    if pin_menu_item(ui, &palette, thumb_label, "Shift+双击", false).clicked() {
                        self.thumbnail_mode = !self.thumbnail_mode;
                        self.pending_resize = Some(self.desired_logical_size(ppp));
                        ui.close_menu();
                    }
                    let pt_label = if self.click_through {
                        "关闭鼠标穿透"
                    } else {
                        "开启鼠标穿透"
                    };
                    if pin_menu_item(ui, &palette, pt_label, "F4", false).clicked() {
                        self.click_through = !self.click_through;
                        ui.close_menu();
                    }
                    ui.separator();
                    if pin_menu_item(ui, &palette, "关闭贴图", "Esc / 双击", true).clicked() {
                        action = PinAction::Close;
                        ui.close_menu();
                    }
                });

                // Transient HUD badge (scale / opacity / rotation)
                if let Some((msg, expires)) = &self.hud_message {
                    if now < *expires {
                        let galley = painter.layout_no_wrap(
                            msg.clone(),
                            FontId::proportional(12.5),
                            palette.text_primary,
                        );
                        let hud_rect = Rect::from_center_size(
                            rect.center(),
                            galley.size() + Vec2::new(16.0, 8.0),
                        );
                        painter.rect_filled(hud_rect, 6.0, palette.toolbar_bg);
                        painter.rect_stroke(hud_rect, 6.0, Stroke::new(1.0_f32, palette.toolbar_border), StrokeKind::Outside);
                        painter.galley(hud_rect.min + Vec2::new(8.0, 4.0), galley, palette.text_primary);
                        ctx.request_repaint();
                    } else {
                        self.hud_message = None;
                    }
                }

                // Subtle thumbnail badge
                if self.thumbnail_mode {
                    painter.text(
                        Pos2::new(rect.max.x - 4.0, rect.max.y - 4.0),
                        Align2::RIGHT_BOTTOM,
                        "缩略",
                        FontId::proportional(10.0),
                        Color32::WHITE,
                    );
                }
            });

        // Keep top-level order clean
        let _ = Order::Foreground;
        action
    }

    fn handle_pin_annotation_pointer(
        &mut self,
        resp: &egui::Response,
        ui_to_img: impl Fn(Pos2) -> [f32; 2],
    ) {
        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let p = ui_to_img(pos);
                match self.tool {
                    AnnotationTool::Number => {
                        let num = self.stack.next_number();
                        let id = self.stack.alloc_id();
                        self.stack.push(Annotation {
                            id,
                            kind: AnnotationKind::NumberBadge {
                                center: p,
                                number: num,
                                radius: 14.0,
                            },
                            color: self.active_color,
                            stroke_width: self.stroke_width,
                            filled: true,
                        });
                    }
                    AnnotationTool::Eraser => {
                        self.stack.erase_at(p, 14.0);
                    }
                    _ => {}
                }
            }
        }

        if resp.drag_started_by(egui::PointerButton::Primary) {
            if let Some(pos) = resp.interact_pointer_pos() {
                let p = ui_to_img(pos);
                if self.tool == AnnotationTool::Eraser {
                    self.stack.erase_at(p, 14.0);
                } else {
                    let id = self.stack.alloc_id();
                    let kind = match self.tool {
                        AnnotationTool::Rectangle => AnnotationKind::Rect { start: p, end: p },
                        AnnotationTool::Ellipse => AnnotationKind::Ellipse { start: p, end: p },
                        AnnotationTool::Arrow => AnnotationKind::Arrow { start: p, end: p },
                        AnnotationTool::Pencil => AnnotationKind::Freehand {
                            points: vec![p],
                            is_marker: false,
                        },
                        AnnotationTool::Marker => AnnotationKind::Freehand {
                            points: vec![p],
                            is_marker: true,
                        },
                        AnnotationTool::Mosaic => AnnotationKind::MosaicRect {
                            start: p,
                            end: p,
                            block_size: self.mosaic_block,
                        },
                        AnnotationTool::Blur => AnnotationKind::BlurRect {
                            start: p,
                            end: p,
                            radius: self.blur_radius,
                        },
                        _ => return,
                    };
                    self.draft = Some(Annotation {
                        id,
                        kind,
                        color: self.active_color,
                        stroke_width: self.stroke_width,
                        filled: false,
                    });
                }
            }
        }

        if resp.dragged_by(egui::PointerButton::Primary) {
            if let Some(pos) = resp.interact_pointer_pos() {
                let p = ui_to_img(pos);
                if self.tool == AnnotationTool::Eraser {
                    self.stack.erase_at(p, 14.0);
                } else if let Some(draft) = &mut self.draft {
                    match &mut draft.kind {
                        AnnotationKind::Rect { end, .. }
                        | AnnotationKind::Ellipse { end, .. }
                        | AnnotationKind::Arrow { end, .. }
                        | AnnotationKind::MosaicRect { end, .. }
                        | AnnotationKind::BlurRect { end, .. } => *end = p,
                        AnnotationKind::Freehand { points, .. } => {
                            if points.last().map(|l| (l[0] - p[0]).powi(2) + (l[1] - p[1]).powi(2) >= 4.0).unwrap_or(true) {
                                points.push(p);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        if resp.drag_stopped() {
            if let Some(d) = self.draft.take() {
                self.stack.push(d);
            }
        }
    }
}

fn pin_menu_item(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    label: &str,
    shortcut: &str,
    danger: bool,
) -> egui::Response {
    let w = ui.available_width().max(200.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    if resp.hovered() {
        let fill = if danger {
            Color32::from_rgba_unmultiplied(
                palette.danger.r(),
                palette.danger.g(),
                palette.danger.b(),
                if palette.is_dark { 38 } else { 22 },
            )
        } else {
            palette.toolbar_hover_bg
        };
        ui.painter().rect_filled(rect, CornerRadius::same(5), fill);
    }

    let label_col = if danger {
        palette.danger
    } else {
        palette.text_primary
    };
    ui.painter().text(
        Pos2::new(rect.min.x + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        label_col,
    );
    ui.painter().text(
        Pos2::new(rect.max.x - 10.0, rect.center().y),
        Align2::RIGHT_CENTER,
        shortcut,
        FontId::monospace(11.0),
        palette.text_muted,
    );
    resp
}
