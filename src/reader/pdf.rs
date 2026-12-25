//! Trình đọc PDF: một widget vẽ trang, và một luồng riêng dựng trang bằng Poppler.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;

use gtk4 as gtk;
use gtk::glib;
use gtk::prelude::*;

use crate::reader::pdf_core::{
    PageImage, PdfDoc, PdfError, clamp_page, export_annotated, page_fraction,
};
use crate::notes::{Anchor, Highlight, Mark, PdfRect};
use crate::reader::pdf_marks::{bounds, draw, hit_test};
use crate::reader::wheel::Wheel;
use crate::reader::{Hit, Location, MAX_HITS, OpenError, Reader, ReaderEvent, ScreenRect, TocEntry};
use crate::theme::Rgb;
use crate::theme::{Appearance, Palette, PdfZoom, palette};

/// Khung nhìn tính bằng pixel logic, và hệ số HiDPI.
#[derive(Clone, Copy, PartialEq, Default)]
struct View {
    width: i32,
    height: i32,
    scale: i32,
}

#[derive(Clone, Copy)]
struct Look {
    zoom: PdfZoom,
    recolor: Option<Palette>,
}

enum Request {
    Open {
        session: u64,
        path: PathBuf,
        password: Option<String>,
    },
    Render {
        generation: u64,
        page: u32,
        view: View,
        look: Look,
    },
    Select {
        drag: u64,
        page: u32,
        from: (f64, f64),
        to: (f64, f64),
        /// Đã thả chuột.
        done: bool,
    },
    /// Tìm một đợt trang, bắt đầu từ `from`.
    Search {
        id: u64,
        query: String,
        from: u32,
        found: usize,
    },
}

struct Opened {
    pages: u32,
    title: Option<String>,
    author: Option<String>,
    cover_png: Option<Vec<u8>>,
    toc: Vec<TocEntry>,
    info: Vec<(String, String)>,
}

enum Response {
    Opened {
        session: u64,
        result: Result<Opened, PdfError>,
    },
    Page {
        generation: u64,
        page: u32,
        result: Result<PageImage, OpenError>,
    },
    Selection {
        drag: u64,
        page: u32,
        found: Option<(String, Vec<PdfRect>)>,
        done: bool,
    },
    Search {
        id: u64,
        query: String,
        hits: Vec<Hit>,
        /// Trang tìm tiếp, và số đã thấy.
        next: Option<(u32, usize)>,
    },
}

/// Số trang tìm trong một đợt.
const SEARCH_BATCH: u32 = 10;

/// Vòng lặp của luồng dựng trang. Luồng này sở hữu `PdfDoc` và tự kết thúc
/// khi trình đọc bị hủy (kênh yêu cầu đóng).
fn worker(
    requests: mpsc::Receiver<Request>,
    responses: async_channel::Sender<Response>,
    generation_now: Arc<AtomicU64>,
    drag_now: Arc<AtomicU64>,
    search_now: Arc<AtomicU64>,
) {
    let mut doc: Option<PdfDoc> = None;
    for request in requests {
        let response = match request {
            Request::Open { session, path, password } => {
                let result = PdfDoc::open(&path, password.as_deref()).map(|opened| {
                    let info = Opened {
                        pages: opened.pages(),
                        title: opened.title(),
                        author: opened.author(),
                        cover_png: cover(&opened),
                        toc: opened.toc(),
                        info: opened.info(),
                    };
                    doc = Some(opened);
                    info
                });
                Response::Opened { session, result }
            }
            Request::Render { generation, page, view, look } => {
                // Yêu cầu cũ (đã đổi cỡ, theme hoặc sách) thì bỏ, khỏi dựng phí.
                if generation != generation_now.load(Ordering::Relaxed) {
                    continue;
                }
                let Some(doc) = &doc else { continue };
                let result = doc.render_or_placeholder(
                    page,
                    view.width * view.scale,
                    view.height * view.scale,
                    look.zoom,
                    look.recolor.as_ref(),
                );
                Response::Page { generation, page, result }
            }
            Request::Select { drag, page, from, to, done } => {
                // Đang kéo thì chỉ vị trí mới nhất có ý nghĩa.
                if !done && drag != drag_now.load(Ordering::Relaxed) {
                    continue;
                }
                let Some(doc) = &doc else { continue };
                Response::Selection { drag, page, found: doc.select(page, from, to), done }
            }
            Request::Search { id, query, from, found } => {
                if id != search_now.load(Ordering::Relaxed) {
                    continue;
                }
                let Some(doc) = &doc else {
                    // File không mở được: vẫn báo xong.
                    let done = Response::Search { id, query, hits: Vec::new(), next: None };
                    if responses.send_blocking(done).is_err() {
                        break;
                    }
                    continue;
                };
                // Mỗi đợt vài trang, để lật trang không phải đợi tìm hết sách.
                let end = from.saturating_add(SEARCH_BATCH).min(doc.pages());
                let hits: Vec<Hit> = (from..end)
                    .flat_map(|page| {
                        doc.find(page, &query).into_iter().map(move |(excerpt, rects)| Hit {
                            anchor: Anchor::Pdf { page, rects },
                            excerpt,
                            label: format!("Trang {}", page + 1),
                        })
                    })
                    .take(MAX_HITS.saturating_sub(found))
                    .collect();
                let found = found + hits.len();
                let next = (end < doc.pages() && found < MAX_HITS).then_some((end, found));
                Response::Search { id, query, hits, next }
            }
        };
        if responses.send_blocking(response).is_err() {
            break;
        }
    }
}

