//! Cửa sổ chính: mở file, điều khiển trình đọc, nhớ vị trí đọc.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::external::{CATALOGS, lookup_url};
use crate::translate::source_language;
use crate::nav::{History, bars_visible};
use crate::notes::{Highlight, Anchor, Notes, book_id, citation, export_json, parse_export, to_markdown};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4 as gtk;
use libadwaita as adw;

use crate::reader::epub::EpubReader;
use crate::reader::pdf::PdfReader;
use crate::reader::{Format, Location, OpenError, Reader, ReaderEvent, ScreenRect, inspect};
use crate::sync::{Marked, Place, Shared, exchange};
use crate::store::{Damaged, Library, NoteKeeper, Settings, Store};
use crate::theme::{Appearance, palette};
use crate::ui::appearance::{AppearancePanel, theme_css};
use crate::ui::library::LibraryView;
use crate::ui::selection::{MarkAction, MarkUi};
use crate::ui::sidebar::{Sidebar, Transfer};

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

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
    history: History,
    /// Thông tin để hiện trong hộp "Thông tin sách".
    info: Vec<(String, String)>,
    /// Sách này đánh dấu được (EPUB bố cục cố định thì không).
    can_mark: bool,
    format: Format,
    /// Lúc đổi chỗ đọc của máy này, ghi lại trước khi mở sách.
    seen_at: u64,
    /// Trang sách đã báo vị trí lần đầu.
    opened: bool,
    /// Chỗ đọc của máy khác, đợi sách mở xong thì nhảy tới.
    jump: Option<Location>,
}

struct Inner {
    window: adw::ApplicationWindow,
    toolbar: adw::ToolbarView,
    header: adw::HeaderBar,
    search_button: gtk::Button,
    catalog_button: gtk::MenuButton,
    sync_button: gtk::MenuButton,
    /// Đang hiện hộp "không đồng bộ được", đừng chồng thêm.
    sync_alert: Cell<bool>,
    info_button: gtk::Button,
    return_button: gtk::Button,
    detail: gtk::Label,
    /// Chỗ con trỏ lần cuối (theo chiều dọc), để tự ẩn thanh.
    pointer_y: Cell<Option<f64>>,
    note_keeper: RefCell<NoteKeeper>,
    /// Đang hiện hộp "không lưu được", đừng chồng thêm.
    save_alert: Cell<bool>,
    last_slide: Cell<Option<Instant>>,
    title: adw::WindowTitle,
    stack: gtk::Stack,
    holder: gtk::Box,
    split: adw::OverlaySplitView,
    sidebar: Sidebar,
    shelf: LibraryView,
    back_button: gtk::Button,
    contents_button: gtk::ToggleButton,
    bookmark_button: gtk::ToggleButton,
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
    toasts: adw::ToastOverlay,
    /// Nút "Hoàn tác" gắn với sách đang đọc: đóng sách thì bỏ.
    book_toasts: RefCell<Vec<adw::Toast>>,
    /// Tự trỏ tới mình, cho việc chạy nền.
    this: RefCell<Option<std::rc::Weak<Inner>>>,
}

#[derive(Clone)]
pub struct ReaderWindow {
    inner: Rc<Inner>,
}

