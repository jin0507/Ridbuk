//! Màn hình đầu: các sách đã mở.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, pango};
use gtk4 as gtk;
use libadwaita as adw;

use crate::store::BookEntry;

type OnBook = Rc<dyn Fn(PathBuf)>;

pub struct LibraryView {
    root: gtk::Stack,
    grid: gtk::FlowBox,
    search: gtk::SearchEntry,
    on_open: OnBook,
    on_remove: OnBook,
}

impl LibraryView {
    pub fn new(
        on_open: impl Fn(PathBuf) + 'static,
        on_remove: impl Fn(PathBuf) + 'static,
        on_search: impl Fn() + 'static,
    ) -> LibraryView {
        let empty = adw::StatusPage::builder()
            .icon_name("accessories-dictionary-symbolic")
            .title("Chưa mở cuốn nào")
            .description("Bấm \"Mở sách\" hoặc kéo file EPUB, PDF, MOBI, FB2, CBZ vào đây.")
            .build();
        let grid = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .activate_on_single_click(true)
            .valign(gtk::Align::Start)
            .halign(gtk::Align::Start)
            .column_spacing(12)
            .row_spacing(12)
            .margin_top(18)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .max_children_per_line(12)
            .build();
        let scroll = gtk::ScrolledWindow::builder().child(&grid).vexpand(true).hexpand(true).build();
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Tìm theo tên sách hoặc tác giả…")
            .halign(gtk::Align::Center)
            .width_request(360)
            .margin_top(12)
            .build();
        search.connect_search_changed(move |_| on_search());
        search.connect_stop_search(|entry| entry.set_text(""));
        let none = adw::StatusPage::builder().title("Không tìm thấy").vexpand(true).build();
        let results = gtk::Stack::new();
        results.add_named(&scroll, Some("grid"));
        results.add_named(&none, Some("none"));
        let shelf = gtk::Box::new(gtk::Orientation::Vertical, 0);
        shelf.append(&search);
        shelf.append(&results);
        let root = gtk::Stack::new();
        root.add_named(&empty, Some("empty"));
        root.add_named(&shelf, Some("books"));
        LibraryView {
            root,
            grid,
            search,
            on_open: Rc::new(on_open),
            on_remove: Rc::new(on_remove),
        }
    }

    pub fn widget(&self) -> &gtk::Stack {
        &self.root
    }

    pub fn query(&self) -> String {
        self.search.text().to_string()
    }

    pub fn focus_search(&self) {
        self.search.grab_focus();
    }

    /// Vẽ lại lưới theo thứ tự đã cho.
    pub fn show(&self, books: &[&BookEntry], cover_path: impl Fn(&str) -> PathBuf) {
        while let Some(child) = self.grid.first_child() {
            self.grid.remove(&child);
        }
        for book in books {
            let cover = book.cover.as_deref().map(&cover_path);
            self.grid.append(&self.card(book, cover.as_deref()));
        }
        let nothing = books.is_empty() && self.query().trim().is_empty();
        self.root.set_visible_child_name(if nothing { "empty" } else { "books" });
        if let Some(results) = self.grid.ancestor(gtk::Stack::static_type()).and_downcast::<gtk::Stack>() {
            results.set_visible_child_name(if books.is_empty() { "none" } else { "grid" });
        }
    }

    fn card(&self, book: &BookEntry, cover: Option<&Path>) -> gtk::FlowBoxChild {
        let picture: gtk::Widget = match cover.and_then(|p| gdk::Texture::from_filename(p).ok()) {
            Some(texture) => gtk::Picture::builder()
                .paintable(&texture)
                .content_fit(gtk::ContentFit::Contain)
                .can_shrink(true)
                .build()
                .upcast(),
            None => gtk::Image::builder()
                .icon_name("accessories-dictionary-symbolic")
                .pixel_size(64)
                .build()
                .upcast(),
        };
        // Khung cố định để bìa to nhỏ khác nhau vẫn thẳng hàng.
        let frame = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::External)
            .width_request(150)
            .height_request(200)
            .can_target(false)
            .child(&picture)
            .build();
        let title = gtk::Label::builder()
            .label(&book.title)
            .ellipsize(pango::EllipsizeMode::End)
            .max_width_chars(16)
            .lines(2)
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let percent = gtk::Label::new(Some(&format!("{:.0}%", book.fraction * 100.0)));
        percent.add_css_class("dim-label");
        let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
        column.append(&frame);
        column.append(&title);
        column.append(&percent);

        let button = gtk::Button::builder().child(&column).build();
        button.add_css_class("flat");
        button.set_tooltip_text(Some(&book.path.to_string_lossy()));
        let (open, path) = (self.on_open.clone(), book.path.clone());
        button.connect_clicked(move |_| open(path.clone()));

        let remove = gtk::Button::with_label("Gỡ khỏi thư viện");
        remove.add_css_class("flat");
        let menu = gtk::Popover::builder().child(&remove).build();
        // Nút ⋮ trên bìa: thấy được và tới được bằng bàn phím, không chỉ bằng chuột phải.
        let more = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text("Tùy chọn cho sách")
            .popover(&menu)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .margin_top(6)
            .margin_end(6)
            .build();
        more.add_css_class("osd");
        more.add_css_class("circular");
        let (on_remove, path, popup) = (self.on_remove.clone(), book.path.clone(), menu.clone());
        remove.connect_clicked(move |_| {
            popup.popdown();
            on_remove(path.clone());
        });
        let right_click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let popup = menu.downgrade();
        right_click.connect_pressed(move |_, _, _, _| {
            if let Some(menu) = popup.upgrade() {
                menu.popup();
            }
        });
        button.add_controller(right_click);
        let cell = gtk::Overlay::new();
        cell.set_child(Some(&button));
        cell.add_overlay(&more);

        let child = gtk::FlowBoxChild::new();
        child.set_child(Some(&cell));
        child.set_focusable(false);
        child
    }
}
