//! Cài đặt và thư viện, lưu dạng JSON.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use gtk4::gdk_pixbuf::PixbufLoader;
use gtk4::glib;
use gtk4::gdk_pixbuf::prelude::*;
use md5::{Digest, Md5};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::notes::{Mark, Notes};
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
    #[serde(with = "stored_path")]
    pub path: PathBuf,
    pub title: String,
    pub author: Option<String>,
    pub fraction: f64,
    pub location: Option<Location>,
    pub bookmarks: Vec<Bookmark>,
    pub cover: Option<String>,
    pub opened_at: u64,
    /// Lần đổi chỗ đọc và đổi đánh dấu trang gần nhất, để đồng bộ biết bản nào mới.
    pub moved_at: u64,
    pub marked_at: u64,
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

    pub fn is_bookmarked(&self, location: &Location) -> bool {
        self.bookmarks.iter().any(|b| b.location == *location)
    }

    /// Luôn mới hơn lần trước, kể cả khi hoàn tác trong cùng một giây, để đồng bộ nhận ra.
    pub fn stamp_marks(&mut self, now: u64) {
        self.marked_at = now.max(self.marked_at.saturating_add(1));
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
    /// Gỡ một cuốn và trả nó lại, để còn hoàn tác được.
    pub fn take(&mut self, path: &Path) -> Option<BookEntry> {
        let path = key(path);
        let i = self.books.iter().position(|b| b.path == path)?;
        Some(self.books.remove(i))
    }
    /// Đặt lại cuốn đã gỡ. Nếu sách đã được mở lại thì chỉ lấy lại đánh dấu còn thiếu.
    pub fn restore(&mut self, entry: BookEntry) {
        match self.books.iter_mut().find(|b| b.path == entry.path) {
            Some(now) => {
                for mark in entry.bookmarks {
                    if !now.is_bookmarked(&mark.location) {
                        now.bookmarks.push(mark);
                    }
                }
            }
            None => self.books.push(entry),
        }
    }
    /// Sách có tên hoặc tác giả chứa `query`, mới mở trước; không phân biệt hoa thường và dấu.
    pub fn search(&self, query: &str) -> Vec<&BookEntry> {
        let query = plain(query.trim());
        let mut found = self.recent();
        found.retain(|b| {
            plain(&b.title).contains(&query)
                || b.author.as_deref().is_some_and(|a| plain(a).contains(&query))
        });
        found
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
    /// Kiểu đánh dấu dùng lần trước.
    pub last_mark: Mark,
    /// Thư mục dùng để đồng bộ giữa các máy; `None` là tắt.
    pub sync_dir: Option<PathBuf>,
}

/// Giữ những ghi chú chưa ghi được xuống đĩa, để thử lại chứ không mất.
#[derive(Default)]
pub struct NoteKeeper {
    unsaved: HashMap<String, Notes>,
}

impl NoteKeeper {
    pub fn save(&mut self, store: &Store, id: &str, notes: &Notes) -> io::Result<()> {
        let result = store.save_notes(id, notes);
        match &result {
            Ok(()) => self.unsaved.remove(id),
            Err(_) => self.unsaved.insert(id.to_string(), notes.clone()),
        };
        result
    }

    /// Bản chưa lưu được (nếu có) mới hơn bản trên đĩa.
    pub fn load(&self, store: &Store, id: &str) -> Result<Notes, Damaged> {
        match self.unsaved.get(id) {
            Some(notes) => Ok(notes.clone()),
            None => store.read_notes(id),
        }
    }

    /// Ghi lại mọi thứ còn nợ; trả lỗi đầu tiên nếu vẫn chưa được.
    pub fn retry(&mut self, store: &Store) -> io::Result<()> {
        let mut first = Ok(());
        self.unsaved.retain(|id, notes| match store.save_notes(id, notes) {
            Ok(()) => false,
            Err(e) => {
                if first.is_ok() {
                    first = Err(e);
                }
                true
            }
        });
        first
    }

    pub fn has_unsaved(&self) -> bool {
        !self.unsaved.is_empty()
    }
}

/// Chuyển thư mục dữ liệu mang tên cũ sang tên mới. Tên mới đã có thì để nguyên cả hai.
pub fn adopt_dir(old: &Path, new: &Path) {
    if new.exists() || !old.is_dir() {
        return;
    }
    if let Err(e) = fs::rename(old, new) {
        eprintln!("không chuyển được {} sang {}: {e}", old.display(), new.display());
    }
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
        // Đọc từng trường một, để một giá trị sai không kéo theo mất theme đã lưu.
        let raw: Value = load(&self.config_dir.join("settings.json"));
        let saved_themes = raw["saved_themes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|pair| Some((pair.get(0)?.as_str()?.to_string(), lenient(pair.get(1)?))))
            .collect();
        Settings {
            appearance: lenient::<Appearance>(&raw["appearance"]).clamped(),
            saved_themes,
            last_mark: Mark::deserialize(&raw["last_mark"]).unwrap_or_default(),
            sync_dir: raw["sync_dir"].as_str().map(PathBuf::from),
        }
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
    fn notes_path(&self, id: &str) -> PathBuf {
        self.data_dir.join("notes").join(format!("{id}.json"))
    }
    pub fn load_notes(&self, id: &str) -> Notes {
        self.read_notes(id).unwrap_or_default()
    }
    /// Như `load_notes`, nhưng nói rõ khi file hỏng.
    pub fn read_notes(&self, id: &str) -> Result<Notes, Damaged> {
        read(&self.notes_path(id))
    }
    pub fn save_notes(&self, id: &str, n: &Notes) -> io::Result<()> {
        save(&self.notes_path(id), n)
    }
    pub fn cover_path(&self, name: &str) -> PathBuf {
        self.data_dir.join("covers").join(name)
    }
    pub fn save_cover(&self, book: &Path, png: &[u8]) -> io::Result<String> {
        let hash = Md5::digest(book.as_os_str().as_encoded_bytes());
        let name: String = hash.iter().map(|b| format!("{b:02x}")).collect::<String>() + ".png";
        let small = shrink(png);
        write_atomic(&self.data_dir.join("covers").join(&name), small.as_deref().unwrap_or(png))?;
        Ok(name)
    }
}

/// Chữ thường, bỏ dấu tiếng Việt.
fn plain(text: &str) -> String {
    glib::normalize(text, glib::NormalizeMode::Default)
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'đ' { 'd' } else { c })
        .collect()
}

/// Khóa của một cuốn sách: đường dẫn chuẩn, hoặc giữ nguyên nếu file không còn.
fn key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// File thiếu thì dùng mặc định. File hỏng hoặc không đọc được thì đổi tên thành
/// `.bak`, để lần lưu sau không ghi đè mất nó.
fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    read(path).unwrap_or_default()
}

