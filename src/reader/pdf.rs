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
use crate::reader::pdf_layout::{Placed, Sheet, arrange, slot, step};
use crate::reader::pdf_marks::{bounds, draw, hit_test};
use crate::reader::wheel::Wheel;
use crate::reader::{Hit, Location, MAX_HITS, OpenError, Reader, ReaderEvent, ScreenRect, TocEntry};
use crate::theme::Rgb;
use crate::theme::{Appearance, Palette, PdfLayout, PdfZoom, palette};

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
    layout: PdfLayout,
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
    sizes: Vec<(f64, f64)>,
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
                        sizes: opened.sizes(),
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
    /// Cỡ từng trang; rỗng khi sách chưa mở xong.
    sizes: RefCell<Vec<(f64, f64)>>,
    /// Chỗ của các trang đang xếp trên khung vẽ.
    sheet: RefCell<Sheet>,
    page: Cell<u32>,
    start: Cell<u32>,
    /// Ảnh trang, kèm đợt dựng; đợt cũ vẫn được vẽ tạm trong lúc chờ ảnh mới.
    cache: RefCell<HashMap<u32, (cairo::ImageSurface, u64)>>,
    /// Độ cao cần cuộn tới, đợi khung vẽ nhận cỡ mới.
    pending: Cell<Option<f64>>,
    /// Đang tự đặt thanh cuộn, không coi là người đọc cuộn.
    quiet: Cell<bool>,
    marks: RefCell<Vec<Highlight>>,
    /// Vùng đang bôi đen và trang của nó.
    selection: RefCell<Vec<PdfRect>>,
    selected_page: Cell<u32>,
    /// Đánh số các lần kéo chuột, để bỏ kết quả cũ.
    drag: Arc<AtomicU64>,
    search: Arc<AtomicU64>,
    /// Chỗ cần cuộn tới khi sách mở xong: (trang, độ cao trên trang).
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
            sizes: RefCell::default(),
            sheet: RefCell::default(),
            page: Cell::new(0),
            start: Cell::new(0),
            cache: RefCell::default(),
            pending: Cell::new(None),
            quiet: Cell::new(false),
            marks: RefCell::default(),
            selection: RefCell::default(),
            selected_page: Cell::new(0),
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
        inner.scrolled.vadjustment().connect_changed(move |_| {
            // Tín hiệu này tới giữa lúc dàn trang: đặt thanh cuộn ngay thì hình không đi theo.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.apply_scroll();
                }
            });
        });
        let weak = Rc::downgrade(&inner);
        inner.scrolled.vadjustment().connect_value_changed(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.scrolled_by_reader();
            }
        });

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
        layout: a.pdf_layout,
    }
}

impl Inner {
    fn pages(&self) -> u32 {
        u32::try_from(self.sizes.borrow().len()).unwrap_or(u32::MAX)
    }

    /// Khung nhìn (cao, rộng) tính bằng pixel logic.
    fn window(&self) -> (f64, f64) {
        let view = self.view.get();
        (f64::from(view.width), f64::from(view.height))
    }

    fn paint(&self, cx: &cairo::Context) {
        let look = self.look.get();
        let dark = look.recolor.is_some_and(|p| p.dark);
        // Chỉ vẽ những trang nằm trong phần đang cần vẽ.
        let (top, bottom) = cx.clip_extents().map_or((0.0, f64::MAX), |(_, y1, _, y2)| (y1, y2));
        let sheet = self.sheet.borrow();
        for place in sheet.placed.iter().filter(|p| p.y < bottom && p.y + p.height > top) {
            if cx.save().is_err() {
                return;
            }
            cx.translate(place.x, place.y);
            if let Err(e) = self.paint_page(cx, place, dark) {
                eprintln!("Không vẽ được trang {}: {e}", place.page + 1);
            }
            if cx.restore().is_err() {
                return;
            }
        }
    }

