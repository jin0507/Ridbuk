//! Cửa sổ chính: mở file, điều khiển trình đọc, nhớ vị trí đọc.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::notes::{Anchor, Notes, book_id};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4 as gtk;
use libadwaita as adw;

use crate::reader::epub::EpubReader;
use crate::reader::pdf::PdfReader;
use crate::reader::{Format, Location, OpenError, Reader, ReaderEvent, ScreenRect, inspect};
use crate::store::{Library, Settings, Store};
use crate::theme::{Appearance, palette};
use crate::ui::appearance::{AppearancePanel, theme_css};
use crate::ui::library::LibraryView;
use crate::ui::selection::{MarkAction, MarkUi};
use crate::ui::sidebar::Sidebar;

struct Current {
    path: PathBuf,
    reader: Rc<dyn Reader>,
    /// Chỗ đang đọc và nhãn để đặt cho đánh dấu trang.
    at: Option<(Location, String)>,
    /// Tên chương đang đọc, để đặt cho ghi chú.
    chapter: Option<String>,
    /// Mã sách và ghi chú; `None` khi còn đang đọc file.
    notes: Option<(String, Notes)>,
    /// Đoạn đang bôi đen và chỗ của nó trên màn hình.
    selected: Option<(Anchor, String, ScreenRect)>,
}

struct Inner {
    window: adw::ApplicationWindow,
    title: adw::WindowTitle,
    stack: gtk::Stack,
    holder: gtk::Box,
    split: adw::OverlaySplitView,
    sidebar: Sidebar,
    shelf: LibraryView,
    back_button: gtk::Button,
    contents_button: gtk::ToggleButton,
    bookmark_button: gtk::Button,
    bottom: gtk::Box,
    progress: gtk::Scale,
    percent: gtk::Label,
    marks_ui: MarkUi,
    notes_pending: Cell<bool>,
    store: Rc<Store>,
    library: RefCell<Library>,
    settings: Rc<RefCell<Settings>>,
    appearance_button: gtk::MenuButton,
    colours: gtk::CssProvider,
    settings_pending: Cell<bool>,
    current: RefCell<Option<Current>>,
    /// Tăng mỗi lần mở sách, để sự kiện của sách cũ bị bỏ qua.
    session: Cell<u64>,
    save_pending: Cell<bool>,
    /// Tự trỏ tới mình, cho việc chạy nền.
    this: RefCell<Option<std::rc::Weak<Inner>>>,
}

#[derive(Clone)]
pub struct ReaderWindow {
    inner: Rc<Inner>,
}

