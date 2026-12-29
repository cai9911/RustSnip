use crate::annotation::{Annotation, AnnotationStack};
use crate::capture::{HistoryEntry, HistoryStore, PhysRect, ScreenCapture};
use crate::clipboard::{self, ClipboardContent};
use crate::config::AppConfig;
use crate::platform;
use crate::render::{
    composite_annotations_owned, render_color_pin_card, render_text_pin_card, save_image_to_path,
};
use crate::tray_hotkeys::{AppCommand, TrayAndHotkeys};
use crate::ui::configure_fonts_and_style;
use crate::ui::overlay::{OverlayOutcome, SnipOverlay};
use crate::ui::panel::{MainPanel, PanelAction};
use crate::ui::pin::{PinAction, PinWindow};
use crate::ui::theme::apply_theme;
use ab_glyph::FontRef;
use chrono::Local;
use egui::{Pos2, ViewportCommand};
use image::RgbaImage;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct RustSnipApp {
    config: AppConfig,
    command_queue: Arc<Mutex<VecDeque<AppCommand>>>,
    tray_hotkeys: TrayAndHotkeys,
    /// Zero-copy view into the read-only memory-mapped system CJK font (shared with egui).
    export_font: Option<FontRef<'static>>,

    show_panel: bool,
    panel: MainPanel,
    overlay: Option<SnipOverlay>,
    pending_snip_at: Option<Instant>,
    /// Deferred native save dialog so fullscreen overlay finishes closing first (prevents black screen covering dialog).
    pending_save: Option<(RgbaImage, bool, Instant)>,

    pins: Vec<PinWindow>,
    pins_hidden: bool,
    next_pin_id: u64,

    history_store: HistoryStore,
    history: Vec<HistoryEntry>,
    next_history_id: u64,

    /// Extra root-viewport frames requested after closing a viewport so eframe drops GL surfaces
    /// and flushes freed textures immediately instead of holding them until the next user event.
    gc_frames_remaining: u8,
    trim_after_gc: bool,

    last_status: String,
    should_quit: bool,
}

