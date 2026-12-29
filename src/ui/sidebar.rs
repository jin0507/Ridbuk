//! Thanh bên: tìm trong sách, mục lục, ghi chú và đánh dấu trang.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{glib, pango};
use gtk4 as gtk;
use libadwaita as adw;

use crate::notes::{Anchor, Highlight, Notes};
use crate::reader::{Hit, Location, TocEntry, current_entry};
use crate::store::Bookmark;
use crate::ui::selection::symbol;

type OnLocation = Rc<dyn Fn(Location)>;
type OnId = Rc<dyn Fn(u64)>;
type OnHit = Rc<dyn Fn(Anchor)>;

#[derive(Clone, Copy)]
pub enum Transfer {
    Markdown,
    Json,
    /// Bản sao PDF có kèm chú thích.
    Pdf,
    Import,
}
type OnTransfer = Rc<RefCell<Option<Rc<dyn Fn(Transfer)>>>>;

/// Tab "Ghi chú": giữ bản sao để lọc mà không cần hỏi lại cửa sổ.
struct NoteList {
    groups: gtk::Box,
    search: gtk::SearchEntry,
    notes: RefCell<Notes>,
    on_go: OnLocation,
    on_delete: OnId,
    /// Nhảy tới đúng đoạn và bôi nó, không chỉ tới trang.
    on_show: OnHit,
}

impl NoteList {
    fn rebuild(&self) {
        while let Some(child) = self.groups.first_child() {
            self.groups.remove(&child);
        }
        let notes = self.notes.borrow();
        let found = notes.filter(&self.search.text());
        if found.is_empty() {
            let text = if notes.items.is_empty() { "Chưa có ghi chú nào" } else { "Không tìm thấy" };
            let empty = gtk::Label::new(Some(text));
            empty.add_css_class("dim-label");
            empty.set_margin_top(18);
            self.groups.append(&empty);
            return;
        }
        for group in found.chunk_by(|a, b| a.label == b.label) {
            let cards = gtk::Box::new(gtk::Orientation::Vertical, 8);
            cards.set_margin_top(6);
            for item in group {
                cards.append(&self.card(item));
            }
            let section = gtk::Expander::builder()
                .label(group[0].label.as_str())
                .expanded(true)
                .child(&cards)
                .build();
            self.groups.append(&section);
        }
    }

    fn card(&self, item: &Highlight) -> gtk::Box {
        let text = |value: &str, lines: i32| {
            gtk::Label::builder()
                .label(value)
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(pango::WrapMode::WordChar)
                .lines(lines)
                .ellipsize(pango::EllipsizeMode::End)
                .hexpand(true)
                .build()
        };
        let sign = gtk::Label::new(None);
        sign.set_markup(&symbol(item.mark));
        sign.set_valign(gtk::Align::Start);
        sign.set_width_chars(2);
        let quote = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        quote.append(&sign);
        quote.append(&text(&item.text, 4));
        let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        content.append(&quote);
        if let Some(note) = &item.note {
            content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            content.append(&text(note, 4));
        }
        let open = gtk::Button::builder().child(&content).build();
        open.add_css_class("flat");
        let (go, show, anchor) = (self.on_go.clone(), self.on_show.clone(), item.anchor.clone());
        open.connect_clicked(move |_| match &anchor {
            Anchor::Epub(cfi) => go(Location::Epub(cfi.clone())),
            Anchor::Pdf { .. } => show(anchor.clone()),
        });

        let date = glib::DateTime::from_unix_local(item.created_at as i64)
            .and_then(|d| d.format("%d/%m/%Y %H:%M"))
            .map(String::from)
            .unwrap_or_default();
        let date = text(&date, 1);
        date.add_css_class("dim-label");
        date.add_css_class("caption");
        date.set_margin_start(12);
        let remove = gtk::Button::from_icon_name("user-trash-symbolic");
        remove.add_css_class("flat");
        remove.set_tooltip_text(Some("Xóa ghi chú này"));
        let (delete, id) = (self.on_delete.clone(), item.id);
        remove.connect_clicked(move |_| delete(id));
        let foot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        foot.append(&date);
        foot.append(&remove);

        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.add_css_class("card");
        card.append(&open);
        card.append(&foot);
        card
    }
}

