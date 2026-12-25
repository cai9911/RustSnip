use arboard::{Clipboard, ImageData};
use image::RgbaImage;
use std::borrow::Cow;

pub enum ClipboardContent {
    Image(RgbaImage),
    Color { hex: String, rgba: [u8; 4] },
    Text(String),
}

pub fn copy_image(img: &RgbaImage) -> Result<(), String> {
    let mut clipboard = Clipboard::new().map_err(|e| format!("剪贴板初始化失败: {e}"))?;
    let data = ImageData {
        width: img.width() as usize,
        height: img.height() as usize,
        bytes: Cow::Borrowed(img.as_raw()),
    };
    clipboard
        .set_image(data)
        .map_err(|e| format!("写入剪贴板图片失败: {e}"))
}

pub fn copy_text(text: &str) -> Result<(), String> {
    let mut clipboard = Clipboard::new().map_err(|e| format!("剪贴板初始化失败: {e}"))?;
    clipboard
        .set_text(text.to_owned())
        .map_err(|e| format!("写入剪贴板文本失败: {e}"))
}

/// Read clipboard for F3 Pin: supports image, hex/rgb color text, or plain text (just like Snipaste).
pub fn read_for_pin() -> Result<ClipboardContent, String> {
    let mut clipboard = Clipboard::new().map_err(|e| format!("剪贴板访问失败: {e}"))?;

    if let Ok(img_data) = clipboard.get_image() {
        let w = img_data.width as u32;
        let h = img_data.height as u32;
        if w > 0 && h > 0 {
            if let Some(rgba) = RgbaImage::from_raw(w, h, img_data.bytes.into_owned()) {
                return Ok(ClipboardContent::Image(rgba));
            }
        }
    }

    if let Ok(text) = clipboard.get_text() {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            if let Some(rgba) = parse_color_string(trimmed) {
                let hex = format!("#{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2]);
                return Ok(ClipboardContent::Color { hex, rgba });
            }
            return Ok(ClipboardContent::Text(text));
        }
    }

    Err("剪贴板中没有可贴图的图片或文本内容".to_owned())
}

/// Parse `#RGB`, `#RRGGBB`, `RRGGBB`, or `rgb(r, g, b)` color strings.
pub fn parse_color_string(s: &str) -> Option<[u8; 4]> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix('#') {
        return parse_hex(hex);
    }
    if t.len() == 6 && t.chars().all(|c| c.is_ascii_hexdigit()) {
        return parse_hex(t);
    }
    let lower = t.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("rgb(")
        .and_then(|x| x.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split(',').map(|p| p.trim()).collect();
        if parts.len() == 3 {
            let r = parts[0].parse::<u8>().ok()?;
            let g = parts[1].parse::<u8>().ok()?;
            let b = parts[2].parse::<u8>().ok()?;
            return Some([r, g, b, 255]);
        }
    }
    None
}

fn parse_hex(hex: &str) -> Option<[u8; 4]> {
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some([r, g, b, 255])
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some([r, g, b, 255])
        }
        _ => None,
    }
}
