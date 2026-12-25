//! Trình đọc EPUB: foliate-js chạy trong WebKit, nói chuyện với Rust bằng JSON.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use base64::Engine as _;
use gtk4 as gtk;
use gtk::{gio, glib};
use include_dir::{Dir, include_dir};
use serde::Deserialize;
use serde_json::json;
use webkit6::prelude::*;

use crate::nav::position_label;
use crate::notes::{Anchor, Highlight, Mark};
use crate::printing::print_text;
use crate::reader::{Hit, ScreenRect, Location, OpenError, Reader, ReaderEvent, TocEntry};
use crate::theme::{Appearance, epub_css, palette};

static ASSETS: Dir = include_dir!("$CARGO_MANIFEST_DIR/assets");

const SCHEME: &str = "readbok";
const PAGE: &str = "readbok://app/reader/index.html";

#[derive(Deserialize)]
struct TocMessage {
    label: String,
    target: String,
    #[serde(default)]
    children: Vec<TocMessage>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Message {
    Ready {
        title: Option<String>,
        author: Option<String>,
        cover: Option<String>,
        #[serde(default)]
        toc: Vec<TocMessage>,
        #[serde(default)]
        ticks: Vec<f64>,
        #[serde(default)]
        fixed: bool,
        #[serde(default)]
        info: Vec<(String, String)>,
    },
    Relocate {
        cfi: String,
        fraction: f64,
        chapter: Option<String>,
        #[serde(default)]
        location: Option<LocMessage>,
        #[serde(default)]
        time: Option<TimeMessage>,
    },
    Search {
        query: String,
        hits: Vec<HitMessage>,
        done: bool,
    },
    Error {
        message: String,
    },
    Selected {
        cfi: String,
        text: String,
        rect: RectMessage,
    },
    Cleared,
    Text {
        text: String,
    },
    #[serde(rename = "printText")]
    PrintText {
        text: String,
    },
    Highlight {
        id: u64,
        rect: RectMessage,
    },
}

#[derive(Deserialize)]
struct LocMessage {
    current: u32,
    total: u32,
}

#[derive(Deserialize)]
struct TimeMessage {
    section: Option<f64>,
    total: Option<f64>,
}

#[derive(Deserialize)]
struct HitMessage {
    cfi: String,
    excerpt: String,
    label: String,
}

/// Trang web gửi tọa độ số thực.
#[derive(Deserialize)]
struct RectMessage {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl RectMessage {
    fn rounded(&self) -> ScreenRect {
        ScreenRect {
            x: self.x.round() as i32,
            y: self.y.round() as i32,
            width: self.width.round() as i32,
            height: self.height.round() as i32,
        }
    }
}

fn toc(entries: Vec<TocMessage>) -> Vec<TocEntry> {
    entries
        .into_iter()
        .map(|e| TocEntry {
            label: e.label.trim().to_string(),
            target: Location::Epub(e.target),
            children: toc(e.children),
        })
        .collect()
}

/// Đọc một tin nhắn từ trang sách. Trả `None` nếu không hiểu được.
pub fn parse_message(json: &str) -> Option<ReaderEvent> {
    Some(match serde_json::from_str(json).ok()? {
        Message::Ready { title, author, cover, toc: entries, ticks, info, fixed } => ReaderEvent::Ready {
            can_mark: !fixed,
            title,
            author,
            cover_png: cover.and_then(|c| base64::engine::general_purpose::STANDARD.decode(c).ok()),
            toc: toc(entries),
            ticks,
            info,
        },
        Message::Relocate { cfi, fraction, chapter, location, time } => ReaderEvent::Relocated {
            location: Location::Epub(cfi),
            fraction: fraction.clamp(0.0, 1.0),
            chapter,
            detail: match (location, time) {
                (Some(at), Some(time)) => position_label(
                    at.current,
                    at.total,
                    time.section.unwrap_or(0.0),
                    time.total.unwrap_or(0.0),
                ),
                _ => String::new(),
            },
        },
        Message::Search { query, hits, done } => ReaderEvent::SearchResults {
            query,
            hits: hits
                .into_iter()
                .map(|h| Hit {
                    anchor: Anchor::Epub(h.cfi),
                    excerpt: h.excerpt.trim().to_string(),
                    label: h.label,
                })
                .collect(),
            done,
        },
        Message::Error { message } => ReaderEvent::Failed(OpenError::Damaged(message)),
        Message::Selected { cfi, text, rect } if !text.trim().is_empty() => ReaderEvent::Selected {
            anchor: Anchor::Epub(cfi),
            text: text.trim().to_string(),
            at: rect.rounded(),
        },
        Message::Selected { .. } | Message::Cleared => ReaderEvent::SelectionCleared,
        Message::Text { text } => ReaderEvent::PageText(text),
        // Được xử lý ngay trong trình đọc.
        Message::PrintText { .. } => return None,
        Message::Highlight { id, rect } => ReaderEvent::HighlightClicked { id, at: rect.rounded() },
    })
}

/// Những gì trang sách cần để vẽ: không gửi đoạn trích hay ghi chú.
fn payload(items: &[Highlight]) -> serde_json::Value {
    items
        .iter()
        .filter_map(|h| {
            let Anchor::Epub(cfi) = &h.anchor else {
                return None;
            };
            let (style, colour) = match h.mark {
                Mark::Highlight(c) => ("highlight", c.hex()),
                Mark::Underline => ("underline", "#e01b24".to_string()),
                Mark::Squiggly => ("squiggly", "#e01b24".to_string()),
                Mark::Strikethrough => ("strikethrough", "#e01b24".to_string()),
            };
            Some(json!({ "id": h.id, "cfi": cfi, "style": style, "color": colour }))
        })
        .collect()
}

/// Phần cài đặt mà trang sách cần.
fn options(a: &Appearance) -> serde_json::Value {
    json!({ "css": epub_css(a), "margin": a.margin, "columns": a.columns, "dark": palette(&a.theme).dark, "scrolled": a.scrolled, "maxWidth": a.max_width })
}

/// File của app và cuốn sách đang mở, phục vụ qua `readbok://app/`.
fn serve(request: &webkit6::URISchemeRequest, book: &RefCell<Option<PathBuf>>) {
    let path = request.path().unwrap_or_default();
    let path = path.trim_start_matches('/');
    let body = if path == "book" {
        book.borrow()
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .map(glib::Bytes::from_owned)
    } else {
        ASSETS.get_file(path).map(|f| glib::Bytes::from_static(f.contents()))
    };
    let Some(body) = body else {
        request.finish_error(&mut glib::Error::new(gio::IOErrorEnum::NotFound, "không có"));
        return;
    };
    let mime = match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html",
        Some("js") => "text/javascript",
        _ => "application/octet-stream",
    };
    let length = body.len() as i64;
    request.finish(&gio::MemoryInputStream::from_bytes(&body), length, Some(mime));
}

type Handler = Rc<dyn Fn(ReaderEvent)>;

struct Inner {
    view: webkit6::WebView,
    handler: RefCell<Option<Handler>>,
    book: Rc<RefCell<Option<PathBuf>>>,
    start: RefCell<Option<String>>,
    appearance: RefCell<Appearance>,
    /// Các đoạn cần vẽ, giữ lại để gửi khi trang tải xong.
    marks: RefCell<serde_json::Value>,
    /// Trang đã tải xong script và nhận được lệnh.
    booted: Cell<bool>,
}

pub struct EpubReader {
    inner: Rc<Inner>,
}

impl EpubReader {
    pub fn new() -> EpubReader {
        let book: Rc<RefCell<Option<PathBuf>>> = Rc::default();

        let context = webkit6::WebContext::new();
        let shared = book.clone();
        context.register_uri_scheme(SCHEME, move |request| serve(request, &shared));
        if let Some(security) = context.security_manager() {
            security.register_uri_scheme_as_secure(SCHEME);
            security.register_uri_scheme_as_cors_enabled(SCHEME);
        }
        let messages = webkit6::UserContentManager::new();
        messages.register_script_message_handler(SCHEME, None);

        // CSP không chặn được `preconnect`: trỏ mọi kết nối mạng vào một proxy chết.
        let network = webkit6::NetworkSession::new_ephemeral();
        network.set_proxy_settings(
            webkit6::NetworkProxyMode::Custom,
            Some(&webkit6::NetworkProxySettings::new(Some("http://127.0.0.1:9"), &[])),
        );
        let view = webkit6::WebView::builder()
            .web_context(&context)
            // Phiên tạm: không lưu cookie hay dữ liệu web nào xuống đĩa.
            .network_session(&network)
            .user_content_manager(&messages)
            .hexpand(true)
            .vexpand(true)
            .build();
        view.connect_context_menu(|_, _, _| true);
        // Không cho sách dẫn đi đâu ra ngoài app.
        view.connect_decide_policy(|_, decision, _| {
            let uri = decision
                .downcast_ref::<webkit6::NavigationPolicyDecision>()
                .and_then(|d| d.navigation_action())
                .and_then(|a| a.clone().request())
                .and_then(|r| r.uri());
            match uri {
                Some(uri) if !["readbok:", "blob:", "about:"].iter().any(|s| uri.starts_with(s)) => {
                    decision.ignore();
                    true
                }
                _ => false,
            }
        });

        let inner = Rc::new(Inner {
            view,
            handler: RefCell::new(None),
            book,
            start: RefCell::new(None),
            appearance: RefCell::default(),
            marks: RefCell::new(json!([])),
            booted: Cell::new(false),
        });

        let weak = Rc::downgrade(&inner);
        messages.connect_script_message_received(Some(SCHEME), move |_, value| {
            let Some(inner) = weak.upgrade() else { return };
            inner.receive(value.to_str().as_str());
        });
        let weak = Rc::downgrade(&inner);
        inner.view.connect_web_process_terminated(move |_, _| {
            if let Some(inner) = weak.upgrade() {
                inner.emit(ReaderEvent::Failed(OpenError::Damaged("trình hiển thị bị dừng".into())));
            }
        });

        EpubReader { inner }
    }
}

impl Default for EpubReader {
    fn default() -> Self {
        Self::new()
    }
}

impl Inner {
    fn emit(&self, event: ReaderEvent) {
        let handler = self.handler.borrow().clone();
        if let Some(handler) = handler {
            handler(event);
        }
    }

