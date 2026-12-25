//! Những việc nhờ chương trình khác làm: tra cứu trong trình duyệt, đọc thành tiếng.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::{gio, glib};

#[derive(Debug, Clone, Copy)]
pub enum Lookup {
    Dictionary,
    Wikipedia,
    Translate,
}

/// Trang để mở trong trình duyệt. App không tự nối mạng: chỉ khi người đọc bấm,
/// đoạn chữ mới đi ra ngoài, qua trình duyệt của họ.
pub fn lookup_url(kind: Lookup, text: &str) -> String {
    let text: String = text.trim().chars().take(1000).collect();
    let text = glib::Uri::escape_string(&text, None, false);
    match kind {
        Lookup::Dictionary => format!("https://vi.wiktionary.org/wiki/Special:Search?search={text}"),
        Lookup::Wikipedia => format!("https://vi.wikipedia.org/wiki/Special:Search?search={text}"),
        Lookup::Translate => {
            format!("https://translate.google.com/?sl=auto&tl=vi&op=translate&text={text}")
        }
    }
}

/// Nơi tải sách miễn phí, hợp pháp.
pub const CATALOGS: [(&str, &str); 3] = [
    ("Project Gutenberg", "https://www.gutenberg.org/"),
    ("Standard Ebooks", "https://standardebooks.org/ebooks"),
    ("Wikisource tiếng Việt", "https://vi.wikisource.org/"),
];

/// Giọng đọc: có chữ riêng của tiếng Việt thì đọc tiếng Việt.
pub fn speech_language(text: &str) -> &'static str {
    let vietnamese = text.to_lowercase().chars().any(|c| {
        matches!(c, 'ă' | 'đ' | 'ơ' | 'ư' | '\u{1ea0}'..='\u{1ef9}')
    });
    if vietnamese { "vi" } else { "en" }
}

/// Đọc thành tiếng bằng `spd-say` (speech-dispatcher), chạy ngay trên máy.
#[derive(Default)]
pub struct Speaker {
    /// Đổi số mỗi lần bắt đầu hoặc dừng, để lời đọc cũ không gọi tiếp.
    turn: Rc<Cell<u64>>,
    /// Tiến trình đang đọc dở; đọc xong thì bỏ ra.
    process: Rc<RefCell<Option<gio::Subprocess>>>,
}

impl Speaker {
    pub fn available() -> bool {
        glib::find_program_in_path("spd-say").is_some()
    }

    /// Đọc `text`; đọc hết thì gọi `done` (không gọi nếu bị dừng).
    pub fn say(&self, text: &str, done: impl FnOnce(bool) + 'static) -> Result<(), glib::Error> {
        self.stop();
        // Chữ đi thành một đối số riêng sau `--`, không qua shell.
        let args = ["spd-say", "--wait", "-l", speech_language(text), "--", text];
        let args: Vec<&std::ffi::OsStr> = args.iter().map(std::ffi::OsStr::new).collect();
        let process = gio::Subprocess::newv(&args, gio::SubprocessFlags::NONE)?;
        self.process.replace(Some(process.clone()));
        let (turn, mine, running) = (self.turn.clone(), self.turn.get(), self.process.clone());
        process.wait_check_async(gio::Cancellable::NONE, move |result| {
            if turn.get() == mine {
                running.take();
                done(result.is_ok());
            }
        });
        Ok(())
    }

    pub fn stop(&self) {
        self.turn.set(self.turn.get() + 1);
        if let Some(process) = self.process.take() {
            process.force_exit();
            // Tắt `spd-say` chưa làm loa im: phải bảo speech-dispatcher hủy.
            let cancel = ["spd-say", "-C"].map(std::ffi::OsStr::new);
            // Đợi hủy xong: chạy song song thì có thể hủy luôn đoạn đọc ngay sau đó.
            let cancelled = gio::Subprocess::newv(&cancel, gio::SubprocessFlags::NONE)
                .and_then(|p| p.wait(gio::Cancellable::NONE));
            if let Err(e) = cancelled {
                eprintln!("Không dừng được giọng đọc: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_links_escape_the_selected_text() {
        let url = lookup_url(Lookup::Wikipedia, "  con mèo & chó?#x\n");
        assert_eq!(
            url,
            "https://vi.wikipedia.org/wiki/Special:Search?search=con%20m%C3%A8o%20%26%20ch%C3%B3%3F%23x"
        );
        assert!(lookup_url(Lookup::Dictionary, "a").starts_with("https://vi.wiktionary.org/"));
        assert!(lookup_url(Lookup::Translate, "a").ends_with("&op=translate&text=a"));
    }

    #[test]
    fn a_very_long_selection_is_cut_at_a_character_boundary() {
        let url = lookup_url(Lookup::Translate, &"ế".repeat(5000));
        assert_eq!(url.matches("%E1%BA%BF").count(), 1000);
    }

    #[test]
    fn speech_language_follows_the_text() {
        assert_eq!(speech_language("Trời ngả chiều"), "vi");
        assert_eq!(speech_language("The quick brown fox, café"), "en");
    }
}