/// File hỏng hoặc không đọc được. `backup` là chỗ đã cất bản gốc; `None` nghĩa là
/// không cất được, nên đừng ghi đè lên nó.
#[derive(Debug, PartialEq)]
pub struct Damaged {
    pub backup: Option<PathBuf>,
}

fn read<T: DeserializeOwned + Default>(path: &Path) -> Result<T, Damaged> {
    let parsed = match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(_) => None,
    };
    parsed.ok_or_else(|| {
        // Không đè lên bản sao lưu cũ.
        let free = (0..1000)
            .map(|i| match i {
                0 => path.with_extension("json.bak"),
                _ => path.with_extension(format!("json.bak{i}")),
            })
            .find(|p| !p.exists());
        Damaged { backup: free.filter(|to| fs::rename(path, to).is_ok()) }
    })
}

/// Đọc `T` từ JSON, giữ mọi trường hợp lệ và để mặc định cho trường sai.
fn lenient<T: Serialize + DeserializeOwned + Default>(value: &Value) -> T {
    fn merge(good: &mut Value, at: &str, value: &Value, valid: &dyn Fn(&Value) -> bool) {
        let Some(fields) = value.as_object() else { return };
        for (key, field) in fields {
            let pointer = format!("{at}/{key}");
            let Some(old) = good.pointer(&pointer).cloned() else { continue };
            if old.is_object() && field.is_object() {
                merge(good, &pointer, field, valid);
                continue;
            }
            if let Some(slot) = good.pointer_mut(&pointer) {
                *slot = field.clone();
            }
            if !valid(good)
                && let Some(slot) = good.pointer_mut(&pointer)
            {
                *slot = old;
            }
        }
    }
    let mut good = serde_json::to_value(T::default()).unwrap_or_default();
    merge(&mut good, "", value, &|v| T::deserialize(v).is_ok());
    T::deserialize(&good).unwrap_or_default()
}

/// Đường dẫn là chuỗi khi là UTF-8, ngược lại là mảng byte (tên file mã cũ).
mod stored_path {
    use std::ffi::OsString;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Text(String),
        Bytes(Vec<u8>),
    }

    pub fn serialize<S: Serializer>(path: &Path, s: S) -> Result<S::Ok, S::Error> {
        match path.to_str() {
            Some(text) => Stored::Text(text.to_string()),
            None => Stored::Bytes(path.as_os_str().as_bytes().to_vec()),
        }
        .serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<PathBuf, D::Error> {
        Ok(match Stored::deserialize(d)? {
            Stored::Text(text) => text.into(),
            Stored::Bytes(bytes) => OsString::from_vec(bytes).into(),
        })
    }
}

