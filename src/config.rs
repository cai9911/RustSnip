use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    Light,
    Dark,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::Light
    }
}

impl ThemeMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "亮色主题",
            Self::Dark => "暗色主题",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageFormatPref {
    Png,
    Jpeg,
    Bmp,
}

impl ImageFormatPref {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Bmp => "bmp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG (无损推荐)",
            Self::Jpeg => "JPEG (较小体积)",
            Self::Bmp => "BMP (未压缩)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub auto_detect_windows: bool,
    pub show_magnifier: bool,
    pub show_panel_on_startup: bool,
    #[serde(default)]
    pub launch_at_startup: bool,
    #[serde(default)]
    pub theme: ThemeMode,
    pub default_save_dir: PathBuf,
    pub default_format: ImageFormatPref,
    pub jpeg_quality: u8,
    pub max_history: usize,
    pub default_stroke_width: f32,
    pub default_font_size: f32,
    pub default_mosaic_block: u32,
    pub default_blur_radius: u32,
    pub pin_default_opacity: f32,
    pub pin_border_color: [u8; 3],
    pub copy_color_uppercase: bool,
    pub color_hex_default: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        let save_dir = directories::UserDirs::new()
            .and_then(|u| u.picture_dir().map(|p| p.join("RustSnip")))
            .unwrap_or_else(|| PathBuf::from("screenshots"));
        Self {
            auto_detect_windows: true,
            show_magnifier: true,
            show_panel_on_startup: true,
            launch_at_startup: false,
            theme: ThemeMode::Light,
            default_save_dir: save_dir,
            default_format: ImageFormatPref::Png,
            jpeg_quality: 92,
            max_history: 20,
            default_stroke_width: 3.0,
            default_font_size: 20.0,
            default_mosaic_block: 12,
            default_blur_radius: 10,
            pin_default_opacity: 1.0,
            pin_border_color: [0, 174, 255],
            copy_color_uppercase: true,
            color_hex_default: true,
        }
    }
}

impl AppConfig {
    fn config_path() -> Option<PathBuf> {
        ProjectDirs::from("com", "rustsnip", "RustSnip")
            .map(|dirs| dirs.config_dir().join("config.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(content) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&content).unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }

    pub fn ensure_save_dir(&self) -> PathBuf {
        let _ = std::fs::create_dir_all(&self.default_save_dir);
        self.default_save_dir.clone()
    }
}
