//! Đoạn đánh dấu và ghi chú. Không phụ thuộc giao diện.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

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
    /// Lần sửa ghi chú hay kiểu đánh dấu gần nhất.
    #[serde(default)]
    pub updated_at: u64,
}

impl Highlight {
    fn stamp(&self) -> u64 {
        self.updated_at.max(self.created_at)
    }
}

/// Dấu vết của một đoạn đã xóa, để đồng bộ không làm nó sống lại.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Removed {
    pub anchor: Anchor,
    pub at: u64,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notes {
    pub items: Vec<Highlight>,
    pub removed: Vec<Removed>,
}

impl Notes {
    pub fn add(&mut self, anchor: Anchor, text: &str, mark: Mark, label: &str, now: u64) -> u64 {
        // Đánh dấu lại đúng đoạn cũ thì dùng lại, khỏi có hai thẻ giống nhau.
        if let Some(old) = self.items.iter().find(|h| h.anchor == anchor) {
            return old.id;
        }
        self.removed.retain(|r| r.anchor != anchor);
        let id = self.next_id();
        self.items.push(Highlight {
            id,
            anchor,
            text: text.to_string(),
            note: None,
            mark,
            label: label.to_string(),
            created_at: now,
            updated_at: now,
        });
        id
    }

    fn next_id(&self) -> u64 {
        self.items.iter().map(|h| h.id).max().map_or(1, |m| m.saturating_add(1))
    }

