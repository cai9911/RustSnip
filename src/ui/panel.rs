use crate::capture::HistoryEntry;
use crate::config::{AppConfig, ImageFormatPref, ThemeMode};
use crate::ui::icons::{paint_brand_logo, paint_icon, ToolIcon};
use crate::ui::rgba_to_color_image;
use crate::ui::theme::{apply_theme, ThemePalette};
use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, Vec2, ViewportBuilder, ViewportId,
};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelTab {
    Overview,
    History,
    Settings,
}

pub enum PanelAction {
    None,
    ClosePanel,
    StartSnip,
    PinClipboard,
    ToggleHidePins,
    DisableAllClickThrough,
    CloseAllPins,
    Quit,
    HistoryPin(usize),
    HistoryCopy(usize),
    HistorySave(usize),
    HistoryEdit(usize),
    ToggleAutoStart(bool),
    ChangeTheme(ThemeMode),
    ConfigSaved,
}

pub struct MainPanel {
    pub tab: PanelTab,
    thumb_cache: HashMap<u64, TextureHandle>,
    pub request_focus: bool,
}

impl Default for MainPanel {
    fn default() -> Self {
        Self {
            tab: PanelTab::Overview,
            thumb_cache: HashMap::new(),
            request_focus: false,
        }
    }
}

impl MainPanel {
    pub fn viewport_id() -> ViewportId {
        ViewportId::from_hash_of("rustsnip_main_panel")
    }

    /// Free all GPU thumbnail textures (e.g. when hiding panel to tray or leaving History tab).
    pub fn clear_thumb_cache(&mut self) {
        if !self.thumb_cache.is_empty() {
            self.thumb_cache.clear();
            self.thumb_cache.shrink_to_fit();
        }
    }

