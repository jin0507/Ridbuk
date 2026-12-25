//! Nội dung bảng dịch: chọn tiếng nguồn, chờ, hiện bản dịch.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;

use crate::translate::{LANGUAGES, MAX_CHARS, Refusal, translate};

/// `from` là vị trí trong `LANGUAGES`; `browser` mở Google Dịch khi người đọc muốn.
pub fn panel(text: &str, from: usize, browser: impl Fn() + 'static) -> gtk::Box {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.set_width_request(360);

    let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let names: Vec<&str> = LANGUAGES.iter().map(|(_, name)| *name).collect();
    let choice = gtk::DropDown::from_strings(&names);
    choice.set_selected(from as u32);
    top.append(&choice);
    top.append(&gtk::Label::new(Some("→ Tiếng Việt")));
    body.append(&top);

    let result = gtk::Label::builder()
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .max_width_chars(40)
        .xalign(0.0)
        .selectable(true)
        .build();
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(220)
        .child(&result)
        .build();
    body.append(&scroll);

    let note = gtk::Label::builder().xalign(0.0).wrap(true).max_width_chars(40).build();
    note.add_css_class("dim-label");
    note.add_css_class("caption");
    note.set_label(&if text.chars().count() > MAX_CHARS {
        format!("Chỉ dịch {MAX_CHARS} ký tự đầu. Dịch bởi MyMemory.")
    } else {
        "Dịch bởi MyMemory.".to_string()
    });
    body.append(&note);

    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let copy = gtk::Button::with_label("Chép bản dịch");
    let open = gtk::Button::with_label("Mở Google Dịch");
    actions.append(&copy);
    actions.append(&open);
    body.append(&actions);
    open.connect_clicked(move |_| browser());
    let translated = result.clone();
    copy.connect_clicked(move |button| button.clipboard().set_text(&translated.label()));

    // Lần gửi đang chờ; đổi tiếng hay đóng bảng thì bỏ.
    let running: Rc<RefCell<Option<glib::JoinHandle<()>>>> = Rc::default();
    let run = {
        let (text, running) = (text.to_string(), running.clone());
        let (result, copy) = (result.downgrade(), copy.downgrade());
        move |from: usize| {
            if let Some(old) = running.take() {
                old.abort();
            }
            let (Some(result), Some(copy)) = (result.upgrade(), copy.upgrade()) else { return };
            result.set_label("Đang dịch…");
            copy.set_sensitive(false);
            let (text, code) = (text.clone(), LANGUAGES[from].0);
            running.replace(Some(glib::spawn_future_local(async move {
                match translate(text, code).await {
                    Ok(done) => {
                        result.set_label(&done);
                        copy.set_sensitive(true);
                    }
                    Err(Refusal::Quota) => result.set_label(
                        "Đã hết lượt dịch miễn phí hôm nay. Thử lại vào ngày mai, \
                         hoặc mở Google Dịch.",
                    ),
                    Err(Refusal::Failed(why)) => result.set_label(&format!("Không dịch được: {why}")),
                }
            })));
        }
    };
    run(from);
    choice.connect_selected_notify(move |choice| run(choice.selected() as usize));
    body.connect_unrealize(move |_| {
        if let Some(old) = running.take() {
            old.abort();
        }
    });
    body
}
