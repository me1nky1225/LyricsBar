//! CSS 颜色与阴影字符串的解析，行为逐条对应 C# 版 `LyricsNativeRenderer` 的 `ParseCssColor` / `BuildShadow`。
//! 组件一律用 8 位分量存，和 C# 的 `System.Windows.Media.Color` 一样，解析时的取整规则才不会走样。

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub a: u8,
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const WHITE: Color = Color { a: 255, r: 255, g: 255, b: 255 };
    pub const TRANSPARENT: Color = Color { a: 0, r: 0, g: 0, b: 0 };

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { a: 255, r, g, b }
    }

    pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> Self {
        Self { a, r, g, b }
    }

    /// 解析失败时 `parse_css_color` 的哨兵：只有"试解析"那条路会拿它来区分成功与失败。
    const SENTINEL: Color = Color { a: 1, r: 2, g: 3, b: 4 };

    /// 预乘后的 BGRA 字节序，用于直接写 DIB 像素。
    pub fn to_premultiplied_bgra(self) -> [u8; 4] {
        let alpha = self.a as u32;
        let scale = |channel: u8| ((channel as u32 * alpha + 127) / 255) as u8;
        [scale(self.b), scale(self.g), scale(self.r), self.a]
    }

    pub fn to_d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.r as f32 / 255.0,
            g: self.g as f32 / 255.0,
            b: self.b as f32 / 255.0,
            a: self.a as f32 / 255.0,
        }
    }

    /// 不透明度乘一个系数（0~1），分量取整后仍是 8 位。
    pub fn with_alpha_scale(self, factor: f64) -> Self {
        let alpha = (self.a as f64 * factor.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8;
        Self { a: alpha, ..self }
    }
}

/// 解析一个可选颜色；空串或解析不了时返回 `fallback`。
pub fn parse_css_color(value: Option<&str>, fallback: Color) -> Color {
    let text = match value.map(str::trim) {
        Some(text) if !text.is_empty() => text,
        _ => return fallback,
    };

    if let Some(hex) = text.strip_prefix('#') {
        let expanded;
        let mut digits = hex;
        if hex.len() == 3 {
            let chars: Vec<char> = hex.chars().collect();
            expanded = format!("{}{}{}{}{}{}", chars[0], chars[0], chars[1], chars[1], chars[2], chars[2]);
            digits = &expanded;
        }

        let padded;
        if digits.len() == 6 {
            padded = format!("FF{digits}");
            digits = &padded;
        }

        if digits.len() == 8 {
            if let Ok(packed) = u32::from_str_radix(digits, 16) {
                return Color {
                    a: ((packed >> 24) & 0xFF) as u8,
                    r: ((packed >> 16) & 0xFF) as u8,
                    g: ((packed >> 8) & 0xFF) as u8,
                    b: (packed & 0xFF) as u8,
                };
            }
        }

        return fallback;
    }

    let lower = text.to_ascii_lowercase();
    if lower.starts_with("rgba(") || lower.starts_with("rgb(") {
        let parts = split_arguments(text);
        if parts.len() < 3 {
            return fallback;
        }

        let alpha = if parts.len() > 3 { parse_alpha(parts[3]) } else { 255 };
        return Color {
            a: alpha,
            r: parse_number(parts[0]).round().clamp(0.0, 255.0) as u8,
            g: parse_number(parts[1]).round().clamp(0.0, 255.0) as u8,
            b: parse_number(parts[2]).round().clamp(0.0, 255.0) as u8,
        };
    }

    if lower.starts_with("hsl(") {
        let parts = split_arguments(text);
        if parts.len() < 3 {
            return fallback;
        }

        return from_hsl(
            parse_number(parts[0]) / 360.0,
            parse_percent(parts[1]),
            parse_percent(parts[2]),
        );
    }

    fallback
}

/// 解析一个"可选"颜色：空串与解析失败都返回 `None`，由调用方决定退回什么。
pub fn try_parse_css_color(value: Option<&str>) -> Option<Color> {
    let text = value.map(str::trim)?;
    if text.is_empty() {
        return None;
    }

    let parsed = parse_css_color(Some(text), Color::SENTINEL);
    (parsed != Color::SENTINEL).then_some(parsed)
}

/// 文本阴影。`blur` 是 CSS 里的模糊半径（DIP），`color.a` 是不透明度。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub blur: f64,
    pub color: Color,
}

/// 解析 `0 0 3px rgba(0, 0, 0, 0.85)` 这种形式；`none` 或空串返回 `None`。
pub fn parse_shadow(value: Option<&str>) -> Option<Shadow> {
    let text = value?.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("none") {
        return None;
    }

    let parts: Vec<&str> = text.split_whitespace().collect();
    let mut blur = 3.0;
    let mut color = Color::argb(0xD9, 0, 0, 0);

    for (index, part) in parts.iter().enumerate() {
        if !part.to_ascii_lowercase().ends_with("px") {
            continue;
        }

        if let Ok(parsed) = part[..part.len() - 2].trim().parse::<f64>() {
            blur = parsed;
        }

        if let Some(next) = parts.get(index + 1) {
            color = parse_css_color(Some(next), Color::argb(0xD9, 0, 0, 0));
        }

        break;
    }

    Some(Shadow { blur: blur.max(0.0), color })
}

fn split_arguments(text: &str) -> Vec<&str> {
    let open = match text.find('(') {
        Some(index) => index,
        None => return Vec::new(),
    };
    let close = match text.find(')') {
        Some(index) if index > open => index,
        _ => return Vec::new(),
    };

    text[open + 1..close].split(',').map(str::trim).collect()
}

fn parse_number(value: &str) -> f64 {
    value.trim().parse::<f64>().unwrap_or(0.0)
}

fn parse_percent(value: &str) -> f64 {
    let text = value.trim().trim_end_matches('%');
    match text.parse::<f64>() {
        Ok(parsed) => (parsed / 100.0).clamp(0.0, 1.0),
        Err(_) => 0.0,
    }
}

fn parse_alpha(value: &str) -> u8 {
    let text = value.trim();
    if let Some(percent) = text.strip_suffix('%') {
        return (parse_number(percent) / 100.0).clamp(0.0, 1.0).mul_round(255.0);
    }

    let parsed = parse_number(text);
    if parsed <= 1.0 {
        parsed.mul_round(255.0)
    } else {
        parsed.round().clamp(0.0, 255.0) as u8
    }
}

trait MulRound {
    fn mul_round(self, factor: f64) -> u8;
}

impl MulRound for f64 {
    fn mul_round(self, factor: f64) -> u8 {
        (self * factor).round().clamp(0.0, 255.0) as u8
    }
}

fn from_hsl(hue: f64, saturation: f64, lightness: f64) -> Color {
    let h = (hue.rem_euclid(1.0)) * 6.0;
    let c = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let m = lightness - (c / 2.0);

    let (r, g, b) = match h.floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };

    let to_byte = |value: f64| ((value + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::rgb(to_byte(r), to_byte(g), to_byte(b))
}
