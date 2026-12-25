//! Phần chung của các trình đọc.

pub mod epub;
pub mod pdf;
pub mod pdf_core;
pub mod pdf_marks;

use std::fs::File;
use std::io::{ErrorKind, Read};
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
            OpenError::Unsupported => "Chỉ đọc được file EPUB và PDF.".into(),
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
    /// Chữ đang hiện trên trang, để đọc thành tiếng.
    PageText(String),
    Failed(OpenError),
}

/// Một trình đọc: cửa sổ app không cần biết đang đọc EPUB hay PDF.
pub trait Reader {
    fn widget(&self) -> gtk4::Widget;
    fn open(&self, path: &Path, start: Option<Location>, password: Option<&str>);
    fn connect_event(&self, f: Box<dyn Fn(ReaderEvent)>);
    fn next(&self);
    fn prev(&self);
    /// Sang phần kế khi đang đọc to: không được sót chữ nào.
    fn advance(&self) {
        self.next();
    }
    fn go_to(&self, to: &Location);
    fn go_to_fraction(&self, fraction: f64);
    fn apply(&self, a: &Appearance);
    /// In sách: PDF in cả file, EPUB in chương đang đọc.
    fn print(&self);
    /// Xin chữ đang hiện; trả lời bằng `ReaderEvent::PageText`.
    fn page_text(&self);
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
    let damaged = |e: &dyn std::fmt::Display| OpenError::Damaged(e.to_string());
    let mut file = File::open(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => OpenError::NotFound,
        _ => damaged(&e),
    })?;
    let mut head = Vec::new();
    (&mut file).take(5).read_to_end(&mut head).map_err(|e| damaged(&e))?;
    if head == b"%PDF-" {
        return Ok(Format::Pdf);
    }
    if !head.starts_with(b"PK") {
        return Err(OpenError::Unsupported);
    }
    let mut zip = zip::ZipArchive::new(file).map_err(|e| damaged(&e))?;
    let is_epub = entry(&mut zip, "mimetype").is_some_and(|m| m.trim() == "application/epub+zip")
        || zip.index_for_name("META-INF/container.xml").is_some();
    if !is_epub {
        return Err(OpenError::Unsupported);
    }
    match entry(&mut zip, "META-INF/encryption.xml") {
        Some(xml) if has_drm(&xml) => Err(OpenError::Drm),
        _ => Ok(Format::Epub),
    }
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