/// Bìa là trang 1 thu nhỏ.
fn cover(doc: &PdfDoc) -> Option<Vec<u8>> {
    let image = doc.render(0, 240, 320, PdfZoom::FitPage, None).ok()?;
    let mut png = Vec::new();
    surface(image)?.write_to_png(&mut png).ok()?;
    Some(png)
}

fn surface(image: PageImage) -> Option<cairo::ImageSurface> {
    cairo::ImageSurface::create_for_data(
        image.data,
        cairo::Format::ARgb32,
        image.width,
        image.height,
        image.stride,
    )
    .ok()
}

type Handler = Rc<dyn Fn(ReaderEvent)>;

/// Kéo ít hơn chừng này pixel thì coi là bấm.
const CLICK_SLOP: f64 = 4.0;

struct Inner {
    root: gtk::Overlay,
    scrolled: gtk::ScrolledWindow,
    canvas: gtk::DrawingArea,
    requests: mpsc::Sender<Request>,
    generation: Arc<AtomicU64>,
    session: Cell<u64>,
    handler: RefCell<Option<Handler>>,
    view: Cell<View>,
    look: Cell<Look>,
    pages: Cell<u32>,
    page: Cell<u32>,
    start: Cell<u32>,
    /// Ảnh trang và số pixel trên một điểm PDF.
    cache: RefCell<HashMap<u32, (cairo::ImageSurface, f64)>>,
    shown: RefCell<Option<cairo::ImageSurface>>,
    /// Số pixel logic của khung vẽ trên một điểm PDF.
    zoom: Cell<f64>,
    marks: RefCell<Vec<Highlight>>,
    /// Vùng đang bôi đen.
    selection: RefCell<Vec<PdfRect>>,
    /// Đánh số các lần kéo chuột, để bỏ kết quả cũ.
    drag: Arc<AtomicU64>,
    search: Arc<AtomicU64>,
    /// Trang và độ cao cần cuộn tới khi ảnh trang đó đã về.
    scroll_to: Cell<Option<(u32, f64)>>,
    /// File đang mở và mật khẩu, để mở lại khi in.
    file: RefCell<Option<(PathBuf, Option<String>)>>,
}

pub struct PdfReader {
    inner: Rc<Inner>,
}

impl PdfReader {
    pub fn new() -> PdfReader {
        let canvas = gtk::DrawingArea::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Start)
            .build();
        let scrolled = gtk::ScrolledWindow::builder()
            .child(&canvas)
            .hexpand(true)
            .vexpand(true)
            .focusable(true)
            .build();
        // Lớp phủ trong suốt chỉ để biết kích thước khung nhìn.
        let probe = gtk::DrawingArea::builder().can_target(false).build();
        let root = gtk::Overlay::new();
        root.set_child(Some(&scrolled));
        root.add_overlay(&probe);

        let (requests, worker_requests) = mpsc::channel();
        let (worker_responses, responses) = async_channel::unbounded();
        let generation = Arc::new(AtomicU64::new(0));
        let shared = generation.clone();
        let drag = Arc::new(AtomicU64::new(0));
        let shared_drag = drag.clone();
        let search = Arc::new(AtomicU64::new(0));
        let shared_search = search.clone();
        std::thread::spawn(move || {
            worker(worker_requests, worker_responses, shared, shared_drag, shared_search)
        });

