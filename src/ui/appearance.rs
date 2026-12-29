//! Bảng "Aa": màu giấy, kiểu chữ EPUB, thu phóng PDF.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::{gdk, glib};
use gtk::prelude::*;
use gtk4 as gtk;

use crate::reader::Format;
use crate::store::Settings;
use crate::theme::{Appearance, Palette, PdfLayout, PdfZoom, Preset, ReadingMode, Rgb, Theme, dim_opacity, palette};

/// CSS cho cửa sổ và thanh công cụ, để cùng màu với trang sách.
pub fn theme_css(p: &Palette) -> String {
    format!(
        "window.ridbuk, window.ridbuk headerbar, window.ridbuk .bottom-bar, window.ridbuk .book-sidebar {{ background-color: {}; color: {}; }}\n\
         window.ridbuk .book-sidebar list {{ background-color: transparent; }}\n\
         window.ridbuk .book-sidebar .card button, window.ridbuk .book-sidebar list button {{ font-weight: normal; }}\n\
         window.ridbuk .book-sidebar list button.current-chapter {{ font-weight: bold; background-color: alpha(currentColor, 0.12); }}\n\
         window.ridbuk headerbar button.bookmark:checked {{ background-color: @accent_bg_color; color: @accent_fg_color; }}\n\
         window.ridbuk .dim-label, window.ridbuk headerbar .subtitle {{ opacity: {}; }}",
        p.bg.hex(),
        p.fg.hex(),
        dim_opacity(p)
    )
}

const PRESETS: [(Preset, &str); 4] = [
    (Preset::White, "Trắng"),
    (Preset::Yellow, "Vàng"),
    (Preset::Sepia, "Sepia"),
    (Preset::Dark, "Tối"),
];
const BOOK_FONT: &str = "Theo sách";
const PDF_LAYOUTS: [(PdfLayout, &str); 3] =
    [(PdfLayout::One, "Một trang"), (PdfLayout::Two, "Hai trang"), (PdfLayout::Scroll, "Cuộn")];
const MODES: [(ReadingMode, &str); 3] = [
    (ReadingMode::OnePage, "Một trang"),
    (ReadingMode::TwoPages, "Hai trang"),
    (ReadingMode::Scrolled, "Cuộn"),
];

type OnChange = Rc<dyn Fn(&Appearance)>;

/// Các điều khiển cần cập nhật khi giá trị đổi từ nơi khác (chọn theme có sẵn).
struct Controls {
    settings: Rc<RefCell<Settings>>,
    on_change: OnChange,
    /// Đang tự đặt giá trị cho điều khiển, không coi là người dùng chỉnh.
    syncing: Cell<bool>,
    warmth: gtk::Scale,
    brightness: gtk::Scale,
    background: gtk::ColorDialogButton,
    text: gtk::ColorDialogButton,
    saved: gtk::Box,
}

impl Controls {
    fn change(self: &Rc<Self>, edit: impl FnOnce(&mut Appearance)) {
        if self.syncing.get() {
            return;
        }
        let appearance = {
            let mut settings = self.settings.borrow_mut();
            edit(&mut settings.appearance);
            settings.appearance.clone()
        };
        self.sync();
        (self.on_change)(&appearance);
    }

    /// Đưa các điều khiển màu về đúng theme hiện tại.
    fn sync(&self) {
        let theme = self.settings.borrow().appearance.theme;
        let colours = palette(&theme);
        self.syncing.set(true);
        self.warmth.set_value(theme.warmth);
        self.brightness.set_value(theme.brightness);
        self.background.set_rgba(&rgba(colours.bg));
        self.text.set_rgba(&rgba(colours.fg));
        self.syncing.set(false);
    }

