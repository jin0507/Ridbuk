//! Màu giấy, kiểu chữ và đổi màu trang. Không phụ thuộc giao diện.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Serialize for Rgb {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.hex())
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgb::parse(&s).ok_or_else(|| serde::de::Error::custom("màu phải có dạng #rrggbb"))
    }
}

impl Rgb {
    pub fn hex(&self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
    pub fn parse(s: &str) -> Option<Rgb> {
        let h = s.strip_prefix('#')?;
        if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let c = |i| u8::from_str_radix(&h[i..i + 2], 16).ok();
        Some(Rgb(c(0)?, c(2)?, c(4)?))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Preset {
    White,
    #[default]
    Yellow,
    Sepia,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub preset: Preset,
    pub warmth: f64,
    pub brightness: f64,
    pub custom_bg: Option<Rgb>,
    pub custom_fg: Option<Rgb>,
}

impl Default for Theme {
    fn default() -> Self {
        Theme::from_preset(Preset::Yellow)
    }
}

impl Theme {
    pub fn from_preset(p: Preset) -> Theme {
        let (warmth, brightness) = match p {
            Preset::White => (0.0, 1.0),
            Preset::Yellow => (0.45, 0.97),
            Preset::Sepia => (0.35, 0.95),
            Preset::Dark => (0.3, 1.0),
        };
        Theme { preset: p, warmth, brightness, custom_bg: None, custom_fg: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub bg: Rgb,
    pub fg: Rgb,
    pub dark: bool,
}

pub fn palette(t: &Theme) -> Palette {
    let (bg, fg) = if t.preset == Preset::Dark {
        let fg = mix(Rgb(208, 208, 208), Rgb(216, 192, 140), t.warmth);
        (Rgb(30, 30, 30), scale(fg, t.brightness))
    } else {
        let paper = mix(Rgb(255, 255, 255), Rgb(255, 219, 139), t.warmth);
        let fg = if t.preset == Preset::Sepia { Rgb(91, 70, 54) } else { Rgb(26, 26, 26) };
        (scale(paper, t.brightness), fg)
    };
    let bg = t.custom_bg.unwrap_or(bg);
    let fg = t.custom_fg.unwrap_or(fg);
    Palette { bg, fg, dark: luminance(bg.0, bg.1, bg.2) < 0.5 }
}

fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let c = |x: u8, y: u8| (f64::from(x) + (f64::from(y) - f64::from(x)) * t).round() as u8;
    Rgb(c(a.0, b.0), c(a.1, b.1), c(a.2, b.2))
}

fn scale(c: Rgb, k: f64) -> Rgb {
    mix(Rgb(0, 0, 0), c, k)
}

/// Tỉ lệ tương phản theo WCAG, 1..=21.
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let linear = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let light = |c: Rgb| 0.2126 * linear(c.0) + 0.7152 * linear(c.1) + 0.0722 * linear(c.2);
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Độ đậm của chữ phụ: mờ nhất có thể mà vẫn đạt 4,5:1 trên màu giấy đang dùng.
pub fn dim_opacity(p: &Palette) -> f64 {
    (60..100)
        .map(|percent| f64::from(percent) / 100.0)
        .find(|&alpha| contrast(mix(p.bg, p.fg, alpha), p.bg) >= 4.6)
        .unwrap_or(1.0)
}

/// Độ chói 0..=1.
fn luminance(r: u8, g: u8, b: u8) -> f64 {
    (0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)) / 255.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PdfZoom {
    #[default]
    FitWidth,
    FitPage,
    /// Phần trăm so với vừa rộng.
    Percent(u32),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: Theme,
    pub font_family: Option<String>,
    pub font_size: u32,
    pub line_height: f64,
    pub margin: u32,
    pub justify: bool,
    pub columns: u8,
    pub pdf_zoom: PdfZoom,
    pub pdf_keep_colors: bool,
    pub pdf_layout: PdfLayout,
    /// EPUB: cuộn thay vì lật trang.
    pub scrolled: bool,
    pub hyphenate: bool,
    /// EPUB: bề rộng tối đa của một cột chữ (px).
    pub max_width: u32,
    /// Ẩn thanh trên và dưới khi đang đọc.
    pub autohide: bool,
    /// EPUB: đảo màu ảnh khi nền tối.
    pub invert_images: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance {
            theme: Theme::default(),
            font_family: None,
            font_size: 18,
            line_height: 1.5,
            margin: 48,
            justify: true,
            columns: 2,
            pdf_zoom: PdfZoom::FitWidth,
            pdf_keep_colors: false,
            pdf_layout: PdfLayout::One,
            scrolled: false,
            hyphenate: true,
            max_width: 720,
            autohide: true,
            invert_images: false,
        }
    }
}

/// Cách xếp trang PDF.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum PdfLayout {
    #[default]
    One,
    Two,
    Scroll,
}

/// Cách xếp trang EPUB; lưu trong `columns` và `scrolled`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReadingMode {
    OnePage,
    TwoPages,
    Scrolled,
}

impl Appearance {
    pub fn reading_mode(&self) -> ReadingMode {
        match (self.scrolled, self.columns) {
            (true, _) => ReadingMode::Scrolled,
            (false, 1) => ReadingMode::OnePage,
            _ => ReadingMode::TwoPages,
        }
    }