    fn receive(&self, json: &str) {
        if json == r#"{"type":"boot"}"# {
            self.booted.set(true);
            let mut args = options(&self.appearance.borrow());
            args["lastLocation"] = json!(*self.start.borrow());
            args["highlights"] = self.marks.borrow().clone();
            self.call("open", &args);
        } else if let Ok(Message::PrintText { text }) = serde_json::from_str(json) {
            let window = self.view.root().and_downcast::<gtk::Window>();
            print_text(window.as_ref(), &text);
        } else if let Some(event) = parse_message(json) {
            self.emit(event);
        }
    }

    /// Gọi `readbok.<name>(arg)` trong trang. Tham số đi qua JSON nên không chèn được mã.
    fn call(&self, name: &str, arg: &serde_json::Value) {
        if !self.booted.get() {
            return;
        }
        let script = format!("readbok.{name}({arg})");
        self.view.evaluate_javascript(&script, None, None, gio::Cancellable::NONE, |result| {
            if let Err(e) = result {
                eprintln!("Lỗi trong trang sách: {e}");
            }
        });
    }
}

impl Reader for EpubReader {
    fn widget(&self) -> gtk::Widget {
        self.inner.view.clone().upcast()
    }

    fn open(&self, path: &Path, start: Option<Location>, _password: Option<&str>) {
        self.inner.booted.set(false);
        self.inner.book.replace(Some(path.to_path_buf()));
        self.inner.start.replace(match start {
            Some(Location::Epub(cfi)) => Some(cfi),
            _ => None,
        });
        self.inner.view.load_uri(PAGE);
    }

