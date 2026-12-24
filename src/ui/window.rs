//! Cửa sổ chính: mở file, điều khiển trình đọc, nhớ vị trí đọc.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4 as gtk;
use libadwaita as adw;

use crate::reader::epub::EpubReader;
use crate::reader::pdf::PdfReader;
use crate::reader::{Format, Location, OpenError, Reader, ReaderEvent, inspect};
use crate::store::{Library, Settings, Store};
use crate::theme::{Appearance, palette};
use crate::ui::appearance::{AppearancePanel, theme_css};

struct Current {
    path: PathBuf,
    reader: Rc<dyn Reader>,
}

struct Inner {
    window: adw::ApplicationWindow,
    title: adw::WindowTitle,
    stack: gtk::Stack,
    holder: gtk::Box,
    bottom: gtk::Box,
    progress: gtk::Scale,
    percent: gtk::Label,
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
}

#[derive(Clone)]
pub struct ReaderWindow {
    inner: Rc<Inner>,
}

impl ReaderWindow {
    pub fn new(app: &adw::Application, store: Rc<Store>) -> ReaderWindow {
        let title = adw::WindowTitle::new("Readbok", "");
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        let open_button = gtk::Button::with_label("Mở sách");
        header.pack_start(&open_button);
        let appearance_button = gtk::MenuButton::builder()
            .label("Aa")
            .tooltip_text("Màu giấy và kiểu chữ")
            .visible(false)
            .build();
        header.pack_end(&appearance_button);

        let empty = adw::StatusPage::builder()
            .icon_name("accessories-dictionary-symbolic")
            .title("Chưa mở cuốn nào")
            .description("Bấm \"Mở sách\" hoặc kéo file EPUB, PDF vào đây.")
            .build();
        let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let stack = gtk::Stack::new();
        stack.add_named(&empty, Some("empty"));
        stack.add_named(&holder, Some("reading"));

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

        let library = store.load_library();
        let settings = store.load_settings();
        let inner = Rc::new(Inner {
            window,
            title,
            stack,
            holder,
            bottom,
            progress,
            percent,
            store,
            library: RefCell::new(library),
            settings: Rc::new(RefCell::new(settings)),
            appearance_button,
            colours,
            settings_pending: Cell::new(false),
            current: RefCell::new(None),
            session: Cell::new(0),
            save_pending: Cell::new(false),
        });
        let this = ReaderWindow { inner };
        this.connect(&open_button, &prev, &next);
        this.inner.paint();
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
            if panel_open || inner.window.visible_dialog().is_some() {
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
        inner.current.replace(Some(Current { path: path.to_path_buf(), reader }));
    }

    fn on_event(&self, book: &Path, format: Format, event: ReaderEvent) {
        let inner = &self.inner;
        match event {
            ReaderEvent::Ready { title, author, cover_png, .. } => {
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
            ReaderEvent::Relocated { location, fraction, .. } => {
                inner.relocated(book, location, fraction);
            }
            ReaderEvent::PasswordNeeded => self.ask_password(book, format),
            ReaderEvent::Failed(e) => inner.show_error(&e),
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

    fn relocated(self: &Rc<Self>, book: &Path, location: Location, fraction: f64) {
        if self.current.borrow().as_ref().is_none_or(|c| c.path != book) {
            return;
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
