//! Mở và dựng trang PDF bằng Poppler. Không phụ thuộc widget nào.

use std::ffi::CStr;
use std::path::Path;

use gtk4::glib::{self, translate::ToGlibPtr};
use poppler::ffi;

use crate::notes::{Anchor, Highlight, Mark, PdfRect};
use crate::reader::pdf_marks::bounds;
use crate::reader::{Location, OpenError, TocEntry};
use crate::theme::{Palette, PdfZoom, Rgb, recolor_argb32};

/// Cạnh lớn nhất của ảnh trang, để trang khổng lồ không ngốn hết bộ nhớ.
const MAX_SIDE: f64 = 8192.0;

/// Pixel cairo ARGB32 (byte theo thứ tự B, G, R, A).
pub struct PageImage {
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub data: Vec<u8>,
    /// Số pixel của ảnh trên một điểm PDF.
    pub scale: f64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PdfError {
    NeedPassword,
    Open(OpenError),
}

#[derive(Debug)]
pub struct PdfDoc {
    doc: poppler::Document,
}

impl PdfDoc {
    pub fn open(path: &Path, password: Option<&str>) -> Result<PdfDoc, PdfError> {
        let damaged = |why: String| PdfError::Open(OpenError::Damaged(why));
        let absolute = std::path::absolute(path).map_err(|e| damaged(e.to_string()))?;
        if !absolute.exists() {
            return Err(PdfError::Open(OpenError::NotFound));
        }
        let uri = glib::filename_to_uri(&absolute, None).map_err(|e| damaged(e.to_string()))?;
        match poppler::Document::from_file(&uri, password) {
            Ok(doc) if doc.n_pages() > 0 => Ok(PdfDoc { doc }),
            Ok(_) => Err(damaged("không có trang nào".into())),
            Err(e) if e.matches(poppler::Error::Encrypted) => Err(match password {
                None => PdfError::NeedPassword,
                Some(_) => PdfError::Open(OpenError::WrongPassword),
            }),
            Err(e) => Err(damaged(e.to_string())),
        }
    }

    pub fn pages(&self) -> u32 {
        u32::try_from(self.doc.n_pages()).unwrap_or(0)
    }

    pub fn title(&self) -> Option<String> {
        self.doc.title().map(String::from).filter(|t| !t.trim().is_empty())
    }

    pub fn author(&self) -> Option<String> {
        self.doc.author().map(String::from).filter(|a| !a.trim().is_empty())
    }

    /// Thông tin để hiện trong hộp "Thông tin sách".
    pub fn info(&self) -> Vec<(String, String)> {
        let fields = [
            ("Chủ đề", self.doc.subject()),
            ("Từ khóa", self.doc.keywords()),
            ("Tạo bằng", self.doc.creator()),
        ];
        let mut info: Vec<(String, String)> = fields
            .into_iter()
            .filter_map(|(name, value)| {
                let value = value.map(String::from).filter(|v| !v.trim().is_empty())?;
                Some((name.to_string(), value))
            })
            .collect();
        info.push(("Số trang".to_string(), self.pages().to_string()));
        info
    }

    pub fn toc(&self) -> Vec<TocEntry> {
        // SAFETY: con trỏ document còn sống suốt lời gọi. Hàm trả NULL khi sách không
        // có mục lục, điều mà `poppler::IndexIter::new` của binding không xử lý được.
        unsafe {
            let iter = ffi::poppler_index_iter_new(self.doc.to_glib_none().0);
            self.walk(iter, 0)
        }
    }

    /// Duyệt một tầng mục lục rồi giải phóng `iter`.
    unsafe fn walk(&self, iter: *mut ffi::PopplerIndexIter, depth: u32) -> Vec<TocEntry> {
        let mut entries = Vec::new();
        if iter.is_null() {
            return entries;
        }
        // SAFETY: `iter` khác NULL và do chính hàm này sở hữu; mọi action và iter con
        // lấy ra đều được giải phóng đúng một lần.
        unsafe {
            loop {
                let action = ffi::poppler_index_iter_get_action(iter);
                if !action.is_null() {
                    let title = (*action).any.title;
                    let label = if title.is_null() {
                        String::new()
                    } else {
                        CStr::from_ptr(title).to_string_lossy().into_owned()
                    };
                    let page = self.action_page(&*action);
                    ffi::poppler_action_free(action);
                    let child = ffi::poppler_index_iter_get_child(iter);
                    // Giới hạn độ sâu để file cố ý lồng nhau không làm tràn stack.
                    let children = if depth < 32 {
                        self.walk(child, depth + 1)
                    } else {
                        if !child.is_null() {
                            ffi::poppler_index_iter_free(child);
                        }
                        Vec::new()
                    };
                    if let Some(page) = page {
                        entries.push(TocEntry { label, target: Location::Pdf(page), children });
                    } else {
                        entries.extend(children);
                    }
                }
                if ffi::poppler_index_iter_next(iter) == 0 {
                    break;
                }
            }
            ffi::poppler_index_iter_free(iter);
        }
        entries
    }