    /// Dựng lại danh sách theme riêng.
    fn list_saved(self: &Rc<Self>) {
        while let Some(child) = self.saved.first_child() {
            self.saved.remove(&child);
        }
        let themes = self.settings.borrow().saved_themes.clone();
        for (name, theme) in themes {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            row.add_css_class("linked");
            let apply = gtk::Button::with_label(&name);
            apply.set_hexpand(true);
            let remove = gtk::Button::from_icon_name("user-trash-symbolic");
            remove.set_tooltip_text(Some("Xóa theme này"));
            row.append(&apply);
            row.append(&remove);
            self.saved.append(&row);

            let weak = Rc::downgrade(self);
            apply.connect_clicked(move |_| {
                if let Some(controls) = weak.upgrade() {
                    controls.change(|a| a.theme = theme);
                }
            });
            let weak = Rc::downgrade(self);
            remove.connect_clicked(move |_| {
                if let Some(controls) = weak.upgrade() {
                    controls.settings.borrow_mut().saved_themes.retain(|(n, _)| *n != name);
                    // Đợi nút đang được bấm xử lý xong rồi mới gỡ nó.
                    glib::idle_add_local_once(move || {
                        controls.list_saved();
                        controls.change(|_| {});
                    });
                }
            });
        }
    }
}

fn rgba(c: Rgb) -> gdk::RGBA {
    let part = |v: u8| f32::from(v) / 255.0;
    gdk::RGBA::new(part(c.0), part(c.1), part(c.2), 1.0)
}

fn rgb(c: gdk::RGBA) -> Rgb {
    let part = |v: f32| (v * 255.0).round() as u8;
    Rgb(part(c.red()), part(c.green()), part(c.blue()))
}

fn slider(min: f64, max: f64, step: f64, value: f64) -> gtk::Scale {
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, step);
    scale.set_value(value);
    scale.set_draw_value(false);
    scale.set_hexpand(true);
    scale
}

fn row(content: &gtk::Box, label: &str, control: &impl IsA<gtk::Widget>) {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let label = gtk::Label::builder().label(label).xalign(0.0).width_chars(10).build();
    line.append(&label);
    control.set_hexpand(true);
    line.append(control);
    content.append(&line);
}

fn color_button() -> gtk::ColorDialogButton {
    gtk::ColorDialogButton::new(Some(gtk::ColorDialog::builder().with_alpha(false).build()))
}

pub struct AppearancePanel;

