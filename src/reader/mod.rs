//! Phần chung của các trình đọc.

pub mod epub;
pub mod pdf;
pub mod pdf_core;
pub mod pdf_marks;
pub mod pdf_layout;
mod wheel;

use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::notes::{Anchor, Highlight};
use crate::theme::Appearance;

/// Vị trí trong sách: CFI/href của EPUB, hoặc số trang PDF tính từ 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Location {
    Epub(String),
    Pdf(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Epub,
    Pdf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    NotFound,
    Unsupported,
    Damaged(String),
    Drm,
    WrongPassword,
}

impl OpenError {
    pub fn message(&self) -> String {
        match self {
            OpenError::NotFound => "Không tìm thấy file.".into(),
            OpenError::Unsupported => "Chỉ đọc được file EPUB, PDF, MOBI, AZW3, FB2 và CBZ.".into(),
            OpenError::Damaged(why) => format!("File bị hỏng, không mở được ({why})."),
            OpenError::Drm => "Sách có khóa bản quyền (DRM), chưa hỗ trợ.".into(),
            OpenError::WrongPassword => "Sai mật khẩu.".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocEntry {
    pub label: String,
    pub target: Location,
    pub children: Vec<TocEntry>,
}

/// Mục lục đang đọc, tính theo thứ tự trong danh sách đã trải phẳng.
/// PDF: mục cuối cùng bắt đầu không sau trang này. EPUB: mục trùng tên chương.
pub fn current_entry(toc: &[TocEntry], at: &Location, chapter: Option<&str>) -> Option<usize> {
    fn flatten<'a>(items: &'a [TocEntry], out: &mut Vec<&'a TocEntry>) {
        for item in items {
            out.push(item);
            flatten(&item.children, out);
        }
    }
    let mut flat = Vec::new();
    flatten(toc, &mut flat);
    match at {
        Location::Pdf(page) => flat.iter().rposition(|e| matches!(e.target, Location::Pdf(p) if p <= *page)),
        Location::Epub(_) => flat.iter().position(|e| Some(e.label.trim()) == chapter),
    }
}

/// Một chỗ tìm thấy.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub anchor: Anchor,
    pub excerpt: String,
    /// Tên chương hoặc "Trang N".
    pub label: String,
}

/// Số kết quả tìm tối đa.
pub const MAX_HITS: usize = 500;

/// Vị trí trên màn hình, tính theo widget của trình đọc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ReaderEvent {
    /// Người đọc vừa bôi đen một đoạn.
    Selected {
        anchor: Anchor,
        text: String,
        at: ScreenRect,
    },
    SelectionCleared,
    /// Thêm một đợt kết quả cho lần tìm `query`.
    SearchResults {
        query: String,
        hits: Vec<Hit>,
        done: bool,
    },
    /// Bấm vào một đoạn đã đánh dấu.
    HighlightClicked {
        id: u64,
        at: ScreenRect,
    },
    Ready {
        title: Option<String>,
        author: Option<String>,
        cover_png: Option<Vec<u8>>,
        toc: Vec<TocEntry>,
        /// Chỗ bắt đầu các phần (0..1), để vạch trên thanh tiến độ.
        ticks: Vec<f64>,
        /// Thông tin sách: (tên mục, giá trị).
        info: Vec<(String, String)>,
        /// Đánh dấu được đoạn chữ trong sách này.
        can_mark: bool,
    },
    Relocated {
        location: Location,
        fraction: f64,
        chapter: Option<String>,
        /// Dòng chữ ở chân trang.
        detail: String,
    },
    PasswordNeeded,
    Failed(OpenError),
}

/// Một trình đọc: cửa sổ app không cần biết đang đọc EPUB hay PDF.
pub trait Reader {
    fn widget(&self) -> gtk4::Widget;
    fn open(&self, path: &Path, start: Option<Location>, password: Option<&str>);
    fn connect_event(&self, f: Box<dyn Fn(ReaderEvent)>);
    fn next(&self);
    fn prev(&self);
    fn go_to(&self, to: &Location);
    fn go_to_fraction(&self, fraction: f64);
    fn apply(&self, a: &Appearance);
    /// In sách: PDF luôn in cả file; EPUB in chương đang đọc, hoặc cả cuốn nếu `whole`.
    fn print(&self, whole: bool);
    /// Lưu bản sao có kèm đánh dấu và ghi chú; chỉ PDF làm được.
    fn export_annotated(&self, _marks: &[Highlight], _out: &Path) -> Result<(), String> {
        Err("chỉ PDF mới ghi được chú thích vào file".into())
    }
    /// Thay toàn bộ những đoạn đang được vẽ.
    fn set_highlights(&self, items: &[Highlight]);
    fn clear_selection(&self);
    /// Tìm trong sách; kết quả về qua `SearchResults`. Chuỗi rỗng để dừng.
    fn search(&self, query: &str);
    /// Nhảy tới một kết quả và bôi chữ đó.
    fn show_hit(&self, anchor: &Anchor);
}