    pub fn show(
        &mut self,
        root_ctx: &egui::Context,
        config: &mut AppConfig,
        history: &[HistoryEntry],
        hotkey_status: &str,
        tray_status: &str,
        pin_count: usize,
        pins_hidden: bool,
        last_status: &str,
    ) -> PanelAction {
        let mut action = PanelAction::None;
        let palette = ThemePalette::from_mode(config.theme);

        let builder = ViewportBuilder::default()
            .with_title("RustSnip — 截图与贴图工具")
            .with_inner_size(Vec2::new(760.0, 560.0))
            .with_min_inner_size(Vec2::new(640.0, 460.0));

        root_ctx.show_viewport_immediate(Self::viewport_id(), builder, |ctx, _class| {
            apply_theme(ctx, config.theme);

            if self.request_focus {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.request_focus = false;
            }
            if ctx.input(|i| i.viewport().close_requested()) {
                action = PanelAction::ClosePanel;
                return;
            }

            // Top Header + Segmented Navigation
            egui::TopBottomPanel::top("panel_header")
                .frame(
                    egui::Frame::new()
                        .fill(palette.header_bg)
                        .stroke(Stroke::new(1.0_f32, palette.hairline))
                        .inner_margin(egui::Margin::symmetric(18, 13)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        // Brand emblem
                        let (logo_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                        paint_brand_logo(ui.painter(), logo_rect);
                        ui.add_space(6.0);

                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("RustSnip")
                                        .size(18.0)
                                        .strong()
                                        .color(palette.text_primary),
                                );
                                // Version pill
                                egui::Frame::new()
                                    .fill(palette.accent_soft)
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(egui::Margin::symmetric(7, 1))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                                                .size(10.5)
                                                .strong()
                                                .color(palette.accent),
                                        );
                                    });
                            });
                            ui.label(
                                RichText::new("灵感源自 Snipaste · 跨平台截图、标注与贴图")
                                    .size(11.5)
                                    .color(palette.text_muted),
                            );
                        });

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;

                            // Quit button
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("退出").size(12.5).color(palette.danger),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::new(1.0_f32, palette.card_border))
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(Vec2::new(54.0, 28.0)),
                                )
                                .clicked()
                            {
                                action = PanelAction::Quit;
                            }

                            // Minimize to tray button
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("隐藏到托盘")
                                            .size(12.5)
                                            .color(palette.text_secondary),
                                    )
                                    .fill(palette.button_subtle_bg)
                                    .stroke(Stroke::new(1.0_f32, palette.card_border))
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(Vec2::new(82.0, 28.0)),
                                )
                                .clicked()
                            {
                                action = PanelAction::ClosePanel;
                            }

                            // One-click Light / Dark Theme toggle pill
                            if theme_toggle_pill(ui, &palette, config.theme).clicked() {
                                let next = config.theme.toggle();
                                config.theme = next;
                                action = PanelAction::ChangeTheme(next);
                            }
                        });
                    });

                    ui.add_space(12.0);

                    // Clean segmented tab bar
                    egui::Frame::new()
                        .fill(palette.tab_bg)
                        .stroke(Stroke::new(1.0_f32, palette.card_border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                segmented_tab(
                                    ui,
                                    &palette,
                                    &mut self.tab,
                                    PanelTab::Overview,
                                    "概览与快捷键",
                                );
                                segmented_tab(
                                    ui,
                                    &palette,
                                    &mut self.tab,
                                    PanelTab::History,
                                    &format!("截图历史 ({})", history.len()),
                                );
                                segmented_tab(
                                    ui,
                                    &palette,
                                    &mut self.tab,
                                    PanelTab::Settings,
                                    "偏好设置",
                                );
                            });
                        });
                });

            // Bottom Status Bar
            egui::TopBottomPanel::bottom("panel_status")
                .frame(
                    egui::Frame::new()
                        .fill(palette.status_bg)
                        .stroke(Stroke::new(1.0_f32, palette.hairline))
                        .inner_margin(egui::Margin::symmetric(16, 7)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        // Live green status indicator dot
                        let (dot_r, _) =
                            ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(dot_r.center(), 3.8, palette.success);
                        ui.label(
                            RichText::new(tray_status)
                                .size(11.5)
                                .color(palette.success),
                        );
                        ui.label(RichText::new("·").color(palette.text_muted));
                        ui.label(
                            RichText::new(hotkey_status)
                                .size(11.5)
                                .color(palette.text_muted),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !last_status.is_empty() {
                                ui.label(
                                    RichText::new(last_status)
                                        .size(11.5)
                                        .color(palette.accent),
                                );
                            }
                        });
                    });
                });

            // Central Workspace
            if self.tab != PanelTab::History {
                self.clear_thumb_cache();
            }
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(palette.window_bg)
                        .inner_margin(egui::Margin::same(18)),
                )
                .show(ctx, |ui| match self.tab {
                    PanelTab::Overview => {
                        if let Some(a) = self.ui_overview(ui, &palette, pin_count, pins_hidden) {
                            action = a;
                        }
                    }
                    PanelTab::History => {
                        if let Some(a) = self.ui_history(ctx, ui, &palette, history) {
                            action = a;
                        }
                    }
                    PanelTab::Settings => {
                        if let Some(a) = self.ui_settings(ui, &palette, config) {
                            action = a;
                        }
                    }
                });
        });

        action
    }

    fn ui_overview(
        &self,
        ui: &mut Ui,
        palette: &ThemePalette,
        pin_count: usize,
        pins_hidden: bool,
    ) -> Option<PanelAction> {
        let mut action = None;

        // Top Hero Row: 2 Primary Action Cards + Active Pin Control Card
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;

            if hero_action_button(
                ui,
                ToolIcon::Snip,
                "立即截屏",
                "F1",
                "自动探测窗口 · 标注 · 取色",
                palette.accent,
                Vec2::new(208.0, 68.0),
            )
            .clicked()
            {
                action = Some(PanelAction::StartSnip);
            }

            if hero_action_button(
                ui,
                ToolIcon::Pin,
                "贴图剪贴板",
                "F3",
                "图片 · 文本 · 颜色值置顶",
                palette.accent_secondary,
                Vec2::new(208.0, 68.0),
            )
            .clicked()
            {
                action = Some(PanelAction::PinClipboard);
            }

            // Active Pins quick control card
            egui::Frame::new()
                .fill(palette.card_bg)
                .stroke(Stroke::new(1.0_f32, palette.card_border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_min_height(50.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("桌面贴图")
                                    .size(12.0)
                                    .strong()
                                    .color(palette.text_secondary),
                            );
                            egui::Frame::new()
                                .fill(if pin_count > 0 {
                                    palette.accent_soft
                                } else {
                                    palette.kbd_bg
                                })
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(egui::Margin::symmetric(6, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(format!("{pin_count} 个"))
                                            .size(11.0)
                                            .strong()
                                            .color(if pin_count > 0 {
                                                palette.accent
                                            } else {
                                                palette.text_muted
                                            }),
                                    );
                                });
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let toggle_lbl = if pins_hidden { "显示全部" } else { "隐藏全部" };
                            if ui
                                .add_enabled(pin_count > 0, egui::Button::new(toggle_lbl).small())
                                .clicked()
                            {
                                action = Some(PanelAction::ToggleHidePins);
                            }
                            if ui
                                .add_enabled(pin_count > 0, egui::Button::new("取消穿透").small())
                                .on_hover_text("全局快捷键: Ctrl+Shift+F4")
                                .clicked()
                            {
                                action = Some(PanelAction::DisableAllClickThrough);
                            }
                            if ui
                                .add_enabled(pin_count > 0, egui::Button::new("清空").small())
                                .clicked()
                            {
                                action = Some(PanelAction::CloseAllPins);
                            }
                        });
                    });
                });
        });

        ui.add_space(16.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            shortcut_card(
                ui,
                palette,
                ToolIcon::Snip,
                "截图模式快捷键（按 F1 进入）",
                &[
                    ("单击窗口 / 滚轮", "单击窗口直接选定整窗；悬停时滚动滚轮切入子元素或显示器"),
                    ("方向键 ←↑→↓", "框选前 1px 精确移动光标；框选后 1px 微调选区位置"),
                    ("Shift / Ctrl + 方向键", "1px 精确调整选区右下角 / 左上角边界"),
                    ("C / Tab", "复制光标处色值 (HEX/RGB)，按 Tab 切换格式"),
                    (", / .", "回放上一条 / 下一条历史截图（含当时的选区与全部标注）"),
                    ("Enter / 双击 / Ctrl+C", "复制截图到剪贴板并退出"),
                    ("F3 / Ctrl+T", "直接将当前选区（或悬停窗口）置顶贴图"),
                    ("Ctrl+S / Ctrl+Shift+S", "弹出另存为窗口 / 快速保存到默认目录"),
                    ("右键 / Esc", "逐级退出工具 / 重置选区 / 取消截屏"),
                ],
            );

            ui.add_space(12.0);

            shortcut_card(
                ui,
                palette,
                ToolIcon::Pencil,
                "标注工具快捷键",
                &[
                    ("1 ~ 8", "矩形 / 椭圆 / 直线 / 箭头 / 画笔 / 马克笔 / 马赛克 / 高斯模糊"),
                    ("9 / 0 / V / E", "文字标注 / 序号徽章 / 移动标注 / 橡皮擦"),
                    ("Shift + 拖动", "强制正圆 / 正方形 / 45° 直线与箭头"),
                    ("Ctrl+Z / Ctrl+Y", "多步撤销 / 重做；选中标注后按 Delete 删除"),
                ],
            );

            ui.add_space(12.0);

            shortcut_card(
                ui,
                palette,
                ToolIcon::Pin,
                "贴图窗口快捷键（按 F3 贴图）",
                &[
                    ("滚轮 / + - / 0", "缩放贴图大小 (15%~500%) / 重置 100%"),
                    ("Ctrl + 滚轮", "实时调节贴图透明度 (15%~100%)"),
                    ("1 / 2 / 3 / 4", "逆时针旋转 90° / 顺时针旋转 90° / 水平翻转 / 垂直翻转"),
                    ("Space", "开启或应用贴图内直接标注"),
                    ("Shift + 双击", "切换紧凑缩略图模式"),
                    ("F4 / Ctrl+Shift+F4", "开启鼠标穿透 / 全局取消所有贴图穿透"),
                    ("双击 / Esc / Shift+F3", "关闭当前贴图 / 全局隐藏或恢复所有贴图"),
                ],
            );
        });

        action
    }

    fn ui_history(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        palette: &ThemePalette,
        history: &[HistoryEntry],
    ) -> Option<PanelAction> {
        let mut action = None;
        if history.is_empty() {
            egui::Frame::new()
                .fill(palette.card_bg)
                .stroke(Stroke::new(1.0_f32, palette.card_border))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::same(36))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        let (icon_r, _) =
                            ui.allocate_exact_size(Vec2::splat(42.0), Sense::hover());
                        paint_icon(ui.painter(), icon_r, ToolIcon::Snip, palette.text_muted);
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("暂无截图历史")
                                .size(16.0)
                                .strong()
                                .color(palette.text_primary),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("按 F1 完成截屏后，记录会保留在这里，也可在截屏时按 , / . 随时回放")
                                .size(12.5)
                                .color(palette.text_muted),
                        );
                        ui.add_space(14.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("立即开始第一次截屏 (F1)")
                                        .color(Color32::WHITE)
                                        .strong(),
                                )
                                .fill(palette.accent)
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(180.0, 34.0)),
                            )
                            .clicked()
                        {
                            action = Some(PanelAction::StartSnip);
                        }
                    });
                });
            return action;
        }

        // Prune GPU textures for evicted history entries
        self.thumb_cache
            .retain(|id, _| history.iter().any(|e| e.id == *id));

        egui::ScrollArea::vertical().show(ui, |ui| {
            for (idx, entry) in history.iter().enumerate().rev() {
                let tex = self.thumb_cache.entry(entry.id).or_insert_with(|| {
                    let img = entry
                        .decode_thumbnail()
                        .unwrap_or_else(|| image::RgbaImage::new(1, 1));
                    let ci = rgba_to_color_image(&img);
                    ctx.load_texture(format!("hist_thumb_{}", entry.id), ci, TextureOptions::LINEAR)
                });

                egui::Frame::new()
                    .fill(palette.card_bg)
                    .stroke(Stroke::new(1.0_f32, palette.card_border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            // Framed thumbnail preview
                            egui::Frame::new()
                                .fill(palette.window_bg)
                                .stroke(Stroke::new(1.0_f32, palette.card_border))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::same(3))
                                .show(ui, |ui| {
                                    let sz = tex.size_vec2();
                                    let scale = (116.0 / sz.x.max(1.0))
                                        .min(72.0 / sz.y.max(1.0))
                                        .min(1.0);
                                    ui.image((tex.id(), sz * scale));
                                });

                            ui.add_space(12.0);
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    pill_badge(
                                        ui,
                                        palette,
                                        &format!("{} × {} px", entry.selection.width, entry.selection.height),
                                        true,
                                    );
                                    pill_badge(
                                        ui,
                                        palette,
                                        &format!("{} 处标注", entry.annotations.len()),
                                        false,
                                    );
                                    ui.label(
                                        RichText::new(
                                            entry.timestamp.format("%Y-%m-%d %H:%M:%S").to_string(),
                                        )
                                        .size(11.5)
                                        .color(palette.text_muted),
                                    );
                                });
                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if small_icon_action(ui, palette, ToolIcon::Pin, "贴图", true)
                                        .clicked()
                                    {
                                        action = Some(PanelAction::HistoryPin(idx));
                                    }
                                    if small_icon_action(ui, palette, ToolIcon::Copy, "复制", false)
                                        .clicked()
                                    {
                                        action = Some(PanelAction::HistoryCopy(idx));
                                    }
                                    if small_icon_action(ui, palette, ToolIcon::Save, "保存", false)
                                        .clicked()
                                    {
                                        action = Some(PanelAction::HistorySave(idx));
                                    }
                                    if small_icon_action(ui, palette, ToolIcon::Pencil, "重新标注", false)
                                        .clicked()
                                    {
                                        action = Some(PanelAction::HistoryEdit(idx));
                                    }
                                });
                            });
                        });
                    });
                ui.add_space(8.0);
            }
        });

        action
    }

    fn ui_settings(
        &self,
        ui: &mut Ui,
        palette: &ThemePalette,
        config: &mut AppConfig,
    ) -> Option<PanelAction> {
        let mut action = None;

        egui::ScrollArea::vertical().show(ui, |ui| {
            // Card 1: Appearance & Startup
            settings_section(ui, palette, "外观与启动", |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("界面主题:")
                            .size(13.0)
                            .color(palette.text_secondary),
                    );
                    ui.add_space(12.0);
                    if theme_choice_card(
                        ui,
                        palette,
                        ThemeMode::Light,
                        config.theme == ThemeMode::Light,
                    )
                    .clicked()
                    {
                        config.theme = ThemeMode::Light;
                        action = Some(PanelAction::ChangeTheme(ThemeMode::Light));
                    }
                    ui.add_space(8.0);
                    if theme_choice_card(
                        ui,
                        palette,
                        ThemeMode::Dark,
                        config.theme == ThemeMode::Dark,
                    )
                    .clicked()
                    {
                        config.theme = ThemeMode::Dark;
                        action = Some(PanelAction::ChangeTheme(ThemeMode::Dark));
                    }
                });

                ui.add_space(10.0);
                let resp = ui.checkbox(
                    &mut config.launch_at_startup,
                    "开机自动启动（随系统启动并静默驻留托盘）",
                );
                if resp.changed() {
                    action = Some(PanelAction::ToggleAutoStart(config.launch_at_startup));
                }
                ui.checkbox(
                    &mut config.show_panel_on_startup,
                    "手动打开程序时显示主面板",
                );
            });

            ui.add_space(10.0);

            // Card 2: Capture & Color Picker
            settings_section(ui, palette, "截屏与取色器", |ui| {
                egui::Grid::new("settings_capture_grid")
                    .num_columns(2)
                    .spacing([20.0, 10.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("窗口自动探测").color(palette.text_secondary));
                        ui.checkbox(
                            &mut config.auto_detect_windows,
                            "截屏时自动高亮识别桌面窗口与 UI 元素",
                        );
                        ui.end_row();

                        ui.label(RichText::new("放大镜与取色器").color(palette.text_secondary));
                        ui.checkbox(
                            &mut config.show_magnifier,
                            "显示 15×15 像素放大镜与实时色值",
                        );
                        ui.end_row();

                        ui.label(RichText::new("取色默认格式").color(palette.text_secondary));
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut config.color_hex_default, true, "HEX (#RRGGBB)");
                            ui.radio_value(&mut config.color_hex_default, false, "RGB (R,G,B)");
                            ui.checkbox(&mut config.copy_color_uppercase, "HEX 大写");
                        });
                        ui.end_row();
                    });
            });

            ui.add_space(10.0);

            // Card 3: Save & History
            settings_section(ui, palette, "保存与历史记录", |ui| {
                egui::Grid::new("settings_save_grid")
                    .num_columns(2)
                    .spacing([20.0, 10.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("默认保存目录").color(palette.text_secondary));
                        ui.horizontal(|ui| {
                            let mut dir_str = config.default_save_dir.display().to_string();
                            if ui
                                .add(egui::TextEdit::singleline(&mut dir_str).desired_width(290.0))
                                .changed()
                            {
                                config.default_save_dir = dir_str.into();
                            }
                            if ui.button("选择文件夹...").clicked() {
                                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                    config.default_save_dir = folder;
                                }
                            }
                        });
                        ui.end_row();

                        ui.label(RichText::new("默认保存格式").color(palette.text_secondary));
                        egui::ComboBox::from_id_salt("fmt_combo")
                            .selected_text(config.default_format.label())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut config.default_format,
                                    ImageFormatPref::Png,
                                    ImageFormatPref::Png.label(),
                                );
                                ui.selectable_value(
                                    &mut config.default_format,
                                    ImageFormatPref::Jpeg,
                                    ImageFormatPref::Jpeg.label(),
                                );
                                ui.selectable_value(
                                    &mut config.default_format,
                                    ImageFormatPref::Bmp,
                                    ImageFormatPref::Bmp.label(),
                                );
                            });
                        ui.end_row();

                        ui.label(RichText::new("JPEG 压缩质量").color(palette.text_secondary));
                        ui.add(egui::Slider::new(&mut config.jpeg_quality, 50..=100).suffix("%"));
                        ui.end_row();

                        ui.label(RichText::new("最大历史条数").color(palette.text_secondary));
                        ui.add(egui::Slider::new(&mut config.max_history, 5..=50));
                        ui.end_row();
                    });
            });

            ui.add_space(10.0);

            // Card 4: Annotation & Pin defaults
            settings_section(ui, palette, "标注与贴图默认项", |ui| {
                egui::Grid::new("settings_ann_grid")
                    .num_columns(2)
                    .spacing([20.0, 10.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("默认标注线宽").color(palette.text_secondary));
                        ui.add(
                            egui::Slider::new(&mut config.default_stroke_width, 1.0..=14.0)
                                .suffix("px"),
                        );
                        ui.end_row();

                        ui.label(RichText::new("默认文字字号").color(palette.text_secondary));
                        ui.add(
                            egui::Slider::new(&mut config.default_font_size, 12.0..=48.0)
                                .suffix("px"),
                        );
                        ui.end_row();

                        ui.label(RichText::new("马赛克默认粒度").color(palette.text_secondary));
                        ui.add(
                            egui::Slider::new(&mut config.default_mosaic_block, 4..=32)
                                .suffix("px"),
                        );
                        ui.end_row();

                        ui.label(RichText::new("高斯模糊强度").color(palette.text_secondary));
                        ui.add(egui::Slider::new(&mut config.default_blur_radius, 3..=24));
                        ui.end_row();

                        ui.label(RichText::new("贴图默认透明度").color(palette.text_secondary));
                        ui.add(egui::Slider::new(&mut config.pin_default_opacity, 0.2..=1.0));
                        ui.end_row();
                    });
            });

            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("保存配置").strong().color(Color32::WHITE))
                            .fill(palette.accent)
                            .corner_radius(CornerRadius::same(7))
                            .min_size(Vec2::new(112.0, 34.0)),
                    )
                    .clicked()
                {
                    config.save();
                    action = Some(PanelAction::ConfigSaved);
                }
                ui.add_space(6.0);
                if ui
                    .add(
                        egui::Button::new("恢复默认配置")
                            .corner_radius(CornerRadius::same(7))
                            .min_size(Vec2::new(110.0, 34.0)),
                    )
                    .clicked()
                {
                    *config = AppConfig::default();
                    config.save();
                    action = Some(PanelAction::ConfigSaved);
                }
            });
        });

        action
    }
}