impl AppearancePanel {
    #[allow(clippy::new_ret_no_self)]
    pub fn new(
        settings: Rc<RefCell<Settings>>,
        format: Format,
        on_change: impl Fn(&Appearance) + 'static,
    ) -> gtk::Popover {
        let now = settings.borrow().appearance.clone();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
        content.set_width_request(320);

        let presets = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        presets.add_css_class("linked");
        presets.set_homogeneous(true);
        content.append(&presets);

        let controls = Rc::new(Controls {
            settings,
            on_change: Rc::new(on_change),
            syncing: Cell::new(false),
            warmth: slider(0.0, 1.0, 0.01, now.theme.warmth),
            brightness: slider(0.5, 1.0, 0.01, now.theme.brightness),
            background: color_button(),
            text: color_button(),
            saved: gtk::Box::new(gtk::Orientation::Vertical, 4),
        });

        for (preset, label) in PRESETS {
            let button = gtk::Button::with_label(label);
            presets.append(&button);
            let c = controls.clone();
            button.connect_clicked(move |_| c.change(|a| a.theme = Theme::from_preset(preset)));
        }

        row(&content, "Độ vàng", &controls.warmth);
        row(&content, "Độ sáng", &controls.brightness);
        row(&content, "Màu nền", &controls.background);
        row(&content, "Màu chữ", &controls.text);

        // Các điều khiển giữ `Weak` để `Controls` không tự giữ chính nó.
        let weak = Rc::downgrade(&controls);
        controls.warmth.connect_value_changed(move |s| {
            if let Some(c) = weak.upgrade() {
                c.change(|a| {
                    a.theme.warmth = s.value();
                    a.theme.custom_bg = None;
                });
            }
        });
        let weak = Rc::downgrade(&controls);
        controls.brightness.connect_value_changed(move |s| {
            if let Some(c) = weak.upgrade() {
                c.change(|a| {
                    a.theme.brightness = s.value();
                    a.theme.custom_bg = None;
                });
            }
        });
        let weak = Rc::downgrade(&controls);
        controls.background.connect_rgba_notify(move |b| {
            if let Some(c) = weak.upgrade() {
                c.change(|a| a.theme.custom_bg = Some(rgb(b.rgba())));
            }
        });
        let weak = Rc::downgrade(&controls);
        controls.text.connect_rgba_notify(move |b| {
            if let Some(c) = weak.upgrade() {
                c.change(|a| a.theme.custom_fg = Some(rgb(b.rgba())));
            }
        });

        content.append(&controls.saved);
        let save_line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let name = gtk::Entry::builder().placeholder_text("Tên theme riêng").hexpand(true).build();
        let save = gtk::Button::with_label("Lưu theme");
        save_line.append(&name);
        save_line.append(&save);
        content.append(&save_line);
        let c = controls.clone();
        save.connect_clicked(move |_| {
            let title = name.text().trim().to_string();
            if title.is_empty() {
                name.grab_focus();
                return;
            }
            {
                let mut settings = c.settings.borrow_mut();
                let theme = settings.appearance.theme;
                settings.saved_themes.retain(|(n, _)| *n != title);
                settings.saved_themes.push((title, theme));
            }
            name.set_text("");
            c.list_saved();
            c.change(|_| {});
        });

        // Tab thứ hai: kiểu chữ và bố cục trang.
        let layout = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let autohide = gtk::CheckButton::with_label("Tự ẩn thanh công cụ khi đọc");
        autohide.set_active(now.autohide);
        let c = controls.clone();
        autohide.connect_toggled(move |b| c.change(|a| a.autohide = b.is_active()));
        match format {
            Format::Epub => epub_rows(&layout, &controls, &now),
            Format::Pdf => pdf_rows(&layout, &controls, &now),
        }
        layout.append(&autohide);

        let pages = gtk::Stack::new();
        pages.set_vhomogeneous(false);
        pages.add_titled(&content, Some("colours"), "Màu");
        pages.add_titled(&layout, Some("page"), "Trang");
        let switcher = gtk::StackSwitcher::builder()
            .stack(&pages)
            .halign(gtk::Align::Center)
            .build();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
        body.append(&switcher);
        body.append(&pages);

        controls.list_saved();
        controls.sync();

        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(560)
            .child(&body)
            .build();
        let popover = gtk::Popover::builder().child(&scroll).build();
        // Popover sống cùng `Controls`.
        popover.connect_destroy(move |_| drop(controls.clone()));
        popover
    }
}

fn epub_rows(content: &gtk::Box, controls: &Rc<Controls>, now: &Appearance) {
    let mut families: Vec<String> = content
        .pango_context()
        .list_families()
        .iter()
        .map(|f| gtk::pango::prelude::FontFamilyExt::name(f).to_string())
        .collect();
    families.sort();
    families.insert(0, BOOK_FONT.to_string());
    let font = gtk::DropDown::from_strings(&families.iter().map(String::as_str).collect::<Vec<_>>());
    let selected = now
        .font_family
        .as_ref()
        .and_then(|f| families.iter().position(|n| n == f))
        .unwrap_or(0);
    font.set_selected(selected as u32);
    let c = controls.clone();
    font.connect_selected_notify(move |d| {
        let i = d.selected() as usize;
        let family = (i > 0).then(|| families.get(i).cloned()).flatten();
        c.change(|a| a.font_family = family);
    });
    row(content, "Font", &font);

    let mode = gtk::DropDown::from_strings(&MODES.map(|(_, label)| label));
    let selected = MODES.iter().position(|(m, _)| *m == now.reading_mode()).unwrap_or(0);
    mode.set_selected(selected as u32);
    let c = controls.clone();
    mode.connect_selected_notify(move |d| {
        if let Some(&(mode, _)) = MODES.get(d.selected() as usize) {
            c.change(|a| a.set_reading_mode(mode));
        }
    });
    row(content, "Cách đọc", &mode);

    let size = gtk::SpinButton::with_range(10.0, 40.0, 1.0);
    size.set_value(f64::from(now.font_size));
    let c = controls.clone();
    size.connect_value_changed(move |s| c.change(|a| a.font_size = s.value_as_int() as u32));
    row(content, "Cỡ chữ", &size);

    let line = slider(1.0, 2.4, 0.05, now.line_height);
    let c = controls.clone();
    line.connect_value_changed(move |s| c.change(|a| a.line_height = (s.value() * 20.0).round() / 20.0));
    row(content, "Giãn dòng", &line);

    let margin = slider(0.0, 120.0, 4.0, f64::from(now.margin));
    let c = controls.clone();
    margin.connect_value_changed(move |s| c.change(|a| a.margin = s.value().round() as u32));
    row(content, "Lề", &margin);

    let justify = gtk::CheckButton::with_label("Căn đều hai bên");
    justify.set_active(now.justify);
    let c = controls.clone();
    justify.connect_toggled(move |b| c.change(|a| a.justify = b.is_active()));
    content.append(&justify);

    let width = slider(400.0, 1400.0, 20.0, f64::from(now.max_width));
    let c = controls.clone();
    width.connect_value_changed(move |s| c.change(|a| a.max_width = s.value().round() as u32));
    row(content, "Rộng cột", &width);

    let hyphenate = gtk::CheckButton::with_label("Ngắt từ cuối dòng");
    hyphenate.set_active(now.hyphenate);
    let c = controls.clone();
    hyphenate.connect_toggled(move |b| c.change(|a| a.hyphenate = b.is_active()));
    content.append(&hyphenate);

    let invert = gtk::CheckButton::with_label("Đảo màu ảnh ở nền tối");
    invert.set_active(now.invert_images);
    let c = controls.clone();
    invert.connect_toggled(move |b| c.change(|a| a.invert_images = b.is_active()));
    content.append(&invert);
}

