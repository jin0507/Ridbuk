//! Thanh bên: mục lục và đánh dấu trang.

use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use gtk4 as gtk;

use crate::reader::{Location, TocEntry};
use crate::store::Bookmark;

type OnLocation = Rc<dyn Fn(Location)>;

pub struct Sidebar {
    root: gtk::Box,
    contents: gtk::ListBox,
    bookmarks: gtk::ListBox,
    on_go: OnLocation,
    on_delete: OnLocation,
}

fn list(placeholder: &str) -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    let empty = gtk::Label::new(Some(placeholder));
    empty.add_css_class("dim-label");
    empty.set_margin_top(18);
    list.set_placeholder(Some(&empty));
    list
}

fn clear(list: &gtk::ListBox) {
    while let Some(row) = list.row_at_index(0) {
        list.remove(&row);
    }
}

fn entry(text: &str, indent: i32) -> gtk::Button {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .margin_start(indent * 16)
        .build();
    let button = gtk::Button::builder().child(&label).hexpand(true).build();
    button.add_css_class("flat");
    button
}

impl Sidebar {
    pub fn new(
        on_go: impl Fn(Location) + 'static,
        on_delete: impl Fn(Location) + 'static,
    ) -> Sidebar {
        let contents = list("Sách này không có mục lục");
        let bookmarks = list("Chưa đánh dấu trang nào");
        let pages = gtk::Stack::new();
        for (child, name, title) in [(&contents, "toc", "Mục lục"), (&bookmarks, "marks", "Đánh dấu")] {
            let scroll = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vexpand(true)
                .child(child)
                .build();
            pages.add_titled(&scroll, Some(name), title);
        }
        let switcher = gtk::StackSwitcher::builder()
            .stack(&pages)
            .halign(gtk::Align::Center)
            .margin_top(6)
            .margin_bottom(6)
            .build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("book-sidebar");
        root.append(&switcher);
        root.append(&pages);
        Sidebar {
            root,
            contents,
            bookmarks,
            on_go: Rc::new(on_go),
            on_delete: Rc::new(on_delete),
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    pub fn set_contents(&self, toc: &[TocEntry]) {
        clear(&self.contents);
        self.add_contents(toc, 0);
    }

    fn add_contents(&self, toc: &[TocEntry], depth: i32) {
        for item in toc {
            let button = entry(&item.label, depth);
            let (go, target) = (self.on_go.clone(), item.target.clone());
            button.connect_clicked(move |_| go(target.clone()));
            self.contents.append(&button);
            self.add_contents(&item.children, depth + 1);
        }
    }

    pub fn set_bookmarks(&self, marks: &[Bookmark]) {
        clear(&self.bookmarks);
        for mark in marks {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let button = entry(&mark.label, 0);
            let (go, target) = (self.on_go.clone(), mark.location.clone());
            button.connect_clicked(move |_| go(target.clone()));
            let remove = gtk::Button::from_icon_name("user-trash-symbolic");
            remove.add_css_class("flat");
            remove.set_tooltip_text(Some("Bỏ đánh dấu"));
            let (delete, target) = (self.on_delete.clone(), mark.location.clone());
            remove.connect_clicked(move |_| delete(target.clone()));
            row.append(&button);
            row.append(&remove);
            self.bookmarks.append(&row);
        }
    }
}