impl ReaderWindow {
    pub fn new(app: &adw::Application, store: Rc<Store>) -> ReaderWindow {
        let title = adw::WindowTitle::new("Readbok", "");
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        let back_button = gtk::Button::from_icon_name("go-home-symbolic");
        back_button.set_tooltip_text(Some("Về thư viện"));
        back_button.set_visible(false);
        header.pack_start(&back_button);
        let contents_button = gtk::ToggleButton::builder()
            .icon_name("view-list-symbolic")
            .tooltip_text("Mục lục và đánh dấu")
            .visible(false)
            .build();
        header.pack_start(&contents_button);
        let open_button = gtk::Button::with_label("Mở sách");
        header.pack_start(&open_button);
        let appearance_button = gtk::MenuButton::builder()
            .label("Aa")
            .tooltip_text("Màu giấy và kiểu chữ")
            .visible(false)
            .build();
        header.pack_end(&appearance_button);
        let bookmark_button = gtk::Button::from_icon_name("user-bookmarks-symbolic");
        bookmark_button.set_tooltip_text(Some("Đánh dấu trang này"));
        bookmark_button.set_visible(false);
        header.pack_end(&bookmark_button);

        // Các widget con gọi ngược về cửa sổ qua `Weak`, gán sau khi `Inner` được tạo.
        let back: Rc<OnceCell<std::rc::Weak<Inner>>> = Rc::default();
        let call = |f: fn(ReaderWindow, PathBuf)| {
            let back = back.clone();
            move |path: PathBuf| {
                if let Some(inner) = back.get().and_then(std::rc::Weak::upgrade) {
                    f(ReaderWindow { inner }, path);
                }
            }
        };
        let shelf = LibraryView::new(
            call(|w, path| w.open_from_library(&path)),
            call(|w, path| w.remove_book(&path)),
        );
        let go = back.clone();
        let delete = back.clone();
        let drop_note = back.clone();
        let sidebar = Sidebar::new(
            move |to| {
                if let Some(reader) = go.get().and_then(std::rc::Weak::upgrade).and_then(|i| i.reader()) {
                    reader.go_to(&to);
                }
            },
            move |to| {
                if let Some(inner) = delete.get().and_then(std::rc::Weak::upgrade) {
                    // Đợi nút đang được bấm xử lý xong rồi mới dựng lại danh sách.
                    glib::idle_add_local_once(move || inner.toggle_bookmark(&to, ""));
                }
            },
            move |id| {
                if let Some(inner) = drop_note.get().and_then(std::rc::Weak::upgrade) {
                    glib::idle_add_local_once(move || inner.mark_action(MarkAction::Delete(id)));
                }
            },
        );

        let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let split = adw::OverlaySplitView::builder()
            .sidebar(sidebar.widget())
            .content(&holder)
            .max_sidebar_width(340.0)
            .collapsed(true)
            .show_sidebar(false)
            .build();
        let stack = gtk::Stack::new();
        stack.add_named(shelf.widget(), Some("library"));
        stack.add_named(&split, Some("reading"));

        let prev = gtk::Button::from_icon_name("go-previous-symbolic");
        prev.set_tooltip_text(Some("Trang trước"));
        let next = gtk::Button::from_icon_name("go-next-symbolic");
        next.set_tooltip_text(Some("Trang sau"));
        let progress = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.001);
        progress.set_hexpand(true);
        progress.set_draw_value(false);
        let percent = gtk::Label::builder().width_chars(5).build();
        let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        for widget in [
            prev.upcast_ref::<gtk::Widget>(),
            progress.upcast_ref(),
            percent.upcast_ref(),
            next.upcast_ref(),
        ] {
            bottom.append(widget);
        }
        bottom.set_margin_start(6);
        bottom.set_margin_end(6);
        bottom.set_visible(false);

        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&stack));
        toolbar.add_bottom_bar(&bottom);

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Readbok")
            .default_width(1000)
            .default_height(720)
            .content(&toolbar)
            .build();
        window.add_css_class("readbok");
        bottom.add_css_class("bottom-bar");
        let colours = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            &gtk::prelude::WidgetExt::display(&window),
            &colours,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        let actions = back.clone();
        let marks_ui = MarkUi::new(&holder, move |action| {
            if let Some(inner) = actions.get().and_then(std::rc::Weak::upgrade) {
                inner.mark_action(action);
            }
        });

        let library = store.load_library();
        let settings = store.load_settings();
        let inner = Rc::new(Inner {
            window,
            title,
            stack,
            holder,
            split,
            sidebar,
            shelf,
            back_button,
            contents_button,
            bookmark_button,
            bottom,
            progress,
            percent,
            marks_ui,
            notes_pending: Cell::new(false),
            store,
            library: RefCell::new(library),
            settings: Rc::new(RefCell::new(settings)),
            appearance_button,
            colours,
            settings_pending: Cell::new(false),
            current: RefCell::new(None),
            session: Cell::new(0),
            save_pending: Cell::new(false),
            this: RefCell::default(),
        });
        inner.this.replace(Some(Rc::downgrade(&inner)));
        let _ = back.set(Rc::downgrade(&inner));
        let this = ReaderWindow { inner };
        this.connect(&open_button, &prev, &next);
        this.inner.paint();
        this.inner.show_library();
        this
    }

    pub fn present(&self) {
        self.inner.window.present();
    }

    fn connect(&self, open_button: &gtk::Button, prev: &gtk::Button, next: &gtk::Button) {
        let inner = &self.inner;

        let weak = Rc::downgrade(inner);
        open_button.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                ReaderWindow { inner }.choose_file();
            }
        });

        let weak = Rc::downgrade(inner);
        inner.back_button.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.show_library();
            }
        });
        inner
            .contents_button
            .bind_property("active", &inner.split, "show-sidebar")
            .bidirectional()
            .sync_create()
            .build();
        let weak = Rc::downgrade(inner);
        inner.bookmark_button.connect_clicked(move |_| {
            let Some(inner) = weak.upgrade() else { return };
            let at = inner.current.borrow().as_ref().and_then(|c| c.at.clone());
            if let Some((location, label)) = at {
                inner.toggle_bookmark(&location, &label);
            }
        });

        let weak = Rc::downgrade(inner);
        prev.connect_clicked(move |_| {
            if let Some(reader) = weak.upgrade().and_then(|i| i.reader()) {
                reader.prev();
            }
        });
        let weak = Rc::downgrade(inner);
        next.connect_clicked(move |_| {
            if let Some(reader) = weak.upgrade().and_then(|i| i.reader()) {
                reader.next();
            }
        });
        // `change-value` chỉ phát khi người dùng kéo, không phát khi app tự đặt giá trị.
        let weak = Rc::downgrade(inner);
        inner.progress.connect_change_value(move |_, _, value| {
            if let Some(reader) = weak.upgrade().and_then(|i| i.reader()) {
                reader.go_to_fraction(value);
            }
            glib::Propagation::Proceed
        });

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(inner);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(inner) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            // Đang có hộp thoại hay bảng "Aa" thì không giành phím.
            let panel_open = inner.appearance_button.popover().is_some_and(|p| p.is_visible());
            if panel_open || inner.marks_ui.is_open() || inner.window.visible_dialog().is_some() {
                return glib::Propagation::Proceed;
            }
            match key {
                gdk::Key::F11 => inner.window.set_fullscreened(!inner.window.is_fullscreen()),
                gdk::Key::Escape if inner.window.is_fullscreen() => inner.window.set_fullscreened(false),
                gdk::Key::Left | gdk::Key::Page_Up => match inner.reader() {
                    Some(reader) => reader.prev(),
                    None => return glib::Propagation::Proceed,
                },
                gdk::Key::Right | gdk::Key::Page_Down => match inner.reader() {
                    Some(reader) => reader.next(),
                    None => return glib::Propagation::Proceed,
                },
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        inner.window.add_controller(keys);

        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        drop.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(inner);
        drop.connect_drop(move |_, value, _, _| {
            let path = value
                .get::<gdk::FileList>()
                .ok()
                .and_then(|list| list.files().first().and_then(|f| f.path()));
            match (weak.upgrade(), path) {
                (Some(inner), Some(path)) => {
                    ReaderWindow { inner }.open_file(&path);
                    true
                }
                _ => false,
            }
        });
        inner.window.add_controller(drop);

        // Cửa sổ giữ `Inner` sống cho tới khi đóng.
        let keep = self.clone();
        inner.window.connect_close_request(move |_| {
            keep.inner.save_library();
            keep.inner.flush_notes();
            keep.inner.save_settings();
            glib::Propagation::Proceed
        });
    }

    fn choose_file(&self) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("EPUB, PDF"));
        filter.add_suffix("epub");
        filter.add_suffix("pdf");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title("Mở sách")
            .filters(&filters)
            .build();
        let this = self.clone();
        dialog.open(Some(&self.inner.window), gio::Cancellable::NONE, move |result| {
            if let Some(path) = result.ok().and_then(|file| file.path()) {
                this.open_file(&path);
            }
        });
    }

    /// Mở từ lưới thư viện: file đã mất thì hỏi có gỡ không.
    fn open_from_library(&self, path: &Path) {
        if path.exists() {
            return self.open_file(path);
        }
        let dialog = adw::AlertDialog::new(
            Some("Không tìm thấy file"),
            Some("File đã bị xóa hoặc chuyển chỗ. Gỡ khỏi thư viện?"),
        );
        dialog.add_responses(&[("cancel", "Giữ lại"), ("remove", "Gỡ")]);
        dialog.set_close_response("cancel");
        let (this, path) = (self.clone(), path.to_path_buf());
        dialog.connect_response(Some("remove"), move |_, _| this.remove_book(&path));
        dialog.present(Some(&self.inner.window));
    }

    /// Gỡ khỏi danh sách; không đụng tới file sách.
    fn remove_book(&self, path: &Path) {
        self.inner.library.borrow_mut().remove(path);
        self.inner.save_library();
        let this = self.clone();
        // Lưới đang xử lý cú bấm, đợi xong rồi mới dựng lại.
        glib::idle_add_local_once(move || this.inner.show_library());
    }

    pub fn open_file(&self, path: &Path) {
        let format = match inspect(path) {
            Ok(format) => format,
            Err(e) => return self.inner.show_error(&e),
        };
        self.start(path, format, None);
    }

    fn start(&self, path: &Path, format: Format, password: Option<&str>) {
        let inner = &self.inner;
        let reader: Rc<dyn Reader> = match format {
            Format::Pdf => Rc::new(PdfReader::new()),
            Format::Epub => Rc::new(EpubReader::new()),
        };
        inner.marks_ui.close();
        inner.flush_notes();
        inner.save_library();
        let session = inner.session.get() + 1;
        inner.session.set(session);

        let weak = Rc::downgrade(inner);
        let book = path.to_path_buf();
        reader.connect_event(Box::new(move |event| {
            let Some(inner) = weak.upgrade() else { return };
            if inner.session.get() == session {
                ReaderWindow { inner }.on_event(&book, format, event);
            }
        }));

        reader.apply(&inner.settings.borrow().appearance);
        let start = inner.library.borrow().find(path).and_then(|b| b.location.clone());
        while let Some(child) = inner.holder.first_child() {
            inner.holder.remove(&child);
        }
        inner.holder.append(&reader.widget());
        inner.sidebar.set_contents(&[]);
        let marks = inner.library.borrow().find(path).map(|b| b.bookmarks.clone());
        inner.sidebar.set_bookmarks(&marks.unwrap_or_default());
        inner.sidebar.reset_filter();
        inner.sidebar.set_notes(&Notes::default());
        inner.split.set_show_sidebar(false);
        inner.back_button.set_visible(true);
        inner.contents_button.set_visible(true);
        inner.bookmark_button.set_visible(true);
        inner.stack.set_visible_child_name("reading");
        inner.bottom.set_visible(true);
        inner.percent.set_label("");
        inner.progress.set_value(0.0);
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        inner.title.set_title(&name);
        inner.title.set_subtitle("");
        reader.open(path, start, password);
        let weak = Rc::downgrade(inner);
        let panel = AppearancePanel::new(inner.settings.clone(), format, move |a| {
            if let Some(inner) = weak.upgrade() {
                inner.appearance_changed(a);
            }
        });
        inner.appearance_button.set_popover(Some(&panel));
        inner.appearance_button.set_visible(true);
        inner.current.replace(Some(Current {
            path: path.to_path_buf(),
            reader,
            at: None,
            chapter: None,
            notes: None,
            selected: None,
        }));
        inner.load_notes(path, session);
    }

    fn on_event(&self, book: &Path, format: Format, event: ReaderEvent) {
        let inner = &self.inner;
        match event {
            ReaderEvent::Ready { title, author, cover_png, toc } => {
                inner.sidebar.set_contents(&toc);
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                {
                    let mut library = inner.library.borrow_mut();
                    let entry = library.open_entry(book, now);
                    if let Some(title) = title {
                        entry.title = title;
                    }
                    entry.author = author;
                    if let Some(png) = cover_png {
                        match inner.store.save_cover(&entry.path, &png) {
                            Ok(name) => entry.cover = Some(name),
                            Err(e) => eprintln!("Không lưu được bìa: {e}"),
                        }
                    }
                    inner.title.set_title(&entry.title);
                    inner.title.set_subtitle(entry.author.as_deref().unwrap_or(""));
                }
                inner.save_library();
            }
            ReaderEvent::Relocated { location, fraction, chapter } => {
                inner.relocated(book, location, fraction, chapter);
            }
            ReaderEvent::PasswordNeeded => self.ask_password(book, format),
            ReaderEvent::Selected { anchor, text, at } => {
                let can_mark = {
                    let mut current = inner.current.borrow_mut();
                    let Some(current) = current.as_mut() else { return };
                    current.selected = Some((anchor, text.clone(), at));
                    current.notes.is_some()
                };
                inner.marks_ui.selection(at, &text, can_mark);
            }
            ReaderEvent::SelectionCleared => inner.marks_ui.close_selection(),
            ReaderEvent::HighlightClicked { id, at } => inner.edit_mark(id, at),
            ReaderEvent::Failed(e) => {
                inner.show_library();
                inner.show_error(&e);
            }
        }
    }

    fn ask_password(&self, book: &Path, format: Format) {
        let entry = gtk::PasswordEntry::builder()
            .show_peek_icon(true)
            .activates_default(true)
            .build();
        let dialog = adw::AlertDialog::new(Some("File có mật khẩu"), Some("Nhập mật khẩu để mở."));
        dialog.set_extra_child(Some(&entry));
        dialog.add_responses(&[("cancel", "Hủy"), ("open", "Mở")]);
        dialog.set_default_response(Some("open"));
        dialog.set_close_response("cancel");
        let weak = Rc::downgrade(&self.inner);
        dialog.connect_response(Some("cancel"), move |_, _| {
            if let Some(inner) = weak.upgrade() {
                inner.show_library();
            }
        });
        let (this, book) = (self.clone(), book.to_path_buf());
        dialog.connect_response(Some("open"), move |_, _| {
            this.start(&book, format, Some(&entry.text()));
        });
        dialog.present(Some(&self.inner.window));
    }
}

