use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use libadwaita as adw;

use ridbuk::store::{Store, adopt_dir};
use ridbuk::ui::window::ReaderWindow;

const APP_ID: &str = "io.github.ridbuk.Ridbuk";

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
            let dirs = [glib::user_config_dir(), glib::user_data_dir()];
            // App từng tên là Readbok: nhận lại cài đặt, thư viện và ghi chú cũ.
            for dir in &dirs {
                adopt_dir(&dir.join("readbok"), &dir.join("ridbuk"));
            }
            let [config, data] = dirs.map(|d| d.join("ridbuk"));
            let store = Store::new(config, data);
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