    /// Trang (tính từ 0) mà một mục lục trỏ tới.
    unsafe fn action_page(&self, action: &ffi::PopplerAction) -> Option<u32> {
        // SAFETY: chỉ đọc nhánh `goto_dest` khi `type_` nói đúng là GOTO_DEST.
        unsafe {
            if action.type_ != ffi::POPPLER_ACTION_GOTO_DEST || action.goto_dest.dest.is_null() {
                return None;
            }
            let dest = action.goto_dest.dest;
            let number = if (*dest).type_ == ffi::POPPLER_DEST_NAMED {
                let name = (*dest).named_dest;
                if name.is_null() {
                    return None;
                }
                let found = ffi::poppler_document_find_dest(self.doc.to_glib_none().0, name);
                if found.is_null() {
                    return None;
                }
                let number = (*found).page_num;
                ffi::poppler_dest_free(found);
                number
            } else {
                (*dest).page_num
            };
            u32::try_from(number - 1).ok()
        }
    }

    pub fn render(
        &self,
        page: u32,
        view_w: i32,
        view_h: i32,
        zoom: PdfZoom,
        recolor: Option<&Palette>,
    ) -> Result<PageImage, OpenError> {
        let damaged = |e: &dyn std::fmt::Display| OpenError::Damaged(e.to_string());
        let page = self
            .doc
            .page(clamp_page(page, self.pages()) as i32)
            .ok_or_else(|| OpenError::Damaged("thiếu trang".into()))?;
        let (pw, ph) = page.size();
        if !(pw > 0.0 && ph > 0.0) {
            return Err(OpenError::Damaged("trang không có kích thước".into()));
        }
        let by_width = f64::from(view_w.max(1)) / pw;
        let scale = match zoom {
            PdfZoom::FitWidth => by_width,
            PdfZoom::FitPage => by_width.min(f64::from(view_h.max(1)) / ph),
            PdfZoom::Percent(p) => by_width * f64::from(p) / 100.0,
        }
        .min(MAX_SIDE / pw.max(ph));
        let width = ((pw * scale).round() as i32).max(1);
        let height = ((ph * scale).round() as i32).max(1);

        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height)
            .map_err(|e| damaged(&e))?;
        {
            let cx = cairo::Context::new(&surface).map_err(|e| damaged(&e))?;
            cx.set_source_rgb(1.0, 1.0, 1.0);
            cx.paint().map_err(|e| damaged(&e))?;
            cx.scale(scale, scale);
            page.render(&cx);
            cx.status().map_err(|e| damaged(&e))?;
        }
        surface.flush();
        let stride = surface.stride();
        let mut data = surface.data().map_err(|e| damaged(&e))?.to_vec();
        if let Some(palette) = recolor {
            recolor_argb32(&mut data, palette);
        }
        Ok(PageImage { width, height, stride, data, scale })
    }
}

