//! Những việc nhờ chương trình khác làm: tra cứu trong trình duyệt.

use gtk4::glib;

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
}