/// Nhận dạng file theo nội dung và chặn sớm những file không mở được.
pub fn inspect(path: &Path) -> Result<Format, OpenError> {
    Ok(match kind(path)? {
        "pdf" => Format::Pdf,
        _ => Format::Epub,
    })
}

/// Đuôi file đúng với nội dung, để trang sách chọn bộ đọc; `None` nếu không mở được.
pub fn web_extension(path: &Path) -> Option<&'static str> {
    kind(path).ok()
}

fn kind(path: &Path) -> Result<&'static str, OpenError> {
    let damaged = |e: &dyn std::fmt::Display| OpenError::Damaged(e.to_string());
    let mut file = File::open(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => OpenError::NotFound,
        _ => damaged(&e),
    })?;
    let mut head = Vec::new();
    (&mut file).take(4096).read_to_end(&mut head).map_err(|e| damaged(&e))?;
    if head.starts_with(b"%PDF-") {
        return Ok("pdf");
    }
    if head.get(60..68) == Some(b"BOOKMOBI") {
        return if mobi_locked(&mut file, &head).map_err(|e| damaged(&e))? {
            Err(OpenError::Drm)
        } else {
            Ok("mobi")
        };
    }
    if !head.starts_with(b"PK") {
        return if head.windows(12).any(|w| w == b"<FictionBook") {
            Ok("fb2")
        } else {
            Err(OpenError::Unsupported)
        };
    }
    file.rewind().map_err(|e| damaged(&e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| damaged(&e))?;
    let is_epub = entry(&mut zip, "mimetype").is_some_and(|m| m.trim() == "application/epub+zip")
        || zip.index_for_name("META-INF/container.xml").is_some();
    if !is_epub {
        return zipped_book(&zip).ok_or(OpenError::Unsupported);
    }
    match entry(&mut zip, "META-INF/encryption.xml") {
        Some(xml) if has_drm(&xml) => Err(OpenError::Drm),
        _ => Ok("epub"),
    }
}

/// Trường "mã hóa" trong bản ghi đầu của MOBI khác 0 là có DRM.
fn mobi_locked(file: &mut File, head: &[u8]) -> std::io::Result<bool> {
    let Some(first) = head.get(78..82).and_then(|b| b.try_into().ok()) else {
        return Ok(false);
    };
    file.seek(SeekFrom::Start(u64::from(u32::from_be_bytes(first)) + 12))?;
    let mut flag = [0; 2];
    file.read_exact(&mut flag)?;
    Ok(flag != [0, 0])
}

/// FB2 nén, hoặc truyện tranh (chỉ có ảnh, thêm file mô tả).
fn zipped_book(zip: &zip::ZipArchive<File>) -> Option<&'static str> {
    let names: Vec<String> = zip
        .file_names()
        .filter_map(Result::ok)
        .filter(|n| !n.ends_with('/'))
        .map(|n| n.to_lowercase())
        .collect();
    if names.iter().any(|n| n.ends_with(".fb2")) {
        return Some("fbz");
    }
    let image = |n: &String| {
        [".jpg", ".jpeg", ".png", ".gif", ".webp", ".bmp", ".avif"].iter().any(|e| n.ends_with(e))
    };
    let extra = |n: &String| n.ends_with(".xml") || n.ends_with("thumbs.db") || n.ends_with(".ds_store");
    (names.iter().any(image) && names.iter().all(|n| image(n) || extra(n))).then_some("cbz")
}

/// Đọc một mục trong zip, giới hạn 1 MiB để file độc hại không ngốn bộ nhớ.
fn entry(zip: &mut zip::ZipArchive<File>, name: &str) -> Option<String> {
    let mut text = String::new();
    zip.by_name(name).ok()?.take(1 << 20).read_to_string(&mut text).ok()?;
    Some(text)
}

