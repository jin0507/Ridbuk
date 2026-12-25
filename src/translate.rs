//! Dịch sang tiếng Việt bằng MyMemory. Chỉ nối mạng khi người đọc bấm "Dịch".

use gtk4::glib;
use soup::prelude::*;

/// Tiếng nguồn chọn được: (mã gửi đi, tên hiện ra).
pub const LANGUAGES: [(&str, &str); 8] = [
    ("en", "Tiếng Anh"),
    ("fr", "Tiếng Pháp"),
    ("de", "Tiếng Đức"),
    ("es", "Tiếng Tây Ban Nha"),
    ("zh-CN", "Tiếng Trung"),
    ("ja", "Tiếng Nhật"),
    ("ko", "Tiếng Hàn"),
    ("ru", "Tiếng Nga"),
];
/// MyMemory nhận tối đa chừng này byte mỗi lần gửi.
pub const MAX_BYTES: usize = 500;
/// Mỗi ngày chỉ được 5000 ký tự, nên một lần không gửi quá chừng này.
pub const MAX_CHARS: usize = 2000;

#[derive(Debug, PartialEq)]
pub enum Refusal {
    /// Hết hạn mức trong ngày.
    Quota,
    Failed(String),
}

/// Vị trí trong `LANGUAGES` theo tiếng của sách; không biết thì tiếng Anh.
pub fn source_language(book: Option<&str>) -> usize {
    let main = book.unwrap_or("").split(['-', '_']).next().unwrap_or("").to_lowercase();
    LANGUAGES
        .iter()
        .position(|(code, _)| code.split('-').next() == Some(main.as_str()))
        .unwrap_or(0)
}

/// Cắt thành các đoạn vừa `MAX_BYTES`, ưu tiên cắt sau câu rồi tới khoảng trắng.
pub fn chunks(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest = text.trim();
    while rest.len() > MAX_BYTES {
        let mut limit = MAX_BYTES;
        while !rest.is_char_boundary(limit) {
            limit -= 1;
        }
        // Tính cả ký tự ngay sau giới hạn: khoảng trắng ở đó vẫn là chỗ cắt được.
        let next = limit + rest[limit..].chars().next().map_or(0, char::len_utf8);
        let head = &rest[..next];
        let ends = ['.', '!', '?', '…', '。', '！', '？'];
        let sentence = head
            .char_indices()
            .filter_map(|(i, c)| c.is_whitespace().then_some(i))
            .rfind(|&i| i <= limit && head[..i].ends_with(ends));
        let space = head.rfind(char::is_whitespace).filter(|&i| i <= limit);
        let cut = sentence.or(space).filter(|&i| i > 0).unwrap_or(limit);
        parts.push(rest[..cut].trim_end().to_string());
        rest = rest[cut..].trim_start();
    }
    if !rest.is_empty() {
        parts.push(rest.to_string());
    }
    parts
}

pub fn request_url(chunk: &str, from: &str) -> String {
    let text = glib::Uri::escape_string(chunk, None, false);
    format!("https://api.mymemory.translated.net/get?q={text}&langpair={from}%7Cvi")
}

pub fn parse(body: &[u8]) -> Result<String, Refusal> {
    let unreadable = || Refusal::Failed("máy chủ trả lời không đọc được".into());
    let json: serde_json::Value = serde_json::from_slice(body).map_err(|_| unreadable())?;
    // Trạng thái khi là số, khi là chuỗi.
    let status = &json["responseStatus"];
    let status = status.as_u64().or_else(|| status.as_str()?.parse().ok());
    if status == Some(429) || json["quotaFinished"] == true {
        return Err(Refusal::Quota);
    }
    if status != Some(200) {
        let why = json["responseDetails"].as_str().filter(|s| !s.is_empty());
        return Err(why.map_or_else(unreadable, |why| Refusal::Failed(why.into())));
    }
    let text = json["responseData"]["translatedText"].as_str().ok_or_else(unreadable)?;
    // `&amp;` giải sau cùng để không giải hai lần.
    Ok([("&#39;", "'"), ("&quot;", "\""), ("&lt;", "<"), ("&gt;", ">"), ("&amp;", "&")]
        .iter()
        .fold(text.to_string(), |text, (from, to)| text.replace(from, to)))
}

/// Dịch cả đoạn, gửi lần lượt từng phần.
pub async fn translate(text: String, from: &'static str) -> Result<String, Refusal> {
    let session = soup::Session::new();
    session.set_timeout(15);
    session.set_user_agent("readbok");
    let text: String = text.chars().take(MAX_CHARS).collect();
    let mut done = Vec::new();
    for chunk in chunks(&text) {
        let message = soup::Message::new("GET", &request_url(&chunk, from))
            .map_err(|e| Refusal::Failed(e.to_string()))?;
        let body = session
            .send_and_read_future(&message, glib::Priority::DEFAULT)
            .await
            .map_err(|e| Refusal::Failed(e.to_string()))?;
        done.push(parse(&body)?);
    }
    Ok(done.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_language_follows_the_book_and_falls_back_to_english() {
        assert_eq!(LANGUAGES[source_language(Some("fr-FR"))].0, "fr");
        assert_eq!(LANGUAGES[source_language(Some("ZH"))].0, "zh-CN");
        for other in [None, Some("vi"), Some(""), Some("xx")] {
            assert_eq!(LANGUAGES[source_language(other)].0, "en");
        }
    }

    #[test]
    fn long_text_is_cut_at_sentences_within_the_byte_limit() {
        let text = "One two. ".repeat(100);
        let parts = chunks(&text);
        assert!(parts.len() > 1);
        assert!(parts.iter().all(|p| p.len() <= MAX_BYTES && p.ends_with('.')));
        assert_eq!(parts.join(" "), text.trim());
    }

    #[test]
    fn text_without_sentences_or_spaces_still_fits() {
        let words = "chữ ".repeat(300);
        assert!(chunks(&words).iter().all(|p| p.len() <= MAX_BYTES && p.ends_with("chữ")));
        let solid = "ế".repeat(600);
        let parts = chunks(&solid);
        assert!(parts.iter().all(|p| p.len() <= MAX_BYTES));
        assert_eq!(parts.concat(), solid);
        assert!(chunks("  \n ").is_empty());
    }

    #[test]
    fn request_escapes_the_text() {
        assert_eq!(
            request_url("a&b #", "en"),
            "https://api.mymemory.translated.net/get?q=a%26b%20%23&langpair=en%7Cvi"
        );
    }

    #[test]
    fn reads_the_translation_and_its_entities() {
        let body = br#"{"responseData":{"translatedText":"Anh &#39;A&#39; &amp;amp;"},"responseStatus":200}"#;
        assert_eq!(parse(body).unwrap(), "Anh 'A' &amp;");
    }

    #[test]
    fn a_refusal_is_an_error_not_a_translation() {
        let quota = br#"{"responseData":{"translatedText":"MYMEMORY WARNING: YOU USED ALL"},"responseStatus":429,"quotaFinished":true}"#;
        assert_eq!(parse(quota), Err(Refusal::Quota));
        let bad = br#"{"responseData":{"translatedText":"INVALID"},"responseStatus":"403","responseDetails":"INVALID LANGUAGE PAIR"}"#;
        assert_eq!(parse(bad), Err(Refusal::Failed("INVALID LANGUAGE PAIR".into())));
        assert!(matches!(parse(b"<html>"), Err(Refusal::Failed(_))));
    }
}
