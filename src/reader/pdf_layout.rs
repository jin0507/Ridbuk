//! Xếp các trang PDF lên khung vẽ: một trang, hai trang, hoặc cuộn liên tục.
//! Không phụ thuộc widget.

use crate::theme::{PdfLayout, PdfZoom};

/// Khoảng cách giữa hai trang (px).
pub const GAP: f64 = 12.0;

/// Cạnh lớn nhất của ảnh trang, để trang khổng lồ không ngốn hết bộ nhớ.
pub const MAX_SIDE: f64 = 8192.0;

/// Số pixel trên một điểm PDF của một trang cỡ `size` trong khung `view`.
pub fn scale(size: (f64, f64), view: (f64, f64), zoom: PdfZoom) -> f64 {
    let (pw, ph) = (size.0.max(1.0), size.1.max(1.0));
    let by_width = view.0.max(1.0) / pw;
    match zoom {
        PdfZoom::FitWidth => by_width,
        PdfZoom::FitPage => by_width.min(view.1.max(1.0) / ph),
        PdfZoom::Percent(p) => by_width * f64::from(p) / 100.0,
    }
    .min(MAX_SIDE / pw.max(ph))
}

/// Phần khung nhìn dành cho một trang.
pub fn slot(mode: PdfLayout, view: (f64, f64)) -> (f64, f64) {
    match mode {
        PdfLayout::Two => (((view.0 - GAP) / 2.0).max(1.0), view.1),
        PdfLayout::One | PdfLayout::Scroll => view,
    }
}

/// Một trang đã đặt lên khung vẽ; `k` là số pixel trên một điểm PDF.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub page: u32,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub k: f64,
}

#[derive(Debug, Default)]
pub struct Sheet {
    pub placed: Vec<Placed>,
    pub width: f64,
    pub height: f64,
}

pub fn arrange(
    mode: PdfLayout,
    sizes: &[(f64, f64)],
    current: u32,
    view: (f64, f64),
    zoom: PdfZoom,
) -> Sheet {
    let count = sizes.len() as u32;
    let current = current.min(count.saturating_sub(1));
    let shown = match mode {
        PdfLayout::One => current..(current + 1).min(count),
        PdfLayout::Two => (current - current % 2)..(current - current % 2 + 2).min(count),
        PdfLayout::Scroll => 0..count,
    };
    let view = slot(mode, view);
    let mut sheet = Sheet::default();
    let (mut x, mut y) = (0.0_f64, 0.0_f64);
    for page in shown {
        let size = sizes[page as usize];
        let k = scale(size, view, zoom);
        let (width, height) = ((size.0 * k).round().max(1.0), (size.1 * k).round().max(1.0));
        sheet.placed.push(Placed { page, x, y, width, height, k });
        sheet.width = sheet.width.max(x + width);
        sheet.height = sheet.height.max(y + height);
        match mode {
            PdfLayout::Two => x += width + GAP,
            _ => y += height + GAP,
        }
    }
    if mode == PdfLayout::Scroll {
        for p in &mut sheet.placed {
            p.x = ((sheet.width - p.width) / 2.0).floor();
        }
    }
    sheet
}

impl Sheet {
    pub fn of(&self, page: u32) -> Option<&Placed> {
        self.placed.iter().find(|p| p.page == page)
    }
    pub fn at(&self, x: f64, y: f64) -> Option<&Placed> {
        self.placed
            .iter()
            .find(|p| (p.x..p.x + p.width).contains(&x) && (p.y..p.y + p.height).contains(&y))
    }
    /// Các trang chạm vào dải dọc `top .. top + height`.
    pub fn visible(&self, top: f64, height: f64) -> Vec<u32> {
        self.placed
            .iter()
            .filter(|p| p.y < top + height && p.y + p.height > top)
            .map(|p| p.page)
            .collect()
    }
    /// Trang coi là đang đọc: trang ở quãng một phần ba trên của khung nhìn.
    pub fn reading(&self, top: f64, height: f64) -> Option<u32> {
        let line = top + height * 0.3;
        self.placed
            .iter()
            .find(|p| p.y + p.height + GAP > line)
            .or_else(|| self.placed.last())
            .map(|p| p.page)
    }
}

