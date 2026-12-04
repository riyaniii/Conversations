use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gio, glib};

use crate::application::ConversationsApplication;
use crate::constants::DONATE_URL;

const REMINDER_INTERVAL: i64 = 30 * 24 * 60 * 60;

pub fn reminder_due(settings: &gio::Settings) -> bool {
    whatsapp::util::now() - settings.int64("donate-reminder-at") >= REMINDER_INTERVAL
}

fn remember_reminder(settings: &gio::Settings) {
    let _ = settings.set_int64("donate-reminder-at", whatsapp::util::now());
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/components/donate.ui")]
    pub struct DonateDialog {}

    #[glib::object_subclass]
    impl ObjectSubclass for DonateDialog {
        const NAME: &'static str = "ConversationsDonateDialog";
        type Type = super::DonateDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl DonateDialog {
        #[template_callback]
        fn on_donate_clicked(&self) {
            let obj = self.obj();
            gtk::UriLauncher::new(DONATE_URL).launch(
                obj.root().and_downcast_ref::<gtk::Window>(),
                gio::Cancellable::NONE,
                |_| {},
            );
            obj.close();
        }

        #[template_callback]
        fn on_later_clicked(&self) {
            self.obj().close();
        }
    }

    impl ObjectImpl for DonateDialog {
        fn constructed(&self) {
            self.parent_constructed();
            remember_reminder(&ConversationsApplication::instance().settings());
        }
    }

    impl WidgetImpl for DonateDialog {}
    impl AdwDialogImpl for DonateDialog {}
}

glib::wrapper! {
    pub struct DonateDialog(ObjectSubclass<imp::DonateDialog>)
        @extends gtk::Widget, adw::Dialog,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl DonateDialog {
    pub fn new() -> Self {
        glib::Object::new()
    }
}