impl Inner {
    fn reader(&self) -> Option<Rc<dyn Reader>> {
        self.current.borrow().as_ref().map(|c| c.reader.clone())
    }

    /// Đóng sách đang đọc và hiện lưới thư viện.
    fn show_library(&self) {
        self.marks_ui.close();
        self.flush_notes();
        self.session.set(self.session.get() + 1);
        self.save_library();
        let closed = self.current.borrow_mut().take();
        drop(closed);
        while let Some(child) = self.holder.first_child() {
            self.holder.remove(&child);
        }
        self.split.set_show_sidebar(false);
        for widget in [
            self.back_button.upcast_ref::<gtk::Widget>(),
            self.contents_button.upcast_ref(),
            self.bookmark_button.upcast_ref(),
            self.appearance_button.upcast_ref(),
            self.bottom.upcast_ref(),
        ] {
            widget.set_visible(false);
        }
        self.title.set_title("Readbok");
        self.title.set_subtitle("");
        let library = self.library.borrow();
        self.shelf
            .show(&library.recent(), |name| self.store.cover_path(name));
        self.stack.set_visible_child_name("library");
    }

    fn toggle_bookmark(&self, location: &Location, label: &str) {
        let Some(book) = self.current.borrow().as_ref().map(|c| c.path.clone()) else {
            return;
        };
        let marks = {
            let mut library = self.library.borrow_mut();
            let Some(opened_at) = library.find(&book).map(|b| b.opened_at) else {
                return;
            };
            let entry = library.open_entry(&book, opened_at);
            entry.toggle_bookmark(location, label);
            entry.bookmarks.clone()
        };
        self.sidebar.set_bookmarks(&marks);
        self.save_library();
    }

