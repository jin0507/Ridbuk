//! Lịch sử nhảy trang, nhãn vị trí và luật hiện thanh công cụ. Không phụ thuộc giao diện.

use crate::reader::Location;

/// Những chỗ đã rời đi khi nhảy, để quay lại.
#[derive(Default)]
pub struct History {
    stack: Vec<Location>,
}

impl History {
    pub fn push(&mut self, from: Location) {
        if self.stack.last() == Some(&from) {
            return;
        }
        if self.stack.len() == 100 {
            self.stack.remove(0);
        }
        self.stack.push(from);
    }
    pub fn pop(&mut self) -> Option<Location> {
        self.stack.pop()
    }
    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }
}

/// Vị trí (tính từ 0) và số phút còn lại, để hiện ở chân trang.
pub fn position_label(current: u32, total: u32, section_min: f64, total_min: f64) -> String {
    let minutes = |m: f64| {
        if m.is_nan() || m < 1.0 {
            "dưới 1 phút".to_string()
        } else {
            format!("{} phút", m.ceil())
        }
    };
    // Thời gian cả sách không bao giờ ghi "dưới": còn chữ thì ít nhất 1 phút.
    let whole = format!("{} phút", total_min.ceil().max(1.0));
    format!(
        "Vị trí {}/{total} · còn {} trong chương, {whole} cả sách",
        current.saturating_add(1).min(total.max(1)),
        minutes(section_min),
    )
}

/// Thanh công cụ tự ẩn thì chỉ hiện khi con trỏ sát mép trên hoặc dưới.
pub fn bars_visible(pointer_y: Option<f64>, height: f64, pinned: bool) -> bool {
    const EDGE: f64 = 60.0;
    pinned || pointer_y.is_some_and(|y| y < EDGE || y > height - EDGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(page: u32) -> Location {
        Location::Pdf(page)
    }

    #[test]
    fn history_returns_in_reverse_and_skips_repeats() {
        let mut h = History::default();
        assert!(h.is_empty() && h.pop().is_none());
        h.push(at(1));
        h.push(at(1));
        h.push(at(5));
        assert_eq!((h.pop(), h.pop(), h.pop()), (Some(at(5)), Some(at(1)), None));
    }

    #[test]
    fn history_is_bounded() {
        let mut h = History::default();
        (0..500).for_each(|p| h.push(at(p)));
        assert_eq!(std::iter::from_fn(|| h.pop()).count(), 100);
    }

    #[test]
    fn position_label_rounds_minutes_up() {
        assert_eq!(
            position_label(2, 14, 3.2, 12.4),
            "Vị trí 3/14 · còn 4 phút trong chương, 13 phút cả sách"
        );
        assert_eq!(
            position_label(13, 14, 0.0, 0.3),
            "Vị trí 14/14 · còn dưới 1 phút trong chương, 1 phút cả sách"
        );
    }

    #[test]
    fn position_past_the_end_is_clamped() {
        assert!(position_label(14, 14, 0.0, 0.0).starts_with("Vị trí 14/14"));
    }

    #[test]
    fn bars_show_near_edges_or_when_pinned() {
        assert!(bars_visible(Some(10.0), 800.0, false) && bars_visible(Some(790.0), 800.0, false));
        assert!(!bars_visible(Some(400.0), 800.0, false));
        assert!(bars_visible(Some(400.0), 800.0, true));
        // Con trỏ chưa đụng tới, hoặc đã hết thời gian chào: ẩn.
        assert!(!bars_visible(None, 800.0, false));
        assert!(bars_visible(None, 800.0, true));
    }
}
