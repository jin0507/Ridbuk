//! Đoạn đánh dấu và ghi chú. Không phụ thuộc giao diện.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};

use crate::theme::Rgb;

/// Kiểu đánh dấu một đoạn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mark {
    Highlight(Rgb),
    Underline,
    Squiggly,
    Strikethrough,
}

impl Default for Mark {
    fn default() -> Self {
        Mark::Highlight(Rgb(255, 255, 0))
    }
}

/// Tính bằng điểm PDF, gốc ở góc trên bên trái trang.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PdfRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Anchor {
    /// CFI của một khoảng chữ.
    Epub(String),
    Pdf { page: u32, rects: Vec<PdfRect> },
}

impl Anchor {
    /// Khóa để xếp các đoạn theo thứ tự trong sách.
    pub fn order_key(&self) -> Vec<i64> {
        match self {
            // CFI khoảng: "epubcfi(cha,đầu,cuối)". Lấy các bước số của cha và điểm đầu,
            // bỏ phần trong ngoặc vuông (mã phần tử có thể chứa chữ số).
            Anchor::Epub(cfi) => {
                let mut key = Vec::new();
                let (mut number, mut bracket, mut commas) = (None::<i64>, false, 0);
                for c in cfi.strip_prefix("epubcfi(").unwrap_or(cfi).chars() {
                    match c {
                        '[' => bracket = true,
                        ']' => bracket = false,
                        _ if bracket => {}
                        '0'..='9' => {
                            let digit = i64::from(c as u8 - b'0');
                            number = Some(number.unwrap_or(0).saturating_mul(10).saturating_add(digit));
                        }
                        _ => {
                            key.extend(number.take());
                            commas += u8::from(c == ',');
                            if commas == 2 {
                                break;
                            }
                        }
                    }
                }
                key.extend(number);
                key
            }
            Anchor::Pdf { page, rects } => {
                let (x, y) = rects.first().map_or((0.0, 0.0), |r| (r.x, r.y));
                vec![i64::from(*page), (y * 100.0) as i64, (x * 100.0) as i64]
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Highlight {
    pub id: u64,
    pub anchor: Anchor,
    pub text: String,
    pub note: Option<String>,
    pub mark: Mark,
    /// Tên chương hoặc "Trang N".
    pub label: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notes {
    pub items: Vec<Highlight>,
}

impl Notes {
    pub fn add(&mut self, anchor: Anchor, text: &str, mark: Mark, label: &str, now: u64) -> u64 {
        let id = self.items.iter().map(|h| h.id).max().map_or(1, |m| m.saturating_add(1));
        self.items.push(Highlight {
            id,
            anchor,
            text: text.to_string(),
            note: None,
            mark,
            label: label.to_string(),
            created_at: now,
        });
        id
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Highlight> {
        self.items.iter_mut().find(|h| h.id == id)
    }

    /// Chuỗi chỉ có khoảng trắng nghĩa là bỏ ghi chú.
    pub fn set_note(&mut self, id: u64, note: &str) {
        if let Some(h) = self.get_mut(id) {
            h.note = (!note.trim().is_empty()).then(|| note.to_string());
        }
    }

    pub fn set_mark(&mut self, id: u64, mark: Mark) {
        if let Some(h) = self.get_mut(id) {
            h.mark = mark;
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.items.retain(|h| h.id != id);
    }

    pub fn get(&self, id: u64) -> Option<&Highlight> {
        self.items.iter().find(|h| h.id == id)
    }

    /// Lọc theo đoạn trích hoặc ghi chú, không phân biệt hoa thường; theo thứ tự trong sách.
    pub fn filter(&self, query: &str) -> Vec<&Highlight> {
        let query = query.to_lowercase();
        let has = |text: &str| text.to_lowercase().contains(&query);
        let mut found: Vec<&Highlight> = self
            .items
            .iter()
            .filter(|h| has(&h.text) || h.note.as_deref().is_some_and(has))
            .collect();
        found.sort_by_cached_key(|h| h.anchor.order_key());
        found
    }
}

/// Mã nhận dạng theo nội dung file, để ghi chú đi theo sách khi đổi tên hay chuyển chỗ.
pub fn book_id(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Md5::new();
    let mut block = vec![0; 64 * 1024];
    loop {
        let n = file.read(&mut block)?;
        if n == 0 {
            break;
        }
        hasher.update(&block[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use std::fs;
    use tempfile::tempdir;

    fn add(n: &mut Notes, text: &str) -> u64 {
        n.add(Anchor::Epub("epubcfi(/6/2!/4)".into()), text, Mark::default(), "Chương 1", 1)
    }

    #[test]
    fn ids_are_unique_after_removal() {
        let mut n = Notes::default();
        let (a, b) = (add(&mut n, "a"), add(&mut n, "b"));
        n.remove(a);
        let c = add(&mut n, "c");
        assert!(c != b && n.get(a).is_none() && n.items.len() == 2);
    }

    #[test]
    fn blank_note_clears_it_and_mark_can_change() {
        let mut n = Notes::default();
        let id = add(&mut n, "a");
        n.set_note(id, "hay\n");
        assert_eq!(n.get(id).unwrap().note.as_deref(), Some("hay\n"));
        n.set_note(id, "  \n ");
        n.set_mark(id, Mark::Squiggly);
        assert_eq!((n.get(id).unwrap().note.as_deref(), n.get(id).unwrap().mark), (None, Mark::Squiggly));
    }

    #[test]
    fn filter_matches_quote_or_note_ignoring_case() {
        let mut n = Notes::default();
        let a = add(&mut n, "Trôi đi thật chậm");
        let b = add(&mut n, "khác");
        n.set_note(b, "Đọc lại đoạn TRÔI");
        add(&mut n, "không liên quan");
        let ids: Vec<u64> = n.filter("trôi").iter().map(|h| h.id).collect();
        assert_eq!(ids, [a, b]);
        assert_eq!(n.filter("").len(), 3);
    }

    #[test]
    fn listed_in_book_order_not_creation_order() {
        let mut n = Notes::default();
        let at = |n: &mut Notes, cfi: &str| n.add(Anchor::Epub(cfi.into()), "x", Mark::default(), "C", 1);
        let later = at(&mut n, "epubcfi(/6/10!/4/2,/1:0,/1:5)");
        let second = at(&mut n, "epubcfi(/6/4[ch2]!/4/12,/1:0,/1:5)");
        let first = at(&mut n, "epubcfi(/6/4[ch2]!/4/2[p9],/1:30,/1:35)");
        let ids: Vec<u64> = n.filter("").iter().map(|h| h.id).collect();
        assert_eq!(ids, [first, second, later]);
    }

    #[test]
    fn pdf_order_is_page_then_top_to_bottom() {
        let key = |page, y| {
            Anchor::Pdf { page, rects: vec![PdfRect { x: 0.0, y, width: 1.0, height: 1.0 }] }.order_key()
        };
        assert!(key(0, 700.0) < key(1, 10.0));
        assert!(key(1, 10.0) < key(1, 90.0));
    }

    #[test]
    fn id_follows_content_not_path() {
        let d = tempdir().unwrap();
        let (a, b, c) = (d.path().join("a"), d.path().join("đổi tên"), d.path().join("c"));
        fs::write(&a, vec![7u8; 200_000]).unwrap();
        fs::write(&b, vec![7u8; 200_000]).unwrap();
        fs::write(&c, b"khac").unwrap();
        assert_eq!(book_id(&a).unwrap(), book_id(&b).unwrap());
        assert_ne!(book_id(&a).unwrap(), book_id(&c).unwrap());
        assert!(book_id(&d.path().join("khong-co")).is_err());
    }

    #[test]
    fn notes_round_trip_and_corrupt_file_is_kept() {
        let d = tempdir().unwrap();
        let store = Store::new(d.path().join("c"), d.path().join("d"));
        let mut n = Notes::default();
        let id = add(&mut n, "\"nháy\" <script>x</script>");
        n.set_note(id, "dòng 1\ndòng 2");
        n.add(
            Anchor::Pdf { page: 3, rects: vec![PdfRect { x: 1.0, y: 2.0, width: 3.0, height: 4.0 }] },
            "pdf",
            Mark::Underline,
            "Trang 4",
            2,
        );
        store.save_notes("abc", &n).unwrap();
        assert_eq!(store.load_notes("abc"), n);
        assert_eq!(store.load_notes("chưa-có"), Notes::default());
        fs::write(d.path().join("d/notes/abc.json"), "{oops").unwrap();
        assert_eq!(store.load_notes("abc"), Notes::default());
        assert!(d.path().join("d/notes/abc.json.bak").exists());
    }
}