fn theme_toggle_pill(ui: &mut Ui, palette: &ThemePalette, mode: ThemeMode) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(76.0, 28.0), Sense::click());
    let bg = if resp.hovered() {
        palette.accent_soft
    } else {
        palette.button_subtle_bg
    };
    let border = if resp.hovered() {
        palette.accent
    } else {
        palette.card_border
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let (icon, label, icon_col) = match mode {
        ThemeMode::Light => (ToolIcon::Sun, "亮色", Color32::from_rgb(217, 119, 6)),
        ThemeMode::Dark => (ToolIcon::Moon, "暗色", Color32::from_rgb(129, 140, 248)),
    };

    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.min.x + 17.0, rect.center().y),
        Vec2::splat(15.0),
    );
    paint_icon(ui.painter(), icon_rect, icon, icon_col);
    ui.painter().text(
        Pos2::new(rect.min.x + 31.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        palette.text_primary,
    );

    resp.on_hover_text("一键切换亮色 / 暗色主题")
}

fn segmented_tab(
    ui: &mut Ui,
    palette: &ThemePalette,
    current: &mut PanelTab,
    target: PanelTab,
    label: &str,
) {
    let active = *current == target;
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        FontId::proportional(13.0),
        if active {
            palette.tab_active_text
        } else {
            palette.text_secondary
        },
    );
    let size = Vec2::new(galley.size().x + 26.0, 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());

    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), palette.tab_active_bg);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, palette.card_border),
            StrokeKind::Inside,
        );
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), palette.toolbar_hover_bg);
    }

    let text_pos = Pos2::new(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, palette.text_primary);

    if resp.clicked() {
        *current = target;
    }
}