    fn connect_event(&self, f: Box<dyn Fn(ReaderEvent)>) {
        self.inner.handler.replace(Some(Rc::from(f)));
    }

    fn next(&self) {
        self.inner.call("next", &json!(null));
    }

    fn advance(&self) {
        self.inner.call("advance", &json!(null));
    }

    fn prev(&self) {
        self.inner.call("prev", &json!(null));
    }

    fn go_to(&self, to: &Location) {
        if let Location::Epub(target) = to {
            self.inner.call("goTo", &json!(target));
        }
    }

    fn go_to_fraction(&self, fraction: f64) {
        self.inner.call("goToFraction", &json!(fraction.clamp(0.0, 1.0)));
    }

    fn set_highlights(&self, items: &[Highlight]) {
        let marks = payload(items);
        self.inner.marks.replace(marks.clone());
        self.inner.call("setHighlights", &marks);
    }

    fn clear_selection(&self) {
        self.inner.call("clearSelection", &json!(null));
    }

    fn search(&self, query: &str) {
        self.inner.call("search", &json!(query));
    }

    fn show_hit(&self, anchor: &Anchor) {
        if let Anchor::Epub(cfi) = anchor {
            self.inner.call("showMatch", &json!(cfi));
        }
    }

    fn print(&self) {
        self.inner.call("printChapter", &json!(null));
    }