impl PdfDoc {
    /// Chữ nằm giữa hai điểm (điểm PDF, gốc trên-trái), và các khung bao từng dòng.
    pub fn select(&self, page: u32, from: (f64, f64), to: (f64, f64)) -> Option<(String, Vec<PdfRect>)> {
        /// Poppler trả vùng chọn theo số nguyên, nên tính ở tỉ lệ lớn rồi chia lại.
        const PRECISION: f64 = 4.0;
        if (from.0 - to.0).hypot(from.1 - to.1) < 2.0 {
            return None;
        }
        let page = self.doc.page(i32::try_from(page).ok()?)?;
        let (width, height) = page.size();
        // Đưa về thứ tự đọc để kéo xuôi hay ngược đều như nhau.
        let (from, to) = if (from.1, from.0) <= (to.1, to.0) { (from, to) } else { (to, from) };
        let mut area = poppler::Rectangle::new();
        area.set_x1(from.0.clamp(0.0, width));
        area.set_y1(from.1.clamp(0.0, height));
        area.set_x2(to.0.clamp(0.0, width));
        area.set_y2(to.1.clamp(0.0, height));
        let text = page.selected_text(poppler::SelectionStyle::Glyph, &mut area)?;
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return None;
        }
        let region = page.selected_region(PRECISION, poppler::SelectionStyle::Glyph, &mut area)?;
        let bands: Vec<PdfRect> = (0..region.num_rectangles())
            .map(|i| region.rectangle(i))
            .filter(|r| r.width() > 0 && r.height() > 0)
            .map(|r| PdfRect {
                x: f64::from(r.x()) / PRECISION,
                y: f64::from(r.y()) / PRECISION,
                width: f64::from(r.width()) / PRECISION,
                height: f64::from(r.height()) / PRECISION,
            })
            .collect();
        // Vùng của cairo gộp các dòng sát nhau thành một khối, không dùng để gạch chân được.
        // Lấy các ký tự nằm trong vùng rồi gom lại theo từng dòng.
        let chosen = layout(&page).map(|chars| {
            line_rects(chars.into_iter().map(|(c, r)| {
                let (x, y) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
                let inside = bands.iter().any(|b| {
                    (b.x..=b.x + b.width).contains(&x) && (b.y..=b.y + b.height).contains(&y)
                });
                // Xuống dòng luôn được giữ để tách dòng.
                (c, (inside || c == '\n').then_some(r))
            }))
        });
        let rects = chosen.filter(|r| !r.is_empty()).unwrap_or(bands);
        (!rects.is_empty()).then_some((text, rects))
    }

    /// Các chỗ có `query` trên một trang: đoạn chữ xung quanh và khung từng dòng của nó.
    /// Tìm trên chữ của trang, nên thấy cả câu bị xuống dòng.
    pub fn find(&self, page: u32, query: &str) -> Vec<(String, Vec<PdfRect>)> {
        let Some(page) = i32::try_from(page).ok().and_then(|p| self.doc.page(p)) else {
            return Vec::new();
        };
        let needle: Vec<char> = fold(query.trim().chars()).into_iter().map(|(c, _)| c).collect();
        let Some(chars) = layout(&page).filter(|_| !needle.is_empty()) else {
            return Vec::new();
        };
        let folded = fold(chars.iter().map(|(c, _)| *c));
        let mut hits = Vec::new();
        let mut at = 0;
        while at + needle.len() <= folded.len() {
            if !folded[at..at + needle.len()].iter().map(|(c, _)| c).eq(needle.iter()) {
                at += 1;
                continue;
            }
            let (from, to) = (folded[at].1, folded[at + needle.len() - 1].1);
            let around = &chars[from.saturating_sub(30)..(to + 31).min(chars.len())];
            let excerpt: String = around.iter().map(|(c, _)| *c).collect();
            let excerpt = excerpt.split_whitespace().collect::<Vec<_>>().join(" ");
            let rects = line_rects(chars[from..=to].iter().map(|(c, r)| (*c, Some(*r))));
            hits.push((excerpt, rects));
            at += needle.len();
        }
        hits
    }

    /// Vẽ một trang lên tờ giấy `width` x `height`, giữ tỉ lệ và căn giữa.
    /// Trả `false` nếu không có trang đó hoặc vẽ lỗi.
    pub fn print_page(&self, page: u32, cx: &cairo::Context, width: f64, height: f64) -> bool {
        let Some(page) = i32::try_from(page).ok().and_then(|p| self.doc.page(p)) else {
            return false;
        };
        let (pw, ph) = page.size();
        if !(pw > 0.0 && ph > 0.0 && width > 0.0 && height > 0.0) {
            return false;
        }
        let scale = (width / pw).min(height / ph);
        if cx.save().is_err() {
            return false;
        }
        cx.translate((width - pw * scale) / 2.0, (height - ph * scale) / 2.0);
        cx.scale(scale, scale);
        page.render_for_printing(cx);
        cx.restore().is_ok() && cx.status().is_ok()
    }

    pub fn render_or_placeholder(
        &self,
        page: u32,
        view_w: i32,
        view_h: i32,
        zoom: PdfZoom,
        recolor: Option<&Palette>,
    ) -> Result<PageImage, OpenError> {
        self.render(page, view_w, view_h, zoom, recolor)
            .or_else(|_| placeholder(view_w, view_h, recolor))
    }
}