    fn relocated(self: &Rc<Self>, book: &Path, location: Location, fraction: f64, chapter: Option<String>) {
        {
            let mut current = self.current.borrow_mut();
            let Some(current) = current.as_mut().filter(|c| c.path == book) else {
                return;
            };
            let label = match (&location, chapter.as_deref()) {
                (Location::Pdf(page), _) => format!("Trang {}", page + 1),
                (Location::Epub(_), Some(chapter)) => format!("{chapter} · {:.0}%", fraction * 100.0),
                (Location::Epub(_), None) => format!("Vị trí {:.0}%", fraction * 100.0),
            };
            current.at = Some((location.clone(), label));
            current.chapter = chapter;
        }
        self.progress.set_value(fraction);
        self.percent.set_label(&format!("{:.0}%", fraction * 100.0));
        {
            let mut library = self.library.borrow_mut();
            let opened_at = library.find(book).map_or(0, |b| b.opened_at);
            let entry = library.open_entry(book, opened_at);
            entry.location = Some(location);
            entry.fraction = fraction;
        }
        if !self.save_pending.replace(true) {
            let inner = self.clone();
            glib::timeout_add_local_once(Duration::from_secs(1), move || {
                if inner.save_pending.get() {
                    inner.save_library();
                }
            });
        }
    }

