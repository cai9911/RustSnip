use crate::config::ThemeMode;
use egui::{Color32, CornerRadius, Stroke, Visuals};

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub window_bg: Color32,
    pub header_bg: Color32,
    pub status_bg: Color32,
    pub card_bg: Color32,
    pub card_border: Color32,
    pub hairline: Color32,

    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,

    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_secondary: Color32,
    pub success: Color32,
    pub danger: Color32,

    pub kbd_bg: Color32,
    pub kbd_border: Color32,
    pub kbd_text: Color32,

    pub tab_bg: Color32,
    pub tab_active_bg: Color32,
    pub tab_active_text: Color32,
    pub button_subtle_bg: Color32,

    // Floating overlay & pin toolbars
    pub toolbar_bg: Color32,
    pub toolbar_border: Color32,
    pub toolbar_icon: Color32,
    pub toolbar_icon_hover: Color32,
    pub toolbar_icon_disabled: Color32,
    pub toolbar_hover_bg: Color32,
    pub toolbar_divider: Color32,
}

impl ThemePalette {
    pub fn from_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            window_bg: Color32::from_rgb(244, 246, 250),
            header_bg: Color32::from_rgb(255, 255, 255),
            status_bg: Color32::from_rgb(248, 250, 252),
            card_bg: Color32::from_rgb(255, 255, 255),
            card_border: Color32::from_rgb(226, 232, 240),
            hairline: Color32::from_rgb(226, 232, 240),

            text_primary: Color32::from_rgb(15, 23, 42),
            text_secondary: Color32::from_rgb(51, 65, 85),
            text_muted: Color32::from_rgb(100, 116, 139),

            accent: Color32::from_rgb(2, 132, 199),
            accent_soft: Color32::from_rgb(224, 242, 254),
            accent_secondary: Color32::from_rgb(79, 70, 229),
            success: Color32::from_rgb(5, 150, 105),
            danger: Color32::from_rgb(220, 38, 38),

            kbd_bg: Color32::from_rgb(241, 245, 249),
            kbd_border: Color32::from_rgb(203, 213, 225),
            kbd_text: Color32::from_rgb(15, 23, 42),

            tab_bg: Color32::from_rgb(241, 245, 249),
            tab_active_bg: Color32::from_rgb(255, 255, 255),
            tab_active_text: Color32::from_rgb(2, 132, 199),
            button_subtle_bg: Color32::from_rgb(241, 245, 249),

            toolbar_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 246),
            toolbar_border: Color32::from_rgba_unmultiplied(203, 213, 225, 235),
            toolbar_icon: Color32::from_rgb(51, 65, 85),
            toolbar_icon_hover: Color32::from_rgb(15, 23, 42),
            toolbar_icon_disabled: Color32::from_rgba_unmultiplied(148, 163, 184, 140),
            toolbar_hover_bg: Color32::from_rgba_unmultiplied(15, 23, 42, 16),
            toolbar_divider: Color32::from_rgba_unmultiplied(203, 213, 225, 220),
        }
    }

    pub fn dark() -> Self {
        Self {
            is_dark: true,
            window_bg: Color32::from_rgb(18, 21, 30),
            header_bg: Color32::from_rgb(24, 28, 39),
            status_bg: Color32::from_rgb(20, 23, 32),
            card_bg: Color32::from_rgb(29, 34, 48),
            card_border: Color32::from_rgb(45, 53, 72),
            hairline: Color32::from_rgb(40, 47, 64),

            text_primary: Color32::from_rgb(241, 245, 249),
            text_secondary: Color32::from_rgb(203, 213, 225),
            text_muted: Color32::from_rgb(138, 150, 172),

            accent: Color32::from_rgb(14, 165, 233),
            accent_soft: Color32::from_rgba_unmultiplied(14, 165, 233, 42),
            accent_secondary: Color32::from_rgb(99, 102, 241),
            success: Color32::from_rgb(52, 211, 153),
            danger: Color32::from_rgb(248, 113, 113),

            kbd_bg: Color32::from_rgb(38, 45, 64),
            kbd_border: Color32::from_rgb(62, 72, 98),
            kbd_text: Color32::from_rgb(250, 204, 21),

            tab_bg: Color32::from_rgb(18, 21, 30),
            tab_active_bg: Color32::from_rgb(36, 43, 61),
            tab_active_text: Color32::from_rgb(56, 189, 248),
            button_subtle_bg: Color32::from_rgb(38, 45, 64),

            toolbar_bg: Color32::from_rgba_unmultiplied(24, 27, 36, 244),
            toolbar_border: Color32::from_rgba_unmultiplied(64, 72, 92, 230),
            toolbar_icon: Color32::from_rgb(214, 223, 238),
            toolbar_icon_hover: Color32::WHITE,
            toolbar_icon_disabled: Color32::from_rgba_unmultiplied(148, 163, 184, 90),
            toolbar_hover_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 24),
            toolbar_divider: Color32::from_rgba_unmultiplied(120, 132, 156, 95),
        }
    }
}

pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) {
    let p = ThemePalette::from_mode(mode);
    let mut visuals = match mode {
        ThemeMode::Light => Visuals::light(),
        ThemeMode::Dark => Visuals::dark(),
    };

    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.panel_fill = p.window_bg;
    visuals.window_fill = p.card_bg;
    visuals.window_stroke = Stroke::new(1.0_f32, p.card_border);

    visuals.widgets.noninteractive.bg_fill = p.card_bg;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.card_border);

    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.inactive.bg_fill = p.button_subtle_bg;
    visuals.widgets.inactive.weak_bg_fill = p.button_subtle_bg;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.card_border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.bg_fill = if p.is_dark {
        Color32::from_rgb(48, 57, 80)
    } else {
        Color32::from_rgb(226, 232, 240)
    };
    visuals.widgets.hovered.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.bg_fill = p.accent;
    visuals.widgets.active.weak_bg_fill = p.accent;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);

    visuals.selection.bg_fill = p.accent;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.extreme_bg_color = if p.is_dark {
        Color32::from_rgb(16, 19, 27)
    } else {
        Color32::from_rgb(248, 250, 252)
    };

    ctx.set_visuals(visuals);
}