/// Trang thay thế cho một trang hỏng, để người đọc vẫn lật qua được.
fn placeholder(view_w: i32, view_h: i32, recolor: Option<&Palette>) -> Result<PageImage, OpenError> {
    let damaged = |e: &dyn std::fmt::Display| OpenError::Damaged(e.to_string());
    let side = |v: i32| v.clamp(1, MAX_SIDE as i32);
    let (width, height) = (side(view_w), side(view_h));
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height)
        .map_err(|e| damaged(&e))?;
    {
        let cx = cairo::Context::new(&surface).map_err(|e| damaged(&e))?;
        cx.set_source_rgb(1.0, 1.0, 1.0);
        cx.paint().map_err(|e| damaged(&e))?;
        cx.set_source_rgb(0.1, 0.1, 0.1);
        cx.set_font_size(f64::from(width) / 28.0);
        cx.move_to(f64::from(width) * 0.1, f64::from(height) * 0.4);
        cx.show_text("Không dựng được trang này.").map_err(|e| damaged(&e))?;
    }
    surface.flush();
    let stride = surface.stride();
    let mut data = surface.data().map_err(|e| damaged(&e))?.to_vec();
    if let Some(palette) = recolor {
        recolor_argb32(&mut data, palette);
    }
    // Trang thay thế không có chữ để chọn hay vẽ đè.
    Ok(PageImage { width, height, stride, data, scale: 0.0 })
}

/// Ghi một bản sao của PDF có sẵn các đoạn đánh dấu và ghi chú, dạng chú thích chuẩn
/// mà trình đọc khác cũng thấy. File gốc không bị đụng tới.
pub fn export_annotated(
    source: &Path,
    password: Option<&str>,
    marks: &[Highlight],
    out: &Path,
) -> Result<(), String> {
    let out = std::path::absolute(out).map_err(|e| e.to_string())?;
    let same = |p: &Path| p.canonicalize().ok();
    if same(&out).is_some() && same(&out) == same(source) {
        return Err("hãy chọn tên khác, không ghi đè file sách gốc".into());
    }
    // Mở riêng: thêm chú thích làm đổi tài liệu đang mở.
    let pdf = PdfDoc::open(source, password).map_err(|_| "không mở lại được file sách".to_string())?;
    for item in marks {
        let Anchor::Pdf { page, rects } = &item.anchor else { continue };
        let Some(page) = i32::try_from(*page).ok().and_then(|i| pdf.doc.page(i)) else { continue };
        if rects.is_empty() {
            continue;
        }
        add_annot(&pdf.doc, &page, rects, item);
    }
    let uri = glib::filename_to_uri(&out, None).map_err(|e| e.to_string())?;
    pdf.doc.save(&uri).map_err(|e| e.to_string())
}

fn add_annot(doc: &poppler::Document, page: &poppler::Page, rects: &[PdfRect], item: &Highlight) {
    let height = page.size().1;
    // Chú thích PDF tính từ mép dưới; đoạn đánh dấu của app tính từ mép trên.
    let point = |x: f64, y: f64| ffi::PopplerPoint { x, y: height - y };
    let all = bounds(rects);
    let mut area = ffi::PopplerRectangle {
        x1: all.x,
        y1: height - (all.y + all.height),
        x2: all.x + all.width,
        y2: height - all.y,
    };
    let Rgb(red, green, blue) = match item.mark {
        Mark::Highlight(colour) => colour,
        _ => Rgb(224, 27, 36),
    };
    let wide = |v: u8| u16::from(v) * 257;
    let mut colour = ffi::PopplerColor { red: wide(red), green: wide(green), blue: wide(blue) };
    // SAFETY: tài liệu và trang còn sống suốt khối này. Mảng khung được poppler chép lại
    // khi tạo chú thích nên giải phóng ngay được; chú thích được trang giữ tham chiếu,
    // tham chiếu của mình thả đúng một lần.
    unsafe {
        let size = std::mem::size_of::<ffi::PopplerQuadrilateral>() as u32;
        let quads = glib::ffi::g_array_sized_new(0, 0, size, rects.len() as u32);
        for r in rects {
            let mut quad = ffi::PopplerQuadrilateral {
                p1: point(r.x, r.y),
                p2: point(r.x + r.width, r.y),
                p3: point(r.x, r.y + r.height),
                p4: point(r.x + r.width, r.y + r.height),
            };
            glib::ffi::g_array_append_vals(quads, (&raw mut quad).cast(), 1);
        }
        let new = match item.mark {
            Mark::Highlight(_) => ffi::poppler_annot_text_markup_new_highlight,
            Mark::Underline => ffi::poppler_annot_text_markup_new_underline,
            Mark::Squiggly => ffi::poppler_annot_text_markup_new_squiggly,
            Mark::Strikethrough => ffi::poppler_annot_text_markup_new_strikeout,
        };
        let annot = new(doc.to_glib_none().0, &mut area, quads);
        glib::ffi::g_array_unref(quads);
        if annot.is_null() {
            return;
        }
        ffi::poppler_annot_set_color(annot, &mut colour);
        if let Some(note) = &item.note {
            ffi::poppler_annot_set_contents(annot, note.to_glib_none().0);
        }
        ffi::poppler_page_add_annot(page.to_glib_none().0, annot);
        glib::gobject_ffi::g_object_unref(annot.cast());
    }
}

