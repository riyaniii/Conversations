use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use gtk::glib::subclass::Signal;

use crate::application::ConversationsApplication;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct StatusSheet {
        pub closed: std::cell::Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for StatusSheet {
        const NAME: &'static str = "ConversationsStatusSheet";
        type Type = super::StatusSheet;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.add_binding(gtk::gdk::Key::Escape, gtk::gdk::ModifierType::empty(), |sheet| {
                sheet.close();
                glib::Propagation::Stop
            });
        }
    }

    impl ObjectImpl for StatusSheet {
        fn signals() -> &'static [Signal] {
            static SIGNALS: std::sync::OnceLock<Vec<Signal>> = std::sync::OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("closed").build()])
        }
    }

    impl WidgetImpl for StatusSheet {
        fn unrealize(&self) {
            self.obj().finish();
            self.parent_unrealize();
        }
    }

    impl BinImpl for StatusSheet {}
}

glib::wrapper! {
    pub struct StatusSheet(ObjectSubclass<imp::StatusSheet>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for StatusSheet {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl StatusSheet {
    fn finish(&self) {
        if !self.imp().closed.replace(true) {
            self.emit_by_name::<()>("closed", &[]);
        }
    }

    pub fn close(&self) {
        self.finish();
        if let Some(window) = ConversationsApplication::instance().window() {
            window.close_detail(self.upcast_ref());
        }
    }

    pub fn present(&self, _parent: Option<&impl IsA<gtk::Widget>>) {
        self.set_focusable(true);
        if let Some(window) = ConversationsApplication::instance().window() {
            window.show_detail(self.upcast_ref());
        }
    }

    pub fn connect_closed<F: Fn(&Self) + 'static>(&self, run: F) -> glib::SignalHandlerId {
        self.connect_local("closed", false, move |values| {
            let sheet = values[0].get::<Self>().expect("a status sheet");
            run(&sheet);
            None
        })
    }
}