    /// Gộp các đoạn nhập vào, bỏ đoạn đã có; đoạn cũ chưa có ghi chú thì nhận ghi chú mới.
    /// Trả số đoạn được thêm hoặc bổ sung.
    pub fn merge(&mut self, items: Vec<Highlight>) -> usize {
        let mut changed = 0;
        for mut item in items {
            match self.items.iter_mut().find(|h| h.anchor == item.anchor) {
                Some(old) if old.note.is_none() && item.note.is_some() => {
                    old.note = item.note;
                    old.updated_at = now();
                }
                Some(_) => continue,
                None => {
                    self.removed.retain(|r| r.anchor != item.anchor);
                    item.updated_at = now();
                    item.id = self.next_id();
                    self.items.push(item);
                }
            }
            changed += 1;
        }
        changed
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Highlight> {
        self.items.iter_mut().find(|h| h.id == id)
    }

    /// Chuỗi chỉ có khoảng trắng nghĩa là bỏ ghi chú.
    pub fn set_note(&mut self, id: u64, note: &str) {
        if let Some(h) = self.get_mut(id) {
            h.note = (!note.trim().is_empty()).then(|| note.to_string());
            h.updated_at = now();
        }
    }

    pub fn set_mark(&mut self, id: u64, mark: Mark) {
        if let Some(h) = self.get_mut(id) {
            h.mark = mark;
            h.updated_at = now();
        }
    }

    pub fn remove(&mut self, id: u64) {
        if let Some(i) = self.items.iter().position(|h| h.id == id) {
            let gone = self.items.remove(i);
            // Không sớm hơn lần sửa cuối, kẻo đồng hồ lệch làm việc xóa mất tác dụng.
            let at = now().max(gone.stamp());
            self.removed.push(Removed { anchor: gone.anchor, at });
        }
    }

    /// Hoàn tác việc xóa. Đóng dấu mới hơn dấu xóa, để đồng bộ không xóa lại.
    pub fn restore(&mut self, mut item: Highlight) {
        if self.items.iter().any(|h| h.anchor == item.anchor) {
            return;
        }
        let deleted = self.removed.iter().filter(|r| r.anchor == item.anchor).map(|r| r.at).max();
        self.removed.retain(|r| r.anchor != item.anchor);
        item.updated_at = now().max(deleted.map_or(0, |at| at.saturating_add(1)));
        if self.get(item.id).is_some() {
            item.id = self.next_id();
        }
        self.items.push(item);
    }

    /// Gộp bản của máy khác: cùng một đoạn thì lần sửa (hay xóa) mới hơn thắng.
    pub fn sync(&mut self, other: &Notes) {
        for gone in &other.removed {
            match self.removed.iter_mut().find(|r| r.anchor == gone.anchor) {
                Some(old) => old.at = old.at.max(gone.at),
                None => self.removed.push(gone.clone()),
            }
        }
        for item in &other.items {
            match self.items.iter_mut().find(|h| h.anchor == item.anchor) {
                Some(old) if item.stamp() > old.stamp() => *old = Highlight { id: old.id, ..item.clone() },
                Some(_) => {}
                None => {
                    let id = self.next_id();
                    self.items.push(Highlight { id, ..item.clone() });
                }
            }
        }
        let removed = &mut self.removed;
        self.items.retain(|h| !removed.iter().any(|r| r.anchor == h.anchor && r.at >= h.stamp()));
        let items = &self.items;
        removed.retain(|r| !items.iter().any(|h| h.anchor == r.anchor));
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

#[derive(Serialize, Deserialize)]
struct Export {
    book: String,
    items: Vec<Highlight>,
}

/// Bản xuất để nhập lại được.
pub fn export_json(book: &str, notes: &Notes) -> String {
    let export = Export { book: book.to_string(), items: notes.items.clone() };
    serde_json::to_string_pretty(&export).unwrap_or_default()
}

/// Mã sách và các đoạn trong một bản xuất; `None` nếu không phải bản xuất.
pub fn parse_export(json: &str) -> Option<(String, Vec<Highlight>)> {
    let export: Export = serde_json::from_str(json).ok()?;
    Some((export.book, export.items))
}

/// Bản xuất để đọc, theo thứ tự trong sách.
pub fn to_markdown(title: &str, author: Option<&str>, notes: &Notes) -> String {
    let mut out = format!("# {title}\n");
    if let Some(author) = author {
        out += &format!("\n{author}\n");
    }
    let mut label = None;
    for item in notes.filter("") {
        if label != Some(&item.label) {
            out += &format!("\n## {}\n", item.label);
            label = Some(&item.label);
        }
        let quote: Vec<String> = item.text.lines().map(|line| format!("> {line}")).collect();
        out += &format!("\n{}\n", quote.join("\n"));
        if let Some(note) = &item.note {
            out += &format!("\n{note}\n");
        }
    }
    out
}

/// Đoạn trích kèm nguồn, để dán vào chỗ khác.
pub fn citation(text: &str, author: Option<&str>, title: &str, label: &str) -> String {
    let source: Vec<&str> = [author.unwrap_or(""), title, label]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    format!("“{text}” — {}", source.join(", "))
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
        // Mỗi lần một chỗ khác nhau.
        let cfi = format!("epubcfi(/6/2!/4/{})", 2 * (n.items.len() + 1) + usize::from(text == "c") * 100);
        n.add(Anchor::Epub(cfi), text, Mark::default(), "Chương 1", 1)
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

    #[test]
    fn marking_the_same_passage_again_reuses_it() {
        let mut n = Notes::default();
        let a = n_at(&mut n, "epubcfi(/6/2!/4)", "a");
        assert_eq!(n_at(&mut n, "epubcfi(/6/2!/4)", "a"), a);
        assert_eq!(n.items.len(), 1);
    }

    #[test]
    fn export_then_import_merges_without_duplicates() {
        let mut from = Notes::default();
        let a = n_at(&mut from, "epubcfi(/6/2!/4)", "một");
        from.set_note(a, "ghi");
        n_at(&mut from, "epubcfi(/6/4!/4)", "hai");
        let (book, items) = parse_export(&export_json("abc", &from)).unwrap();
        assert_eq!(book, "abc");
        let mut into = Notes::default();
        n_at(&mut into, "epubcfi(/6/4!/4)", "hai");
        assert_eq!(into.merge(items), 1);
        assert_eq!(into.items.len(), 2);
        assert!(into.items.iter().any(|h| h.note.as_deref() == Some("ghi")));
        assert!(into.items[0].id != into.items[1].id);
        assert!(parse_export("rác").is_none() && parse_export("{}").is_none());
    }

    fn n_at(n: &mut Notes, cfi: &str, text: &str) -> u64 {
        n.add(Anchor::Epub(cfi.into()), text, Mark::default(), "Chương 1", 1)
    }

    #[test]
    fn markdown_and_citation_read_well() {
        let mut n = Notes::default();
        let a = n_at(&mut n, "epubcfi(/6/2!/4)", "dòng một\ndòng hai");
        n.set_note(a, "nghĩ thêm");
        assert_eq!(
            to_markdown("Sách", Some("An"), &n),
            "# Sách\n\nAn\n\n## Chương 1\n\n> dòng một\n> dòng hai\n\nnghĩ thêm\n"
        );
        assert_eq!(citation("câu", Some("An"), "Sách", "Trang 3"), "“câu” — An, Sách, Trang 3");
        assert_eq!(citation("câu", None, "Sách", ""), "“câu” — Sách");
    }

    #[test]
    fn import_fills_in_a_note_missing_on_an_existing_highlight() {
        let mut notes = Notes::default();
        let anchor = Anchor::Epub("a".into());
        let id = notes.add(anchor.clone(), "chữ", Mark::default(), "", 0);
        let mut other = notes.get(id).unwrap().clone();
        other.note = Some("lời ghi".into());
        assert_eq!(notes.merge(vec![other.clone()]), 1);
        assert_eq!(notes.get(id).unwrap().note.as_deref(), Some("lời ghi"));
        // Đã có ghi chú thì giữ nguyên của mình.
        other.note = Some("khác".into());
        assert_eq!(notes.merge(vec![other]), 0);
        assert_eq!(notes.items.len(), 1);
    }

    #[test]
    fn a_restored_highlight_survives_sync_with_its_deletion() {
        let mut n = Notes::default();
        let id = add(&mut n, "a");
        let gone = n.get(id).unwrap().clone();
        n.remove(id);
        let deleted = n.clone();
        n.restore(gone.clone());
        n.sync(&deleted);
        assert_eq!(n.items.len(), 1);
        assert_eq!((n.items[0].id, n.items[0].text.as_str()), (id, "a"));
        assert!(n.removed.is_empty());
        n.restore(gone);
        assert_eq!(n.items.len(), 1);
    }
}