fn pdf_rows(content: &gtk::Box, controls: &Rc<Controls>, now: &Appearance) {
    let zoom = gtk::DropDown::from_strings(&["Vừa rộng", "Vừa trang", "Tùy chỉnh"]);
    let percent = gtk::SpinButton::with_range(30.0, 400.0, 10.0);
    let (selected, value) = match now.pdf_zoom {
        PdfZoom::FitWidth => (0, 100),
        PdfZoom::FitPage => (1, 100),
        PdfZoom::Percent(p) => (2, p),
    };
    zoom.set_selected(selected);
    percent.set_value(f64::from(value));
    let (c, spin) = (controls.clone(), percent.clone());
    zoom.connect_selected_notify(move |d| {
        let zoom = match d.selected() {
            0 => PdfZoom::FitWidth,
            1 => PdfZoom::FitPage,
            _ => PdfZoom::Percent(spin.value_as_int() as u32),
        };
        c.change(|a| a.pdf_zoom = zoom);
    });
    let (c, list) = (controls.clone(), zoom.clone());
    percent.connect_value_changed(move |s| {
        list.set_selected(2);
        c.change(|a| a.pdf_zoom = PdfZoom::Percent(s.value_as_int() as u32));
    });
    let layout = gtk::DropDown::from_strings(&PDF_LAYOUTS.map(|(_, label)| label));
    let selected = PDF_LAYOUTS.iter().position(|(l, _)| *l == now.pdf_layout).unwrap_or(0);
    layout.set_selected(selected as u32);
    let c = controls.clone();
    layout.connect_selected_notify(move |d| {
        if let Some(&(layout, _)) = PDF_LAYOUTS.get(d.selected() as usize) {
            c.change(|a| a.pdf_layout = layout);
        }
    });
    row(content, "Cách đọc", &layout);
    row(content, "Thu phóng", &zoom);
    row(content, "Phóng %", &percent);

    let keep = gtk::CheckButton::with_label("Giữ màu gốc của trang");
    keep.set_active(now.pdf_keep_colors);
    let c = controls.clone();
    keep.connect_toggled(move |b| c.change(|a| a.pdf_keep_colors = b.is_active()));
    content.append(&keep);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Rgb;

    #[test]
    fn toolbar_css_uses_palette() {
        let css = theme_css(&Palette { bg: Rgb(255, 237, 197), fg: Rgb(91, 70, 54), dark: false });
        assert!(css.contains("background-color: #ffedc5"));
        assert!(css.contains("color: #5b4636"));
    }
}