/// Từng ký tự của trang kèm khung của nó (gốc trên-trái). `None` nếu trang không có chữ.
fn layout(page: &poppler::Page) -> Option<Vec<(char, PdfRect)>> {
    let text = page.text()?;
    let mut rects: *mut ffi::PopplerRectangle = std::ptr::null_mut();
    let mut count: std::ffi::c_uint = 0;
    // SAFETY: trang còn sống suốt lời gọi. Khi trả về đúng, `rects` trỏ tới `count` khung
    // do poppler cấp phát; chép xong thì giải phóng đúng một lần bằng `g_free`.
    let found = unsafe {
        let ok = ffi::poppler_page_get_text_layout(page.to_glib_none().0, &mut rects, &mut count);
        if ok == 0 || rects.is_null() {
            return None;
        }
        let found: Vec<PdfRect> = std::slice::from_raw_parts(rects, count as usize)
            .iter()
            .map(|r| PdfRect { x: r.x1, y: r.y1, width: r.x2 - r.x1, height: r.y2 - r.y1 })
            .collect();
        glib::ffi::g_free(rects.cast());
        found
    };
    Some(text.chars().zip(found).collect())
}

/// Một khung bao cho mỗi dòng. Ký tự không được chọn mang `None`; '\n' kết thúc dòng.
fn line_rects(chars: impl Iterator<Item = (char, Option<PdfRect>)>) -> Vec<PdfRect> {
    let mut lines = Vec::new();
    let mut line: Option<PdfRect> = None;
    for (c, rect) in chars {
        if c == '\n' {
            lines.extend(line.take());
            continue;
        }
        let Some(rect) = rect.filter(|r| r.width > 0.0 && r.height > 0.0) else { continue };
        line = Some(line.map_or(rect, |l| bounds(&[l, rect])));
    }
    lines.extend(line);
    lines
}

/// Chữ thường, các khoảng trắng liền nhau gộp một; kèm vị trí trong chuỗi gốc.
fn fold(chars: impl Iterator<Item = char>) -> Vec<(char, usize)> {
    let mut out: Vec<(char, usize)> = Vec::new();
    for (i, c) in chars.enumerate() {
        if c.is_whitespace() {
            if out.last().is_none_or(|(last, _)| *last != ' ') {
                out.push((' ', i));
            }
        } else {
            out.push((c.to_lowercase().next().unwrap_or(c), i));
        }
    }
    out
}

pub fn clamp_page(page: u32, pages: u32) -> u32 {
    page.min(pages.saturating_sub(1))
}

