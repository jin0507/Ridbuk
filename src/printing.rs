//! In chữ của một chương sách.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4 as gtk;
use gtk::glib::translate::ToGlibPtr;
use gtk::pango;
use gtk::prelude::*;

// Thư viện này GTK đã nạp sẵn; khai báo một hàm thì khỏi phải thêm crate.
#[link(name = "pangocairo-1.0")]
unsafe extern "C" {
    fn pango_cairo_show_layout_line(cr: *mut cairo::ffi::cairo_t, line: *mut pango::ffi::PangoLayoutLine);
}

/// Dòng đầu của mỗi trang, biết chiều cao từng dòng và chiều cao trang.
/// Dòng cao hơn cả trang vẫn được một trang riêng.
pub fn paginate(heights: &[f64], page: f64) -> Vec<usize> {
    let mut starts = vec![0];
    let mut used = 0.0;
    for (i, height) in heights.iter().enumerate() {
        if used > 0.0 && used + height > page {
            starts.push(i);
            used = 0.0;
        }
        used += height;
    }
    starts
}

/// Bố cục và dòng đầu mỗi trang, tính lúc biết khổ giấy.
type Pages = Rc<RefCell<Option<(pango::Layout, Vec<usize>)>>>;

/// Mở hộp in cho một đoạn chữ dài (chỉ chữ, không hình).
pub fn print_text(parent: Option<&gtk::Window>, text: &str) {
    let operation = gtk::PrintOperation::new();
    operation.set_embed_page_setup(true);
    let pages = Pages::default();
    let (shared, text) = (pages.clone(), text.to_string());
    operation.connect_begin_print(move |operation, context| {
        let layout = context.create_pango_layout();
        layout.set_font_description(Some(&pango::FontDescription::from_string("Serif 11")));
        layout.set_width((context.width() * f64::from(pango::SCALE)) as i32);
        layout.set_wrap(pango::WrapMode::WordChar);
        layout.set_spacing(3 * pango::SCALE);
        layout.set_text(&text);
        let heights: Vec<f64> = (0..layout.line_count())
            .filter_map(|i| layout.line_readonly(i))
            .map(|line| f64::from(line.extents().1.height() + 3 * pango::SCALE) / f64::from(pango::SCALE))
            .collect();
        let starts = paginate(&heights, context.height());
        operation.set_n_pages(i32::try_from(starts.len()).unwrap_or(i32::MAX));
        shared.replace(Some((layout, starts)));
    });
    operation.connect_draw_page(move |_, context, page| {
        let pages = pages.borrow();
        let Some((layout, starts)) = pages.as_ref() else { return };
        let page = usize::try_from(page).unwrap_or(0);
        let Some(&from) = starts.get(page) else { return };
        let to = starts.get(page + 1).copied().unwrap_or(layout.line_count() as usize);
        let cx = context.cairo_context();
        let mut y = 0.0;
        for i in from..to {
            let Some(line) = layout.line_readonly(i as i32) else { continue };
            let height = line.extents().1;
            // `y()` âm: đỉnh dòng nằm trên đường chân chữ.
            cx.move_to(0.0, y - f64::from(height.y()) / f64::from(pango::SCALE));
            // SAFETY: `cx` và `line` còn sống suốt lời gọi, hàm không giữ lại con trỏ nào.
            unsafe { pango_cairo_show_layout_line(cx.to_raw_none(), line.to_glib_none().0) };
            y += f64::from(height.height() + 3 * pango::SCALE) / f64::from(pango::SCALE);
        }
    });
    if let Err(e) = operation.run(gtk::PrintOperationAction::PrintDialog, parent) {
        eprintln!("Không in được: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_split_into_pages_without_cutting_any() {
        assert_eq!(paginate(&[10.0; 7], 30.0), vec![0, 3, 6]);
        assert_eq!(paginate(&[10.0, 100.0, 10.0], 30.0), vec![0, 1, 2]);
        assert_eq!(paginate(&[], 30.0), vec![0]);
    }
}