/// Làm rối font là hợp lệ; mọi thuật toán mã hóa khác được coi là DRM.
fn has_drm(xml: &str) -> bool {
    const OBFUSCATION: [&str; 2] = [
        "http://www.idpf.org/2008/embedding",
        "http://ns.adobe.com/pdf/enc#RC",
    ];
    xml.split("Algorithm=").skip(1).any(|rest| {
        let mut parts = rest.splitn(3, ['"', '\'']);
        parts.next();
        !parts.next().is_some_and(|value| OBFUSCATION.contains(&value))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;
    use tempfile::{TempDir, tempdir};
    use zip::write::SimpleFileOptions;

    fn file(name: &str, bytes: &[u8]) -> (TempDir, PathBuf) {
        let d = tempdir().unwrap();
        let p = d.path().join(name);
        fs::write(&p, bytes).unwrap();
        (d, p)
    }

    fn zip_bytes(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, body) in entries {
            z.start_file(*name, SimpleFileOptions::default()).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn epub(encryption: Option<&str>) -> Vec<u8> {
        let mut e = vec![("mimetype", "application/epub+zip")];
        let xml;
        if let Some(algorithm) = encryption {
            xml = format!(
                r#"<encryption><EncryptedData><EncryptionMethod Algorithm="{algorithm}"/></EncryptedData></encryption>"#
            );
            e.push(("META-INF/encryption.xml", &xml));
        }
        zip_bytes(&e)
    }

    /// Một file PalmDB tối thiểu: chỉ đủ phần đầu để nhận dạng.
    fn mobi(encryption: u16) -> Vec<u8> {
        let mut b = vec![0u8; 78 + 8 + 16];
        b[60..68].copy_from_slice(b"BOOKMOBI");
        b[76..78].copy_from_slice(&1u16.to_be_bytes());
        b[78..82].copy_from_slice(&86u32.to_be_bytes());
        b[86 + 12..86 + 14].copy_from_slice(&encryption.to_be_bytes());
        b
    }

    #[test]
    fn mobi_is_recognised_and_drm_is_refused() {
        let (_a, p) = file("a.azw3", &mobi(0));
        assert_eq!(inspect(&p), Ok(Format::Epub));
        assert_eq!(web_extension(&p), Some("mobi"));
        let (_b, locked) = file("b.mobi", &mobi(2));
        assert_eq!(inspect(&locked), Err(OpenError::Drm));
    }

    #[test]
    fn fiction_books_and_comics_are_recognised() {
        let xml = br#"<?xml version="1.0"?><FictionBook xmlns="x"></FictionBook>"#;
        let (_a, plain) = file("a.fb2", xml);
        assert_eq!(web_extension(&plain), Some("fb2"));
        let (_b, zipped) = file("b.zip", &zip_bytes(&[("truyen.FB2", "<FictionBook/>")]));
        assert_eq!(web_extension(&zipped), Some("fbz"));
        let (_c, comic) = file("c.cbz", &zip_bytes(&[("01.jpg", "x"), ("02.PNG", "x"), ("ComicInfo.xml", "x")]));
        assert_eq!(web_extension(&comic), Some("cbz"));
        let (_d, epub_book) = file("d.epub", &epub(None));
        assert_eq!(web_extension(&epub_book), Some("epub"));
        for p in [plain, zipped, comic] {
            assert_eq!(inspect(&p), Ok(Format::Epub));
        }
        // Một zip có ảnh lẫn file khác không phải truyện tranh.
        let (_e, mixed) = file("e.cbz", &zip_bytes(&[("01.jpg", "x"), ("a.txt", "x")]));
        assert_eq!(inspect(&mixed), Err(OpenError::Unsupported));
    }

    #[test]
    fn detects_by_content_not_extension() {
        let (_a, pdf) = file("A.PDF", b"%PDF-1.7\n");
        let (_b, book) = file("sach.bin", &epub(None));
        assert_eq!(inspect(&pdf), Ok(Format::Pdf));
        assert_eq!(inspect(&book), Ok(Format::Epub));
    }

    #[test]
    fn missing_is_not_found() {
        assert_eq!(inspect(Path::new("/khong/co.epub")), Err(OpenError::NotFound));
    }

    #[test]
    fn random_bytes_and_plain_zip_are_unsupported() {
        let (_a, junk) = file("a.epub", b"hello");
        let (_b, plain) = file("b.epub", &zip_bytes(&[("x.txt", "x")]));
        assert_eq!(inspect(&junk), Err(OpenError::Unsupported));
        assert_eq!(inspect(&plain), Err(OpenError::Unsupported));
    }

    #[test]
    fn truncated_zip_is_damaged() {
        let bytes = epub(None);
        let (_d, p) = file("a.epub", &bytes[..bytes.len() / 2]);
        assert!(matches!(inspect(&p), Err(OpenError::Damaged(_))));
    }

    #[test]
    fn font_obfuscation_is_not_drm() {
        for algorithm in ["http://www.idpf.org/2008/embedding", "http://ns.adobe.com/pdf/enc#RC"] {
            let (_d, p) = file("a.epub", &epub(Some(algorithm)));
            assert_eq!(inspect(&p), Ok(Format::Epub), "{algorithm}");
        }
    }

    #[test]
    fn other_encryption_is_drm() {
        let (_d, p) = file("a.epub", &epub(Some("http://www.w3.org/2001/04/xmlenc#aes128-cbc")));
        assert_eq!(inspect(&p), Err(OpenError::Drm));
    }
}

#[cfg(test)]
mod toc_tests {
    use super::*;

    fn item(label: &str, page: u32, children: Vec<TocEntry>) -> TocEntry {
        TocEntry { label: label.into(), target: Location::Pdf(page), children }
    }

    #[test]
    fn current_entry_is_found_by_page_or_chapter() {
        let toc = [item("Một", 0, vec![item("Một.a", 3, vec![])]), item("Hai", 7, vec![])];
        // Số thứ tự tính theo danh sách đã trải phẳng.
        assert_eq!(current_entry(&toc, &Location::Pdf(0), None), Some(0));
        assert_eq!(current_entry(&toc, &Location::Pdf(5), None), Some(1));
        assert_eq!(current_entry(&toc, &Location::Pdf(20), None), Some(2));
        let cfi = Location::Epub("x".into());
        assert_eq!(current_entry(&toc, &cfi, Some("Hai")), Some(2));
        assert_eq!(current_entry(&toc, &cfi, Some("không có")), None);
        assert_eq!(current_entry(&toc, &cfi, None), None);
    }
}
