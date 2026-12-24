//! Cài đặt và thư viện, lưu dạng JSON.

use std::path::{Path, PathBuf};
use std::{fs, io};

use md5::{Digest, Md5};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::reader::Location;
use crate::theme::{Appearance, Theme};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub location: Location,
    pub label: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookEntry {
    pub path: PathBuf,
    pub title: String,
    pub author: Option<String>,
    pub fraction: f64,
    pub location: Option<Location>,
    pub bookmarks: Vec<Bookmark>,
    pub cover: Option<String>,
    pub opened_at: u64,
}

impl BookEntry {
    /// Thêm đánh dấu, hoặc bỏ nếu chỗ này đã đánh dấu. Trả `true` khi vừa thêm.
    pub fn toggle_bookmark(&mut self, location: &Location, label: &str) -> bool {
        let before = self.bookmarks.len();
        self.bookmarks.retain(|b| b.location != *location);
        let added = self.bookmarks.len() == before;
        if added {
            self.bookmarks.push(Bookmark {
                location: location.clone(),
                label: label.to_string(),
            });
        }
        added
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub books: Vec<BookEntry>,
}

impl Library {
    pub fn open_entry(&mut self, path: &Path, now: u64) -> &mut BookEntry {
        let path = key(path);
        let i = match self.books.iter().position(|b| b.path == path) {
            Some(i) => i,
            None => {
                let title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                self.books.push(BookEntry { path, title, ..BookEntry::default() });
                self.books.len() - 1
            }
        };
        self.books[i].opened_at = now;
        &mut self.books[i]
    }
    pub fn find(&self, path: &Path) -> Option<&BookEntry> {
        let path = key(path);
        self.books.iter().find(|b| b.path == path)
    }
    pub fn remove(&mut self, path: &Path) {
        let path = key(path);
        self.books.retain(|b| b.path != path);
    }
    pub fn recent(&self) -> Vec<&BookEntry> {
        let mut all: Vec<&BookEntry> = self.books.iter().collect();
        all.sort_by_key(|b| std::cmp::Reverse(b.opened_at));
        all
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub appearance: Appearance,
    pub saved_themes: Vec<(String, Theme)>,
}

pub struct Store {
    config_dir: PathBuf,
    data_dir: PathBuf,
}

impl Store {
    pub fn new(config_dir: PathBuf, data_dir: PathBuf) -> Store {
        Store { config_dir, data_dir }
    }
    pub fn load_settings(&self) -> Settings {
        let mut s: Settings = load(&self.config_dir.join("settings.json"));
        s.appearance = s.appearance.clamped();
        s
    }
    pub fn save_settings(&self, s: &Settings) -> io::Result<()> {
        save(&self.config_dir.join("settings.json"), s)
    }
    pub fn load_library(&self) -> Library {
        load(&self.data_dir.join("library.json"))
    }
    pub fn save_library(&self, l: &Library) -> io::Result<()> {
        save(&self.data_dir.join("library.json"), l)
    }
    pub fn cover_path(&self, name: &str) -> PathBuf {
        self.data_dir.join("covers").join(name)
    }
    pub fn save_cover(&self, book: &Path, png: &[u8]) -> io::Result<String> {
        let hash = Md5::digest(book.as_os_str().as_encoded_bytes());
        let name: String = hash.iter().map(|b| format!("{b:02x}")).collect::<String>() + ".png";
        write_atomic(&self.data_dir.join("covers").join(&name), png)?;
        Ok(name)
    }
}

/// Khóa của một cuốn sách: đường dẫn chuẩn, hoặc giữ nguyên nếu file không còn.
fn key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// File thiếu thì dùng mặc định; file hỏng được đổi tên thành `.bak` để không mất.
fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(bytes) = fs::read(path) else {
        return T::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        let _ = fs::rename(path, path.with_extension("json.bak"));
        T::default()
    })
}

