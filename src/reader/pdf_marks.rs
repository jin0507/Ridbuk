//! Vẽ đoạn đánh dấu lên trang PDF, và tìm đoạn nằm dưới con trỏ. Không phụ thuộc widget.

use crate::notes::{Anchor, Highlight, Mark, PdfRect};
use crate::theme::Rgb;

/// Đoạn trên trang `page` chứa điểm (tính bằng điểm PDF); chồng nhau thì lấy đoạn mới nhất.
pub fn hit_test(items: &[Highlight], page: u32, point: (f64, f64)) -> Option<u64> {
    items
        .iter()
        .filter(|h| {
            matches!(&h.anchor, Anchor::Pdf { page: p, rects } if *p == page && rects.iter().any(|r| {
                (r.x..=r.x + r.width).contains(&point.0) && (r.y..=r.y + r.height).contains(&point.1)
            }))
        })
        .map(|h| h.id)
        .max()
}

/// Khung bao tất cả các dòng.
pub fn bounds(rects: &[PdfRect]) -> PdfRect {
    let Some(first) = rects.first() else {
        return PdfRect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 };
    };
    let (mut left, mut top) = (first.x, first.y);
    let (mut right, mut bottom) = (first.x + first.width, first.y + first.height);
    for r in &rects[1..] {
        left = left.min(r.x);
        top = top.min(r.y);
        right = right.max(r.x + r.width);
        bottom = bottom.max(r.y + r.height);
    }
    PdfRect { x: left, y: top, width: right - left, height: bottom - top }
}

/// Vẽ một đoạn; `k` là số pixel trên một điểm PDF.
pub fn draw(cx: &cairo::Context, rects: &[PdfRect], mark: Mark, k: f64, dark: bool) -> Result<(), cairo::Error> {
    cx.save()?;
    for r in rects {
        let (x, y, width, height) = (r.x * k, r.y * k, r.width * k, r.height * k);
        match mark {
            Mark::Highlight(Rgb(red, green, blue)) => {
                let channel = |v: u8| f64::from(v) / 255.0;
                // Giấy sáng thì nhân màu để chữ đen vẫn đen; giấy tối thì phủ nhạt.
                if dark {
                    cx.set_operator(cairo::Operator::Over);
                    cx.set_source_rgba(channel(red), channel(green), channel(blue), 0.35);
                } else {
                    cx.set_operator(cairo::Operator::Multiply);
                    cx.set_source_rgba(channel(red), channel(green), channel(blue), 0.45);
                }
                cx.rectangle(x, y, width, height);
                cx.fill()?;
            }
            Mark::Underline | Mark::Strikethrough => {
                cx.set_source_rgb(0.88, 0.11, 0.14);
                let at = if mark == Mark::Underline { height - 1.5 } else { height / 2.0 - 1.0 };
                cx.rectangle(x, y + at, width, 2.0);
                cx.fill()?;
            }
            Mark::Squiggly => {
                cx.set_source_rgb(0.88, 0.11, 0.14);
                cx.set_line_width(1.5);
                let base = y + height - 2.0;
                cx.move_to(x, base);
                let mut step = 0;
                while f64::from(step) * 3.0 < width {
                    step += 1;
                    let next = (x + f64::from(step) * 3.0).min(x + width);
                    cx.line_to(next, base + if step % 2 == 1 { 2.0 } else { -1.0 });
                }
                cx.stroke()?;
            }
        }
    }
    cx.restore()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> PdfRect {
        PdfRect { x, y, width, height }
    }

    fn item(id: u64, page: u32, rects: Vec<PdfRect>) -> Highlight {
        Highlight {
            id,
            anchor: Anchor::Pdf { page, rects },
            text: String::new(),
            note: None,
            mark: Mark::default(),
            label: String::new(),
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn newest_highlight_under_the_point_wins() {
        let items = [
            item(1, 0, vec![rect(0.0, 0.0, 50.0, 10.0)]),
            item(2, 0, vec![rect(40.0, 0.0, 50.0, 10.0)]),
            item(3, 1, vec![rect(0.0, 0.0, 99.0, 99.0)]),
        ];
        assert_eq!(hit_test(&items, 0, (45.0, 5.0)), Some(2));
        assert_eq!(hit_test(&items, 0, (5.0, 5.0)), Some(1));
        assert_eq!(hit_test(&items, 0, (5.0, 50.0)), None);
    }

    #[test]
    fn bounds_covers_every_line() {
        let b = bounds(&[rect(30.0, 10.0, 70.0, 12.0), rect(5.0, 30.0, 40.0, 12.0)]);
        assert_eq!(b, rect(5.0, 10.0, 95.0, 32.0));
        assert_eq!(bounds(&[]), rect(0.0, 0.0, 0.0, 0.0));
    }

    /// Vẽ lên nền một màu rồi đọc lại pixel (r, g, b).
    fn painted(mark: Mark, dark: bool, paper: f64, at: (usize, usize)) -> (u8, u8, u8) {
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 40, 40).unwrap();
        {
            let cx = cairo::Context::new(&surface).unwrap();
            cx.set_source_rgb(paper, paper, paper);
            cx.paint().unwrap();
            // Chữ đen giữa trang.
            cx.set_source_rgb(0.0, 0.0, 0.0);
            cx.rectangle(10.0, 10.0, 4.0, 4.0);
            cx.fill().unwrap();
            draw(&cx, &[rect(2.0, 2.0, 15.0, 15.0)], mark, 2.0, dark).unwrap();
        }
        surface.flush();
        let stride = surface.stride() as usize;
        let data = surface.data().unwrap();
        let p = &data[at.1 * stride + at.0 * 4..];
        (p[2], p[1], p[0])
    }

    #[test]
    fn highlight_colours_paper_and_keeps_ink_readable() {
        let yellow = Mark::Highlight(Rgb(255, 255, 0));
        let (r, g, b) = painted(yellow, false, 1.0, (6, 6));
        assert!(r > 240 && g > 240 && b < 160, "{r} {g} {b}");
        assert_eq!(painted(yellow, false, 1.0, (11, 11)), (0, 0, 0));
        assert_eq!(painted(yellow, false, 1.0, (38, 38)), (255, 255, 255));
    }

    #[test]
    fn highlight_on_dark_paper_stays_visible_but_dim() {
        let (r, g, b) = painted(Mark::Highlight(Rgb(255, 255, 0)), true, 0.12, (6, 6));
        assert!(r > 70 && r < 150 && g > 70 && b < 40, "{r} {g} {b}");
    }

    #[test]
    fn line_marks_do_not_fill_the_text() {
        for mark in [Mark::Underline, Mark::Squiggly, Mark::Strikethrough] {
            assert_eq!(painted(mark, false, 1.0, (6, 6)), (255, 255, 255), "{mark:?}");
        }
        // Gạch chân nằm sát đáy, gạch ngang nằm giữa.
        assert_ne!(painted(Mark::Underline, false, 1.0, (20, 32)), (255, 255, 255));
        assert_ne!(painted(Mark::Strikethrough, false, 1.0, (20, 19)), (255, 255, 255));
    }
}