pub fn page_fraction(page: u32, pages: u32) -> f64 {
    if pages <= 1 {
        return 1.0;
    }
    f64::from(clamp_page(page, pages)) / f64::from(pages - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tempfile::{TempDir, tempdir};

    /// PDF 3 trang 200×400 pt, tùy chọn có mục lục hai cấp.
    fn sample(outline: bool) -> (TempDir, PathBuf) {
        let d = tempdir().unwrap();
        let path = d.path().join("mẫu 1.pdf");
        let surface = cairo::PdfSurface::new(200.0, 400.0, &path).unwrap();
        let cx = cairo::Context::new(&surface).unwrap();
        for _ in 0..3 {
            cx.show_page().unwrap();
        }
        if outline {
            let part = surface
                .add_outline(0, "Phần 1", "page=1", cairo::PdfOutline::OPEN)
                .unwrap();
            surface
                .add_outline(part, "Chương 2", "page=2", cairo::PdfOutline::OPEN)
                .unwrap();
        }
        drop(cx);
        surface.finish();
        (d, path)
    }

    fn open(path: &Path) -> PdfDoc {
        PdfDoc::open(path, None).expect("mở PDF")
    }

    fn pixel(img: &PageImage) -> [u8; 4] {
        img.data[..4].try_into().unwrap()
    }

    #[test]
    fn exported_copy_carries_the_highlight_and_note() {
            let (d, p) = sample(false);
        let item = |id, mark, y: f64| Highlight {
            id,
            anchor: Anchor::Pdf { page: 0, rects: vec![PdfRect { x: 10.0, y, width: 50.0, height: 20.0 }] },
            text: "chữ".into(),
            note: Some("lời ghi".into()),
            mark,
            label: String::new(),
            created_at: 0,
            updated_at: 0,
        };
        let marks = [item(1, Mark::Highlight(Rgb(255, 255, 0)), 20.0), item(2, Mark::Underline, 80.0)];
        let before = std::fs::read(&p).unwrap();
        let out = d.path().join("bản có ghi chú.pdf");
        export_annotated(&p, None, &marks, &out).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), before, "file gốc không đổi");
        // Dựng ở đúng một pixel mỗi điểm: chỗ đánh dấu phải vàng, tính từ mép trên.
        let width = 100.0_f64;
        let img = open(&out).render(0, width as i32, 1000, PdfZoom::FitWidth, None).unwrap();
        let at = |x: f64, y: f64| {
            let i = (y * img.scale) as usize * img.stride as usize + (x * img.scale) as usize * 4;
            [img.data[i], img.data[i + 1], img.data[i + 2]]
        };
        assert!(at(30.0, 30.0)[0] < 100, "phải vàng, được {:?}", at(30.0, 30.0));
        assert_eq!(at(30.0, 160.0), [255, 255, 255]);
        assert!(export_annotated(&p, None, &marks, &p).is_err(), "không ghi đè file gốc");
    }

    #[test]
    fn opens_and_counts_pages() {
        let (_d, p) = sample(false);
        assert_eq!(open(&p).pages(), 3);
    }

    #[test]
    fn fit_width_scales_to_view() {
        let (_d, p) = sample(false);
        let img = open(&p).render(0, 400, 400, PdfZoom::FitWidth, None).unwrap();
        assert_eq!((img.width, img.height), (400, 800));
        assert_eq!(img.data.len(), (img.stride * img.height) as usize);
    }

    #[test]
    fn fit_page_stays_inside_view() {
        let (_d, p) = sample(false);
        let img = open(&p).render(0, 400, 400, PdfZoom::FitPage, None).unwrap();
        assert_eq!((img.width, img.height), (200, 400));
    }

    #[test]
    fn recolor_tints_white_paper_and_keep_colours_does_not() {
        let (_d, p) = sample(false);
        let doc = open(&p);
        let palette = Palette { bg: Rgb(255, 237, 197), fg: Rgb(26, 26, 26), dark: false };
        let tinted = doc.render(0, 100, 100, PdfZoom::FitPage, Some(&palette)).unwrap();
        let plain = doc.render(0, 100, 100, PdfZoom::FitPage, None).unwrap();
        assert_eq!(pixel(&tinted), [197, 237, 255, 255]);
        assert_eq!(pixel(&plain), [255, 255, 255, 255]);
    }

    #[test]
    fn huge_view_is_capped() {
        let (_d, p) = sample(false);
        let img = open(&p).render(0, 100_000, 100_000, PdfZoom::FitWidth, None).unwrap();
        assert_eq!((img.width, img.height), (4096, 8192));
    }

    #[test]
    fn saved_page_past_end_is_clamped() {
        assert_eq!(clamp_page(10, 3), 2);
        assert_eq!(clamp_page(1, 3), 1);
        assert_eq!(clamp_page(5, 0), 0);
        assert_eq!(page_fraction(0, 1), 1.0);
        assert_eq!(page_fraction(1, 3), 0.5);
    }

    #[test]
    fn page_past_end_renders_the_last_page() {
        let (_d, p) = sample(false);
        assert!(open(&p).render(99, 100, 100, PdfZoom::FitPage, None).is_ok());
    }

    #[test]
    fn outline_is_read_as_nested_toc() {
        let (_d, p) = sample(true);
        let toc = open(&p).toc();
        assert_eq!(toc.len(), 1);
        assert_eq!((toc[0].label.as_str(), &toc[0].target), ("Phần 1", &Location::Pdf(0)));
        assert_eq!(toc[0].children[0].label, "Chương 2");
        assert_eq!(toc[0].children[0].target, Location::Pdf(1));
    }

    #[test]
    fn missing_outline_is_an_empty_toc() {
        let (_d, p) = sample(false);
        assert!(open(&p).toc().is_empty());
    }

    #[test]
    fn garbage_is_damaged_and_missing_is_not_found() {
        let d = tempdir().unwrap();
        let p = d.path().join("x.pdf");
        std::fs::write(&p, b"%PDF-1.7 rubbish").unwrap();
        assert!(matches!(PdfDoc::open(&p, None), Err(PdfError::Open(OpenError::Damaged(_)))));
        let missing = PdfDoc::open(&d.path().join("no.pdf"), None);
        assert!(matches!(missing, Err(PdfError::Open(OpenError::NotFound))));
    }

    /// PDF 2 trang mà trang thứ hai trỏ tới một đối tượng không tồn tại.
    fn broken_second_page() -> (TempDir, PathBuf) {
        let d = tempdir().unwrap();
        let path = d.path().join("hỏng.pdf");
        std::fs::write(
            &path,
            "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
             2 0 obj<</Type/Pages/Count 2/Kids[3 0 R 9 0 R]>>endobj\n\
             3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 400]>>endobj\n\
             trailer<</Root 1 0 R>>\n%%EOF\n",
        )
        .unwrap();
        (d, path)
    }

    #[test]
    fn a_broken_page_becomes_a_placeholder() {
        let (_d, p) = broken_second_page();
        let doc = open(&p);
        assert!(doc.render(1, 100, 200, PdfZoom::FitPage, None).is_err());
        let image = doc.render_or_placeholder(1, 100, 200, PdfZoom::FitPage, None).unwrap();
        assert!(image.width > 0 && image.height > 0);
        assert_eq!(image.data.len(), (image.stride * image.height) as usize);
    }

    /// Một trang 200×400 pt có hai dòng chữ (đường chân ở y = 50 và y = 90), và một trang trắng.
    fn text_sample() -> (TempDir, PathBuf) {
        let d = tempdir().unwrap();
        let path = d.path().join("chữ.pdf");
        let surface = cairo::PdfSurface::new(200.0, 400.0, &path).unwrap();
        let cx = cairo::Context::new(&surface).unwrap();
        cx.set_font_size(12.0);
        cx.move_to(20.0, 50.0);
        cx.show_text("hello world").unwrap();
        cx.move_to(20.0, 90.0);
        cx.show_text("second line").unwrap();
        cx.show_page().unwrap();
        cx.show_page().unwrap();
        drop(cx);
        surface.finish();
        (d, path)
    }

    #[test]
    fn dragging_across_a_line_selects_it() {
        let (_d, p) = text_sample();
        let (text, rects) = open(&p).select(0, (0.0, 46.0), (199.0, 46.0)).unwrap();
        assert_eq!(text.trim(), "hello world");
        assert_eq!(rects.len(), 1);
        let r = rects[0];
        assert!((r.x - 20.0).abs() < 3.0 && r.y < 46.0 && r.y + r.height > 46.0 && r.width > 40.0, "{r:?}");
    }

    #[test]
    fn dragging_backwards_selects_the_same() {
        let (_d, p) = text_sample();
        let doc = open(&p);
        assert_eq!(doc.select(0, (199.0, 86.0), (0.0, 46.0)), doc.select(0, (0.0, 46.0), (199.0, 86.0)));
    }

    #[test]
    fn two_lines_give_two_rects() {
        let (_d, p) = text_sample();
        let (text, rects) = open(&p).select(0, (0.0, 46.0), (199.0, 86.0)).unwrap();
        // Ngắt dòng trên trang không phải ngắt đoạn: đoạn trích nối liền bằng dấu cách.
        assert_eq!(text, "hello world second line");
        assert_eq!(rects.len(), 2);
    }

    #[test]
    fn outside_the_page_is_clamped() {
        let (_d, p) = text_sample();
        let (text, _) = open(&p).select(0, (-500.0, -500.0), (5000.0, 5000.0)).unwrap();
        assert!(text.contains("hello") && text.contains("second"), "{text}");
    }

    #[test]
    fn a_click_or_blank_page_selects_nothing() {
        let (_d, p) = text_sample();
        let doc = open(&p);
        assert_eq!(doc.select(0, (30.0, 46.0), (30.5, 46.0)), None);
        assert_eq!(doc.select(1, (0.0, 0.0), (199.0, 399.0)), None);
        assert_eq!(doc.select(99, (0.0, 0.0), (199.0, 399.0)), None);
    }

    #[test]
    fn find_returns_each_hit_with_rects_and_context() {
        let (_d, p) = text_sample();
        let hits = open(&p).find(0, "LINE");
        assert_eq!(hits.len(), 1);
        let (excerpt, rects) = &hits[0];
        assert!(excerpt.contains("second line"), "{excerpt}");
        // Gốc tọa độ ở góc trên: dòng thứ hai có đường chân ở y = 90.
        let r = rects[0];
        assert!(r.y < 90.0 && r.y + r.height > 86.0 && r.x > 20.0, "{r:?}");
        assert!(open(&p).find(1, "line").is_empty());
        assert!(open(&p).find(0, "  ").is_empty());
    }

    /// Các dòng sát nhau như sách thật (chữ 12 pt, cách dòng 13 pt), và một câu bị xuống dòng.
    fn tight_sample() -> (TempDir, PathBuf) {
        let d = tempdir().unwrap();
        let path = d.path().join("sát.pdf");
        let surface = cairo::PdfSurface::new(200.0, 400.0, &path).unwrap();
        let cx = cairo::Context::new(&surface).unwrap();
        cx.set_font_size(12.0);
        let lines = ["the first line yellow", "paper continues here", "one more long line here", "a yellow paper end"];
        for (i, line) in lines.iter().enumerate() {
            cx.move_to(20.0, 50.0 + 13.0 * i as f64);
            cx.show_text(line).unwrap();
        }
        cx.show_page().unwrap();
        drop(cx);
        surface.finish();
        (d, path)
    }

    #[test]
    fn selection_gives_one_rect_per_line_even_when_lines_touch() {
        let (_d, p) = tight_sample();
        let (_, rects) = open(&p).select(0, (0.0, 46.0), (199.0, 120.0)).unwrap();
        assert_eq!(rects.len(), 4, "{rects:?}");
        assert!(rects.iter().all(|r| r.height < 20.0 && r.width > 40.0), "{rects:?}");
    }

    #[test]
    fn find_matches_across_a_line_break_with_its_own_excerpt() {
        let (_d, p) = tight_sample();
        let hits = open(&p).find(0, "Yellow  Paper");
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert_eq!(hits[0].1.len(), 2);
        assert_eq!(hits[1].1.len(), 1);
        assert!(hits[0].0.contains("first line yellow paper continues"), "{}", hits[0].0);
        assert!(hits[1].0.ends_with("a yellow paper end"), "{}", hits[1].0);
        assert!(hits[1].1[0].y > hits[0].1[1].y);
    }

    #[test]
    fn a_page_prints_onto_paper_of_another_size() {
        let (_d, p) = text_sample();
        let mut sheet = cairo::ImageSurface::create(cairo::Format::ARgb32, 100, 100).unwrap();
        {
            let cx = cairo::Context::new(&sheet).unwrap();
            assert!(open(&p).print_page(0, &cx, 100.0, 100.0));
            assert!(!open(&p).print_page(99, &cx, 100.0, 100.0));
        }
        sheet.flush();
        let stride = sheet.stride() as usize;
        let data = sheet.data().unwrap();
        // Trang 200x400 vừa tờ 100x100 thì rộng 50, nằm giữa: chữ chỉ ở cột 25..75.
        let inked = |x: usize| (0..100).any(|y| data[y * stride + x * 4 + 3] != 0);
        assert!((25..75).any(inked));
        assert!(!(0..24).any(inked) && !(76..100).any(inked));
    }
}