    pub fn set_reading_mode(&mut self, mode: ReadingMode) {
        self.scrolled = mode == ReadingMode::Scrolled;
        match mode {
            ReadingMode::OnePage => self.columns = 1,
            ReadingMode::TwoPages => self.columns = 2,
            // Cuộn luôn là một cột; giữ lựa chọn cũ để quay lại.
            ReadingMode::Scrolled => {}
        }
    }

    pub fn clamped(self) -> Appearance {
        let d = Appearance::default();
        let preset = Theme::from_preset(self.theme.preset);
        let fix = |v: f64, lo: f64, hi: f64, or: f64| if v.is_finite() { v.clamp(lo, hi) } else { or };
        Appearance {
            theme: Theme {
                warmth: fix(self.theme.warmth, 0.0, 1.0, preset.warmth),
                brightness: fix(self.theme.brightness, 0.5, 1.0, preset.brightness),
                ..self.theme
            },
            font_size: self.font_size.clamp(10, 40),
            line_height: fix(self.line_height, 1.0, 2.4, d.line_height),
            margin: self.margin.min(120),
            columns: self.columns.clamp(1, 2),
            max_width: self.max_width.clamp(400, 1400),
            pdf_zoom: match self.pdf_zoom {
                PdfZoom::Percent(p) => PdfZoom::Percent(p.clamp(30, 400)),
                other => other,
            },
            ..self
        }
    }
}

impl Appearance {
    /// Phóng to (`step` > 0), thu nhỏ (< 0) hoặc về mặc định (0).
    pub fn zoomed(&self, pdf: bool, step: i8) -> Appearance {
        let mut a = self.clone();
        if pdf {
            let now = match a.pdf_zoom {
                PdfZoom::Percent(p) => p,
                _ => 100,
            };
            a.pdf_zoom = match step {
                0 => PdfZoom::FitWidth,
                s => PdfZoom::Percent(now.saturating_add_signed(10 * i32::from(s.signum()))),
            };
        } else {
            a.font_size = match step {
                0 => Appearance::default().font_size,
                s => a.font_size.saturating_add_signed(i32::from(s.signum())),
            };
        }
        a.clamped()
    }
}

pub fn epub_css(a: &Appearance) -> String {
    let p = palette(&a.theme);
    let (bg, fg) = (p.bg.hex(), p.fg.hex());
    let family = a.font_family.as_deref().map(|f| {
        let safe: String = f.chars().filter(|c| !matches!(c, '"' | '\\' | '<' | '>') && !c.is_control()).collect();
        format!("body, p, li, blockquote, dd, div, span {{ font-family: \"{safe}\" !important; }}\n")
    });
    let align = if a.justify { "p, li, blockquote, dd { text-align: justify; }\n" } else { "" };
    let hyphens = if a.hyphenate { "auto" } else { "manual" };
    let hyphens = format!("p, li, blockquote, dd {{ hyphens: {hyphens}; -webkit-hyphens: {hyphens}; }}\n");
    // Đảo màu rồi xoay sắc độ lại, để màu trong ảnh không bị ngược.
    let images = if a.invert_images && p.dark {
        "img, svg image { filter: invert(1) hue-rotate(180deg); }\n"
    } else {
        ""
    };
    // Màu bôi đen mặc định của WebKit gần như biến mất trên nền tối.
    let selection = if p.dark { "::selection { background: rgba(98, 160, 234, 0.45); }\n" } else { "" };
    format!(
        "html, body {{ background: {bg} !important; color: {fg} !important; }}\n\
         body * {{ background-color: transparent !important; color: {fg} !important; }}\n\
         html {{ font-size: {size}px; }}\n\
         p, li, blockquote, dd {{ line-height: {lh} !important; }}\n\
         {align}{hyphens}{images}{selection}{family}",
        size = a.font_size,
        lh = a.line_height,
        family = family.unwrap_or_default(),
    )
}

/// Đổi màu bộ đệm cairo ARGB32 (byte theo thứ tự B, G, R, A).
pub fn recolor_argb32(data: &mut [u8], p: &Palette) {
    for px in data.as_chunks_mut::<4>().0 {
        if p.dark {
            let l = luminance(px[2], px[1], px[0]);
            let c = mix(p.fg, p.bg, l);
            px[..3].copy_from_slice(&[c.2, c.1, c.0]);
        } else {
            for (v, paper) in px[..3].iter_mut().zip([p.bg.2, p.bg.1, p.bg.0]) {
                *v = ((u16::from(*v) * u16::from(paper) + 127) / 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(w: f64, b: f64) -> Theme {
        Theme {
            warmth: w,
            brightness: b,
            ..Theme::from_preset(Preset::White)
        }
    }

    #[test]
    fn paper_colour_follows_sliders() {
        assert_eq!(palette(&t(0.0, 1.0)).bg, Rgb(255, 255, 255));
        assert_eq!(palette(&t(1.0, 1.0)).bg, Rgb(255, 219, 139));
        assert_eq!(palette(&t(0.5, 1.0)).bg, Rgb(255, 237, 197));
        assert_eq!(palette(&t(0.0, 0.5)).bg, Rgb(128, 128, 128));
    }

    #[test]
    fn custom_colours_win_over_sliders() {
        let theme = Theme {
            custom_bg: Some(Rgb(1, 2, 3)),
            custom_fg: Some(Rgb(4, 5, 6)),
            ..t(1.0, 1.0)
        };
        let p = palette(&theme);
        assert_eq!((p.bg, p.fg, p.dark), (Rgb(1, 2, 3), Rgb(4, 5, 6), true));
    }

    #[test]
    fn sepia_and_dark_have_their_own_text_colour() {
        assert_eq!(palette(&Theme::from_preset(Preset::Sepia)).fg, Rgb(91, 70, 54));
        let dark = palette(&Theme::from_preset(Preset::Dark));
        assert_eq!((dark.bg, dark.dark), (Rgb(30, 30, 30), true));
        assert_eq!(dark.fg, Rgb(210, 203, 188));
    }

    #[test]
    fn light_recolor_multiplies_and_keeps_black() {
        let p = Palette { bg: Rgb(255, 237, 197), fg: Rgb(26, 26, 26), dark: false };
        let mut px = [255, 255, 255, 255, 0, 0, 0, 255];
        recolor_argb32(&mut px, &p);
        assert_eq!(px, [197, 237, 255, 255, 0, 0, 0, 255]);
    }

    #[test]
    fn dark_recolor_maps_white_to_bg_and_black_to_fg() {
        let p = Palette { bg: Rgb(30, 31, 32), fg: Rgb(200, 190, 180), dark: true };
        let mut px = [255, 255, 255, 255, 0, 0, 0, 255];
        recolor_argb32(&mut px, &p);
        assert_eq!(px, [32, 31, 30, 255, 180, 190, 200, 255]);
    }

    #[test]
    fn css_carries_colours_and_typography() {
        let mut a = Appearance::default();
        let p = palette(&a.theme);
        let css = epub_css(&a);
        for needle in [&p.bg.hex(), &p.fg.hex(), "font-size: 18px", "line-height: 1.5", "text-align: justify"] {
            assert!(css.contains(needle), "thiếu {needle}");
        }
        a.justify = false;
        assert!(!epub_css(&a).contains("text-align: justify"));
    }

    #[test]
    fn font_family_cannot_break_out_of_the_css_string() {
        let a = Appearance {
            font_family: Some("x\"; } body { display:none".into()),
            ..Appearance::default()
        };
        assert!(epub_css(&a).contains("font-family: \"x; } body { display:none\""));
    }

    #[test]
    fn hyphenation_is_on_by_default_and_can_be_turned_off() {
        let on = epub_css(&Appearance::default());
        assert!(on.contains("hyphens: auto"));
        let off = epub_css(&Appearance { hyphenate: false, ..Appearance::default() });
        assert!(off.contains("hyphens: manual") && !off.contains("hyphens: auto"));
    }

    #[test]
    fn reading_mode_follows_the_stored_fields() {
        let mut a = Appearance::default();
        assert_eq!(a.reading_mode(), ReadingMode::TwoPages);
        a.columns = 1;
        assert_eq!(a.reading_mode(), ReadingMode::OnePage);
        a.scrolled = true;
        assert_eq!(a.reading_mode(), ReadingMode::Scrolled);
    }

    #[test]
    fn choosing_a_reading_mode_sets_the_fields() {
        let mut a = Appearance::default();
        for mode in [ReadingMode::OnePage, ReadingMode::TwoPages, ReadingMode::Scrolled] {
            a.set_reading_mode(mode);
            assert_eq!(a.reading_mode(), mode);
        }
        a.set_reading_mode(ReadingMode::OnePage);
        assert_eq!((a.columns, a.scrolled), (1, false));
    }

    #[test]
    fn column_width_is_limited() {
        let wide = |max_width| Appearance { max_width, ..Appearance::default() }.clamped().max_width;
        assert_eq!((wide(1), wide(720), wide(9999)), (400, 720, 1400));
    }

    #[test]
    fn clamped_limits_values() {
        let c = Appearance {
            font_size: 500,
            columns: 7,
            margin: 999,
            line_height: f64::NAN,
            theme: Theme { warmth: -1.0, brightness: 0.1, ..Theme::default() },
            ..Appearance::default()
        }
        .clamped();
        assert_eq!((c.font_size, c.columns, c.margin, c.line_height), (40, 2, 120, 1.5));
        assert_eq!((c.theme.warmth, c.theme.brightness), (0.0, 0.5));
    }

    #[test]
    fn colours_round_trip_as_hex() {
        assert_eq!(Rgb(255, 219, 139).hex(), "#ffdb8b");
        assert_eq!(Rgb::parse("#ffdb8b"), Some(Rgb(255, 219, 139)));
        assert_eq!(Rgb::parse("#ffdb8"), None);
        assert_eq!(Rgb::parse("#gggggg"), None);
        assert_eq!(Rgb::parse("#ééé"), None);
    }

    #[test]
    fn images_invert_only_when_asked_and_dark() {
        let mut a = Appearance { theme: Theme::from_preset(Preset::Dark), ..Appearance::default() };
        assert!(!epub_css(&a).contains("invert"));
        a.invert_images = true;
        assert!(epub_css(&a).contains("invert(1)"));
        a.theme = Theme::from_preset(Preset::Yellow);
        assert!(!epub_css(&a).contains("invert"));
    }

    #[test]
    fn quick_zoom_steps_and_resets() {
        let a = Appearance::default();
        assert_eq!(a.zoomed(false, 1).font_size, 19);
        assert_eq!(a.zoomed(false, -1).font_size, 17);
        assert_eq!(a.zoomed(false, 1).zoomed(false, 0).font_size, 18);
        assert_eq!(a.zoomed(true, 1).pdf_zoom, PdfZoom::Percent(110));
        assert_eq!(a.zoomed(true, -1).zoomed(true, -1).pdf_zoom, PdfZoom::Percent(80));
        assert_eq!(a.zoomed(true, 1).zoomed(true, 0).pdf_zoom, PdfZoom::FitWidth);
        let big = Appearance { pdf_zoom: PdfZoom::Percent(9999), font_size: 40, ..a };
        assert_eq!(big.clone().clamped().pdf_zoom, PdfZoom::Percent(400));
        assert_eq!(big.zoomed(false, 1).font_size, 40);
    }

    #[test]
    fn selected_text_stays_visible_on_dark_paper() {
        let dark = Appearance { theme: Theme::from_preset(Preset::Dark), ..Appearance::default() };
        assert!(epub_css(&dark).contains("::selection"));
        assert!(!epub_css(&Appearance::default()).contains("::selection"));
    }

    #[test]
    fn dimmed_text_stays_readable_on_every_paper() {
        for preset in [Preset::White, Preset::Yellow, Preset::Sepia, Preset::Dark] {
            let p = palette(&Theme::from_preset(preset));
            let shown = mix(p.bg, p.fg, dim_opacity(&p));
            assert!(contrast(shown, p.bg) >= 4.5, "{preset:?}: {}", contrast(shown, p.bg));
            assert!(dim_opacity(&p) < 1.0);
        }
        // Màu tự chọn quá nhạt thì không làm mờ thêm.
        let faint = Palette { bg: Rgb(255, 255, 255), fg: Rgb(200, 200, 200), dark: false };
        assert_eq!(dim_opacity(&faint), 1.0);
    }
}