    fn save_library(&self) {
        self.save_pending.set(false);
        if let Err(e) = self.store.save_library(&self.library.borrow()) {
            eprintln!("Không lưu được thư viện: {e}");
        }
    }

    /// Đọc file để lấy mã sách ở luồng phụ, rồi nạp ghi chú.
    fn load_notes(&self, path: &Path, session: u64) {
        let Some(weak) = self.this.borrow().clone() else { return };
        let path = path.to_path_buf();
        glib::spawn_future_local(async move {
            let id = gio::spawn_blocking(move || book_id(&path)).await;
            let Some(inner) = weak.upgrade().filter(|i| i.session.get() == session) else {
                return;
            };
            match id {
                Ok(Ok(id)) => {
                    let notes = inner.store.load_notes(&id);
                    if let Some(current) = inner.current.borrow_mut().as_mut() {
                        current.notes = Some((id, notes));
                    }
                    inner.show_notes(true);
                }
                _ => eprintln!("Không đọc được file để nạp ghi chú"),
            }
        });
    }

    /// Cập nhật thanh bên, và cả trang sách nếu hình vẽ thay đổi.
    fn show_notes(&self, redraw: bool) {
        let (notes, reader) = {
            let current = self.current.borrow();
            let Some(current) = current.as_ref() else { return };
            let Some((_, notes)) = &current.notes else { return };
            (notes.clone(), current.reader.clone())
        };
        self.sidebar.set_notes(&notes);
        if redraw {
            reader.set_highlights(&notes.items);
        }
    }