    fn paint_page(&self, cx: &cairo::Context, place: &Placed, dark: bool) -> Result<(), cairo::Error> {
        let image = self.cache.borrow().get(&place.page).map(|(surface, _)| surface.clone());
        let Some(image) = image else {
            // Ảnh chưa về: giấy trơn cùng màu.
            let paper = self.look.get().recolor.map_or((1.0, 1.0, 1.0), |p| {
                let part = |v: u8| f64::from(v) / 255.0;
                (part(p.bg.0), part(p.bg.1), part(p.bg.2))
            });
            cx.set_source_rgb(paper.0, paper.1, paper.2);
            cx.rectangle(0.0, 0.0, place.width, place.height);
            return cx.fill();
        };
        // Ảnh cũ (vừa đổi cỡ) được co giãn cho khớp chỗ mới.
        cx.save()?;
        cx.scale(place.width / f64::from(image.width()), place.height / f64::from(image.height()));
        cx.set_source_surface(&image, 0.0, 0.0)?;
        cx.paint()?;
        cx.restore()?;
        for item in self.marks.borrow().iter() {
            if let Anchor::Pdf { page, rects } = &item.anchor
                && *page == place.page
            {
                draw(cx, rects, item.mark, place.k, dark)?;
            }
        }
        if self.selected_page.get() == place.page {
            let selecting = Mark::Highlight(Rgb(53, 132, 228));
            draw(cx, &self.selection.borrow(), selecting, place.k, dark)?;
        }
        Ok(())
    }

    /// Xếp lại các trang và đặt cỡ khung vẽ.
    fn relayout(&self) {
        let look = self.look.get();
        let sheet = arrange(look.layout, &self.sizes.borrow(), self.page.get(), self.window(), look.zoom);
        let (width, height) = (sheet.width as i32, sheet.height as i32);
        self.sheet.replace(sheet);
        let waiting = self.quiet.replace(true);
        self.canvas.set_content_width(width);
        self.canvas.set_content_height(height);
        self.quiet.set(waiting);
        self.canvas.queue_draw();
    }