fn hero_action_button(
    ui: &mut Ui,
    icon: ToolIcon,
    title: &str,
    hotkey: &str,
    subtitle: &str,
    bg_color: Color32,
    size: Vec2,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        Color32::from_rgb(
            bg_color.r().saturating_sub(18),
            bg_color.g().saturating_sub(18),
            bg_color.b().saturating_sub(18),
        )
    } else if resp.hovered() {
        Color32::from_rgb(
            bg_color.r().saturating_add(14),
            bg_color.g().saturating_add(14),
            bg_color.b().saturating_add(14),
        )
    } else {
        bg_color
    };

    ui.painter().rect_filled(rect, CornerRadius::same(10), fill);

    // Translucent icon circle on left
    let badge_center = Pos2::new(rect.min.x + 28.0, rect.center().y);
    ui.painter().circle_filled(
        badge_center,
        16.0,
        Color32::from_rgba_unmultiplied(255, 255, 255, 38),
    );
    paint_icon(
        ui.painter(),
        Rect::from_center_size(badge_center, Vec2::splat(18.0)),
        icon,
        Color32::WHITE,
    );

    // Title + hotkey badge + subtitle
    let text_x = rect.min.x + 54.0;
    ui.painter().text(
        Pos2::new(text_x, rect.min.y + 16.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(15.0),
        Color32::WHITE,
    );

    let hk_rect = Rect::from_min_size(
        Pos2::new(rect.max.x - 36.0, rect.min.y + 13.0),
        Vec2::new(26.0, 19.0),
    );
    ui.painter().rect_filled(
        hk_rect,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(255, 255, 255, 48),
    );
    ui.painter().text(
        hk_rect.center(),
        Align2::CENTER_CENTER,
        hotkey,
        FontId::monospace(11.0),
        Color32::WHITE,
    );

    ui.painter().text(
        Pos2::new(text_x, rect.min.y + 39.0),
        Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(11.0),
        Color32::from_rgba_unmultiplied(255, 255, 255, 210),
    );

    resp
}