    fn edit_notes<T>(&self, edit: impl FnOnce(&mut Notes) -> T) -> Option<T> {
        let mut current = self.current.borrow_mut();
        let (_, notes) = current.as_mut()?.notes.as_mut()?;
        Some(edit(notes))
    }

    fn edit_mark(&self, id: u64, at: ScreenRect) {
        let item = self.edit_notes(|notes| notes.get(id).cloned()).flatten();
        if let Some(item) = item {
            self.marks_ui.editor(at, &item);
        }
    }

    fn mark_action(self: &Rc<Inner>, action: MarkAction) {
        match action {
            MarkAction::Create => {
                let taken = self.current.borrow_mut().as_mut().and_then(|c| {
                    let label = match (&c.at, &c.chapter) {
                        (Some((Location::Pdf(page), _)), _) => format!("Trang {}", page + 1),
                        (_, Some(chapter)) => chapter.clone(),
                        _ => "Không có chương".to_string(),
                    };
                    c.selected.take().map(|s| (s, label, c.reader.clone()))
                });
                let Some(((anchor, text, at), label, reader)) = taken else { return };
                let mark = self.settings.borrow().last_mark;
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                self.marks_ui.close();
                reader.clear_selection();
                if let Some(id) = self.edit_notes(|n| n.add(anchor, &text, mark, &label, now)) {
                    self.show_notes(true);
                    self.save_notes_now();
                    self.edit_mark(id, at);
                }
            }
            MarkAction::Copy(text) => self.window.clipboard().set_text(&text),
            MarkAction::SetMark(id, mark) => {
                self.edit_notes(|n| n.set_mark(id, mark));
                self.settings.borrow_mut().last_mark = mark;
                self.save_settings();
                self.show_notes(true);
                self.save_notes_now();
            }
            MarkAction::SetNote(id, note) => {
                self.edit_notes(|n| n.set_note(id, &note));
                // Gõ liên tục thì chỉ ghi đĩa sau nửa giây.
                if !self.notes_pending.replace(true) {
                    let inner = self.clone();
                    glib::timeout_add_local_once(Duration::from_millis(500), move || {
                        inner.flush_notes();
                    });
                }
            }
            MarkAction::Delete(id) => {
                self.marks_ui.close();
                self.edit_notes(|n| n.remove(id));
                self.show_notes(true);
                self.save_notes_now();
            }
            MarkAction::Closed => {
                if self.notes_pending.get() {
                    self.flush_notes();
                }
                if let Some(reader) = self.reader() {
                    reader.clear_selection();
                }
            }
        }
    }