        let appearance = Appearance::default();
        let inner = Rc::new(Inner {
            root,
            scrolled,
            canvas,
            requests,
            generation,
            session: Cell::new(0),
            handler: RefCell::new(None),
            view: Cell::new(View::default()),
            look: Cell::new(look(&appearance)),
            pages: Cell::new(0),
            page: Cell::new(0),
            start: Cell::new(0),
            cache: RefCell::default(),
            shown: RefCell::new(None),
            zoom: Cell::new(0.0),
            marks: RefCell::default(),
            selection: RefCell::default(),
            drag,
            search,
            scroll_to: Cell::new(None),
            file: RefCell::default(),
        });

        let weak = Rc::downgrade(&inner);
        inner.canvas.set_draw_func(move |_, cx, _, _| {
            let Some(inner) = weak.upgrade() else { return };
            inner.paint(cx);
        });
        inner.watch_mouse();
        inner.watch_wheel();

        let weak = Rc::downgrade(&inner);
        probe.connect_resize(move |area, width, height| {
            let Some(inner) = weak.upgrade() else { return };
            let view = View { width, height, scale: area.scale_factor() };
            if view != inner.view.get() {
                inner.view.set(view);
                // Đợi qua vòng layout rồi mới đổi kích thước widget con.
                glib::idle_add_local_once(move || inner.rerender());
            }
        });

        let weak = Rc::downgrade(&inner);
        glib::spawn_future_local(async move {
            while let Ok(response) = responses.recv().await {
                let Some(inner) = weak.upgrade() else { break };
                inner.receive(response);
            }
        });

        PdfReader { inner }
    }
}

impl Default for PdfReader {
    fn default() -> Self {
        Self::new()
    }
}

fn look(a: &Appearance) -> Look {
    Look {
        zoom: a.pdf_zoom,
        recolor: (!a.pdf_keep_colors).then(|| palette(&a.theme)),
    }
}

impl Inner {
    fn paint(&self, cx: &cairo::Context) {
        let Some(page) = self.shown.borrow().clone() else { return };
        if cx.set_source_surface(&page, 0.0, 0.0).is_err() || cx.paint().is_err() {
            return;
        }
        let k = self.zoom.get();
        if k <= 0.0 {
            return;
        }
        let dark = self.look.get().recolor.is_some_and(|p| p.dark);
        for item in self.marks.borrow().iter() {
            if let Anchor::Pdf { page, rects } = &item.anchor
                && *page == self.page.get()
                && let Err(e) = draw(cx, rects, item.mark, k, dark)
            {
                eprintln!("Không vẽ được đánh dấu: {e}");
            }
        }
        let selecting = Mark::Highlight(Rgb(53, 132, 228));
        if let Err(e) = draw(cx, &self.selection.borrow(), selecting, k, dark) {
            eprintln!("Không vẽ được vùng chọn: {e}");
        }
    }

    /// Kéo để bôi đen; bấm vào đoạn đã đánh dấu để sửa.
    /// Lăn quá mép trang thì sang trang; còn lại để khung cuộn tự lo.
    fn watch_wheel(self: &Rc<Self>) {
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        let wheel = RefCell::new(Wheel::default());
        scroll.connect_scroll(move |event, _, dy| {
            let Some(inner) = weak.upgrade() else { return glib::Propagation::Proceed };
            // Ctrl + lăn không phải để lật trang.
            if event.current_event_state().contains(gtk::gdk::ModifierType::CONTROL_MASK) {
                return glib::Propagation::Proceed;
            }
            let adjustment = inner.scrolled.vadjustment();
            let at = (adjustment.value(), adjustment.upper(), adjustment.page_size());
            let pixels = event.unit() == gtk::gdk::ScrollUnit::Surface;
            let now = (glib::monotonic_time() / 1000) as u64;
            let Some(direction) = wheel.borrow_mut().push(dy, pixels, now, at) else {
                return glib::Propagation::Proceed;
            };
            inner.turn(direction);
            glib::Propagation::Stop
        });
        self.scrolled.add_controller(scroll);
    }

    /// Sang trang bằng lăn chuột; lùi lại thì tới cuối trang trước.
    fn turn(&self, direction: i8) {
        let page = self.page.get();
        let target = page.saturating_add_signed(i32::from(direction));
        if target == page || target >= self.pages.get() {
            return;
        }
        if direction < 0 {
            // Số rất lớn: khung cuộn tự dừng ở cuối trang.
            self.scroll_to.set(Some((target, 1e9)));
        }
        self.show_page(target);
    }