fn shortcut_card(
    ui: &mut Ui,
    palette: &ThemePalette,
    icon: ToolIcon,
    title: &str,
    rows: &[(&str, &str)],
) {
    egui::Frame::new()
        .fill(palette.card_bg)
        .stroke(Stroke::new(1.0_f32, palette.card_border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(ui.painter(), ir, icon, palette.accent);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(title)
                        .size(13.5)
                        .strong()
                        .color(palette.text_primary),
                );
            });
            ui.add_space(10.0);
            egui::Grid::new(title)
                .num_columns(2)
                .spacing([18.0, 8.0])
                .show(ui, |ui| {
                    for (k, desc) in rows {
                        kbd_pill(ui, palette, k);
                        ui.label(
                            RichText::new(*desc)
                                .size(12.5)
                                .color(palette.text_secondary),
                        );
                        ui.end_row();
                    }
                });
        });
}

fn kbd_pill(ui: &mut Ui, palette: &ThemePalette, key: &str) {
    egui::Frame::new()
        .fill(palette.kbd_bg)
        .stroke(Stroke::new(1.0_f32, palette.kbd_border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(key)
                    .monospace()
                    .size(11.5)
                    .strong()
                    .color(palette.kbd_text),
            );
        });
}

fn pill_badge(ui: &mut Ui, palette: &ThemePalette, text: &str, accent: bool) {
    egui::Frame::new()
        .fill(if accent {
            palette.accent_soft
        } else {
            palette.kbd_bg
        })
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size(11.5)
                    .strong()
                    .color(if accent {
                        palette.accent
                    } else {
                        palette.text_secondary
                    }),
            );
        });
}

