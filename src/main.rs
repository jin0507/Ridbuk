use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use libadwaita as adw;

use readbok::store::Store;
use readbok::ui::window::ReaderWindow;

const APP_ID: &str = "io.github.readbok.Readbok";

fn main() -> glib::ExitCode {
    // GApplication lo việc chỉ có một tiến trình: lần chạy sau chuyển file sang đây.
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    let window: Rc<RefCell<Option<ReaderWindow>>> = Rc::default();
    let get = move |app: &adw::Application| {
        let mut slot = window.borrow_mut();
        // Cửa sổ đã đóng thì tạo lại.
        if app.windows().is_empty() {
            *slot = None;
        }
        slot.get_or_insert_with(|| {
            let store = Store::new(
                glib::user_config_dir().join("readbok"),
                glib::user_data_dir().join("readbok"),
            );
            ReaderWindow::new(app, Rc::new(store))
        })
        .clone()
    };
    let get = Rc::new(get);
    let activate = get.clone();
    app.connect_activate(move |app| activate(app).present());
    app.connect_open(move |app, files, _| {
        let window = get(app);
        window.present();
        if let Some(path) = files.first().and_then(|f| f.path()) {
            window.open_file(&path);
        }
    });
    app.run()
}
