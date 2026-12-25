//! Bảng nổi khi bôi đen chữ, và bảng sửa một đoạn đã đánh dấu.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::{gdk, glib, pango};
use gtk::prelude::*;
use gtk4 as gtk;

use crate::external::Lookup;
use crate::notes::{Highlight, Mark};
use crate::reader::ScreenRect;
use crate::theme::Rgb;

pub enum MarkAction {
    /// Đánh dấu đoạn đang bôi đen.
    Create,
    /// Mở trang tra cứu trong trình duyệt.
    Lookup(Lookup, String),
    /// Dịch ngay trong app.
    Translate(String),
    Copy(String),
    /// Chép kèm nguồn; `label` rỗng thì dùng chỗ đang đọc.
    Cite { text: String, label: Option<String> },
    SetMark(u64, Mark),
    SetNote(u64, String),
    Delete(u64),
    /// Bảng đã đóng.
    Closed,
}

const COLOURS: [(Rgb, &str); 6] = [
    (Rgb(255, 255, 0), "Vàng"),
    (Rgb(255, 165, 0), "Cam"),
    (Rgb(255, 0, 0), "Đỏ"),
    (Rgb(255, 0, 255), "Hồng tím"),
    (Rgb(0, 255, 255), "Xanh ngọc"),
    (Rgb(0, 255, 0), "Xanh lá"),
];
const LINES: [(Mark, &str); 3] = [
    (Mark::Underline, "Gạch chân"),
    (Mark::Squiggly, "Lượn sóng"),
    (Mark::Strikethrough, "Gạch ngang"),
];

/// Ký hiệu của một kiểu đánh dấu, dạng Pango markup.
pub fn symbol(mark: Mark) -> String {
    match mark {
        Mark::Highlight(c) => format!("<span foreground=\"{}\">●</span>", c.hex()),
        Mark::Underline => "<u>a</u>".to_string(),
        Mark::Squiggly => "<span underline=\"error\">a</span>".to_string(),
        Mark::Strikethrough => "<s>a</s>".to_string(),
    }
}

fn name(mark: Mark) -> &'static str {
    match mark {
        Mark::Highlight(c) => COLOURS
            .iter()
            .find(|(colour, _)| *colour == c)
            .map_or("Màu riêng", |(_, name)| name),
        other => LINES.iter().find(|(m, _)| *m == other).map_or("", |(_, name)| name),
    }
}

fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(tooltip));
    button
}

fn mark_label(mark: Mark) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let sign = gtk::Label::new(None);
    sign.set_markup(&symbol(mark));
    sign.set_width_chars(2);
    row.append(&sign);
    row.append(&gtk::Label::new(Some(name(mark))));
    row
}

type OnAction = Rc<dyn Fn(MarkAction)>;

pub struct MarkUi {
    parent: gtk::Widget,
    /// Bảng đang mở, và nó có phải bảng bôi đen không.
    open: RefCell<Option<(gtk::Popover, bool)>>,
    on: OnAction,
    /// Đang thay bảng này bằng bảng khác: không báo "đã đóng".
    replacing: Rc<Cell<bool>>,
    /// Chữ đang bôi đen.
    quoted: Rc<RefCell<String>>,
}

impl MarkUi {
    pub fn new(parent: &impl IsA<gtk::Widget>, on: impl Fn(MarkAction) + 'static) -> MarkUi {
        MarkUi {
            parent: parent.clone().upcast(),
            open: RefCell::default(),
            on: Rc::new(on),
            replacing: Rc::default(),
            quoted: Rc::default(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.borrow().as_ref().is_some_and(|(p, _)| p.is_visible())
    }

    pub fn close(&self) {
        let popover = self.open.borrow_mut().take();
        if let Some((popover, _)) = popover {
            popover.popdown();
        }
    }

    /// Chỉ đóng bảng bôi đen: chữ hết được chọn không liên quan tới bảng sửa.
    pub fn close_selection(&self) {
        let selection = self.open.borrow().as_ref().is_some_and(|(_, selection)| *selection);
        if selection {
            self.close();
        }
    }

    fn show(&self, at: ScreenRect, child: &impl IsA<gtk::Widget>, selection: bool) {
        // Bảng cũ đóng vì có bảng mới, không phải người đọc bỏ chọn chữ.
        self.replacing.set(true);
        self.close();
        self.replacing.set(false);
        let popover = gtk::Popover::builder().child(child).build();
        popover.set_parent(&self.parent);
        crate::ui::close_on_outside_press(&popover);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(
            at.x,
            at.y,
            at.width.max(1),
            at.height.max(1),
        )));
        let (on, replacing) = (self.on.clone(), self.replacing.clone());
        popover.connect_closed(move |popover| {
            if !replacing.get() {
                on(MarkAction::Closed);
            }
            let popover = popover.clone();
            glib::idle_add_local_once(move || popover.unparent());
        });
        self.open.replace(Some((popover.clone(), selection)));
        popover.popup();
    }

