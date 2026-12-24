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

use crate::reader::pdf_core::{PageImage, PdfDoc, PdfError, clamp_page, page_fraction};
use crate::notes::Highlight;
use crate::reader::{Location, OpenError, Reader, ReaderEvent, TocEntry};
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
}

struct Opened {
    pages: u32,
    title: Option<String>,
    author: Option<String>,
    cover_png: Option<Vec<u8>>,
    toc: Vec<TocEntry>,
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
}

/// Vòng lặp của luồng dựng trang. Luồng này sở hữu `PdfDoc` và tự kết thúc
/// khi trình đọc bị hủy (kênh yêu cầu đóng).
fn worker(
    requests: mpsc::Receiver<Request>,
    responses: async_channel::Sender<Response>,
    generation_now: Arc<AtomicU64>,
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
    cache: RefCell<HashMap<u32, cairo::ImageSurface>>,
    shown: RefCell<Option<cairo::ImageSurface>>,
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
        std::thread::spawn(move || worker(worker_requests, worker_responses, shared));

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
        });

        let weak = Rc::downgrade(&inner);
        inner.canvas.set_draw_func(move |_, cx, _, _| {
            let Some(inner) = weak.upgrade() else { return };
            if let Some(page) = inner.shown.borrow().as_ref()
                && cx.set_source_surface(page, 0.0, 0.0).is_ok()
            {
                let _ = cx.paint();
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
    }
}

impl Inner {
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
        let Some(page) = self.cache.borrow().get(&self.page.get()).cloned() else {
            return;
        };
        let scale = f64::from(self.view.get().scale.max(1));
        page.set_device_scale(scale, scale);
        self.canvas
            .set_content_width((f64::from(page.width()) / scale) as i32);
        self.canvas
            .set_content_height((f64::from(page.height()) / scale) as i32);
        self.shown.replace(Some(page));
        self.canvas.queue_draw();
    }

    fn show_page(&self, page: u32) {
        let pages = self.pages.get();
        if pages == 0 {
            return;
        }
        let page = clamp_page(page, pages);
        if page != self.page.get() {
            self.scrolled.vadjustment().set_value(0.0);
        }
        self.page.set(page);
        self.show_current();
        self.request_pages();
        self.emit(ReaderEvent::Relocated {
            location: Location::Pdf(page),
            fraction: page_fraction(page, pages),
            chapter: None,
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
                        self.emit(ReaderEvent::Ready {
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
                        if let Some(surface) = surface(image) {
                            self.cache.borrow_mut().insert(page, surface);
                        }
                        if page == self.page.get() {
                            self.show_current();
                        }
                    }
                    Err(e) if page == self.page.get() => self.emit(ReaderEvent::Failed(e)),
                    Err(_) => {}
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

    fn set_highlights(&self, _items: &[Highlight]) {}

    fn clear_selection(&self) {}

    fn apply(&self, a: &Appearance) {
        self.inner.look.set(look(a));
        self.inner.rerender();
    }
}