impl RustSnipApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut config = AppConfig::load();
        config.launch_at_startup = platform::is_auto_start_enabled();
        let cjk_slice = platform::load_system_cjk_font_static();
        configure_fonts_and_style(&cc.egui_ctx, cjk_slice, config.theme);
        let export_font = cjk_slice.and_then(|s| FontRef::try_from_slice(s).ok());

        let command_queue = Arc::new(Mutex::new(VecDeque::new()));
        let tray_hotkeys = TrayAndHotkeys::init(cc.egui_ctx.clone(), command_queue.clone());
        let launched_minimized = std::env::args().any(|a| a == "--minimized" || a == "--silent");
        let show_panel = config.show_panel_on_startup && !launched_minimized;

        if !show_panel {
            cc.egui_ctx.request_repaint_after(Duration::from_millis(80));
        }

        Self {
            config,
            command_queue,
            tray_hotkeys,
            export_font,
            show_panel,
            panel: MainPanel::default(),
            overlay: None,
            pending_snip_at: None,
            pending_save: None,
            pins: Vec::new(),
            pins_hidden: false,
            next_pin_id: 1,
            history_store: HistoryStore::new(),
            history: Vec::new(),
            next_history_id: 1,
            gc_frames_remaining: if show_panel { 0 } else { 2 },
            trim_after_gc: !show_panel,
            last_status: "就绪 — 按 F1 截屏 / F3 贴图".to_owned(),
            should_quit: false,
        }
    }

    /// Trigger follow-up frames on the root daemon viewport so `eframe` executes
    /// `remove_viewports_not_in` (destroying closed GL surfaces) and frees OpenGL textures,
    /// followed by OS heap compaction & working-set trim.
    fn schedule_viewport_gc(&mut self, ctx: &egui::Context) {
        self.gc_frames_remaining = self.gc_frames_remaining.max(3);
        self.trim_after_gc = true;
        ctx.request_repaint_after(Duration::from_millis(25));
    }

    fn close_panel(&mut self, ctx: &egui::Context) {
        if self.show_panel {
            self.show_panel = false;
            self.panel.clear_thumb_cache();
            self.schedule_viewport_gc(ctx);
        }
    }

    fn start_snip(&mut self) {
        if self.overlay.is_some() {
            return;
        }
        match platform::capture_virtual_screen(self.config.auto_detect_windows) {
            Ok(capture) => {
                self.overlay = Some(SnipOverlay::new(capture, &self.config));
                self.last_status = "正在截屏...".to_owned();
            }
            Err(e) => {
                self.last_status = format!("截屏失败: {e}");
            }
        }
    }

    fn start_snip_from_history(&mut self, idx: usize) {
        if let Some(entry) = self.history.get(idx) {
            if let Some(capture) = entry.load_capture() {
                let mut ov = SnipOverlay::new(capture, &self.config);
                ov.selection = Some(entry.selection);
                ov.stack = AnnotationStack::from_items(entry.annotations.clone());
                self.overlay = Some(ov);
            }
        }
    }

    fn pin_from_clipboard(&mut self, ctx: &egui::Context) {
        match clipboard::read_for_pin() {
            Ok(content) => {
                let img = match content {
                    ClipboardContent::Image(img) => img,
                    ClipboardContent::Color { hex, rgba } => {
                        render_color_pin_card(&hex, rgba, self.export_font.as_ref())
                    }
                    ClipboardContent::Text(text) => {
                        render_text_pin_card(&text, self.export_font.as_ref())
                    }
                };
                let (cx, cy) = platform::get_cursor_pos();
                let ppp = ctx.pixels_per_point().max(1.0);
                let pos = Pos2::new(
                    (cx as f32 / ppp - (img.width() as f32 / ppp) * 0.5).max(20.0),
                    (cy as f32 / ppp - (img.height() as f32 / ppp) * 0.5).max(20.0),
                );
                self.spawn_pin(img, pos);
                self.pins_hidden = false;
                self.last_status = "已将剪贴板内容贴图到桌面".to_owned();
            }
            Err(e) => {
                self.last_status = e;
            }
        }
    }

    fn spawn_pin(&mut self, img: RgbaImage, pos: Pos2) {
        let id = self.next_pin_id;
        self.next_pin_id += 1;
        self.pins.push(PinWindow::new(id, img, pos, &self.config));
    }

    fn export_selection(
        &self,
        capture: &ScreenCapture,
        selection: PhysRect,
        annotations: &[Annotation],
    ) -> Option<RgbaImage> {
        let cropped = capture.crop(selection)?;
        Some(composite_annotations_owned(
            cropped,
            [selection.x as f32, selection.y as f32],
            annotations,
            self.export_font.as_ref(),
        ))
    }

    fn record_history(
        &mut self,
        capture: ScreenCapture,
        selection: PhysRect,
        annotations: Vec<Annotation>,
        rendered: &RgbaImage,
    ) {
        let id = self.next_history_id;
        self.next_history_id += 1;
        let entry =
            self.history_store
                .create_entry(id, capture, selection, annotations, rendered);
        self.history.push(entry);
        while self.history.len() > self.config.max_history.max(1) {
            self.history.remove(0);
        }
    }

    fn save_image_interactive(&mut self, img: &RgbaImage, quick_save: bool) {
        let dir = self.config.ensure_save_dir();
        let ext = self.config.default_format.extension();
        let filename = format!("RustSnip_{}.{}", Local::now().format("%Y%m%d_%H%M%S"), ext);

        let path = if quick_save {
            Some(dir.join(filename))
        } else {
            rfd::FileDialog::new()
                .set_directory(&dir)
                .set_file_name(&filename)
                .add_filter("PNG 图像", &["png"])
                .add_filter("JPEG 图像", &["jpg", "jpeg"])
                .add_filter("BMP 图像", &["bmp"])
                .save_file()
        };

        if let Some(p) = path {
            match save_image_to_path(img, &p, self.config.default_format, self.config.jpeg_quality)
            {
                Ok(()) => {
                    self.last_status = format!("已保存到 {}", p.display());
                }
                Err(e) => {
                    self.last_status = format!("保存失败: {e}");
                }
            }
        }
    }

    fn finish_pin_selection(
        &mut self,
        ctx: &egui::Context,
        capture: ScreenCapture,
        selection: PhysRect,
        annotations: Vec<Annotation>,
    ) {
        if let Some(img) = self.export_selection(&capture, selection, &annotations) {
            let ppp = ctx.pixels_per_point().max(1.0);
            let pin_pos = Pos2::new(
                (capture.origin_x + selection.x) as f32 / ppp,
                (capture.origin_y + selection.y) as f32 / ppp,
            );
            self.record_history(capture, selection, annotations, &img);
            self.spawn_pin(img, pin_pos);
            self.pins_hidden = false;
            self.last_status = "已将截图贴图置顶到屏幕".to_owned();
        }
    }

    fn toggle_hide_pins(&mut self, ctx: &egui::Context) {
        self.pins_hidden = !self.pins_hidden;
        if self.pins_hidden {
            for p in &mut self.pins {
                p.release_texture();
            }
            self.schedule_viewport_gc(ctx);
            self.last_status = "已隐藏全部贴图 (Shift+F3 恢复)".to_owned();
        } else {
            self.last_status = "已恢复显示全部贴图".to_owned();
        }
    }

    fn close_all_pins(&mut self, ctx: &egui::Context) {
        if !self.pins.is_empty() {
            self.pins.clear();
            self.pins.shrink_to_fit();
            self.schedule_viewport_gc(ctx);
        }
        self.last_status = "已关闭所有贴图".to_owned();
    }

    fn process_commands(&mut self, ctx: &egui::Context) {
        let cmds: Vec<AppCommand> = if let Ok(mut q) = self.command_queue.lock() {
            q.drain(..).collect()
        } else {
            Vec::new()
        };

        for cmd in cmds {
            match cmd {
                AppCommand::StartSnip => self.start_snip(),
                AppCommand::PinClipboard => {
                    if let Some(mut overlay) = self.overlay.take() {
                        if let Some((capture, selection, annotations)) = overlay.take_pin_target() {
                            drop(overlay);
                            self.finish_pin_selection(ctx, capture, selection, annotations);
                            self.schedule_viewport_gc(ctx);
                        } else {
                            drop(overlay);
                            self.schedule_viewport_gc(ctx);
                            self.pin_from_clipboard(ctx);
                        }
                    } else {
                        self.pin_from_clipboard(ctx);
                    }
                }
                AppCommand::ToggleHideAllPins => self.toggle_hide_pins(ctx),
                AppCommand::DisableAllClickThrough => {
                    for p in &mut self.pins {
                        p.set_click_through(false);
                    }
                    self.last_status = "已取消所有贴图的鼠标穿透".to_owned();
                }
                AppCommand::CloseAllPins => self.close_all_pins(ctx),
                AppCommand::ShowMainPanel => {
                    self.show_panel = true;
                    self.panel.request_focus = true;
                }
                AppCommand::Quit => {
                    self.should_quit = true;
                }
            }
        }
    }
}