pub struct Sidebar {
    transfer: OnTransfer,
    root: gtk::Box,
    search: gtk::SearchEntry,
    status: gtk::Label,
    hits: gtk::ListBox,
    on_hit: OnHit,
    contents: gtk::ListBox,
    /// Mục lục và nút của từng mục (trải phẳng), để tô mục đang đọc.
    toc: RefCell<Vec<TocEntry>>,
    toc_buttons: RefCell<Vec<gtk::Button>>,
    pages: adw::ViewStack,
    bookmarks: gtk::ListBox,
    notes: Rc<NoteList>,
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
        on_delete_note: impl Fn(u64) + 'static,
        on_search: impl Fn(String) + 'static,
        on_hit: impl Fn(Anchor) + 'static,
    ) -> Sidebar {
        let on_go: OnLocation = Rc::new(on_go);
        let on_hit: OnHit = Rc::new(on_hit);
        let contents = list("Sách này không có mục lục");
        let bookmarks = list("Chưa đánh dấu trang nào");

        let notes = Rc::new(NoteList {
            groups: gtk::Box::new(gtk::Orientation::Vertical, 10),
            search: gtk::SearchEntry::builder()
                .placeholder_text("Lọc ghi chú…")
                .margin_start(8)
                .margin_end(8)
                .margin_top(6)
                .build(),
            notes: RefCell::default(),
            on_go: on_go.clone(),
            on_delete: Rc::new(on_delete_note),
            on_show: on_hit.clone(),
        });
        notes.groups.set_margin_start(8);
        notes.groups.set_margin_end(8);
        notes.groups.set_margin_top(8);
        notes.groups.set_margin_bottom(8);
        let weak = Rc::downgrade(&notes);
        notes.search.connect_search_changed(move |_| {
            if let Some(notes) = weak.upgrade() {
                notes.rebuild();
            }
        });
        notes.rebuild();

        let scrolled = |child: &gtk::Widget| {
            gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vexpand(true)
                .child(child)
                .build()
        };
        let notes_page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let transfer: OnTransfer = Rc::default();
        let choices = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let menu = gtk::Popover::builder().child(&choices).build();
        for (label, what) in [
            ("Xuất ra Markdown…", Transfer::Markdown),
            ("Xuất để nhập lại (JSON)…", Transfer::Json),
            ("Nhập ghi chú…", Transfer::Import),
            ("Lưu bản PDF kèm ghi chú…", Transfer::Pdf),
        ] {
            let button = gtk::Button::with_label(label);
            button.add_css_class("flat");
            let (transfer, menu) = (transfer.clone(), menu.downgrade());
            button.connect_clicked(move |_| {
                if let Some(menu) = menu.upgrade() {
                    menu.popdown();
                }
                let run = transfer.borrow().clone();
                if let Some(run) = run {
                    run(what);
                }
            });
            choices.append(&button);
        }
        let more = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text("Xuất, nhập ghi chú")
            .popover(&menu)
            .margin_end(8)
            .build();
        notes.search.set_hexpand(true);
        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        tools.append(&notes.search);
        tools.append(&more);
        tools.set_margin_top(2);
        notes_page.append(&tools);
        notes_page.append(&scrolled(notes.groups.upcast_ref()));

        let pages = adw::ViewStack::new();
        pages.set_vexpand(true);
        pages.add_titled_with_icon(
            &scrolled(contents.upcast_ref()),
            Some("toc"),
            "Mục lục",
            "view-list-symbolic",
        );
        pages.add_titled_with_icon(&notes_page, Some("notes"), "Ghi chú", "document-edit-symbolic");
        pages.add_titled_with_icon(
            &scrolled(bookmarks.upcast_ref()),
            Some("marks"),
            "Đánh dấu",
            "user-bookmarks-symbolic",
        );
        // Kiểu hẹp: biểu tượng nằm trên chữ.
        let switcher = adw::ViewSwitcher::builder()
            .stack(&pages)
            .policy(adw::ViewSwitcherPolicy::Narrow)
            .margin_top(4)
            .margin_bottom(4)
            .margin_start(4)
            .margin_end(4)
            .build();
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Tìm trong sách…")
            .margin_start(8)
            .margin_end(8)
            .margin_top(8)
            .margin_bottom(4)
            .build();
        search.connect_stop_search(|entry| entry.set_text(""));
        let status = gtk::Label::new(None);
        status.add_css_class("dim-label");
        let hits = gtk::ListBox::new();
        hits.set_selection_mode(gtk::SelectionMode::None);
        let found = gtk::Box::new(gtk::Orientation::Vertical, 4);
        found.set_visible(false);
        found.append(&status);
        found.append(&scrolled(hits.upcast_ref()));
        // Tab "Ghi chú" có ô lọc riêng: giấu ô tìm trong sách để khỏi nhầm hai ô.
        let entry_for_tabs = search.clone();
        pages.connect_visible_child_name_notify(move |pages| {
            entry_for_tabs.set_visible(pages.visible_child_name().as_deref() != Some("notes"));
        });
        // Đang có chữ trong ô tìm thì danh sách kết quả thay chỗ ba tab.
        let tabs = gtk::Box::new(gtk::Orientation::Vertical, 0);
        tabs.append(&pages);
        tabs.append(&switcher);
        {
            let (tabs, found, hits, status) = (tabs.clone(), found.clone(), hits.clone(), status.clone());
            search.connect_search_changed(move |entry| {
                let query = entry.text().to_string();
                let searching = !query.trim().is_empty();
                tabs.set_visible(!searching);
                found.set_visible(searching);
                clear(&hits);
                status.set_label(if searching { "Đang tìm…" } else { "" });
                on_search(query);
            });
        }
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("book-sidebar");
        root.append(&search);
        root.append(&found);
        root.append(&tabs);
        Sidebar {
            root,
            search,
            status,
            hits,
            on_hit,
            contents,
            toc: RefCell::default(),
            toc_buttons: RefCell::default(),
            pages,
            bookmarks,
            notes,
            transfer,
            on_go,
            on_delete: Rc::new(on_delete),
        }
    }

    pub fn connect_transfer(&self, run: impl Fn(Transfer) + 'static) {
        self.transfer.replace(Some(Rc::new(run)));
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    pub fn focus_search(&self) {
        self.pages.set_visible_child_name("toc");
        self.search.grab_focus();
    }

    pub fn reset_search(&self) {
        self.search.set_text("");
    }

    /// Thêm một đợt kết quả, nếu ô tìm vẫn còn đúng chữ đó.
    pub fn add_hits(&self, query: &str, hits: &[Hit], done: bool) {
        if query != self.search.text() {
            return;
        }
        for hit in hits {
            let text = |value: &str| {
                gtk::Label::builder()
                    .label(value)
                    .xalign(0.0)
                    .wrap(true)
                    .wrap_mode(pango::WrapMode::WordChar)
                    .build()
            };
            let place = text(&hit.label);
            place.add_css_class("dim-label");
            place.add_css_class("caption");
            let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
            content.append(&place);
            content.append(&text(&hit.excerpt));
            let button = gtk::Button::builder().child(&content).build();
            button.add_css_class("flat");
            let (go, anchor) = (self.on_hit.clone(), hit.anchor.clone());
            button.connect_clicked(move |_| go(anchor.clone()));
            self.hits.append(&button);
        }
        let mut count = 0;
        while self.hits.row_at_index(count).is_some() {
            count += 1;
        }
        let more = if done { "" } else { " (đang tìm…)" };
        self.status.set_label(&format!("{count} kết quả{more}"));
    }

    pub fn set_notes(&self, notes: &Notes) {
        self.notes.notes.replace(notes.clone());
        self.notes.rebuild();
    }

    /// Xóa ô lọc khi đổi sách.
    pub fn reset_filter(&self) {
        self.notes.search.set_text("");
    }

    pub fn set_contents(&self, toc: &[TocEntry]) {
        clear(&self.contents);
        self.toc_buttons.borrow_mut().clear();
        self.toc.replace(toc.to_vec());
        self.add_contents(toc, 0);
    }

    pub fn set_current(&self, at: &Location, chapter: Option<&str>) {
        let now = current_entry(&self.toc.borrow(), at, chapter);
        for (i, button) in self.toc_buttons.borrow().iter().enumerate() {
            if Some(i) == now {
                button.add_css_class("current-chapter");
            } else {
                button.remove_css_class("current-chapter");
            }
        }
    }

    fn add_contents(&self, toc: &[TocEntry], depth: i32) {
        for item in toc {
            let button = entry(&item.label, depth);
            let (go, target) = (self.on_go.clone(), item.target.clone());
            button.connect_clicked(move |_| go(target.clone()));
            self.contents.append(&button);
            self.toc_buttons.borrow_mut().push(button);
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