fn save<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    write_atomic(path, &serde_json::to_vec_pretty(value)?)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::{TempDir, tempdir};

    fn store() -> (TempDir, Store) {
        let dir = tempdir().unwrap();
        let s = Store::new(dir.path().join("config"), dir.path().join("data"));
        (dir, s)
    }

    #[test]
    fn settings_round_trip() {
        let (_d, s) = store();
        let mut set = Settings::default();
        set.appearance.font_size = 22;
        set.saved_themes.push(("Của tôi".into(), Theme::default()));
        s.save_settings(&set).unwrap();
        assert_eq!(s.load_settings(), set);
    }

    #[test]
    fn missing_files_give_defaults() {
        let (_d, s) = store();
        assert_eq!(s.load_settings(), Settings::default());
        assert_eq!(s.load_library(), Library::default());
    }

    #[test]
    fn corrupt_file_is_kept_as_bak() {
        let (d, s) = store();
        fs::create_dir_all(d.path().join("data")).unwrap();
        fs::write(d.path().join("data/library.json"), "{oops").unwrap();
        assert_eq!(s.load_library(), Library::default());
        assert_eq!(fs::read_to_string(d.path().join("data/library.json.bak")).unwrap(), "{oops");
    }

    #[test]
    fn partial_and_out_of_range_settings() {
        let (d, s) = store();
        fs::create_dir_all(d.path().join("config")).unwrap();
        fs::write(d.path().join("config/settings.json"), r#"{"appearance":{"font_size":999}}"#).unwrap();
        let mut expected = Settings::default();
        expected.appearance.font_size = 40;
        assert_eq!(s.load_settings(), expected);
    }

    #[test]
    fn same_book_via_different_paths_is_one_entry() {
        let d = tempdir().unwrap();
        let file = d.path().join("sách của tôi.epub");
        fs::write(&file, "x").unwrap();
        let mut lib = Library::default();
        lib.open_entry(&file, 1).fraction = 0.5;
        let again = lib.open_entry(&d.path().join(".").join("sách của tôi.epub"), 2);
        assert_eq!((again.fraction, again.opened_at), (0.5, 2));
        assert_eq!(again.title, "sách của tôi");
        assert_eq!(lib.books.len(), 1);
        lib.remove(&file);
        assert!(lib.books.is_empty());
    }

    #[test]
    fn find_uses_the_same_key_as_open_entry() {
        let d = tempdir().unwrap();
        let file = d.path().join("a.pdf");
        fs::write(&file, "x").unwrap();
        let mut lib = Library::default();
        assert!(lib.find(&file).is_none());
        lib.open_entry(&file, 1);
        assert!(lib.find(&d.path().join(".").join("a.pdf")).is_some());
    }

    #[test]
    fn toggle_bookmark_adds_then_removes() {
        let mut book = BookEntry::default();
        assert!(book.toggle_bookmark(&Location::Pdf(3), "Trang 4"));
        assert_eq!(book.bookmarks.len(), 1);
        assert!(!book.toggle_bookmark(&Location::Pdf(3), "khác"));
        assert!(book.bookmarks.is_empty());
    }

    #[test]
    fn recent_is_newest_first() {
        let mut lib = Library::default();
        lib.open_entry(Path::new("/khong/co/a.pdf"), 1);
        lib.open_entry(Path::new("/khong/co/b.pdf"), 3);
        lib.open_entry(Path::new("/khong/co/c.pdf"), 2);
        let names: Vec<_> = lib.recent().iter().map(|b| b.title.as_str()).collect();
        assert_eq!(names, ["b", "c", "a"]);
    }

    #[test]
    fn cover_is_written_under_the_data_dir() {
        let (d, s) = store();
        let name = s.save_cover(Path::new("/a/b.epub"), b"png").unwrap();
        assert!(name.ends_with(".png"));
        assert_eq!(fs::read(d.path().join("data/covers").join(name)).unwrap(), b"png");
    }
}