    fn page_text(&self) {
        self.inner.call("pageText", &json!(null));
    }

    fn apply(&self, a: &Appearance) {
        self.inner.appearance.replace(a.clone());
        self.inner.call("apply", &options(a));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_with_nested_toc() {
        let json = r#"{"type":"ready","title":"Sách","author":null,"cover":"cG5n",
            "toc":[{"label":" Phần 1 ","target":"a.xhtml","children":[{"label":"Chương","target":"b.xhtml","children":[]}]}]}"#;
        let Some(ReaderEvent::Ready { title, author, cover_png, toc, .. }) = parse_message(json) else {
            panic!("không phải ready");
        };
        assert_eq!((title.as_deref(), author), (Some("Sách"), None));
        assert_eq!(cover_png.as_deref(), Some(&b"png"[..]));
        assert_eq!(toc[0].label, "Phần 1");
        assert_eq!(toc[0].children[0].target, Location::Epub("b.xhtml".into()));
    }

    #[test]
    fn relocate_with_cfi() {
        let json = r#"{"type":"relocate","cfi":"epubcfi(/6/2)","fraction":1.5,"chapter":"Chương 2"}"#;
        assert_eq!(
            parse_message(json),
            Some(ReaderEvent::Relocated {
                location: Location::Epub("epubcfi(/6/2)".into()),
                fraction: 1.0,
                chapter: Some("Chương 2".into()),
                detail: String::new(),
            })
        );
    }

    #[test]
    fn page_text_for_reading_aloud() {
        let Some(ReaderEvent::PageText(text)) = parse_message(r#"{"type":"text","text":"một\nhai"}"#) else {
            panic!("thiếu chữ")
        };
        assert_eq!(text, "một\nhai");
    }