fn small_icon_action(
    ui: &mut Ui,
    palette: &ThemePalette,
    icon: ToolIcon,
    label: &str,
    primary: bool,
) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        FontId::proportional(12.0),
        if primary {
            Color32::WHITE
        } else {
            palette.text_primary
        },
    );
    let size = Vec2::new(galley.size().x + 30.0, 26.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let bg = if primary {
        if resp.hovered() {
            Color32::from_rgb(
                palette.accent.r().saturating_add(14),
                palette.accent.g().saturating_add(14),
                palette.accent.b().saturating_add(14),
            )
        } else {
            palette.accent
        }
    } else if resp.hovered() {
        palette.accent_soft
    } else {
        palette.button_subtle_bg
    };

    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    if !primary {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, if resp.hovered() { palette.accent } else { palette.card_border }),
            StrokeKind::Inside,
        );
    }

    let fg = if primary {
        Color32::WHITE
    } else {
        palette.text_primary
    };
    paint_icon(
        ui.painter(),
        Rect::from_center_size(Pos2::new(rect.min.x + 14.0, rect.center().y), Vec2::splat(13.0)),
        icon,
        fg,
    );
    ui.painter().galley(
        Pos2::new(rect.min.x + 24.0, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );

    resp
}

fn settings_section(
    ui: &mut Ui,
    palette: &ThemePalette,
    title: &str,
    add_contents: impl FnOnce(&mut Ui),
) {
    egui::Frame::new()
        .fill(palette.card_bg)
        .stroke(Stroke::new(1.0_f32, palette.card_border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(title)
                    .size(13.5)
                    .strong()
                    .color(palette.accent),
            );
            ui.add_space(8.0);
            add_contents(ui);
        });
}

