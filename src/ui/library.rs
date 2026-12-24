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
    on_open: OnBook,
    on_remove: OnBook,
}

impl LibraryView {
    pub fn new(
        on_open: impl Fn(PathBuf) + 'static,
        on_remove: impl Fn(PathBuf) + 'static,
    ) -> LibraryView {
        let empty = adw::StatusPage::builder()
            .icon_name("accessories-dictionary-symbolic")
            .title("Chưa mở cuốn nào")
            .description("Bấm \"Mở sách\" hoặc kéo file EPUB, PDF vào đây.")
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
        let root = gtk::Stack::new();
        root.add_named(&empty, Some("empty"));
        root.add_named(&scroll, Some("books"));
        LibraryView {
            root,
            grid,
            on_open: Rc::new(on_open),
            on_remove: Rc::new(on_remove),
        }
    }

    pub fn widget(&self) -> &gtk::Stack {
        &self.root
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
        self.root
            .set_visible_child_name(if books.is_empty() { "empty" } else { "books" });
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
        menu.set_parent(&button);
        let (on_remove, path, popup) = (self.on_remove.clone(), book.path.clone(), menu.clone());
        remove.connect_clicked(move |_| {
            popup.popdown();
            on_remove(path.clone());
        });
        let right_click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let popup = menu.clone();
        right_click.connect_pressed(move |_, _, _, _| popup.popup());
        button.add_controller(right_click);
        button.connect_destroy(move |_| menu.unparent());

        let child = gtk::FlowBoxChild::new();
        child.set_child(Some(&button));
        child.set_focusable(false);
        child
    }
}
