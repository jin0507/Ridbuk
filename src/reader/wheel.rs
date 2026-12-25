//! Lăn chuột ở mép trang PDF thì sang trang.

/// Hai lần sang trang cách nhau ít nhất chừng này.
const PAUSE_MS: u64 = 250;
/// Bàn di chuột phải đẩy quá mép chừng này pixel mới sang trang.
const TOUCHPAD_PUSH: f64 = 50.0;

#[derive(Default)]
pub struct Wheel {
    pushed: f64,
    turned: Option<u64>,
}

impl Wheel {
    /// Một lần lăn `delta` (âm là lên). `at` là (vị trí, chiều cao trang, chiều cao khung nhìn).
    /// Trả về 1 để sang trang sau, -1 để về trang trước.
    pub fn push(&mut self, delta: f64, pixels: bool, now_ms: u64, at: (f64, f64, f64)) -> Option<i8> {
        let (value, upper, page) = at;
        let direction = if delta > 0.0 && value + page >= upper - 1.0 {
            1
        } else if delta < 0.0 && value <= 1.0 {
            -1
        } else {
            self.pushed = 0.0;
            return None;
        };
        if self.turned.is_some_and(|t| now_ms.saturating_sub(t) < PAUSE_MS) {
            return None;
        }
        if self.pushed * delta < 0.0 {
            self.pushed = 0.0;
        }
        self.pushed += delta;
        if pixels && self.pushed.abs() < TOUCHPAD_PUSH {
            return None;
        }
        self.pushed = 0.0;
        self.turned = Some(now_ms);
        Some(direction)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Trang cao 1000, khung nhìn cao 600: cuộn được từ 0 đến 400.
    const TOP: (f64, f64, f64) = (0.0, 1000.0, 600.0);
    const BOTTOM: (f64, f64, f64) = (400.0, 1000.0, 600.0);
    const MIDDLE: (f64, f64, f64) = (200.0, 1000.0, 600.0);

    #[test]
    fn turns_only_past_the_edge() {
        let mut w = Wheel::default();
        assert_eq!(w.push(1.0, false, 0, MIDDLE), None);
        assert_eq!(w.push(1.0, false, 1000, TOP), None);
        assert_eq!(w.push(-1.0, false, 2000, BOTTOM), None);
        assert_eq!(w.push(1.0, false, 3000, BOTTOM), Some(1));
        assert_eq!(w.push(-1.0, false, 4000, TOP), Some(-1));
    }

    #[test]
    fn a_page_that_fits_turns_at_once() {
        let mut w = Wheel::default();
        assert_eq!(w.push(1.0, false, 0, (0.0, 600.0, 600.0)), Some(1));
    }

    #[test]
    fn a_fast_spin_turns_one_page_at_a_time() {
        let mut w = Wheel::default();
        assert_eq!(w.push(1.0, false, 1000, BOTTOM), Some(1));
        assert_eq!(w.push(1.0, false, 1100, BOTTOM), None);
        assert_eq!(w.push(1.0, false, 1300, BOTTOM), Some(1));
    }

    #[test]
    fn a_touchpad_has_to_push_a_little_further() {
        let mut w = Wheel::default();
        assert_eq!(w.push(20.0, true, 1000, BOTTOM), None);
        assert_eq!(w.push(20.0, true, 1020, BOTTOM), None);
        assert_eq!(w.push(20.0, true, 1040, BOTTOM), Some(1));
        // Lực đẩy bị bỏ khi rời mép.
        assert_eq!(w.push(40.0, true, 2000, BOTTOM), None);
        assert_eq!(w.push(-5.0, true, 2010, MIDDLE), None);
        assert_eq!(w.push(40.0, true, 2020, BOTTOM), None);
    }
}
