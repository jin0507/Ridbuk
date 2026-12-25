//! Đồng bộ qua một thư mục do người dùng chọn (Drive, Syncthing, USB…): mỗi cuốn sách
//! một file, hai máy gộp vào nhau. Không có máy chủ, không có tài khoản.

use std::path::Path;
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::notes::Notes;
use crate::reader::Location;
use crate::store::{Bookmark, write_atomic};

/// Chỗ đang đọc, và lúc tới đó.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub location: Location,
    pub fraction: f64,
    pub at: u64,
}

/// Các đánh dấu trang, và lúc đổi lần cuối.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marked {
    pub items: Vec<Bookmark>,
    pub at: u64,
}

/// Những gì hai máy chia sẻ về một cuốn sách.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shared {
    pub notes: Notes,
    pub place: Option<Place>,
    pub bookmarks: Option<Marked>,
}

impl Shared {
    fn absorb(&mut self, other: Shared) {
        self.notes.sync(&other.notes);
        if other.place.as_ref().map(|p| p.at) > self.place.as_ref().map(|p| p.at) {
            self.place = other.place;
        }
        if other.bookmarks.as_ref().map(|m| m.at) > self.bookmarks.as_ref().map(|m| m.at) {
            self.bookmarks = other.bookmarks;
        }
    }
}

/// Gộp phần của máy này vào file chung trong `dir` và trả bản đã gộp. File chung hỏng
/// hoặc thư mục không còn thì báo lỗi, không ghi đè gì.
pub fn exchange(dir: &Path, id: &str, mine: Shared) -> io::Result<Shared> {
    if !dir.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "không thấy thư mục đồng bộ"));
    }
    let path = dir.join(format!("{id}.json"));
    let theirs: Option<Shared> = match fs::read(&path) {
        Ok(bytes) => Some(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let mut merged = theirs.clone().unwrap_or_default();
    merged.absorb(mine);
    // Không đổi gì thì không ghi, để công cụ đồng bộ khỏi tải lên vô ích.
    if theirs.as_ref() != Some(&merged) {
        write_atomic(&path, &serde_json::to_vec_pretty(&merged)?)?;
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::{Anchor, Mark};
    use tempfile::tempdir;

    fn cfi(n: u32) -> Anchor {
        Anchor::Epub(format!("epubcfi(/6/{n}!/4)"))
    }

    fn with(n: u32, text: &str, now: u64) -> Shared {
        let mut s = Shared::default();
        s.notes.add(cfi(n), text, Mark::default(), "", now);
        s
    }

    fn texts(s: &Shared) -> Vec<&str> {
        let mut t: Vec<&str> = s.notes.items.iter().map(|h| h.text.as_str()).collect();
        t.sort_unstable();
        t
    }

    #[test]
    fn highlights_from_both_machines_are_kept_once() {
        let d = tempdir().unwrap();
        exchange(d.path(), "abc", with(2, "a", 10)).unwrap();
        let b = exchange(d.path(), "abc", with(4, "b", 11)).unwrap();
        assert_eq!(texts(&b), ["a", "b"]);
        let a = exchange(d.path(), "abc", with(2, "a", 10)).unwrap();
        assert_eq!(texts(&a), ["a", "b"]);
        assert!(a.notes.items[0].id != a.notes.items[1].id);
    }

    #[test]
    fn a_deleted_highlight_stays_deleted() {
        let d = tempdir().unwrap();
        let old = with(2, "a", 10);
        exchange(d.path(), "abc", old.clone()).unwrap();
        let mut mine = old.clone();
        let id = mine.notes.items[0].id;
        mine.notes.remove(id);
        assert!(exchange(d.path(), "abc", mine).unwrap().notes.items.is_empty());
        // Máy kia còn giữ bản cũ: không được làm đoạn đã xóa sống lại.
        assert!(exchange(d.path(), "abc", old).unwrap().notes.items.is_empty());
        // Đánh dấu lại sau khi xóa thì có lại.
        let again = with(2, "a", u64::MAX);
        assert_eq!(texts(&exchange(d.path(), "abc", again).unwrap()), ["a"]);
    }

    #[test]
    fn the_newer_note_place_and_bookmarks_win() {
        let d = tempdir().unwrap();
        let place = |page, at| Some(Place { location: Location::Pdf(page), fraction: 0.0, at });
        let mut first = with(2, "a", 10);
        first.place = place(3, 100);
        first.bookmarks = Some(Marked { items: vec![], at: 100 });
        exchange(d.path(), "abc", first.clone()).unwrap();
        let mut second = first.clone();
        second.notes.items[0].note = Some("mới".into());
        second.notes.items[0].updated_at = 50;
        second.place = place(9, 200);
        exchange(d.path(), "abc", second).unwrap();
        let back = exchange(d.path(), "abc", first).unwrap();
        assert_eq!(back.notes.items[0].note.as_deref(), Some("mới"));
        assert_eq!(back.place, place(9, 200));
    }

    #[test]
    fn a_broken_file_or_missing_folder_is_left_alone() {
        let d = tempdir().unwrap();
        std::fs::write(d.path().join("abc.json"), "{oops").unwrap();
        assert!(exchange(d.path(), "abc", with(2, "a", 1)).is_err());
        assert_eq!(std::fs::read(d.path().join("abc.json")).unwrap(), b"{oops");
        assert!(exchange(&d.path().join("rút USB rồi"), "abc", Shared::default()).is_err());
    }
}