    fn watch_mouse(self: &Rc<Self>) {
        self.canvas.set_cursor_from_name(Some("text"));
        let gesture = gtk::GestureDrag::new();
        gesture.set_button(gtk::gdk::BUTTON_PRIMARY);
        let weak = Rc::downgrade(self);
        gesture.connect_drag_begin(move |gesture, _, _| {
            let Some(inner) = weak.upgrade() else { return };
            gesture.set_state(gtk::EventSequenceState::Claimed);
            inner.drag.fetch_add(1, Ordering::Relaxed);
            inner.drop_selection();
        });
        let weak = Rc::downgrade(self);
        gesture.connect_drag_update(move |gesture, dx, dy| {
            if let Some(inner) = weak.upgrade()
                && let Some((x, y)) = gesture.start_point()
                && dx.hypot(dy) >= CLICK_SLOP
            {
                inner.select((x, y), (x + dx, y + dy), false);
            }
        });
        let weak = Rc::downgrade(self);
        gesture.connect_drag_end(move |gesture, dx, dy| {
            let Some(inner) = weak.upgrade() else { return };
            let Some((x, y)) = gesture.start_point() else { return };
            if dx.hypot(dy) >= CLICK_SLOP {
                inner.select((x, y), (x + dx, y + dy), true);
            } else {
                inner.click(x, y);
            }
        });
        self.canvas.add_controller(gesture);
    }

    fn select(&self, from: (f64, f64), to: (f64, f64), done: bool) {
        let k = self.zoom.get();
        if k <= 0.0 {
            return;
        }
        let drag = if done {
            self.drag.load(Ordering::Relaxed)
        } else {
            self.drag.fetch_add(1, Ordering::Relaxed) + 1
        };
        let _ = self.requests.send(Request::Select {
            drag,
            page: self.page.get(),
            from: (from.0 / k, from.1 / k),
            to: (to.0 / k, to.1 / k),
            done,
        });
    }

    fn click(&self, x: f64, y: f64) {
        let k = self.zoom.get();
        if k <= 0.0 {
            return;
        }
        let hit = hit_test(&self.marks.borrow(), self.page.get(), (x / k, y / k));
        let rects = self.marks.borrow().iter().find(|h| Some(h.id) == hit).and_then(|h| match &h.anchor {
            Anchor::Pdf { rects, .. } => Some(rects.clone()),
            Anchor::Epub(_) => None,
        });
        match (hit, rects) {
            (Some(id), Some(rects)) => {
                let at = self.on_screen(&rects);
                self.emit(ReaderEvent::HighlightClicked { id, at });
            }
            _ => self.emit(ReaderEvent::SelectionCleared),
        }
    }

    /// Chỗ của một đoạn trên widget của trình đọc.
    fn on_screen(&self, rects: &[PdfRect]) -> ScreenRect {
        let (b, k) = (bounds(rects), self.zoom.get());
        let corner = gtk::graphene::Point::new((b.x * k) as f32, (b.y * k) as f32);
        let corner = self.canvas.compute_point(&self.root, &corner).unwrap_or(corner);
        ScreenRect {
            x: corner.x() as i32,
            y: corner.y() as i32,
            width: (b.width * k) as i32,
            height: (b.height * k) as i32,
        }
    }

    fn drop_selection(&self) {
        if !self.selection.borrow().is_empty() {
            self.selection.borrow_mut().clear();
            self.canvas.queue_draw();
        }
    }

    fn emit(&self, event: ReaderEvent) {
        let handler = self.handler.borrow().clone();
        if let Some(handler) = handler {
            handler(event);
        }
    }

    /// Kích thước hoặc màu đã đổi: ảnh cũ vẫn hiện cho đến khi ảnh mới về.
    fn rerender(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.cache.borrow_mut().clear();
        self.request_pages();
    }

    /// Yêu cầu trang đang xem trước, rồi hai trang kề.
    fn request_pages(&self) {
        let (pages, view) = (self.pages.get(), self.view.get());
        if pages == 0 || view.width <= 0 || view.height <= 0 {
            return;
        }
        let page = self.page.get();
        let wanted = [Some(page), page.checked_add(1), page.checked_sub(1)];
        self.cache
            .borrow_mut()
            .retain(|p, _| p.abs_diff(page) <= 1);
        for p in wanted.into_iter().flatten().filter(|p| *p < pages) {
            if !self.cache.borrow().contains_key(&p) {
                let _ = self.requests.send(Request::Render {
                    generation: self.generation.load(Ordering::Relaxed),
                    page: p,
                    view,
                    look: self.look.get(),
                });
            }
        }
    }

