//! Đọc thành tiếng: đang ở bước nào và làm gì tiếp. Không đụng tới giao diện.

/// Số trang trắng liền nhau tối đa trước khi bỏ cuộc (PDF bản scan không có chữ).
pub const MAX_BLANK: u32 = 5;
/// Số lần xin chữ một trang trước khi bỏ cuộc.
pub const MAX_ASKS: u32 = 5;

#[derive(Debug, PartialEq)]
pub enum Step<L> {
    Nothing,
    /// Ngừng giọng cũ và xin chữ của trang đang xem.
    Ask,
    /// Đọc chữ vừa nhận.
    Say,
    /// Lật sang phần kế.
    Turn { blank: bool },
    Stop,
    /// Không thấy chữ để đọc: dừng và quay về chỗ bắt đầu.
    NoText(Option<L>),
}

#[derive(Default)]
enum State<L> {
    #[default]
    Off,
    Asked(Option<L>),
    Page(Option<L>),
    Turning(Option<L>),
}

pub struct Reading<L> {
    state: State<L>,
    start: Option<L>,
    blanks: u32,
    asks: u32,
    /// Đổi mỗi lần sang bước mới, để hẹn giờ cũ biết mình đã lỗi thời.
    ticket: u64,
}

impl<L> Default for Reading<L> {
    fn default() -> Self {
        Self { state: State::Off, start: None, blanks: 0, asks: 0, ticket: 0 }
    }
}

impl<L: Clone + PartialEq> Reading<L> {
    pub fn is_on(&self) -> bool {
        !matches!(self.state, State::Off)
    }

    pub fn ticket(&self) -> u64 {
        self.ticket
    }

    fn enter(&mut self, state: State<L>) {
        self.state = state;
        self.ticket += 1;
    }

    fn ask(&mut self, at: Option<L>) -> Step<L> {
        self.asks = 0;
        self.enter(State::Asked(at));
        Step::Ask
    }

    pub fn start(&mut self, at: Option<L>) -> Step<L> {
        self.start = at.clone();
        self.blanks = 0;
        self.ask(at)
    }

    pub fn stop(&mut self) {
        self.enter(State::Off);
    }

    pub fn text(&mut self, text: &str, at: Option<L>) -> Step<L> {
        if !matches!(self.state, State::Asked(_)) {
            return Step::Nothing;
        }
        if !text.trim().is_empty() {
            self.blanks = 0;
            self.enter(State::Page(at));
            return Step::Say;
        }
        self.blanks += 1;
        if self.blanks > MAX_BLANK {
            self.stop();
            return Step::NoText(self.start.clone());
        }
        self.enter(State::Turning(at));
        Step::Turn { blank: true }
    }

    /// Đọc xong một trang.
    pub fn finished(&mut self) -> Step<L> {
        let State::Page(at) = &self.state else { return Step::Nothing };
        let at = at.clone();
        self.enter(State::Turning(at));
        Step::Turn { blank: false }
    }

    /// Trang đang xem vừa được báo lại.
    pub fn moved(&mut self, to: Option<L>) -> Step<L> {
        match &self.state {
            State::Off => Step::Nothing,
            // Lật rồi mà vẫn chỗ cũ: hết sách.
            State::Turning(from) if *from == to => {
                self.stop();
                Step::Stop
            }
            State::Asked(at) | State::Page(at) if *at == to => Step::Nothing,
            _ => self.ask(to),
        }
    }

    /// Hẹn giờ gắn với `ticket` đã tới hạn.
    pub fn overdue(&mut self, ticket: u64) -> Step<L> {
        if ticket != self.ticket {
            return Step::Nothing;
        }
        match self.state {
            State::Asked(_) if self.asks + 1 < MAX_ASKS => {
                self.asks += 1;
                Step::Ask
            }
            State::Asked(_) | State::Turning(_) => {
                self.stop();
                Step::Stop
            }
            State::Off | State::Page(_) => Step::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saying(at: u32, text: &str) -> Reading<u32> {
        let mut r = Reading::default();
        assert_eq!(r.start(Some(at)), Step::Ask);
        assert_eq!(r.text(text, Some(at)), Step::Say);
        r
    }

    #[test]
    fn says_a_page_turns_and_asks_for_the_next() {
        let mut r = saying(1, "một");
        assert_eq!(r.finished(), Step::Turn { blank: false });
        assert_eq!(r.moved(Some(2)), Step::Ask);
        assert_eq!(r.text("hai", Some(2)), Step::Say);
    }

    #[test]
    fn gives_up_after_several_blank_pages_and_returns_to_the_start() {
        let mut r = Reading::default();
        r.start(Some(10));
        for page in 10..10 + MAX_BLANK {
            assert_eq!(r.text(" ", Some(page)), Step::Turn { blank: true });
            assert_eq!(r.moved(Some(page + 1)), Step::Ask);
        }
        assert_eq!(r.text("", Some(10 + MAX_BLANK)), Step::NoText(Some(10)));
        assert!(!r.is_on());
    }

    #[test]
    fn turning_by_hand_reads_the_new_page_instead_of_skipping_it() {
        let mut r = saying(5, "năm");
        assert_eq!(r.moved(Some(5)), Step::Nothing);
        assert_eq!(r.moved(Some(8)), Step::Ask);
        // Giọng của trang cũ có báo xong muộn thì cũng không lật.
        assert_eq!(r.finished(), Step::Nothing);
    }

    #[test]
    fn asks_again_when_the_page_changes_before_the_text_arrives() {
        let mut r = Reading::default();
        r.start(Some(1));
        assert_eq!(r.moved(Some(4)), Step::Ask);
    }

    #[test]
    fn asks_again_if_the_page_never_answers_then_stops() {
        let mut r = Reading::<u32>::default();
        r.start(Some(1));
        for _ in 0..MAX_ASKS - 1 {
            assert_eq!(r.overdue(r.ticket()), Step::Ask);
        }
        assert_eq!(r.overdue(r.ticket()), Step::Stop);
    }

    #[test]
    fn an_old_timer_does_not_stop_a_later_turn() {
        let mut r = saying(1, "một");
        r.finished();
        let old = r.ticket();
        r.moved(Some(2));
        r.text("hai", Some(2));
        r.finished();
        assert_eq!(r.overdue(old), Step::Nothing);
        // Lật mà vị trí không đổi, hoặc quá hạn: hết sách.
        assert_eq!(r.moved(Some(2)), Step::Stop);
    }

    #[test]
    fn nothing_happens_after_stop() {
        let mut r = saying(1, "một");
        r.stop();
        assert_eq!(r.finished(), Step::Nothing);
        assert_eq!(r.moved(Some(2)), Step::Nothing);
        assert_eq!(r.text("x", Some(2)), Step::Nothing);
    }
}
