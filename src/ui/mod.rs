pub mod appearance;
pub mod library;
pub mod selection;
pub mod sidebar;
pub mod window;
mod translation;

use gtk4 as gtk;

/// Sau khi dùng một danh sách thả xuống bên trong bảng, GTK vẫn chuyển cú bấm ra ngoài
/// vào bảng mà không đóng nó: cả cửa sổ như bị khóa tới khi bấm Esc. Tự đóng lấy.
pub fn close_on_outside_press(popover: &impl gtk::prelude::IsA<gtk::Popover>) {
    use gtk::prelude::*;
    let popover: gtk::Popover = popover.clone().upcast();
    let watch = gtk::EventControllerLegacy::new();
    watch.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = popover.downgrade();
    watch.connect_event(move |_, event| {
        use gtk::gdk::EventType;
        let press = matches!(event.event_type(), EventType::ButtonPress | EventType::TouchBegin);
        let Some(popover) = weak.upgrade().filter(|_| press) else {
            return gtk::glib::Propagation::Proceed;
        };
        // Bấm trên chính cửa sổ, không phải trên bảng hay danh sách thả xuống của nó.
        let window = popover.root().and_then(|root| root.surface());
        if window.is_some() && event.surface() == window {
            popover.popdown();
            return gtk::glib::Propagation::Stop;
        }
        gtk::glib::Propagation::Proceed
    });
    popover.add_controller(watch);
}