    fn show_current(&self) {
        let Some((page, pixels)) = self.cache.borrow().get(&self.page.get()).cloned() else {
            return;
        };
        let scale = f64::from(self.view.get().scale.max(1));
        page.set_device_scale(scale, scale);
        self.canvas
            .set_content_width((f64::from(page.width()) / scale) as i32);
        self.canvas
            .set_content_height((f64::from(page.height()) / scale) as i32);
        self.zoom.set(pixels / scale);
        self.shown.replace(Some(page));
        self.canvas.queue_draw();
        if let Some((target, y)) = self.scroll_to.take()
            && target == self.page.get()
        {
            let (scrolled, at) = (self.scrolled.clone(), (y * self.zoom.get() - 120.0).max(0.0));
            // Đợi khung vẽ nhận kích thước mới rồi mới cuộn được.
            glib::idle_add_local_once(move || scrolled.vadjustment().set_value(at));
        }
    }

    fn show_page(&self, page: u32) {
        let pages = self.pages.get();
        if pages == 0 {
            return;
        }
        let page = clamp_page(page, pages);
        if page != self.page.get() {
            self.drag.fetch_add(1, Ordering::Relaxed);
            self.selection.borrow_mut().clear();
            // Ảnh trang cũ còn hiện cho tới khi trang mới về: chưa vẽ đè gì lên nó.
            self.zoom.set(0.0);
            self.scrolled.vadjustment().set_value(0.0);
            if self.scroll_to.get().is_some_and(|(target, _)| target != page) {
                self.scroll_to.set(None);
            }
        }
        self.page.set(page);
        self.show_current();
        self.request_pages();
        self.emit(ReaderEvent::Relocated {
            location: Location::Pdf(page),
            fraction: page_fraction(page, pages),
            chapter: None,
            detail: format!("Trang {}/{pages}", page + 1),
        });
    }

    fn receive(&self, response: Response) {
        match response {
            Response::Opened { session, result } => {
                if session != self.session.get() {
                    return;
                }
                match result {
                    Ok(info) => {
                        self.pages.set(info.pages);
                        self.page.set(clamp_page(self.start.get(), info.pages));
                        let mut ticks: Vec<f64> = info
                            .toc
                            .iter()
                            .filter_map(|entry| match entry.target {
                                Location::Pdf(page) => Some(page_fraction(page, info.pages)),
                                Location::Epub(_) => None,
                            })
                            .collect();
                        ticks.dedup();
                        self.emit(ReaderEvent::Ready {
                            can_mark: true,
                            ticks,
                            info: info.info,
                            title: info.title,
                            author: info.author,
                            cover_png: info.cover_png,
                            toc: info.toc,
                        });
                        self.show_page(self.page.get());
                    }
                    Err(PdfError::NeedPassword) => self.emit(ReaderEvent::PasswordNeeded),
                    Err(PdfError::Open(e)) => self.emit(ReaderEvent::Failed(e)),
                }
            }
            Response::Page { generation, page, result } => {
                if generation != self.generation.load(Ordering::Relaxed) {
                    return;
                }
                match result {
                    Ok(image) => {
                        let scale = image.scale;
                        if let Some(surface) = surface(image) {
                            self.cache.borrow_mut().insert(page, (surface, scale));
                        }
                        if page == self.page.get() {
                            self.show_current();
                        }
                    }
                    Err(e) if page == self.page.get() => self.emit(ReaderEvent::Failed(e)),
                    Err(_) => {}
                }
            }
            Response::Search { id, query, hits, next } => {
                if id != self.search.load(Ordering::Relaxed) {
                    return;
                }
                if let Some((from, found)) = next {
                    let _ = self.requests.send(Request::Search { id, query: query.clone(), from, found });
                }
                self.emit(ReaderEvent::SearchResults { query, hits, done: next.is_none() });
            }
            Response::Selection { drag, page, found, done } => {
                if drag != self.drag.load(Ordering::Relaxed) || page != self.page.get() {
                    return;
                }
                let (text, rects) = found.unwrap_or_default();
                self.selection.replace(rects.clone());
                self.canvas.queue_draw();
                if done && !text.is_empty() {
                    let at = self.on_screen(&rects);
                    self.emit(ReaderEvent::Selected { anchor: Anchor::Pdf { page, rects }, text, at });
                }
            }
        }
    }
}