    /// Bảng dịch đoạn `text`, hiện cạnh chỗ đã bôi đen.
    pub fn translation(&self, at: ScreenRect, text: &str, from: usize) {
        let (on, quoted) = (self.on.clone(), text.to_string());
        let panel = crate::ui::translation::panel(text, from, move || {
            on(MarkAction::Lookup(Lookup::Translate, quoted.clone()));
        });
        self.show(at, &panel, false);
    }

    /// Bảng nhỏ sau khi bôi đen: chép, hoặc đánh dấu.
    pub fn selection(&self, at: ScreenRect, text: &str, can_mark: bool) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        row.add_css_class("linked");
        self.quoted.replace(text.to_string());
        let copy = icon_button("edit-copy-symbolic", "Chép");
        let (on, text) = (self.on.clone(), text.to_string());
        copy.connect_clicked(move |button| {
            on(MarkAction::Copy(text.clone()));
            if let Some(popover) = button.ancestor(gtk::Popover::static_type()) {
                popover.set_visible(false);
            }
        });
        row.append(&copy);
        let cite = gtk::Button::with_label("Trích dẫn");
        cite.add_css_class("flat");
        cite.set_tooltip_text(Some("Chép kèm tên sách và chỗ trích"));
        let (on, quoted) = (self.on.clone(), self.quoted.clone());
        cite.connect_clicked(move |button| {
            on(MarkAction::Cite { text: quoted.borrow().clone(), label: None });
            if let Some(popover) = button.ancestor(gtk::Popover::static_type()) {
                popover.set_visible(false);
            }
        });
        row.append(&cite);
        row.append(&self.more_menu());
        if can_mark {
            let mark = icon_button("document-edit-symbolic", "Đánh dấu và ghi chú");
            let on = self.on.clone();
            mark.connect_clicked(move |_| on(MarkAction::Create));
            row.append(&mark);
        }
        self.show(at, &row, true);
    }

    /// Từ điển, Wikipedia, dịch.
    fn more_menu(&self) -> gtk::MenuButton {
        let items = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let menu = gtk::Popover::builder().child(&items).build();
        type Make = fn(String) -> MarkAction;
        let choices: [(&str, Make); 3] = [
            ("Tra từ điển", |t| MarkAction::Lookup(Lookup::Dictionary, t)),
            ("Tìm trên Wikipedia", |t| MarkAction::Lookup(Lookup::Wikipedia, t)),
            ("Dịch sang tiếng Việt", MarkAction::Translate),
        ];
        for (label, make) in choices {
            let button = gtk::Button::with_label(label);
            button.add_css_class("flat");
            let (on, quoted, menu) = (self.on.clone(), self.quoted.clone(), menu.downgrade());
            button.connect_clicked(move |_| {
                if let Some(menu) = menu.upgrade() {
                    menu.popdown();
                }
                let text = quoted.borrow().clone();
                on(make(text));
            });
            items.append(&button);
        }
        gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text("Tra cứu")
            .popover(&menu)
            .has_frame(false)
            .build()
    }

    pub fn editor(&self, at: ScreenRect, item: &Highlight) {
        let id = item.id;
        let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
        body.set_width_request(300);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);

        // Danh sách kiểu đánh dấu.
        let picker = gtk::MenuButton::builder().hexpand(true).build();
        picker.set_child(Some(&mark_label(item.mark)));
        let choices = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let list = gtk::Popover::builder().child(&choices).build();
        let pick = {
            let (on, picker, list) = (self.on.clone(), picker.downgrade(), list.downgrade());
            Rc::new(move |mark: Mark| {
                if let Some(picker) = picker.upgrade() {
                    picker.set_child(Some(&mark_label(mark)));
                }
                if let Some(list) = list.upgrade() {
                    list.popdown();
                }
                on(MarkAction::SetMark(id, mark));
            })
        };
        let marks = LINES
            .iter()
            .map(|(mark, _)| *mark)
            .chain(COLOURS.iter().map(|(colour, _)| Mark::Highlight(*colour)));
        for mark in marks {
            let choice = gtk::Button::builder().child(&mark_label(mark)).build();
            choice.add_css_class("flat");
            let pick = pick.clone();
            choice.connect_clicked(move |_| pick(mark));
            choices.append(&choice);
        }
        // Không dùng `ColorDialogButton`: mở hộp màu là bảng này đóng, nút bị hủy
        // trước khi có kết quả. Gọi hộp màu trực tiếp thì kết quả vẫn tới.
        let swatch = gtk::Label::new(None);
        swatch.set_markup(&symbol(match item.mark {
            Mark::Highlight(c) => Mark::Highlight(c),
            _ => Mark::default(),
        }));
        let custom = gtk::Button::builder().child(&swatch).build();
        custom.set_tooltip_text(Some("Màu tự chọn"));
        let current = match item.mark {
            Mark::Highlight(Rgb(r, g, b)) => Rgb(r, g, b),
            _ => Rgb(255, 255, 0),
        };
        let (on, parent) = (self.on.clone(), self.parent.clone());
        custom.connect_clicked(move |_| {
            let channel = |v: u8| f32::from(v) / 255.0;
            let initial =
                gdk::RGBA::new(channel(current.0), channel(current.1), channel(current.2), 1.0);
            let window = parent.root().and_downcast::<gtk::Window>();
            let on = on.clone();
            gtk::ColorDialog::builder().with_alpha(false).build().choose_rgba(
                window.as_ref(),
                Some(&initial),
                gtk::gio::Cancellable::NONE,
                move |result| {
                    let Ok(c) = result else { return };
                    let channel = |v: f32| (v * 255.0).round() as u8;
                    let colour = Rgb(channel(c.red()), channel(c.green()), channel(c.blue()));
                    on(MarkAction::SetMark(id, Mark::Highlight(colour)));
                },
            );
        });
        picker.set_popover(Some(&list));
        top.append(&picker);
        top.append(&custom);

        let delete = icon_button("user-trash-symbolic", "Xóa đánh dấu");
        let on = self.on.clone();
        delete.connect_clicked(move |_| on(MarkAction::Delete(id)));
        top.append(&delete);

        let copy = gtk::Button::with_label("Sao chép đoạn này");
        copy.add_css_class("flat");
        let cite = gtk::Button::with_label("Chép kèm trích dẫn");
        cite.add_css_class("flat");
        let items = gtk::Box::new(gtk::Orientation::Vertical, 0);
        items.append(&copy);
        items.append(&cite);
        let more_menu = gtk::Popover::builder().child(&items).build();
        let (on, text, label, menu) =
            (self.on.clone(), item.text.clone(), item.label.clone(), more_menu.downgrade());
        cite.connect_clicked(move |_| {
            on(MarkAction::Cite { text: text.clone(), label: Some(label.clone()) });
            if let Some(menu) = menu.upgrade() {
                menu.popdown();
            }
        });
        let (on, text, menu) = (self.on.clone(), item.text.clone(), more_menu.downgrade());
        copy.connect_clicked(move |_| {
            on(MarkAction::Copy(text.clone()));
            if let Some(menu) = menu.upgrade() {
                menu.popdown();
            }
        });
        let more = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .popover(&more_menu)
            .build();
        top.append(&more);
        body.append(&top);

        let note = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .left_margin(8)
            .right_margin(8)
            .top_margin(8)
            .bottom_margin(8)
            .build();
        note.buffer().set_text(item.note.as_deref().unwrap_or(""));
        let hint = gtk::Label::builder()
            .label("Thêm ghi chú…")
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .margin_start(8)
            .margin_top(8)
            .can_target(false)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        hint.add_css_class("dim-label");
        hint.set_visible(item.note.is_none());
        let on = self.on.clone();
        let hint_weak = hint.downgrade();
        note.buffer().connect_changed(move |buffer| {
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            if let Some(hint) = hint_weak.upgrade() {
                hint.set_visible(text.is_empty());
            }
            on(MarkAction::SetNote(id, text.to_string()));
        });
        let scroll = gtk::ScrolledWindow::builder()
            .child(&note)
            .min_content_height(120)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        let area = gtk::Overlay::new();
        area.set_child(Some(&scroll));
        area.add_overlay(&hint);
        area.add_css_class("card");
        body.append(&area);
        self.show(at, &body, false);
        // Gõ được ghi chú ngay sau khi bấm bút.
        note.grab_focus();
    }
}
