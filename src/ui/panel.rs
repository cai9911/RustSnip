use crate::capture::HistoryEntry;
use crate::config::{AppConfig, ImageFormatPref};
use crate::ui::{rgba_to_color_image, ACCENT_CYAN};
use egui::{
    Color32, CornerRadius, RichText, Stroke, TextureHandle, TextureOptions, Vec2, ViewportBuilder,
    ViewportId,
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

        let builder = ViewportBuilder::default()
            .with_title("RustSnip — 截图与贴图工具")
            .with_inner_size(Vec2::new(720.0, 520.0))
            .with_min_inner_size(Vec2::new(600.0, 440.0));

        root_ctx.show_viewport_immediate(Self::viewport_id(), builder, |ctx, _class| {
            if self.request_focus {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.request_focus = false;
            }
            if ctx.input(|i| i.viewport().close_requested()) {
                action = PanelAction::ClosePanel;
                return;
            }

            // Top Header + Navigation Tabs
            egui::TopBottomPanel::top("panel_header")
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgb(20, 23, 30))
                        .inner_margin(egui::Margin::symmetric(16, 12)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("✂ RustSnip")
                                .size(20.0)
                                .strong()
                                .color(ACCENT_CYAN),
                        );
                        ui.label(
                            RichText::new("灵感源自 Snipaste · Rust + egui")
                                .size(12.0)
                                .color(Color32::from_gray(150)),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(RichText::new("退出程序").color(Color32::from_rgb(248, 113, 113)))
                                .clicked()
                            {
                                action = PanelAction::Quit;
                            }
                            if ui.button("隐藏到托盘").clicked() {
                                action = PanelAction::ClosePanel;
                            }
                        });
                    });

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.tab, PanelTab::Overview, "🏠 概览与快捷键");
                        ui.selectable_value(
                            &mut self.tab,
                            PanelTab::History,
                            format!("🕒 截图历史 ({})", history.len()),
                        );
                        ui.selectable_value(&mut self.tab, PanelTab::Settings, "⚙ 偏好设置");
                    });
                });

            // Status bar
            egui::TopBottomPanel::bottom("panel_status")
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgb(18, 20, 26))
                        .inner_margin(egui::Margin::symmetric(14, 6)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tray_status).size(11.5).color(Color32::from_rgb(52, 211, 153)));
                        ui.separator();
                        ui.label(RichText::new(hotkey_status).size(11.5).color(Color32::from_gray(180)));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !last_status.is_empty() {
                                ui.label(RichText::new(last_status).size(11.5).color(ACCENT_CYAN));
                            }
                        });
                    });
                });

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgb(26, 29, 38))
                        .inner_margin(egui::Margin::same(16)),
                )
                .show(ctx, |ui| match self.tab {
                    PanelTab::Overview => {
                        if let Some(a) = self.ui_overview(ui, pin_count, pins_hidden) {
                            action = a;
                        }
                    }
                    PanelTab::History => {
                        if let Some(a) = self.ui_history(ctx, ui, history) {
                            action = a;
                        }
                    }
                    PanelTab::Settings => {
                        if let Some(a) = self.ui_settings(ui, config) {
                            action = a;
                        }
                    }
                });
        });

        action
    }

    fn ui_overview(
        &self,
        ui: &mut egui::Ui,
        pin_count: usize,
        pins_hidden: bool,
    ) -> Option<PanelAction> {
        let mut action = None;

        // Quick action hero bar
        ui.horizontal(|ui| {
            let btn_snip = egui::Button::new(
                RichText::new("✂ 立即截屏 (F1)")
                    .size(15.0)
                    .strong()
                    .color(Color32::WHITE),
            )
            .fill(ACCENT_CYAN)
            .corner_radius(CornerRadius::same(7))
            .min_size(Vec2::new(165.0, 42.0));
            if ui.add(btn_snip).clicked() {
                action = Some(PanelAction::StartSnip);
            }

            let btn_pin = egui::Button::new(
                RichText::new("📌 贴图剪贴板 (F3)")
                    .size(15.0)
                    .strong()
                    .color(Color32::WHITE),
            )
            .fill(Color32::from_rgb(79, 70, 229))
            .corner_radius(CornerRadius::same(7))
            .min_size(Vec2::new(175.0, 42.0));
            if ui.add(btn_pin).clicked() {
                action = Some(PanelAction::PinClipboard);
            }

            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let toggle_lbl = if pins_hidden {
                        format!("👁 显示全部贴图 ({pin_count})")
                    } else {
                        format!("🙈 隐藏全部贴图 ({pin_count})")
                    };
                    if ui.add_enabled(pin_count > 0, egui::Button::new(toggle_lbl)).clicked() {
                        action = Some(PanelAction::ToggleHidePins);
                    }
                    if ui.add_enabled(pin_count > 0, egui::Button::new("✕ 关闭全部贴图")).clicked() {
                        action = Some(PanelAction::CloseAllPins);
                    }
                });
                if ui
                    .add_enabled(pin_count > 0, egui::Button::new("🖱 取消所有贴图鼠标穿透 (Ctrl+Shift+F4)"))
                    .clicked()
                {
                    action = Some(PanelAction::DisableAllClickThrough);
                }
            });
        });

        ui.add_space(16.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            shortcut_card(
                ui,
                "📷 截图模式快捷键 (按 F1 进入)",
                &[
                    ("自动探测窗口", "悬停自动高亮窗口，单击确认或拖动自定义框选"),
                    ("方向键 ←↑→↓", "框选前 1px 移动鼠标；框选后 1px 移动选区"),
                    ("Shift / Ctrl + 方向键", "1px 精确微调选区右下角 / 左上角边缘"),
                    ("C / Tab", "复制当前鼠标位置色值 (HEX/RGB)，Tab 切换格式"),
                    (", / .", "回放上一条 / 下一条截图历史（含选区与标注）"),
                    ("Enter / 双击 / Ctrl+C", "复制截图到剪贴板并退出"),
                    ("F3 / Ctrl+T", "将选区直接贴图置顶到屏幕"),
                    ("Ctrl+S / Ctrl+Shift+S", "另存为图片 / 快速保存到默认目录"),
                    ("右键 / Esc", "逐级取消工具 / 取消选区 / 退出截图"),
                ],
            );

            ui.add_space(10.0);

            shortcut_card(
                ui,
                "✏ 标注工具快捷键",
                &[
                    ("1 ~ 8", "矩形 / 椭圆 / 直线 / 箭头 / 画笔 / 马克笔 / 马赛克 / 高斯模糊"),
                    ("9 / 0 / V / E", "文字标注 / 序号徽章 / 选中移动标注 / 橡皮擦"),
                    ("Shift 拖动", "强制正圆 / 正方形 / 45° 直线与箭头"),
                    ("Ctrl+Z / Ctrl+Y", "多步撤销 / 重做；选中后按 Delete 删除"),
                ],
            );

            ui.add_space(10.0);

            shortcut_card(
                ui,
                "📌 贴图窗口快捷键 (按 F3 贴剪贴板图片/文本/色值)",
                &[
                    ("鼠标滚轮 / + - / 0", "缩放贴图大小 (15%~500%) / 重置 100%"),
                    ("Ctrl + 鼠标滚轮", "实时调节贴图透明度 (15%~100%)"),
                    ("1 / 2 / 3 / 4", "逆时针旋转 90° / 顺时针旋转 90° / 水平翻转 / 垂直翻转"),
                    ("Space", "开启或完成贴图内直接标注"),
                    ("Shift + 双击", "切换紧凑缩略图模式"),
                    ("F4 / 右键菜单", "开启/关闭鼠标穿透 (Ctrl+Shift+F4 全局恢复)"),
                    ("双击 / Esc", "关闭当前贴图；Shift+F3 全局显隐所有贴图"),
                ],
            );
        });

        action
    }

    fn ui_history(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        history: &[HistoryEntry],
    ) -> Option<PanelAction> {
        let mut action = None;
        if history.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new("暂无截图历史，按 F1 开始第一次截图吧！")
                        .size(14.5)
                        .color(Color32::from_gray(160)),
                );
            });
            return None;
        }

        egui::ScrollArea::vertical().show(ui, |ui| {
            for (idx, entry) in history.iter().enumerate().rev() {
                let tex = self.thumb_cache.entry(entry.id).or_insert_with(|| {
                    let ci = rgba_to_color_image(&entry.thumbnail);
                    ctx.load_texture(format!("hist_thumb_{}", entry.id), ci, TextureOptions::LINEAR)
                });

                egui::Frame::new()
                    .fill(Color32::from_rgb(34, 38, 50))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(56, 62, 78)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let sz = tex.size_vec2();
                            let scale = (110.0 / sz.x.max(1.0)).min(72.0 / sz.y.max(1.0)).min(1.0);
                            ui.image((tex.id(), sz * scale));

                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} × {} px   ·   {} 处标注",
                                        entry.selection.width,
                                        entry.selection.height,
                                        entry.annotations.len()
                                    ))
                                    .strong(),
                                );
                                ui.label(
                                    RichText::new(entry.timestamp.format("%Y-%m-%d %H:%M:%S").to_string())
                                        .size(12.0)
                                        .color(Color32::from_gray(160)),
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    if ui.button("📌 贴图").clicked() {
                                        action = Some(PanelAction::HistoryPin(idx));
                                    }
                                    if ui.button("📋 复制").clicked() {
                                        action = Some(PanelAction::HistoryCopy(idx));
                                    }
                                    if ui.button("💾 保存").clicked() {
                                        action = Some(PanelAction::HistorySave(idx));
                                    }
                                    if ui.button("✏ 重新标注").clicked() {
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

    fn ui_settings(&self, ui: &mut egui::Ui, config: &mut AppConfig) -> Option<PanelAction> {
        let mut action = None;

        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("settings_grid")
                .num_columns(2)
                .spacing([20.0, 12.0])
                .show(ui, |ui| {
                    ui.label("窗口自动探测:");
                    ui.checkbox(&mut config.auto_detect_windows, "截屏时自动高亮识别桌面窗口");
                    ui.end_row();

                    ui.label("放大镜与取色器:");
                    ui.checkbox(&mut config.show_magnifier, "截屏时显示像素级放大镜和 RGB/HEX 取色器");
                    ui.end_row();

                    ui.label("启动行为:");
                    ui.vertical(|ui| {
                        let resp = ui.checkbox(
                            &mut config.launch_at_startup,
                            "开机自动启动（随系统启动并静默驻留托盘）",
                        );
                        if resp.changed() {
                            action = Some(PanelAction::ToggleAutoStart(config.launch_at_startup));
                        }
                        ui.checkbox(&mut config.show_panel_on_startup, "手动打开程序时显示主面板");
                    });
                    ui.end_row();

                    ui.label("取色默认格式:");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut config.color_hex_default, true, "HEX (#RRGGBB)");
                        ui.radio_value(&mut config.color_hex_default, false, "RGB (R,G,B)");
                        ui.checkbox(&mut config.copy_color_uppercase, "HEX 大写");
                    });
                    ui.end_row();

                    ui.label("默认保存目录:");
                    ui.horizontal(|ui| {
                        let mut dir_str = config.default_save_dir.display().to_string();
                        if ui.add(egui::TextEdit::singleline(&mut dir_str).desired_width(280.0)).changed() {
                            config.default_save_dir = dir_str.into();
                        }
                        if ui.button("选择文件夹...").clicked() {
                            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                config.default_save_dir = folder;
                            }
                        }
                    });
                    ui.end_row();

                    ui.label("默认保存格式:");
                    egui::ComboBox::from_id_salt("fmt_combo")
                        .selected_text(config.default_format.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut config.default_format, ImageFormatPref::Png, ImageFormatPref::Png.label());
                            ui.selectable_value(&mut config.default_format, ImageFormatPref::Jpeg, ImageFormatPref::Jpeg.label());
                            ui.selectable_value(&mut config.default_format, ImageFormatPref::Bmp, ImageFormatPref::Bmp.label());
                        });
                    ui.end_row();

                    ui.label("JPEG 压缩质量:");
                    ui.add(egui::Slider::new(&mut config.jpeg_quality, 50..=100).suffix("%"));
                    ui.end_row();

                    ui.label("最大历史记录条数:");
                    ui.add(egui::Slider::new(&mut config.max_history, 5..=50));
                    ui.end_row();

                    ui.label("默认标注线宽:");
                    ui.add(egui::Slider::new(&mut config.default_stroke_width, 1.0..=14.0).suffix("px"));
                    ui.end_row();

                    ui.label("默认文字字号:");
                    ui.add(egui::Slider::new(&mut config.default_font_size, 12.0..=48.0).suffix("px"));
                    ui.end_row();

                    ui.label("默认马赛克粒度:");
                    ui.add(egui::Slider::new(&mut config.default_mosaic_block, 4..=32).suffix("px"));
                    ui.end_row();

                    ui.label("默认模糊强度:");
                    ui.add(egui::Slider::new(&mut config.default_blur_radius, 3..=24));
                    ui.end_row();

                    ui.label("贴图默认透明度:");
                    ui.add(egui::Slider::new(&mut config.pin_default_opacity, 0.2..=1.0));
                    ui.end_row();
                });

            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("💾 保存配置").color(Color32::WHITE))
                            .fill(ACCENT_CYAN)
                            .min_size(Vec2::new(110.0, 32.0)),
                    )
                    .clicked()
                {
                    config.save();
                    action = Some(PanelAction::ConfigSaved);
                }
                if ui.button("恢复默认配置").clicked() {
                    *config = AppConfig::default();
                    config.save();
                    action = Some(PanelAction::ConfigSaved);
                }
            });
        });

        action
    }
}

fn shortcut_card(ui: &mut egui::Ui, title: &str, rows: &[(&str, &str)]) {
    egui::Frame::new()
        .fill(Color32::from_rgb(34, 38, 50))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(52, 58, 74)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.label(RichText::new(title).size(14.0).strong().color(ACCENT_CYAN));
            ui.add_space(6.0);
            egui::Grid::new(title)
                .num_columns(2)
                .spacing([18.0, 6.0])
                .show(ui, |ui| {
                    for (k, desc) in rows {
                        ui.label(
                            RichText::new(*k)
                                .monospace()
                                .color(Color32::from_rgb(250, 204, 21)),
                        );
                        ui.label(RichText::new(*desc).color(Color32::from_rgb(220, 226, 236)));
                        ui.end_row();
                    }
                });
        });
}