impl eframe::App for RustSnipApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Transparent root daemon host window
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_commands(ctx);

        if self.gc_frames_remaining > 0 {
            self.gc_frames_remaining -= 1;
            if self.gc_frames_remaining > 0 {
                ctx.request_repaint_after(Duration::from_millis(35));
            } else if self.trim_after_gc {
                self.trim_after_gc = false;
                if self.overlay.is_none() {
                    platform::trim_process_memory();
                }
            }
        }

        if let Some(target) = self.pending_snip_at {
            if Instant::now() >= target {
                self.pending_snip_at = None;
                self.start_snip();
            } else {
                ctx.request_repaint_after(Duration::from_millis(20));
            }
        }

        if let Some((img, quick_save, ready_at)) = self.pending_save.take() {
            if self.overlay.is_none() && Instant::now() >= ready_at {
                self.save_image_interactive(&img, quick_save);
                drop(img);
                self.schedule_viewport_gc(ctx);
            } else {
                self.pending_save = Some((img, quick_save, ready_at));
                ctx.request_repaint_after(Duration::from_millis(20));
            }
        }

        if self.should_quit {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        // 1. Snipping Overlay viewport
        if let Some(mut overlay) = self.overlay.take() {
            let outcome = overlay.show(ctx, &self.config, &self.history);
            match outcome {
                OverlayOutcome::None => {
                    self.overlay = Some(overlay);
                }
                OverlayOutcome::Cancel => {
                    drop(overlay);
                    self.schedule_viewport_gc(ctx);
                    self.last_status = "已取消截屏".to_owned();
                }
                OverlayOutcome::CopyColor(color_str) => {
                    drop(overlay);
                    self.schedule_viewport_gc(ctx);
                    match clipboard::copy_text(&color_str) {
                        Ok(()) => self.last_status = format!("已复制颜色 {color_str}"),
                        Err(e) => self.last_status = e,
                    }
                }
                OverlayOutcome::FinishCopy {
                    capture,
                    selection,
                    annotations,
                } => {
                    drop(overlay);
                    if let Some(img) = self.export_selection(&capture, selection, &annotations) {
                        self.record_history(capture, selection, annotations, &img);
                        match clipboard::copy_image(&img) {
                            Ok(()) => {
                                self.last_status = format!(
                                    "已复制 {}×{} 截图到剪贴板",
                                    img.width(),
                                    img.height()
                                );
                            }
                            Err(e) => self.last_status = e,
                        }
                    }
                    self.schedule_viewport_gc(ctx);
                }
                OverlayOutcome::FinishSave {
                    capture,
                    selection,
                    annotations,
                    quick_save,
                } => {
                    drop(overlay);
                    if let Some(img) = self.export_selection(&capture, selection, &annotations) {
                        self.record_history(capture, selection, annotations, &img);
                        if quick_save {
                            self.save_image_interactive(&img, true);
                        } else {
                            // Defer native file dialog until overlay viewport is fully closed and hidden
                            self.pending_save =
                                Some((img, false, Instant::now() + Duration::from_millis(60)));
                            ctx.request_repaint_after(Duration::from_millis(20));
                        }
                    }
                    self.schedule_viewport_gc(ctx);
                }
                OverlayOutcome::FinishPin {
                    capture,
                    selection,
                    annotations,
                } => {
                    drop(overlay);
                    self.finish_pin_selection(ctx, capture, selection, annotations);
                    self.schedule_viewport_gc(ctx);
                }
            }
        }

        // 2. Floating Pin viewports
        if !self.pins_hidden {
            let mut to_close = Vec::new();
            let mut to_save = Vec::new();
            for (idx, pin) in self.pins.iter_mut().enumerate() {
                match pin.show(ctx, &self.config, self.export_font.as_ref()) {
                    PinAction::None => {}
                    PinAction::Close => to_close.push(idx),
                    PinAction::CopyImage(img) => match clipboard::copy_image(&img) {
                        Ok(()) => self.last_status = "已复制贴图到剪贴板".to_owned(),
                        Err(e) => self.last_status = e,
                    },
                    PinAction::SaveImage(img) => to_save.push(img),
                }
            }
            if !to_close.is_empty() {
                for idx in to_close.into_iter().rev() {
                    self.pins.remove(idx);
                }
                self.schedule_viewport_gc(ctx);
            }
            if let Some(img) = to_save.into_iter().next() {
                self.pending_save =
                    Some((img, false, Instant::now() + Duration::from_millis(40)));
                ctx.request_repaint_after(Duration::from_millis(20));
            }
        }

        // 3. Main Control / Settings Panel viewport
        if self.show_panel {
            let panel_action = self.panel.show(
                ctx,
                &mut self.config,
                &self.history,
                &self.tray_hotkeys.hotkey_status,
                &self.tray_hotkeys.tray_status,
                self.pins.len(),
                self.pins_hidden,
                &self.last_status,
            );
            match panel_action {
                PanelAction::None => {}
                PanelAction::ClosePanel => self.close_panel(ctx),
                PanelAction::StartSnip => {
                    // Hide panel first and wait ~150ms so Windows removes it before BitBlt captures
                    self.close_panel(ctx);
                    self.pending_snip_at = Some(Instant::now() + Duration::from_millis(150));
                    ctx.request_repaint_after(Duration::from_millis(30));
                }
                PanelAction::PinClipboard => self.pin_from_clipboard(ctx),
                PanelAction::ToggleHidePins => self.toggle_hide_pins(ctx),
                PanelAction::DisableAllClickThrough => {
                    for p in &mut self.pins {
                        p.set_click_through(false);
                    }
                    self.last_status = "已取消所有贴图的鼠标穿透".to_owned();
                }
                PanelAction::CloseAllPins => self.close_all_pins(ctx),
                PanelAction::Quit => {
                    self.should_quit = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                PanelAction::HistoryPin(idx) => {
                    if let Some(entry) = self.history.get(idx) {
                        if let Some(capture) = entry.load_capture() {
                            if let Some(img) = self.export_selection(
                                &capture,
                                entry.selection,
                                &entry.annotations,
                            ) {
                                let ppp = ctx.pixels_per_point().max(1.0);
                                let pos = Pos2::new(
                                    (capture.origin_x + entry.selection.x) as f32 / ppp,
                                    (capture.origin_y + entry.selection.y) as f32 / ppp,
                                );
                                self.spawn_pin(img, pos);
                                self.pins_hidden = false;
                                self.last_status = "已从历史记录创建贴图".to_owned();
                            }
                        }
                    }
                }
                PanelAction::HistoryCopy(idx) => {
                    if let Some(entry) = self.history.get(idx) {
                        if let Some(capture) = entry.load_capture() {
                            if let Some(img) = self.export_selection(
                                &capture,
                                entry.selection,
                                &entry.annotations,
                            ) {
                                match clipboard::copy_image(&img) {
                                    Ok(()) => self.last_status = "已复制历史截图到剪贴板".to_owned(),
                                    Err(e) => self.last_status = e,
                                }
                            }
                        }
                    }
                }
                PanelAction::HistorySave(idx) => {
                    if let Some(entry) = self.history.get(idx) {
                        if let Some(capture) = entry.load_capture() {
                            if let Some(img) = self.export_selection(
                                &capture,
                                entry.selection,
                                &entry.annotations,
                            ) {
                                self.save_image_interactive(&img, false);
                            }
                        }
                    }
                }
                PanelAction::HistoryEdit(idx) => {
                    self.close_panel(ctx);
                    self.start_snip_from_history(idx);
                }
                PanelAction::ToggleAutoStart(enabled) => match platform::set_auto_start(enabled) {
                    Ok(()) => {
                        self.config.launch_at_startup = enabled;
                        self.config.save();
                        self.last_status = if enabled {
                            "已开启开机自动启动".to_owned()
                        } else {
                            "已关闭开机自动启动".to_owned()
                        };
                    }
                    Err(e) => {
                        self.config.launch_at_startup = platform::is_auto_start_enabled();
                        self.last_status = e;
                    }
                },
                PanelAction::ChangeTheme(mode) => {
                    self.config.theme = mode;
                    self.config.save();
                    apply_theme(ctx, mode);
                    self.last_status = format!("已切换为{}", mode.label());
                }
                PanelAction::ConfigSaved => {
                    apply_theme(ctx, self.config.theme);
                    while self.history.len() > self.config.max_history.max(1) {
                        self.history.remove(0);
                    }
                    if let Err(e) = platform::set_auto_start(self.config.launch_at_startup) {
                        self.config.launch_at_startup = platform::is_auto_start_enabled();
                        self.last_status = e;
                    } else {
                        self.last_status = "配置已保存".to_owned();
                    }
                }
            }
        }
    }
}