    /// Đặt thanh cuộn tới điểm cao `y` của khung vẽ, sau khi khung nhận cỡ mới.
    fn scroll(self: &Rc<Self>, y: f64) {
        self.quiet.set(true);
        self.pending.set(Some(y.max(0.0)));
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(inner) = weak.upgrade() {
                inner.apply_scroll();
            }
        });
    }

    /// Cuộn khi thanh cuộn đã biết cỡ mới; sớm hơn thì bị kẹp về cỡ cũ.
    fn apply_scroll(&self) {
        let Some(y) = self.pending.get() else { return };
        let adjustment = self.scrolled.vadjustment();
        let expected = self.sheet.borrow().height.floor().max(adjustment.page_size());
        if adjustment.page_size() <= 0.0 || (adjustment.upper() - expected).abs() > 2.0 {
            return;
        }
        self.pending.set(None);
        adjustment.set_value(y);
        self.quiet.set(false);
        self.request_pages();
    }

    /// Chế độ cuộn: trang đang đọc đi theo thanh cuộn.
    fn scrolled_by_reader(&self) {
        if self.quiet.get() || self.look.get().layout != PdfLayout::Scroll {
            return;
        }
        let top = self.scrolled.vadjustment().value();
        let Some(page) = self.sheet.borrow().reading(top, self.window().1) else { return };
        self.request_pages();
        if page != self.page.get() {
            self.page.set(page);
            self.report();
        }
    }

    fn report(&self) {
        let (page, pages) = (self.page.get(), self.pages());
        self.emit(ReaderEvent::Relocated {
            location: Location::Pdf(page),
            fraction: page_fraction(page, pages),
            chapter: None,
            detail: format!("Trang {}/{pages}", page + 1),
        });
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
            // Cuộn liên tục thì khung cuộn tự lo hết.
            if inner.look.get().layout == PdfLayout::Scroll {
                return glib::Propagation::Proceed;
            }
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
    fn turn(self: &Rc<Self>, direction: i8) {
        let layout = self.look.get().layout;
        let Some(target) = step(layout, self.page.get(), direction, self.pages()) else { return };
        // Lùi lại thì tới cuối trang trước; số rất lớn, khung cuộn tự dừng ở cuối.
        self.show_page(target, (direction < 0).then_some(1e9));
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

    /// Kéo chuột: trang tính theo điểm bắt đầu.
    fn select(&self, from: (f64, f64), to: (f64, f64), done: bool) {
        let Some(place) = self.sheet.borrow().at(from.0, from.1).copied() else { return };
        let drag = if done {
            self.drag.load(Ordering::Relaxed)
        } else {
            self.drag.fetch_add(1, Ordering::Relaxed) + 1
        };
        let local = |(x, y): (f64, f64)| ((x - place.x) / place.k, (y - place.y) / place.k);
        let _ = self.requests.send(Request::Select {
            drag,
            page: place.page,
            from: local(from),
            to: local(to),
            done,
        });
    }

    fn click(&self, x: f64, y: f64) {
        let found = self.sheet.borrow().at(x, y).copied().and_then(|place| {
            let point = ((x - place.x) / place.k, (y - place.y) / place.k);
            let id = hit_test(&self.marks.borrow(), place.page, point)?;
            let rects = self.marks.borrow().iter().find(|h| h.id == id).and_then(|h| match &h.anchor {
                Anchor::Pdf { rects, .. } => Some(rects.clone()),
                Anchor::Epub(_) => None,
            })?;
            Some((id, place.page, rects))
        });
        match found {
            Some((id, page, rects)) => {
                let at = self.on_screen(page, &rects);
                self.emit(ReaderEvent::HighlightClicked { id, at });
            }
            None => self.emit(ReaderEvent::SelectionCleared),
        }
    }

    /// Chỗ của một đoạn trên widget của trình đọc.
    fn on_screen(&self, page: u32, rects: &[PdfRect]) -> ScreenRect {
        let b = bounds(rects);
        let (x, y, k) = self.sheet.borrow().of(page).map_or((0.0, 0.0, 1.0), |p| (p.x, p.y, p.k));
        let corner = gtk::graphene::Point::new((x + b.x * k) as f32, (y + b.y * k) as f32);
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

    /// Kích thước, màu hoặc cách xếp đã đổi: ảnh cũ vẫn hiện cho đến khi ảnh mới về.
    fn rerender(self: &Rc<Self>) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        // Cuộn liên tục thì giữ nguyên chỗ đang đọc trên trang.
        let top = self.pending.get().unwrap_or_else(|| self.scrolled.vadjustment().value());
        let within = self.sheet.borrow().of(self.page.get()).map(|p| ((top - p.y) / p.height).clamp(0.0, 1.0));
        self.relayout();
        if self.look.get().layout == PdfLayout::Scroll {
            let y = self.sheet.borrow().of(self.page.get()).map(|p| p.y + within.unwrap_or(0.0) * p.height);
            if let Some(y) = y {
                self.scroll(y);
            }
        }
        self.request_pages();
    }

    /// Yêu cầu các trang đang thấy, rồi các trang kề.
    fn request_pages(&self) {
        let (pages, view) = (self.pages(), self.view.get());
        if pages == 0 || view.width <= 0 || view.height <= 0 {
            return;
        }
        let look = self.look.get();
        let mut visible = {
            let sheet = self.sheet.borrow();
            match look.layout {
                PdfLayout::Scroll => sheet.visible(self.scrolled.vadjustment().value(), self.window().1),
                _ => sheet.placed.iter().map(|p| p.page).collect(),
            }
        };
        if !visible.contains(&self.page.get()) {
            visible.insert(0, self.page.get());
        }
        let first = visible.iter().copied().min().unwrap_or(0);
        let last = visible.iter().copied().max().unwrap_or(0);
        let around = if look.layout == PdfLayout::Two { 2 } else { 1 };
        let near = first.saturating_sub(around)..=last.saturating_add(around).min(pages - 1);
        self.cache.borrow_mut().retain(|p, _| near.contains(p));
        let generation = self.generation.load(Ordering::Relaxed);
        let size = slot(look.layout, self.window());
        let view = View { width: size.0 as i32, height: size.1 as i32, scale: view.scale };
        let neighbours = near.clone().filter(|p| !visible.contains(p));
        for page in visible.iter().copied().chain(neighbours) {
            if self.cache.borrow().get(&page).is_none_or(|(_, made)| *made != generation) {
                let _ = self.requests.send(Request::Render { generation, page, view, look });
            }
        }
    }

    /// Tới một trang; `y` là chỗ trên trang (pixel từ mép trên) cần đưa vào khung nhìn.
    fn show_page(self: &Rc<Self>, page: u32, y: Option<f64>) {
        let pages = self.pages();
        if pages == 0 {
            return;
        }
        let page = clamp_page(page, pages);
        let layout = self.look.get().layout;
        if page != self.page.get() {
            self.drag.fetch_add(1, Ordering::Relaxed);
            self.selection.borrow_mut().clear();
        }
        self.page.set(page);
        if layout != PdfLayout::Scroll {
            self.relayout();
        }
        let top = self.sheet.borrow().of(page).map(|p| (p.y, p.height));
        if let Some((top, height)) = top {
            self.scroll(top + y.map_or(0.0, |y| y.min(height)));
        }
        self.request_pages();
        self.report();
    }

    /// Tới đoạn ở độ cao `y` (điểm PDF) của trang, chừa phía trên một khoảng.
    fn show_hit_at(self: &Rc<Self>, page: u32, y: f64) {
        let look = self.look.get();
        let size = self.sizes.borrow().get(page as usize).copied();
        let Some(size) = size else { return };
        let k = crate::reader::pdf_layout::scale(size, slot(look.layout, self.window()), look.zoom);
        self.show_page(page, Some((y * k - 120.0).max(0.0)));
    }

    fn receive(self: &Rc<Self>, response: Response) {
        match response {
            Response::Opened { session, result } => {
                if session != self.session.get() {
                    return;
                }
                match result {
                    Ok(info) => {
                        let pages = u32::try_from(info.sizes.len()).unwrap_or(u32::MAX);
                        self.sizes.replace(info.sizes);
                        self.page.set(clamp_page(self.start.get(), pages));
                        self.relayout();
                        let mut ticks: Vec<f64> = info
                            .toc
                            .iter()
                            .filter_map(|entry| match entry.target {
                                Location::Pdf(page) => Some(page_fraction(page, pages)),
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
                        let target = self.scroll_to.take();
                        match target {
                            Some((page, y)) => self.show_hit_at(page, y),
                            None => self.show_page(self.page.get(), None),
                        }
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
                        if let Some(surface) = surface(image) {
                            self.cache.borrow_mut().insert(page, (surface, generation));
                        }
                        self.canvas.queue_draw();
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
                if drag != self.drag.load(Ordering::Relaxed) {
                    return;
                }
                let (text, rects) = found.unwrap_or_default();
                self.selection.replace(rects.clone());
                self.selected_page.set(page);
                self.canvas.queue_draw();
                if done && !text.is_empty() {
                    let at = self.on_screen(page, &rects);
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
        inner.sizes.borrow_mut().clear();
        inner.sheet.replace(Sheet::default());
        inner.scroll_to.set(None);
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
        let inner = &self.inner;
        if let Some(page) = step(inner.look.get().layout, inner.page.get(), 1, inner.pages()) {
            inner.show_page(page, None);
        }
    }

    fn prev(&self) {
        let inner = &self.inner;
        if let Some(page) = step(inner.look.get().layout, inner.page.get(), -1, inner.pages()) {
            inner.show_page(page, None);
        }
    }

    fn go_to(&self, to: &Location) {
        if let Location::Pdf(page) = to {
            self.inner.show_page(*page, None);
        }
    }

    fn go_to_fraction(&self, fraction: f64) {
        let last = self.inner.pages().saturating_sub(1);
        let page = (fraction.clamp(0.0, 1.0) * f64::from(last)).round() as u32;
        self.inner.show_page(page, None);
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
        let y = bounds(rects).y;
        if inner.pages() == 0 {
            inner.scroll_to.set(Some((*page, y)));
        } else {
            inner.show_hit_at(*page, y);
        }
        inner.selected_page.set(*page);
        inner.selection.replace(rects.clone());
        inner.canvas.queue_draw();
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