    /// Ghi phần ghi chú đang chờ, nếu có.
    fn flush_notes(&self) {
        if self.notes_pending.get() {
            self.show_notes(false);
            self.save_notes_now();
        }
    }

    fn save_notes_now(&self) {
        self.notes_pending.set(false);
        let result = match self.current.borrow().as_ref().and_then(|c| c.notes.as_ref()) {
            Some((id, notes)) => self.store.save_notes(id, notes),
            None => return,
        };
        if let Err(e) = result {
            self.alert("Không lưu được ghi chú", &e.to_string());
        }
    }

    /// Tô cửa sổ theo theme hiện tại.
    fn paint(&self) {
        let theme = self.settings.borrow().appearance.theme;
        let colours = palette(&theme);
        adw::StyleManager::default().set_color_scheme(if colours.dark {
            adw::ColorScheme::ForceDark
        } else {
            adw::ColorScheme::ForceLight
        });
        self.colours.load_from_string(&theme_css(&colours));
    }

    fn appearance_changed(self: &Rc<Self>, a: &Appearance) {
        self.paint();
        if let Some(reader) = self.reader() {
            reader.apply(a);
        }
        if !self.settings_pending.replace(true) {
            let inner = self.clone();
            glib::timeout_add_local_once(Duration::from_millis(500), move || {
                if inner.settings_pending.get() {
                    inner.save_settings();
                }
            });
        }
    }

    fn save_settings(&self) {
        self.settings_pending.set(false);
        if let Err(e) = self.store.save_settings(&self.settings.borrow()) {
            eprintln!("Không lưu được cài đặt: {e}");
        }
    }

    fn show_error(&self, error: &OpenError) {
        self.alert("Không mở được sách", &error.message());
    }

    fn alert(&self, heading: &str, body: &str) {
        let dialog = adw::AlertDialog::new(Some(heading), Some(body));
        dialog.add_response("ok", "Đóng");
        dialog.present(Some(&self.window));
    }
}