/// Thu bìa về tối đa 300×400 để thư viện mở nhanh và nhẹ. `None` nếu không giải mã được.
fn shrink(image: &[u8]) -> Option<Vec<u8>> {
    let loader = PixbufLoader::new();
    loader.connect_size_prepared(|loader, width, height| {
        let scale = (300.0 / f64::from(width)).min(400.0 / f64::from(height));
        if scale < 1.0 {
            let side = |v: i32| ((f64::from(v) * scale).round() as i32).max(1);
            loader.set_size(side(width), side(height));
        }
    });
    let written = loader.write(image);
    // Phải đóng loader kể cả khi ghi lỗi.
    let closed = loader.close();
    written.ok()?;
    closed.ok()?;
    loader.pixbuf()?.save_to_bufferv("png", &[]).ok()
}

fn save<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    write_atomic(path, &serde_json::to_vec_pretty(value)?)
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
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
    fn sync_folder_is_remembered() {
        let d = tempdir().unwrap();
        let s = Store::new(d.path().join("c"), d.path().join("d"));
        let settings = Settings { sync_dir: Some("/mnt/Đám mây".into()), ..Settings::default() };
        s.save_settings(&settings).unwrap();
        assert_eq!(s.load_settings().sync_dir, settings.sync_dir);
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
        lib.take(&file);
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

    #[test]
    fn non_utf8_path_does_not_block_saving() {
        use std::os::unix::ffi::OsStrExt;
        let (_d, s) = store();
        let odd = Path::new(std::ffi::OsStr::from_bytes(b"/khong/co/s\xe1ch.pdf"));
        let mut lib = Library::default();
        lib.open_entry(odd, 1);
        lib.open_entry(Path::new("/khong/co/b.pdf"), 2);
        s.save_library(&lib).unwrap();
        assert_eq!(s.load_library(), lib);
    }

    #[test]
    fn a_bad_setting_only_resets_itself() {
        let (d, s) = store();
        fs::create_dir_all(d.path().join("config")).unwrap();
        fs::write(
            d.path().join("config/settings.json"),
            r##"{"appearance":{"columns":300,"font_size":-5,"margin":20,
                 "theme":{"custom_bg":"red","warmth":0.2}},
                 "saved_themes":[["tốt",{"warmth":0.1}],["hỏng",{"warmth":"x","preset":5}],7]}"##,
        )
        .unwrap();
        let set = s.load_settings();
        assert_eq!((set.appearance.columns, set.appearance.font_size, set.appearance.margin), (2, 18, 20));
        assert_eq!((set.appearance.theme.custom_bg, set.appearance.theme.warmth), (None, 0.2));
        assert_eq!(set.saved_themes[0].0, "tốt");
        assert_eq!(set.saved_themes[0].1.warmth, 0.1);
        assert!(set.saved_themes.iter().all(|(n, _)| n != "7"));
    }

    #[test]
    fn unreadable_library_is_not_overwritten() {
        use std::os::unix::fs::PermissionsExt;
        let (d, s) = store();
        let file = d.path().join("data/library.json");
        fs::create_dir_all(d.path().join("data")).unwrap();
        fs::write(&file, "quý giá").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(s.load_library(), Library::default());
        s.save_library(&Library::default()).unwrap();
        let kept = d.path().join("data/library.json.bak");
        fs::set_permissions(&kept, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(fs::read_to_string(kept).unwrap(), "quý giá");
    }

    #[test]
    fn a_second_corruption_keeps_the_first_backup() {
        let (d, s) = store();
        fs::create_dir_all(d.path().join("data")).unwrap();
        for text in ["{một", "{hai"] {
            fs::write(d.path().join("data/library.json"), text).unwrap();
            s.load_library();
        }
        assert_eq!(fs::read_to_string(d.path().join("data/library.json.bak")).unwrap(), "{một");
        assert_eq!(fs::read_to_string(d.path().join("data/library.json.bak1")).unwrap(), "{hai");
    }

    #[test]
    fn large_covers_are_shrunk() {
        let (d, s) = store();
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 1600, 2560).unwrap();
        let mut png = Vec::new();
        surface.write_to_png(&mut png).unwrap();
        let name = s.save_cover(Path::new("/a/big.epub"), &png).unwrap();
        let mut saved = fs::File::open(d.path().join("data/covers").join(name)).unwrap();
        let image = cairo::ImageSurface::create_from_png(&mut saved).unwrap();
        assert_eq!((image.width(), image.height()), (250, 400));
    }

    #[test]
    fn last_used_mark_is_remembered() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::new(d.path().join("c"), d.path().join("d"));
        for mark in [Mark::Squiggly, Mark::Highlight(crate::theme::Rgb(1, 2, 3))] {
            let settings = Settings { last_mark: mark, ..Settings::default() };
            store.save_settings(&settings).unwrap();
            assert_eq!(store.load_settings().last_mark, mark);
        }
    }

    #[test]
    fn notes_that_failed_to_save_are_kept_and_retried() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::new(d.path().join("c"), d.path().join("d"));
        // Chỗ của thư mục ghi chú bị một file chiếm: không ghi được.
        std::fs::create_dir_all(d.path().join("d")).unwrap();
        std::fs::write(d.path().join("d/notes"), b"").unwrap();
        let mut notes = Notes::default();
        notes.add(crate::notes::Anchor::Epub("c".into()), "giữ lại", Mark::default(), "C", 1);
        let mut keeper = NoteKeeper::default();
        assert!(keeper.save(&store, "a", &notes).is_err());
        assert!(keeper.has_unsaved());
        assert_eq!(keeper.load(&store, "a"), Ok(notes.clone()));
        assert!(keeper.retry(&store).is_err() && keeper.has_unsaved());
        std::fs::remove_file(d.path().join("d/notes")).unwrap();
        assert!(keeper.retry(&store).is_ok() && !keeper.has_unsaved());
        assert_eq!(store.load_notes("a"), notes);
    }

    #[test]
    fn library_search_ignores_case_and_accents() {
        let mut lib = Library::default();
        lib.books.push(BookEntry { title: "Đất Rừng Phương Nam".into(), author: Some("Đoàn Giỏi".into()), ..BookEntry::default() });
        lib.books.push(BookEntry { title: "Dế Mèn".into(), ..BookEntry::default() });
        let found = |q: &str| lib.search(q).len();
        assert_eq!((found("dat rung"), found("ĐOÀN gioi"), found("de men"), found("  "), found("zzz")), (1, 1, 1, 2, 0));
    }

    #[test]
    fn damaged_notes_are_reported_and_never_overwritten_without_a_backup() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::new(d.path().join("c"), d.path().join("d"));
        let file = d.path().join("d/notes/a.json");
        assert_eq!(store.read_notes("a"), Ok(Notes::default()));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"{hong").unwrap();
        let Err(Damaged { backup: Some(backup) }) = store.read_notes("a") else { panic!("phải báo hỏng") };
        assert_eq!(std::fs::read(backup).unwrap(), b"{hong");
        // Không đổi tên được (thư mục khóa): báo không có bản sao, file gốc còn nguyên.
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(&file, b"{hong2").unwrap();
        let dir = file.parent().unwrap();
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        let result = store.read_notes("a");
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(result, Err(Damaged { backup: None }));
        assert_eq!(std::fs::read(&file).unwrap(), b"{hong2");
    }
    #[test]
    fn data_under_the_old_name_is_taken_over_once() {
        let tmp = tempfile::tempdir().unwrap();
        let (old, new) = (tmp.path().join("cu"), tmp.path().join("moi"));
        fs::create_dir_all(old.join("notes")).unwrap();
        fs::write(old.join("notes/a.json"), "ghi chú").unwrap();
        adopt_dir(&old, &new);
        assert_eq!(fs::read_to_string(new.join("notes/a.json")).unwrap(), "ghi chú");
        assert!(!old.exists());

        // Đã có dữ liệu dưới tên mới thì không đụng tới bên nào.
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("library.json"), "cũ").unwrap();
        adopt_dir(&old, &new);
        assert!(old.join("library.json").exists());
        assert!(!new.join("library.json").exists());
    }


    #[test]
    fn a_removed_book_can_be_put_back() {
        let mut lib = Library::default();
        let path = Path::new("/khong/co/a.pdf");
        lib.open_entry(path, 1).toggle_bookmark(&Location::Pdf(3), "Trang 4");
        let gone = lib.take(path).unwrap();
        assert!(lib.books.is_empty() && lib.take(path).is_none());
        lib.restore(gone.clone());
        assert_eq!(lib.books, std::slice::from_ref(&gone));
        // Mở lại trước khi hoàn tác: giữ bản mới, lấy lại đánh dấu cũ.
        lib.take(path);
        lib.open_entry(path, 9);
        lib.restore(gone);
        assert_eq!(lib.books.len(), 1);
        assert_eq!((lib.books[0].opened_at, lib.books[0].bookmarks.len()), (9, 1));
    }

    #[test]
    fn every_bookmark_change_gets_a_newer_stamp() {
        let mut book = BookEntry::default();
        book.stamp_marks(100);
        book.stamp_marks(100);
        assert_eq!(book.marked_at, 101);
        book.stamp_marks(500);
        assert_eq!(book.marked_at, 500);
        assert!(!book.is_bookmarked(&Location::Pdf(1)));
        book.toggle_bookmark(&Location::Pdf(1), "x");
        assert!(book.is_bookmarked(&Location::Pdf(1)));
    }
}