impl Reader for PdfReader {
    fn widget(&self) -> gtk::Widget {
        self.inner.root.clone().upcast()
    }

    fn open(&self, path: &Path, start: Option<Location>, password: Option<&str>) {
        let inner = &self.inner;
        inner.session.set(inner.session.get() + 1);
        inner.generation.fetch_add(1, Ordering::Relaxed);
        inner.cache.borrow_mut().clear();
        inner.shown.replace(None);
        inner.pages.set(0);
        inner.zoom.set(0.0);
        inner.selection.borrow_mut().clear();
        inner.file.replace(Some((path.to_path_buf(), password.map(str::to_owned))));
        inner.start.set(match start {
            Some(Location::Pdf(page)) => page,
            _ => 0,
        });
        let _ = inner.requests.send(Request::Open {
            session: inner.session.get(),
            path: path.to_path_buf(),
            password: password.map(str::to_owned),
        });
    }

    fn connect_event(&self, f: Box<dyn Fn(ReaderEvent)>) {
        self.inner.handler.replace(Some(Rc::from(f)));
    }

    fn next(&self) {
        self.inner.show_page(self.inner.page.get().saturating_add(1));
    }

    fn prev(&self) {
        self.inner.show_page(self.inner.page.get().saturating_sub(1));
    }

    fn go_to(&self, to: &Location) {
        if let Location::Pdf(page) = to {
            self.inner.show_page(*page);
        }
    }

    fn go_to_fraction(&self, fraction: f64) {
        let last = self.inner.pages.get().saturating_sub(1);
        let page = (fraction.clamp(0.0, 1.0) * f64::from(last)).round() as u32;
        self.inner.show_page(page);
    }

    fn set_highlights(&self, items: &[Highlight]) {
        self.inner.marks.replace(items.to_vec());
        self.inner.canvas.queue_draw();
    }

    fn clear_selection(&self) {
        self.inner.drop_selection();
    }

    fn search(&self, query: &str) {
        let inner = &self.inner;
        let id = inner.search.fetch_add(1, Ordering::Relaxed) + 1;
        if !query.trim().is_empty() {
            let _ = inner.requests.send(Request::Search {
                id,
                query: query.to_string(),
                from: 0,
                found: 0,
            });
        }
    }

    fn show_hit(&self, anchor: &Anchor) {
        let Anchor::Pdf { page, rects } = anchor else { return };
        let inner = &self.inner;
        inner.scroll_to.set(Some((*page, bounds(rects).y)));
        inner.show_page(*page);
        inner.selection.replace(rects.clone());
        inner.show_current();
    }

    fn export_annotated(&self, marks: &[Highlight], out: &Path) -> Result<(), String> {
        let file = self.inner.file.borrow();
        let (path, password) = file.as_ref().ok_or("sách chưa mở xong")?;
        export_annotated(path, password.as_deref(), marks, out)
    }

    fn print(&self, _whole: bool) {
        let parent = self.inner.root.root().and_downcast::<gtk::Window>();
        let Some((path, password)) = self.inner.file.borrow().clone() else { return };
        // Bản riêng cho việc in: `PdfDoc` của luồng dựng trang không dùng chung được.
        let doc = match PdfDoc::open(&path, password.as_deref()) {
            Ok(doc) => Rc::new(doc),
            Err(_) => return eprintln!("Không mở lại được file để in"),
        };
        let operation = gtk::PrintOperation::new();
        operation.set_n_pages(i32::try_from(doc.pages()).unwrap_or(i32::MAX));
        operation.set_current_page(i32::try_from(self.inner.page.get()).unwrap_or(0));
        operation.set_embed_page_setup(true);
        operation.connect_draw_page(move |_, context, page| {
            let page = u32::try_from(page).unwrap_or(0);
            if !doc.print_page(page, &context.cairo_context(), context.width(), context.height()) {
                eprintln!("Không in được trang {}", page + 1);
            }
        });
        if let Err(e) = operation.run(gtk::PrintOperationAction::PrintDialog, parent.as_ref()) {
            eprintln!("Không in được: {e}");
        }
    }

    fn apply(&self, a: &Appearance) {
        self.inner.look.set(look(a));
        self.inner.rerender();
    }
}