/// Trang tới khi lật; `None` nếu đã ở đầu hoặc cuối sách.
pub fn step(mode: PdfLayout, page: u32, direction: i8, pages: u32) -> Option<u32> {
    let size = if mode == PdfLayout::Two { 2 } else { 1 };
    let from = page - page % size;
    let to = if direction > 0 { from.checked_add(size)? } else { from.checked_sub(size)? };
    (to < pages).then_some(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [(f64, f64); 5] = [(100.0, 200.0); 5];

    fn pages(placed: &[Placed]) -> Vec<u32> {
        placed.iter().map(|p| p.page).collect()
    }

    #[test]
    fn one_page_fills_the_width() {
        let s = arrange(PdfLayout::One, &SIZES, 2, (400.0, 300.0), PdfZoom::FitWidth);
        assert_eq!(pages(&s.placed), [2]);
        let p = s.placed[0];
        assert_eq!((p.x, p.y, p.width, p.height, p.k), (0.0, 0.0, 400.0, 800.0, 4.0));
        assert_eq!((s.width, s.height), (400.0, 800.0));
    }

    #[test]
    fn two_pages_sit_side_by_side_as_a_fixed_pair() {
        for current in [2, 3] {
            let s = arrange(PdfLayout::Two, &SIZES, current, (412.0, 300.0), PdfZoom::FitWidth);
            assert_eq!(pages(&s.placed), [2, 3]);
            assert_eq!((s.placed[1].x, s.placed[0].width, s.width), (212.0, 200.0, 412.0));
        }
        // Trang lẻ cuối cùng đứng một mình.
        let last = arrange(PdfLayout::Two, &SIZES, 4, (412.0, 300.0), PdfZoom::FitWidth);
        assert_eq!(pages(&last.placed), [4]);
    }

    #[test]
    fn continuous_stacks_every_page_and_centres_narrow_ones() {
        let sizes = [(100.0, 200.0), (50.0, 100.0), (100.0, 200.0)];
        let s = arrange(PdfLayout::Scroll, &sizes, 0, (200.0, 300.0), PdfZoom::Percent(50));
        assert_eq!(pages(&s.placed), [0, 1, 2]);
        assert_eq!((s.placed[1].y, s.placed[2].y), (212.0, 424.0));
        assert_eq!(s.height, 624.0);
        // Vừa rộng là theo từng trang, nên trang hẹp vẫn rộng bằng nhau.
        assert_eq!((s.placed[1].width, s.placed[1].x), (100.0, 0.0));
    }

    #[test]
    fn finds_the_page_under_a_point_and_on_screen() {
        let s = arrange(PdfLayout::Scroll, &SIZES, 0, (100.0, 100.0), PdfZoom::FitWidth);
        assert_eq!(s.at(50.0, 10.0).map(|p| p.page), Some(0));
        assert_eq!(s.at(50.0, 213.0).map(|p| p.page), Some(1));
        // Trong khe giữa hai trang.
        assert_eq!(s.at(50.0, 205.0), None);
        assert_eq!(s.visible(0.0, 100.0), vec![0]);
        assert_eq!(s.visible(150.0, 100.0), vec![0, 1]);
        assert_eq!(s.reading(0.0, 100.0), Some(0));
        assert_eq!(s.reading(190.0, 100.0), Some(1));
        assert_eq!(s.reading(5000.0, 100.0), Some(4));
    }

    #[test]
    fn stepping_moves_by_what_is_shown() {
        assert_eq!(step(PdfLayout::One, 2, 1, 5), Some(3));
        assert_eq!(step(PdfLayout::One, 4, 1, 5), None);
        assert_eq!(step(PdfLayout::Two, 1, 1, 5), Some(2));
        assert_eq!(step(PdfLayout::Two, 3, -1, 5), Some(0));
        assert_eq!(step(PdfLayout::Two, 4, 1, 5), None);
        assert_eq!(step(PdfLayout::Two, 1, -1, 5), None);
        assert_eq!(step(PdfLayout::Scroll, 0, -1, 5), None);
    }
}
