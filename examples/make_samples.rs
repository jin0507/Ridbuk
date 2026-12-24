//! Tạo `samples/sample.pdf` và `samples/sample.epub` để thử tay.

use std::error::Error;
use std::fs::{self, File};
use std::io::Write;

use zip::write::SimpleFileOptions;

fn pdf() -> Result<(), Box<dyn Error>> {
    let surface = cairo::PdfSurface::new(420.0, 595.0, "samples/sample.pdf")?;
    let cx = cairo::Context::new(&surface)?;
    for page in 1..=20 {
        cx.set_font_size(28.0);
        cx.move_to(50.0, 80.0);
        cx.show_text(&format!("Trang {page}"))?;
        cx.set_font_size(13.0);
        for line in 0..24 {
            cx.move_to(50.0, 130.0 + f64::from(line) * 18.0);
            cx.show_text("Một buổi chiều yên tĩnh, đọc vài trang sách bên cửa sổ.")?;
        }
        cx.show_page()?;
    }
    for (name, page) in [("Mở đầu", 1), ("Giữa sách", 8), ("Đoạn kết", 16)] {
        surface.add_outline(0, name, &format!("page={page}"), cairo::PdfOutline::OPEN)?;
    }
    drop(cx);
    surface.finish();
    Ok(())
}

fn cover_png() -> Result<Vec<u8>, Box<dyn Error>> {
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 300, 400)?;
    let cx = cairo::Context::new(&surface)?;
    cx.set_source_rgb(0.55, 0.32, 0.16);
    cx.paint()?;
    cx.set_source_rgb(0.98, 0.93, 0.80);
    cx.set_font_size(36.0);
    cx.move_to(40.0, 150.0);
    cx.show_text("Sách mẫu")?;
    drop(cx);
    let mut png = Vec::new();
    surface.write_to_png(&mut png)?;
    Ok(png)
}

fn xhtml(title: &str, body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" lang="vi">
<head><title>{title}</title></head><body>{body}</body></html>"#
    )
}

fn epub() -> Result<(), Box<dyn Error>> {
    let mut zip = zip::ZipWriter::new(File::create("samples/sample.epub")?);
    let mut add = |name: &str, bytes: &[u8]| -> Result<(), Box<dyn Error>> {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(bytes)?;
        Ok(())
    };
    add("mimetype", b"application/epub+zip")?;
    add(
        "META-INF/container.xml",
        br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
    )?;
    let manifest: String = (1..=3)
        .map(|i| format!(r#"<item id="c{i}" href="c{i}.xhtml" media-type="application/xhtml+xml"/>"#))
        .collect();
    let spine: String = (1..=3).map(|i| format!(r#"<itemref idref="c{i}"/>"#)).collect();
    add(
        "book.opf",
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:readbok:sample</dc:identifier><dc:title>Sách mẫu tiếng Việt</dc:title><dc:creator>Readbok</dc:creator><dc:language>vi</dc:language><meta property="dcterms:modified">2026-01-01T00:00:00Z</meta></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="cover" href="cover.png" media-type="image/png" properties="cover-image"/>{manifest}</manifest><spine>{spine}</spine></package>"#
        )
        .as_bytes(),
    )?;
    let links: String = (1..=3)
        .map(|i| format!(r#"<li><a href="c{i}.xhtml">Chương {i}</a></li>"#))
        .collect();
    add(
        "nav.xhtml",
        xhtml("Mục lục", &format!(r#"<nav epub:type="toc"><ol>{links}</ol></nav>"#)).as_bytes(),
    )?;
    add("cover.png", &cover_png()?)?;
    for i in 1..=3 {
        let paragraphs: String = (1..=30)
            .map(|p| format!("<p>Đoạn {p} của chương {i}. Trời ngả chiều, nắng vàng rơi trên trang giấy, và câu chuyện cứ thế trôi đi thật chậm. Người đọc lật thêm một trang, rồi thêm một trang nữa.</p>"))
            .collect();
        // Chương 1 có script và ảnh ngoài mạng để kiểm tra rằng cả hai bị chặn.
        let traps = if i == 1 {
            r#"<script>document.getElementById('h').textContent = 'SCRIPT ĐÃ CHẠY';</script><img src="https://example.com/x.png" alt=""/>"#
        } else {
            ""
        };
        let body = format!(r#"<h1 id="h">Chương {i}</h1>{paragraphs}{traps}"#);
        add(&format!("c{i}.xhtml"), xhtml(&format!("Chương {i}"), &body).as_bytes())?;
    }
    zip.finish()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    fs::create_dir_all("samples")?;
    pdf()?;
    epub()?;
    println!("Đã tạo samples/sample.pdf và samples/sample.epub");
    Ok(())
}