fn theme_choice_card(
    ui: &mut Ui,
    palette: &ThemePalette,
    mode: ThemeMode,
    selected: bool,
) -> egui::Response {
    let preview = ThemePalette::from_mode(mode);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(152.0, 56.0), Sense::click());

    let border_col = if selected {
        palette.accent
    } else if resp.hovered() {
        palette.text_muted
    } else {
        palette.card_border
    };
    let border_w = if selected { 2.0_f32 } else { 1.0_f32 };

    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), preview.window_bg);
    // Mini header strip inside preview card
    let header_r = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 16.0));
    ui.painter()
        .rect_filled(header_r, CornerRadius::same(8), preview.header_bg);
    // Mini accent pill dot
    ui.painter().circle_filled(
        Pos2::new(rect.min.x + 12.0, rect.min.y + 8.0),
        3.5,
        preview.accent,
    );
    ui.painter().rect_filled(
        Rect::from_min_size(Pos2::new(rect.min.x + 22.0, rect.min.y + 6.0), Vec2::new(42.0, 4.0)),
        CornerRadius::same(2),
        preview.card_border,
    );

    let icon = match mode {
        ThemeMode::Light => ToolIcon::Sun,
        ThemeMode::Dark => ToolIcon::Moon,
    };
    let icon_col = match mode {
        ThemeMode::Light => Color32::from_rgb(217, 119, 6),
        ThemeMode::Dark => Color32::from_rgb(129, 140, 248),
    };
    paint_icon(
        ui.painter(),
        Rect::from_center_size(Pos2::new(rect.min.x + 22.0, rect.min.y + 36.0), Vec2::splat(16.0)),
        icon,
        icon_col,
    );
    ui.painter().text(
        Pos2::new(rect.min.x + 38.0, rect.min.y + 36.0),
        Align2::LEFT_CENTER,
        mode.label(),
        FontId::proportional(13.0),
        preview.text_primary,
    );

    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(border_w, border_col),
        StrokeKind::Inside,
    );

    resp
}