impl ReaderWindow {
    pub fn new(app: &adw::Application, store: Rc<Store>) -> ReaderWindow {
        let title = adw::WindowTitle::new("Ridbuk", "");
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
        let bookmark_button = gtk::ToggleButton::builder().icon_name("user-bookmarks-symbolic").build();
        bookmark_button.set_tooltip_text(Some("Đánh dấu trang này"));
        bookmark_button.add_css_class("bookmark");
        bookmark_button.set_visible(false);
        header.pack_end(&bookmark_button);
        let search_button = gtk::Button::from_icon_name("system-search-symbolic");
        search_button.set_tooltip_text(Some("Tìm trong sách (Ctrl+F)"));
        search_button.set_visible(false);
        header.pack_end(&search_button);
        let info_button = gtk::Button::from_icon_name("help-about-symbolic");
        info_button.set_tooltip_text(Some("Thông tin sách"));
        info_button.set_visible(false);
        header.pack_end(&info_button);

        let catalogs = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let catalog_menu = gtk::Popover::builder().child(&catalogs).build();
        let catalog_button = gtk::MenuButton::builder()
            .label("Tải sách")
            .tooltip_text("Mở trang sách miễn phí trong trình duyệt")
            .popover(&catalog_menu)
            .build();
        header.pack_start(&catalog_button);

        let sync_choices = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let sync_menu = gtk::Popover::builder().child(&sync_choices).build();
        let sync_button = gtk::MenuButton::builder()
            .label("Đồng bộ")
            .tooltip_text("Đồng bộ ghi chú và chỗ đang đọc qua một thư mục")
            .popover(&sync_menu)
            .build();
        header.pack_start(&sync_button);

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
            {
                let back = back.clone();
                move || {
                    if let Some(inner) = back.get().and_then(std::rc::Weak::upgrade) {
                        inner.fill_shelf();
                    }
                }
            },
        );
        let go = back.clone();
        let delete = back.clone();
        let drop_note = back.clone();
        let search = back.clone();
        let hit = back.clone();
        let sidebar = Sidebar::new(
            move |to| {
                if let Some(inner) = go.get().and_then(std::rc::Weak::upgrade) {
                    inner.leave_place();
                    if let Some(reader) = inner.reader() {
                        reader.go_to(&to);
                    }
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
            move |query| {
                if let Some(reader) = search.get().and_then(std::rc::Weak::upgrade).and_then(|i| i.reader()) {
                    reader.search(&query);
                }
            },
            move |anchor| {
                if let Some(inner) = hit.get().and_then(std::rc::Weak::upgrade) {
                    inner.leave_place();
                    if let Some(reader) = inner.reader() {
                        reader.show_hit(&anchor);
                    }
                }
            },
        );

        let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let split = adw::OverlaySplitView::builder()
            .sidebar(sidebar.widget())
            .content(&holder)
            .max_sidebar_width(340.0)
            // Nằm cạnh trang: chỉ đóng bằng nút, bấm ra ngoài không đóng.
            .collapsed(false)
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
        let return_button = gtk::Button::from_icon_name("edit-undo-symbolic");
        return_button.set_tooltip_text(Some("Quay lại chỗ vừa đọc"));
        return_button.set_visible(false);
        let detail = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        detail.add_css_class("caption");
        detail.add_css_class("dim-label");
        let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        for widget in [
            prev.upcast_ref::<gtk::Widget>(),
            return_button.upcast_ref(),
            progress.upcast_ref(),
            percent.upcast_ref(),
            next.upcast_ref(),
        ] {
            bottom.append(widget);
        }
        bottom.set_margin_start(6);
        bottom.set_margin_end(6);
        bottom.set_visible(false);
        let footer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        footer.add_css_class("bottom-bar");
        footer.append(&bottom);
        footer.append(&detail);

        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&stack));
        toolbar.add_bottom_bar(&footer);
        // Bọc cả cửa sổ: thanh dưới nổi đè lên trang, thông báo phải nằm trên nó.
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&toolbar));

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Ridbuk")
            .default_width(1000)
            .default_height(720)
            .content(&toasts)
            .build();
        window.add_css_class("ridbuk");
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
            toolbar,
            header,
            search_button,
            catalog_button,
            sync_button,
            sync_alert: Cell::new(false),
            info_button,
            return_button,
            detail,
            pointer_y: Cell::new(None),
            note_keeper: RefCell::default(),
            save_alert: Cell::new(false),
            last_slide: Cell::new(None),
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
            toasts,
            book_toasts: RefCell::default(),
            this: RefCell::default(),
        });
        inner.this.replace(Some(Rc::downgrade(&inner)));
        for (name, url) in CATALOGS {
            let button = gtk::Button::with_label(name);
            button.add_css_class("flat");
            let (window, menu) = (inner.window.clone(), catalog_menu.downgrade());
            button.connect_clicked(move |_| {
                if let Some(menu) = menu.upgrade() {
                    menu.popdown();
                }
                open_in_browser(&window, url);
            });
            catalogs.append(&button);
        }
        let _ = back.set(Rc::downgrade(&inner));
        inner.build_sync_menu(&sync_choices);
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
            // Nút bật tắt tự đổi khi bấm: đặt lại theo đúng thư viện.
            inner.update_bookmark_button();
        });

        let weak = Rc::downgrade(inner);
        inner.search_button.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.start_search();
            }
        });
        let weak = Rc::downgrade(inner);
        inner.info_button.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.show_info();
            }
        });
        let weak = Rc::downgrade(inner);
        inner.return_button.connect_clicked(move |_| {
            let Some(inner) = weak.upgrade() else { return };
            let back = inner.current.borrow_mut().as_mut().and_then(|c| {
                let to = c.history.pop()?;
                Some((c.reader.clone(), to, c.history.is_empty()))
            });
            if let Some((reader, to, empty)) = back {
                inner.return_button.set_visible(!empty);
                reader.go_to(&to);
            }
        });
        let weak = Rc::downgrade(inner);
        inner.split.connect_show_sidebar_notify(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.update_bars();
            }
        });
        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(inner);
        motion.connect_motion(move |_, _, y| {
            if let Some(inner) = weak.upgrade() {
                inner.pointer_y.set(Some(y));
                inner.update_bars();
            }
        });
        inner.window.add_controller(motion);

        // Màn hình cảm ứng không có con trỏ để rê: chạm giữa trang để hiện hoặc ẩn thanh.
        let tap = gtk::GestureClick::new();
        tap.set_touch_only(true);
        tap.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(inner);
        tap.connect_released(move |_, _, _, y| {
            let Some(inner) = weak.upgrade() else { return };
            if y < 60.0 || y > f64::from(inner.window.height()) - 60.0 {
                return;
            }
            let hidden = !inner.toolbar.reveals_bottom_bars();
            inner.pointer_y.set(hidden.then_some(0.0));
            inner.update_bars();
        });
        inner.window.add_controller(tap);

        let weak = Rc::downgrade(inner);
        inner.sidebar.connect_transfer(move |what| {
            if let Some(inner) = weak.upgrade() {
                inner.transfer(what);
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
            if let Some(inner) = weak.upgrade() {
                // Một lần kéo phát rất nhiều tín hiệu: chỉ nhớ chỗ trước khi bắt đầu kéo.
                let now = Instant::now();
                let dragging = inner
                    .last_slide
                    .replace(Some(now))
                    .is_some_and(|t| now.duration_since(t) < Duration::from_millis(1500));
                if !dragging {
                    inner.leave_place();
                }
                if let Some(reader) = inner.reader() {
                    reader.go_to_fraction(value);
                }
            }
            glib::Propagation::Proceed
        });

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(inner);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(inner) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            // Đang có hộp thoại hay bảng "Aa" thì không giành phím.
            if key == gdk::Key::f
                && state.contains(gdk::ModifierType::CONTROL_MASK)
                && inner.reader().is_some()
                && inner.window.visible_dialog().is_none()
            {
                inner.start_search();
                return glib::Propagation::Stop;
            }
            if state.contains(gdk::ModifierType::CONTROL_MASK)
                && inner.window.visible_dialog().is_none()
            {
                let step = match key {
                    gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add => Some(1),
                    gdk::Key::minus | gdk::Key::KP_Subtract => Some(-1),
                    gdk::Key::_0 | gdk::Key::KP_0 => Some(0),
                    _ => None,
                };
                if let Some(step) = step
                    && inner.reader().is_some()
                {
                    inner.zoom(step);
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::p && inner.reader().is_some() {
                    inner.print(false);
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::f && inner.reader().is_none() {
                    inner.shelf.focus_search();
                    return glib::Propagation::Stop;
                }
            }
            // Đang gõ trong một ô chữ thì phím mũi tên thuộc về ô đó.
            let typing = gtk::prelude::GtkWindowExt::focus(&inner.window)
                .is_some_and(|w| w.is::<gtk::Text>() || w.is::<gtk::TextView>());
            if typing {
                return glib::Propagation::Proceed;
            }
            let panel_open = inner.appearance_button.popover().is_some_and(|p| p.is_visible());
            if panel_open || inner.marks_ui.is_open() || inner.window.visible_dialog().is_some() {
                return glib::Propagation::Proceed;
            }
            let focus = gtk::prelude::GtkWindowExt::focus(&inner.window);
            if matches!(key, gdk::Key::Tab | gdk::Key::ISO_Left_Tab)
                && inner.reader().is_some()
                && focus.as_ref().is_none_or(|w| w == &inner.holder || w.is_ancestor(&inner.holder))
            {
                inner.focus_toolbar();
                return glib::Propagation::Stop;
            }
            if key == gdk::Key::Escape && inner.keyboard_in_bars() {
                gtk::prelude::GtkWindowExt::set_focus(&inner.window, gtk::Widget::NONE);
                inner.pointer_y.set(None);
                inner.update_bars();
                return glib::Propagation::Stop;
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

        // Tiêu điểm bàn phím rời thanh công cụ thì thanh lại được ẩn.
        let later = |weak: std::rc::Weak<Inner>| {
            move |_: &adw::ApplicationWindow| {
                let weak = weak.clone();
                glib::idle_add_local_once(move || {
                    if let Some(inner) = weak.upgrade() {
                        inner.update_bars();
                    }
                });
            }
        };
        gtk::prelude::GtkWindowExt::connect_focus_widget_notify(&inner.window, later(Rc::downgrade(inner)));
        gtk::prelude::GtkWindowExt::connect_focus_visible_notify(&inner.window, later(Rc::downgrade(inner)));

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
            keep.inner.sync_current(None);
            let owed = keep.inner.note_keeper.borrow_mut().retry(&keep.inner.store);
            if let Err(e) = owed {
                keep.inner.save_settings();
                keep.inner.confirm_close(&e);
                return glib::Propagation::Stop;
            }
            keep.inner.save_settings();
            glib::Propagation::Proceed
        });
    }

    fn choose_file(&self) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Sách (EPUB, PDF, MOBI, FB2, CBZ)"));
        for suffix in ["epub", "pdf", "mobi", "azw", "azw3", "fb2", "fbz", "fb2.zip", "cbz"] {
            filter.add_suffix(suffix);
        }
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
        let Some(entry) = self.inner.library.borrow_mut().take(path) else { return };
        self.inner.save_library();
        let toast = undo_toast(&format!("Đã gỡ \u{201c}{}\u{201d}", entry.title));
        let weak = Rc::downgrade(&self.inner);
        toast.connect_button_clicked(move |_| {
            let Some(inner) = weak.upgrade() else { return };
            inner.library.borrow_mut().restore(entry.clone());
            inner.save_library();
            if inner.current.borrow().is_none() {
                inner.fill_shelf();
                inner.stack.set_visible_child_name("library");
            }
        });
        self.inner.toasts.add_toast(toast);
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
        inner.dismiss_book_toasts();
        inner.flush_notes();
        inner.save_library();
        inner.sync_current(None);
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
        inner.sidebar.reset_search();
        inner.return_button.set_visible(false);
        inner.search_button.set_visible(true);
        inner.info_button.set_visible(true);
        inner.catalog_button.set_visible(false);
        inner.sync_button.set_visible(false);
        inner.detail.set_label("");
        inner.progress.clear_marks();
        inner.back_button.set_visible(true);
        inner.contents_button.set_visible(true);
        inner.bookmark_button.set_visible(true);
        inner.bookmark_button.set_active(false);
        inner.stack.set_visible_child_name("reading");
        inner.bottom.set_visible(true);
        inner.percent.set_label("");
        inner.progress.set_value(0.0);
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        inner.title.set_title(&name);
        inner.title.set_subtitle("");
        reader.open(path, start, password);
        inner.install_panel(format);
        inner.appearance_button.set_visible(true);
        let seen_at = inner.library.borrow().find(path).map_or(0, |b| b.moved_at);
        inner.current.replace(Some(Current {
            path: path.to_path_buf(),
            reader,
            at: None,
            chapter: None,
            notes: None,
            selected: None,
            history: History::default(),
            info: Vec::new(),
            can_mark: true,
            format,
            seen_at,
            opened: false,
            jump: None,
        }));
        inner.load_notes(path, session);
        // Cho người đọc thấy thanh công cụ một lúc rồi mới ẩn.
        inner.pointer_y.set(Some(0.0));
        inner.update_bars();
        let weak = Rc::downgrade(inner);
        glib::timeout_add_local_once(Duration::from_secs(3), move || {
            if let Some(inner) = weak.upgrade()
                && inner.session.get() == session
                && inner.pointer_y.get() == Some(0.0)
            {
                inner.pointer_y.set(None);
                inner.update_bars();
            }
        });
    }

    fn on_event(&self, book: &Path, format: Format, event: ReaderEvent) {
        let inner = &self.inner;
        match event {
            ReaderEvent::Ready { title, author, cover_png, toc, ticks, info, can_mark } => {
                // Quá nhiều vạch thì thanh tiến độ thành một dải đặc.
                if ticks.len() <= 100 {
                    for tick in ticks {
                        inner.progress.add_mark(tick, gtk::PositionType::Top, None);
                    }
                }
                if let Some(current) = inner.current.borrow_mut().as_mut() {
                    current.info = info;
                    current.can_mark = can_mark;
                }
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
            ReaderEvent::Relocated { location, fraction, chapter, detail } => {
                inner.detail.set_label(&detail);
                inner.relocated(book, location, fraction, chapter);
            }
            ReaderEvent::PasswordNeeded => self.ask_password(book, format),
            ReaderEvent::Selected { anchor, text, at } => {
                let can_mark = {
                    let mut current = inner.current.borrow_mut();
                    let Some(current) = current.as_mut() else { return };
                    current.selected = Some((anchor, text.clone(), at));
                    current.can_mark && current.notes.is_some()
                };
                inner.marks_ui.selection(at, &text, can_mark);
            }
            ReaderEvent::SelectionCleared => inner.marks_ui.close_selection(),
            ReaderEvent::SearchResults { query, hits, done } => {
                inner.sidebar.add_hits(&query, &hits, done);
            }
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
        self.sync_current(None);
        self.catalog_button.set_visible(true);
        self.sync_button.set_visible(true);
        self.marks_ui.close();
        self.dismiss_book_toasts();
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
            self.search_button.upcast_ref(),
            self.info_button.upcast_ref(),
            self.return_button.upcast_ref(),
        ] {
            widget.set_visible(false);
        }
        self.title.set_title("Ridbuk");
        self.title.set_subtitle("");
        self.detail.set_label("");
        self.update_bars();
        self.fill_shelf();
        self.stack.set_visible_child_name("library");
    }

    fn fill_shelf(&self) {
        let library = self.library.borrow();
        self.shelf
            .show(&library.search(&self.shelf.query()), |name| self.store.cover_path(name));
    }

    fn toggle_bookmark(&self, location: &Location, label: &str) {
        let Some(book) = self.current.borrow().as_ref().map(|c| c.path.clone()) else {
            return;
        };
        let (marks, removed) = {
            let mut library = self.library.borrow_mut();
            let Some(opened_at) = library.find(&book).map(|b| b.opened_at) else {
                return;
            };
            let entry = library.open_entry(&book, opened_at);
            let removed = entry.bookmarks.iter().find(|b| b.location == *location).cloned();
            entry.toggle_bookmark(location, label);
            entry.stamp_marks(unix_now());
            (entry.bookmarks.clone(), removed)
        };
        self.sidebar.set_bookmarks(&marks);
        self.update_bookmark_button();
        self.save_library();
        self.sync_current(None);
        if let Some(mark) = removed {
            self.offer_undo("Đã bỏ đánh dấu trang", move |inner| {
                let marked = inner
                    .library
                    .borrow()
                    .find(&book)
                    .is_some_and(|b| b.is_bookmarked(&mark.location));
                if !marked {
                    inner.toggle_bookmark(&mark.location, &mark.label);
                }
            });
        }
    }

    fn update_bookmark_button(&self) {
        let marked = self.current.borrow().as_ref().is_some_and(|c| {
            c.at.as_ref().is_some_and(|(at, _)| {
                self.library.borrow().find(&c.path).is_some_and(|b| b.is_bookmarked(at))
            })
        });
        self.bookmark_button.set_active(marked);
        self.bookmark_button.set_tooltip_text(Some(if marked {
            "Bỏ đánh dấu trang này"
        } else {
            "Đánh dấu trang này"
        }));
    }

    /// Thông báo có nút "Hoàn tác", chỉ có tác dụng khi vẫn đang đọc cuốn này.
    fn offer_undo(&self, title: &str, undo: impl Fn(&Rc<Inner>) + 'static) {
        let toast = undo_toast(title);
        let (weak, session) = (self.this.borrow().clone(), self.session.get());
        toast.connect_button_clicked(move |_| {
            let inner = weak.as_ref().and_then(std::rc::Weak::upgrade);
            if let Some(inner) = inner.filter(|i| i.session.get() == session) {
                undo(&inner);
            }
        });
        self.book_toasts.borrow_mut().push(toast.clone());
        self.toasts.add_toast(toast);
    }

    fn dismiss_book_toasts(&self) {
        for toast in self.book_toasts.take() {
            toast.dismiss();
        }
    }

    /// Đang đi lại trên thanh trên hoặc dưới bằng bàn phím.
    fn keyboard_in_bars(&self) -> bool {
        let inside = |w: gtk::Widget| w.is_ancestor(&self.header) || w.is_ancestor(&self.bottom);
        gtk::prelude::GtkWindowExt::gets_focus_visible(&self.window)
            && gtk::prelude::GtkWindowExt::focus(&self.window).is_some_and(inside)
    }

    /// Tab khi đang đọc: hiện thanh công cụ và đưa tiêu điểm vào nút đầu.
    fn focus_toolbar(&self) {
        self.toolbar.set_reveal_top_bars(true);
        self.toolbar.set_reveal_bottom_bars(true);
        self.back_button.grab_focus();
        gtk::prelude::GtkWindowExt::set_focus_visible(&self.window, true);
        self.update_bars();
    }

    fn relocated(self: &Rc<Self>, book: &Path, location: Location, fraction: f64, chapter: Option<String>) {
        let (first, jump) = {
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
            self.sidebar.set_current(&location, chapter.as_deref());
            current.chapter = chapter;
            let first = !std::mem::replace(&mut current.opened, true);
            (first, current.jump.take().map(|to| (current.reader.clone(), to)))
        };
        self.update_bookmark_button();
        self.progress.set_value(fraction);
        self.percent.set_label(&format!("{:.0}%", fraction * 100.0));
        // Sắp nhảy tới chỗ của máy khác thì chưa ghi chỗ cũ lại.
        if let Some((reader, to)) = jump {
            return reader.go_to(&to);
        }
        {
            let mut library = self.library.borrow_mut();
            let opened_at = library.find(book).map_or(0, |b| b.opened_at);
            let entry = library.open_entry(book, opened_at);
            // Lần báo đầu chỉ là chỗ mở lại, không phải người đọc vừa lật tới.
            if !first && entry.location.as_ref() != Some(&location) {
                entry.moved_at = unix_now();
            }
            entry.location = Some(location);
            entry.fraction = fraction;
        }
        if !self.save_pending.replace(true) {
            let inner = self.clone();
            glib::timeout_add_local_once(Duration::from_secs(1), move || {
                if inner.save_pending.get() {
                    inner.save_library();
                    inner.sync_current(None);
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

    /// Nhớ chỗ đang đọc trước khi nhảy đi.
    fn leave_place(&self) {
        let mut current = self.current.borrow_mut();
        let Some(current) = current.as_mut() else { return };
        if let Some((location, _)) = &current.at {
            current.history.push(location.clone());
            self.return_button.set_visible(true);
        }
    }

    /// Tên sách, tác giả và chỗ đang đọc.
    fn book_source(&self) -> Option<(String, Option<String>, String)> {
        let current = self.current.borrow();
        let current = current.as_ref()?;
        let library = self.library.borrow();
        let book = library.find(&current.path)?;
        let here = match (&current.at, &current.chapter) {
            (Some((Location::Pdf(page), _)), _) => format!("Trang {}", page + 1),
            (_, Some(chapter)) => chapter.clone(),
            _ => String::new(),
        };
        Some((book.title.clone(), book.author.clone(), here))
    }

    /// Ctrl +, -, 0.
    fn zoom(self: &Rc<Self>, step: i8) {
        let Some(format) = self.current.borrow().as_ref().map(|c| c.format) else { return };
        let next = self.settings.borrow().appearance.zoomed(format == Format::Pdf, step);
        self.settings.borrow_mut().appearance = next.clone();
        // Dựng lại bảng "Aa" để các nút trong đó khớp giá trị mới.
        self.install_panel(format);
        self.appearance_changed(&next);
    }

    fn install_panel(self: &Rc<Self>, format: Format) {
        let weak = Rc::downgrade(self);
        let panel = AppearancePanel::new(self.settings.clone(), format, move |a| {
            if let Some(inner) = weak.upgrade() {
                inner.appearance_changed(a);
            }
        });
        crate::ui::close_on_outside_press(&panel);
        self.appearance_button.set_popover(Some(&panel));
    }

    fn print(&self, whole: bool) {
        if let Some(reader) = self.reader() {
            reader.print(whole);
        }
    }

    fn transfer(self: &Rc<Self>, what: Transfer) {
        if matches!(what, Transfer::Import) {
            return self.import_notes();
        }
        // Ghi phần đang gõ dở trước khi xuất.
        self.flush_notes();
        let Some((title, author, _)) = self.book_source() else { return };
        let Some((id, notes)) = self.current.borrow().as_ref().and_then(|c| c.notes.clone()) else {
            return;
        };
        if matches!(what, Transfer::Pdf) {
            return self.export_pdf(&title, notes.items);
        }
        let (suffix, content) = match what {
            Transfer::Markdown => ("md", to_markdown(&title, author.as_deref(), &notes)),
            _ => ("json", export_json(&id, &notes)),
        };
        let safe = title.replace(['/', '\0'], "-");
        let dialog = gtk::FileDialog::builder()
            .title("Xuất ghi chú")
            .initial_name(format!("{safe} - ghi chú.{suffix}"))
            .build();
        let weak = Rc::downgrade(self);
        dialog.save(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let Some(path) = result.ok().and_then(|file| file.path()) else { return };
            if let Err(e) = std::fs::write(&path, content)
                && let Some(inner) = weak.upgrade()
            {
                inner.alert("Không xuất được ghi chú", &e.to_string());
            }
        });
    }

    fn export_pdf(self: &Rc<Self>, title: &str, marks: Vec<Highlight>) {
        if self.current.borrow().as_ref().is_none_or(|c| c.format != Format::Pdf) {
            return self.alert("Không làm được", "Chỉ sách PDF mới ghi được ghi chú vào file.");
        }
        let safe = title.replace(['/', '\0'], "-");
        let dialog = gtk::FileDialog::builder()
            .title("Lưu bản PDF kèm ghi chú")
            .initial_name(format!("{safe} - có ghi chú.pdf"))
            .build();
        let weak = Rc::downgrade(self);
        let session = self.session.get();
        dialog.save(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let Some(path) = result.ok().and_then(|file| file.path()) else { return };
            let Some(inner) = weak.upgrade().filter(|i| i.session.get() == session) else { return };
            let Some(reader) = inner.reader() else { return };
            if let Err(e) = reader.export_annotated(&marks, &path) {
                inner.alert("Không lưu được PDF", &e);
            }
        });
    }

    fn import_notes(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder().title("Nhập ghi chú").build();
        let weak = Rc::downgrade(self);
        let session = self.session.get();
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let Some(path) = result.ok().and_then(|file| file.path()) else { return };
            let Some(inner) = weak.upgrade().filter(|i| i.session.get() == session) else { return };
            // Giới hạn cỡ file, để chọn nhầm file lớn không làm treo app.
            let text = std::fs::metadata(&path)
                .ok()
                .filter(|file| file.len() <= 10 << 20)
                .and_then(|_| std::fs::read_to_string(&path).ok());
            let Some((book, items)) = text.as_deref().and_then(parse_export) else {
                return inner.alert("Không nhập được", "File này không phải bản xuất ghi chú của Ridbuk.");
            };
            let ours = inner.current.borrow().as_ref().and_then(|c| c.notes.as_ref()).map(|(id, _)| id.clone());
            let Some(ours) = ours else { return };
            if ours == book {
                return inner.add_imported(items);
            }
            let dialog = adw::AlertDialog::new(
                Some("Ghi chú của sách khác"),
                Some("File ghi chú này được xuất từ một file sách khác. Vị trí đánh dấu có thể sai."),
            );
            dialog.add_responses(&[("cancel", "Hủy"), ("import", "Vẫn nhập")]);
            dialog.set_close_response("cancel");
            let weak = Rc::downgrade(&inner);
            dialog.connect_response(Some("import"), move |_, _| {
                if let Some(inner) = weak.upgrade().filter(|i| i.session.get() == session) {
                    inner.add_imported(items.clone());
                }
            });
            dialog.present(Some(&inner.window));
        });
    }

    fn add_imported(&self, items: Vec<crate::notes::Highlight>) {
        let Some(added) = self.edit_notes(|notes| notes.merge(items)) else { return };
        self.show_notes(true);
        self.save_notes_now();
        self.alert("Nhập ghi chú", &format!("Đã thêm {added} đoạn."));
    }

    fn start_search(&self) {
        self.split.set_show_sidebar(true);
        self.sidebar.focus_search();
    }

    fn show_info(&self) {
        let Some((path, mut lines)) = self.current.borrow().as_ref().map(|c| {
            (c.path.clone(), c.info.clone())
        }) else {
            return;
        };
        if let Some(book) = self.library.borrow().find(&path) {
            lines.insert(0, ("Tên".to_string(), book.title.clone()));
            if let Some(author) = &book.author {
                lines.insert(1, ("Tác giả".to_string(), author.clone()));
            }
        }
        let format = path.extension().unwrap_or_default().to_string_lossy().to_uppercase();
        lines.push(("Định dạng".to_string(), format));
        if let Ok(file) = std::fs::metadata(&path) {
            let size = glib::format_size(file.len()).to_string();
            lines.push(("Dung lượng".to_string(), size));
        }
        lines.push(("Đường dẫn".to_string(), path.display().to_string()));
        // Nhãn và giá trị thành hai cột canh trái, dễ dò hơn một khối canh giữa.
        let table = gtk::Grid::builder().row_spacing(6).column_spacing(12).build();
        for (row, (name, value)) in (0..).zip(&lines) {
            let name = gtk::Label::builder().label(name.as_str()).xalign(0.0).yalign(0.0).build();
            name.add_css_class("dim-label");
            let value = gtk::Label::builder()
                .label(value.as_str())
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .max_width_chars(30)
                .hexpand(true)
                .build();
            table.attach(&name, 0, row, 1, 1);
            table.attach(&value, 1, row, 1, 1);
        }
        let dialog = adw::AlertDialog::new(Some("Thông tin sách"), None);
        dialog.set_extra_child(Some(&table));
        dialog.add_response("ok", "Đóng");
        let pdf = self.current.borrow().as_ref().is_some_and(|c| c.format == Format::Pdf);
        dialog.add_response("print", if pdf { "In…" } else { "In chương này…" });
        let weak = self.this.borrow().clone();
        if !pdf {
            dialog.add_response("print-all", "In cả cuốn…");
        }
        dialog.connect_response(None, move |_, response| {
            if response != "print" && response != "print-all" {
                return;
            }
            let whole = response == "print-all";
            let Some(inner) = weak.as_ref().and_then(std::rc::Weak::upgrade) else { return };
            // Đợi hộp này đóng rồi mới mở hộp in.
            glib::idle_add_local_once(move || inner.print(whole));
        });
        dialog.present(Some(&self.window));
    }

    /// Ẩn hoặc hiện thanh trên và dưới.
    fn update_bars(&self) {
        let reading = self.current.borrow().is_some();
        // Đang mở thanh bên thì giữ thanh công cụ cố định, kẻo đè lên trang lâu dài.
        let autohide = reading
            && !self.split.shows_sidebar()
            && self.settings.borrow().appearance.autohide;
        // Thanh nổi đè lên trang, để ẩn hiện không làm sách dàn trang lại.
        self.toolbar.set_extend_content_to_top_edge(autohide);
        self.toolbar.set_extend_content_to_bottom_edge(autohide);
        let pinned = !autohide
            || self.keyboard_in_bars()
            || self.marks_ui.is_open()
            || self.appearance_button.popover().is_some_and(|p| p.is_visible());
        let show = bars_visible(self.pointer_y.get(), f64::from(self.window.height()), pinned);
        self.toolbar.set_reveal_top_bars(show);
        self.toolbar.set_reveal_bottom_bars(show);
        // Thanh bên không được nằm dưới thanh đang đè lên.
        let margin = |bar_height: i32| if autohide { bar_height } else { 0 };
        let sidebar = self.sidebar.widget();
        sidebar.set_margin_top(margin(self.header.height()));
        sidebar.set_margin_bottom(margin(self.toolbar.bottom_bar_height()));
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
                    let loaded = inner.note_keeper.borrow().load(&inner.store, &id);
                    let (notes, warning) = match loaded {
                        Ok(notes) => (Some(notes), None),
                        Err(Damaged { backup: Some(backup) }) => (
                            Some(Notes::default()),
                            Some(format!("File ghi chú bị hỏng. Bản gốc được giữ ở:\n{}", backup.display())),
                        ),
                        // Không cất được bản gốc thì không cho ghi chú, kẻo đè mất.
                        Err(Damaged { backup: None }) => (
                            None,
                            Some("Không đọc được file ghi chú của sách này. Tạm thời không ghi chú được, để file cũ không bị ghi đè.".to_string()),
                        ),
                    };
                    if let Some(current) = inner.current.borrow_mut().as_mut() {
                        current.notes = notes.map(|notes| (id, notes));
                    }
                    inner.show_notes(true);
                    inner.sync_on_open();
                    if let Some(warning) = warning {
                        inner.alert("Ghi chú", &warning);
                    }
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
            MarkAction::Lookup(kind, text) => open_in_browser(&self.window, &lookup_url(kind, &text)),
            MarkAction::Translate(text) => {
                let found = self.current.borrow().as_ref().and_then(|c| {
                    let (.., at) = c.selected.as_ref()?;
                    let language = c.info.iter().find(|(name, _)| name == "Ngôn ngữ");
                    Some((*at, source_language(language.map(|(_, value)| value.as_str()))))
                });
                if let Some((at, from)) = found {
                    self.marks_ui.translation(at, &text, from);
                }
            }
            MarkAction::Copy(text) => self.window.clipboard().set_text(&text),
            MarkAction::Cite { text, label } => {
                let Some((title, author, here)) = self.book_source() else { return };
                let label = label.unwrap_or(here);
                let quote = citation(&text, author.as_deref(), &title, &label);
                self.window.clipboard().set_text(&quote);
            }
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
                let gone = self.edit_notes(|n| {
                    let item = n.get(id).cloned();
                    n.remove(id);
                    item
                });
                self.show_notes(true);
                self.save_notes_now();
                if let Some(item) = gone.flatten() {
                    self.offer_undo("Đã xóa đánh dấu", move |inner| {
                        if inner.edit_notes(|n| n.restore(item.clone())).is_some() {
                            inner.show_notes(true);
                            inner.save_notes_now();
                        }
                    });
                }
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
            Some((id, notes)) => self.note_keeper.borrow_mut().save(&self.store, id, notes),
            None => return,
        };
        // Bản lỗi được `note_keeper` giữ lại, sẽ ghi lại ở lần lưu sau hoặc khi đóng.
        match result {
            Ok(()) => {
                let _ = self.note_keeper.borrow_mut().retry(&self.store);
                self.sync_current(None);
            }
            Err(e) if !self.save_alert.replace(true) => {
                let dialog = adw::AlertDialog::new(
                    Some("Không lưu được ghi chú"),
                    Some(&format!("{e}\nGhi chú vẫn được giữ và sẽ thử lưu lại.")),
                );
                dialog.add_response("ok", "Đóng");
                let weak = self.this.borrow().clone();
                dialog.connect_response(None, move |_, _| {
                    if let Some(inner) = weak.as_ref().and_then(std::rc::Weak::upgrade) {
                        inner.save_alert.set(false);
                    }
                });
                dialog.present(Some(&self.window));
            }
            Err(e) => eprintln!("Không lưu được ghi chú: {e}"),
        }
    }

    /// Đóng cửa sổ khi còn ghi chú chưa lưu được: hỏi trước.
    fn confirm_close(&self, error: &std::io::Error) {
        let dialog = adw::AlertDialog::new(
            Some("Ghi chú chưa lưu được"),
            Some(&format!("{error}\nĐóng bây giờ sẽ mất phần chưa lưu.")),
        );
        dialog.add_responses(&[("stay", "Ở lại"), ("quit", "Đóng, bỏ ghi chú")]);
        dialog.set_close_response("stay");
        dialog.set_response_appearance("quit", adw::ResponseAppearance::Destructive);
        let window = self.window.clone();
        dialog.connect_response(Some("quit"), move |_, _| window.destroy());
        dialog.present(Some(&self.window));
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
        self.update_bars();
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

    fn build_sync_menu(self: &Rc<Self>, content: &gtk::Box) {
        let status = gtk::Label::builder().xalign(0.0).wrap(true).max_width_chars(34).build();
        let choose = gtk::Button::with_label("Chọn thư mục…");
        let off = gtk::Button::with_label("Tắt đồng bộ");
        content.append(&status);
        content.append(&choose);
        content.append(&off);
        let weak = Rc::downgrade(self);
        let (label, stop) = (status.clone(), off.clone());
        let refresh: Rc<dyn Fn()> = Rc::new(move || {
            let dir = weak.upgrade().and_then(|i| i.settings.borrow().sync_dir.clone());
            label.set_label(&match &dir {
                Some(dir) => format!("Đang đồng bộ qua:\n{}", dir.display()),
                None => "Chọn một thư mục có ở cả hai máy (Drive, Syncthing, USB…). Ghi chú, chỗ đang đọc và đánh dấu trang được gộp qua đó.".to_string(),
            });
            stop.set_visible(dir.is_some());
        });
        refresh();
        let weak = Rc::downgrade(self);
        let again = refresh.clone();
        off.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.settings.borrow_mut().sync_dir = None;
                inner.save_settings();
                again();
            }
        });
        let weak = Rc::downgrade(self);
        choose.connect_clicked(move |_| {
            let Some(inner) = weak.upgrade() else { return };
            inner.sync_button.popdown();
            let dialog = gtk::FileDialog::builder().title("Thư mục đồng bộ").build();
            let (weak, again) = (Rc::downgrade(&inner), refresh.clone());
            dialog.select_folder(Some(&inner.window), gio::Cancellable::NONE, move |result| {
                let Some(path) = result.ok().and_then(|file| file.path()) else { return };
                if let Some(inner) = weak.upgrade() {
                    inner.settings.borrow_mut().sync_dir = Some(path);
                    inner.save_settings();
                    again();
                }
            });
        });
    }

    /// Vừa mở sách: lấy phần của máy khác, và tới chỗ họ đọc nếu mới hơn.
    fn sync_on_open(&self) {
        let Some(seen_at) = self.current.borrow().as_ref().map(|c| c.seen_at) else { return };
        let Some(place) = self.sync_current(Some(seen_at)).filter(|p| p.at > seen_at) else { return };
        let jump = {
            let mut current = self.current.borrow_mut();
            let Some(current) = current.as_mut() else { return };
            let here = current.at.as_ref().map(|(location, _)| location);
            if here == Some(&place.location) {
                return;
            }
            if current.opened {
                Some(current.reader.clone())
            } else {
                current.jump = Some(place.location.clone());
                None
            }
        };
        if let Some(reader) = jump {
            reader.go_to(&place.location);
        }
    }

    /// Gộp sách đang mở với thư mục đồng bộ, trả chỗ đọc mới nhất. `at` đè thời điểm
    /// của chỗ đọc máy này (lúc mới mở, sách chưa được lật).
    fn sync_current(&self, at: Option<u64>) -> Option<Place> {
        let dir = self.settings.borrow().sync_dir.clone()?;
        let (path, id, notes) = self.current.borrow().as_ref().and_then(|c| {
            let (id, notes) = c.notes.clone()?;
            Some((c.path.clone(), id, notes))
        })?;
        let entry = self.library.borrow().find(&path).cloned().unwrap_or_default();
        let place = entry.location.clone().map(|location| Place {
            location,
            fraction: entry.fraction,
            at: at.unwrap_or(entry.moved_at),
        });
        let mine = Shared {
            notes: notes.clone(),
            place: place.filter(|p| p.at > 0),
            bookmarks: (entry.marked_at > 0)
                .then(|| Marked { items: entry.bookmarks.clone(), at: entry.marked_at }),
        };
        let merged = match exchange(&dir, &id, mine) {
            Ok(merged) => merged,
            Err(e) => {
                if !self.sync_alert.replace(true) {
                    self.alert("Không đồng bộ được", &format!("{}\n{e}", dir.display()));
                }
                return None;
            }
        };
        self.sync_alert.set(false);
        if merged.notes != notes {
            if let Some((_, mine)) = self.current.borrow_mut().as_mut().and_then(|c| c.notes.as_mut()) {
                *mine = merged.notes.clone();
            }
            if let Err(e) = self.note_keeper.borrow_mut().save(&self.store, &id, &merged.notes) {
                eprintln!("Không lưu được ghi chú đã đồng bộ: {e}");
            }
            self.show_notes(true);
        }
        if let Some(theirs) = merged.bookmarks.filter(|m| m.at > entry.marked_at) {
            {
                let mut library = self.library.borrow_mut();
                let entry = library.open_entry(&path, entry.opened_at);
                entry.bookmarks = theirs.items.clone();
                entry.marked_at = theirs.at;
            }
            self.sidebar.set_bookmarks(&theirs.items);
            self.update_bookmark_button();
            self.save_library();
        }
        merged.place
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

fn undo_toast(title: &str) -> adw::Toast {
    let toast = adw::Toast::new(title);
    // Tên sách có thể chứa `&` hay `<`.
    toast.set_use_markup(false);
    toast.set_button_label(Some("Hoàn tác"));
    toast.set_timeout(8);
    toast
}

fn open_in_browser(window: &adw::ApplicationWindow, url: &str) {
    gtk::UriLauncher::new(url).launch(Some(window), gio::Cancellable::NONE, |result| {
        if let Err(e) = result {
            eprintln!("Không mở được trình duyệt: {e}");
        }
    });
}
