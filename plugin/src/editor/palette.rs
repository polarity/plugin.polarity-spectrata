//! Framework-independent polarity-plugin-theme-v1 data and color derivation.
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn parse(value: &str) -> Result<Self, String> {
        if value.len() != 7
            || !value.starts_with('#')
            || !value[1..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("Use a color in #RRGGBB format.".into());
        }
        Ok(Self(
            u8::from_str_radix(&value[1..3], 16).unwrap(),
            u8::from_str_radix(&value[3..5], 16).unwrap(),
            u8::from_str_radix(&value[5..7], 16).unwrap(),
        ))
    }

    pub fn hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }

    pub fn mix(self, other: Self, amount: f32) -> Self {
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount).round() as u8;
        Self(
            mix(self.0, other.0),
            mix(self.1, other.1),
            mix(self.2, other.2),
        )
    }

    pub fn hsv(self) -> (f32, f32, f32) {
        let (r, g, b) = (
            self.0 as f32 / 255.0,
            self.1 as f32 / 255.0,
            self.2 as f32 / 255.0,
        );
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let h = if delta == 0.0 {
            0.0
        } else if max == r {
            ((g - b) / delta).rem_euclid(6.0)
        } else if max == g {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        } / 6.0;
        (h, if max == 0.0 { 0.0 } else { delta / max }, max)
    }

    pub fn from_hsv(h: f32, s: f32, v: f32) -> Self {
        let h = h.rem_euclid(1.0) * 6.0;
        let c = v * s;
        let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = match h as u8 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        Self(
            ((r + m) * 255.0).round() as u8,
            ((g + m) * 255.0).round() as u8,
            ((b + m) * 255.0).round() as u8,
        )
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.hex())
    }
}
impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Palette {
    pub primary: Rgb,
    pub secondary: Rgb,
    pub background: Rgb,
    pub surface: Rgb,
    pub text: Rgb,
    pub muted_text: Rgb,
    pub selection: Rgb,
    pub graph_signal: Rgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Primary,
    Secondary,
    Background,
    Surface,
    Text,
    MutedText,
    Selection,
    GraphSignal,
}
impl Role {
    pub const ALL: [(Self, &'static str); 8] = [
        (Self::Primary, "Primary"),
        (Self::Secondary, "Secondary"),
        (Self::Background, "Background"),
        (Self::Surface, "Surface"),
        (Self::Text, "Text"),
        (Self::MutedText, "Muted text"),
        (Self::Selection, "Selection"),
        (Self::GraphSignal, "Graph signal"),
    ];
    pub fn color(self, p: &Palette) -> Rgb {
        *self.color_mut(&mut p.clone())
    }
    pub fn color_mut(self, p: &mut Palette) -> &mut Rgb {
        match self {
            Self::Primary => &mut p.primary,
            Self::Secondary => &mut p.secondary,
            Self::Background => &mut p.background,
            Self::Surface => &mut p.surface,
            Self::Text => &mut p.text,
            Self::MutedText => &mut p.muted_text,
            Self::Selection => &mut p.selection,
            Self::GraphSignal => &mut p.graph_signal,
        }
    }
}
impl Default for Palette {
    fn default() -> Self {
        Self {
            primary: Rgb(136, 231, 200),
            secondary: Rgb(255, 188, 128),
            background: Rgb(26, 33, 37),
            surface: Rgb(20, 29, 34),
            text: Rgb(235, 244, 242),
            muted_text: Rgb(163, 184, 184),
            selection: Rgb(150, 217, 236),
            graph_signal: Rgb(87, 181, 157),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeFile {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub colors: Palette,
}
impl ThemeFile {
    pub fn new(colors: Palette) -> Self {
        Self {
            schema_version: 1,
            name: None,
            colors,
        }
    }
    pub fn parse(json: &str) -> Result<Self, String> {
        let theme: Self = serde_json::from_str(json).map_err(|e| format!("Invalid theme: {e}"))?;
        if theme.schema_version != 1 {
            return Err(format!(
                "Unsupported theme version: {}",
                theme.schema_version
            ));
        }
        Ok(theme)
    }
}

/// Apply semantic colors to the layout stylesheet without CSS custom properties.
/// Replacing exact color literals also covers pseudo-classes and popup widgets.
pub fn stylesheet(source: &str, p: Palette) -> String {
    let border = p.surface.mix(p.text, 0.06);
    let hover = p.surface.mix(p.text, 0.06);
    let raised = p.surface.mix(p.text, 0.025);
    let selected = p.surface.mix(p.selection, 0.18);
    let replacements = [
        ("#88e7c8", p.primary.hex()),
        ("#96d9ec", p.selection.hex()),
        ("#5b6869", p.surface.mix(p.text, 0.28).hex()),
        ("#394446", p.surface.mix(p.text, 0.16).hex()),
        ("#252d30", p.surface.mix(p.text, 0.075).hex()),
        ("#203a40", p.surface.mix(p.selection, 0.14).hex()),
        ("#0a1418", p.background.mix(Rgb(0, 7, 9), 0.55).hex()),
        ("#6ac8d840", format!("{}40", p.primary.hex())),
        ("#e6b23a40", format!("{}40", p.secondary.hex())),
        ("#ffffff0d", format!("{}0D", p.text.hex())),
        ("#ffffff14", format!("{}14", p.text.hex())),
        ("#0b0d14", p.background.hex()),
        ("#080a10", p.background.mix(Rgb(0, 0, 0), 0.27).hex()),
        ("#121624", p.surface.hex()),
        ("#171c2a", raised.hex()),
        ("#161b2b", raised.hex()),
        ("#1f2637", border.hex()),
        ("#1a2030", hover.hex()),
        ("#242c40", p.surface.mix(p.text, 0.10).hex()),
        ("#343c50", p.surface.mix(p.text, 0.15).hex()),
        ("#29374a", selected.hex()),
        ("#f5f7fb", p.text.hex()),
        ("#f5f5f5", p.text.hex()),
        ("#8c92a4", p.muted_text.hex()),
        ("#6ac8d8", p.primary.hex()),
        ("#e6b23a", p.secondary.hex()),
        ("#3c3c3c", p.surface.mix(p.text, 0.15).hex()),
        ("#464646", hover.hex()),
        ("#373737", raised.hex()),
        ("#2d2d2d", selected.hex()),
        ("#3a3a3a", border.hex()),
        ("#232323", p.surface.hex()),
        ("#696969", p.muted_text.hex()),
        ("#b8b8bf", p.muted_text.hex()),
        ("#4a4a50", selected.hex()),
        ("#ffffff", p.text.hex()),
    ];
    // Single pass prevents a user's color from being replaced again as a token.
    let mut result = String::with_capacity(source.len());
    let mut remaining = source;
    while let Some(index) = remaining.find('#') {
        result.push_str(&remaining[..index]);
        remaining = &remaining[index..];
        let len = remaining[1..]
            .bytes()
            .take_while(|c| c.is_ascii_hexdigit())
            .count()
            + 1;
        let literal = &remaining[..len];
        if let Some((_, color)) = replacements
            .iter()
            .find(|(token, _)| token.eq_ignore_ascii_case(literal))
        {
            result.push_str(color);
        } else {
            result.push_str(literal);
        }
        remaining = &remaining[len..];
    }
    result.push_str(remaining);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn theme_contract() {
        let theme = ThemeFile::new(Palette::default());
        let json = serde_json::to_string(&theme).unwrap();
        assert_eq!(ThemeFile::parse(&json).unwrap(), theme);
        assert!(
            ThemeFile::parse(&json.replace("\"schema_version\":1", "\"schema_version\":2"))
                .is_err()
        );
        assert!(ThemeFile::parse(&json.replace("\"primary\"", "\"missing\"")).is_err());
        assert!(ThemeFile::parse(&json.replace("#88E7C8", "#xyz123")).is_err());
        assert!(ThemeFile::parse(&json.replacen('{', "{\"future\":true,", 1)).is_ok());
        for bad in ["#FFF", "red", "#12345678", "#é1234", "#12345Z"] {
            assert!(Rgb::parse(bad).is_err());
        }
    }
    #[test]
    fn token_replacement_is_not_recursive() {
        let mut p = Palette::default();
        p.primary = p.secondary;
        p.secondary = Rgb(1, 2, 3);
        assert_eq!(
            stylesheet("a{color:#6ac8d8;background:#e6b23a40}", p),
            "a{color:#FFBC80;background:#01020340}"
        );
    }
    #[test]
    fn hsv_roundtrip() {
        for color in [
            Rgb(0, 0, 0),
            Rgb(255, 255, 255),
            Rgb(255, 0, 0),
            Rgb(136, 231, 200),
            Rgb(255, 188, 128),
        ] {
            let (h, s, v) = color.hsv();
            assert_eq!(Rgb::from_hsv(h, s, v), color);
        }
    }
}