    #[test]
    fn error_maps_to_damaged() {
        assert_eq!(
            parse_message(r#"{"type":"error","message":"hỏng"}"#),
            Some(ReaderEvent::Failed(OpenError::Damaged("hỏng".into())))
        );
    }

    #[test]
    fn junk_is_ignored() {
        for junk in ["", "{}", "[1]", r#"{"type":"boot"}"#, r#"{"type":"relocate"}"#] {
            assert_eq!(parse_message(junk), None, "{junk}");
        }
    }

    #[test]
    fn relocate_reports_position_and_time_left() {
        let json = r#"{"type":"relocate","cfi":"c","fraction":0.2,"chapter":null,"location":{"current":2,"total":14},"time":{"section":3.5,"total":12}}"#;
        let Some(ReaderEvent::Relocated { detail, .. }) = parse_message(json) else {
            panic!("không đọc được");
        };
        assert_eq!(detail, "Vị trí 3/14 · còn 4 phút trong chương, 12 phút cả sách");
    }

    #[test]
    fn search_results_become_hits() {
        let json = r#"{"type":"search","query":"giấy","hits":[{"cfi":"c1","excerpt":" trang giấy ","label":"Chương 1"}],"done":true}"#;
        assert_eq!(
            parse_message(json),
            Some(ReaderEvent::SearchResults {
                query: "giấy".into(),
                hits: vec![Hit { anchor: Anchor::Epub("c1".into()), excerpt: "trang giấy".into(), label: "Chương 1".into() }],
                done: true,
            })
        );
    }

    #[test]
    fn selection_with_cfi_and_rect() {
        let json = r#"{"type":"selected","cfi":"epubcfi(/6/2!/4,/1:0,/1:5)","text":"  Trôi đi ","rect":{"x":1.6,"y":-2.4,"width":30,"height":10}}"#;
        assert_eq!(
            parse_message(json),
            Some(ReaderEvent::Selected {
                anchor: Anchor::Epub("epubcfi(/6/2!/4,/1:0,/1:5)".into()),
                text: "Trôi đi".into(),
                at: ScreenRect { x: 2, y: -2, width: 30, height: 10 },
            })
        );
    }

    #[test]
    fn empty_selection_and_clearing() {
        let empty = r#"{"type":"selected","cfi":"c","text":"  ","rect":{"x":0,"y":0,"width":1,"height":1}}"#;
        assert_eq!(parse_message(empty), Some(ReaderEvent::SelectionCleared));
        assert_eq!(parse_message(r#"{"type":"cleared"}"#), Some(ReaderEvent::SelectionCleared));
    }

    #[test]
    fn highlight_click() {
        let json = r#"{"type":"highlight","id":7,"rect":{"x":0,"y":0,"width":1,"height":1}}"#;
        assert_eq!(
            parse_message(json),
            Some(ReaderEvent::HighlightClicked { id: 7, at: ScreenRect { x: 0, y: 0, width: 1, height: 1 } })
        );
    }

    #[test]
    fn page_payload_never_carries_note_text() {
        let items = [Highlight {
            id: 3,
            anchor: Anchor::Epub("cfi".into()),
            text: "bí mật".into(),
            note: Some("</script>".into()),
            mark: Mark::Squiggly,
            label: "C".into(),
            created_at: 0,
        }];
        let json = payload(&items).to_string();
        assert!(json.contains(r#""style":"squiggly""#) && json.contains(r#""id":3"#));
        assert!(!json.contains("bí mật") && !json.contains("script"));
    }

    #[test]
    fn the_book_file_can_never_be_loaded_as_page_code() {
        let page = ASSETS.get_file("reader/index.html").unwrap().contents_utf8().unwrap();
        let csp = page.split("content=\"default-src").nth(1).unwrap().split('"').next().unwrap();
        for directive in csp.split(';').map(str::trim) {
            if ["script-src", "style-src", "img-src", "font-src"].iter().any(|d| directive.starts_with(d)) {
                // Chỉ file của app (dưới reader/), không bao giờ là readbok://app/book.
                assert!(
                    directive.split(' ').skip(1).all(|s| !s.starts_with("readbok") || s == "readbok://app/reader/"),
                    "{directive}"
                );
            }
        }
    }
}
