use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;

use crate::application::ConversationsApplication;
use crate::integrations::WhatsApp;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/pages/login/page.ui")]
    pub struct LoginPage {
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub qr_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub qr_picture: TemplateChild<gtk::Image>,
        #[template_child]
        pub phone_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub code_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub code_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub code_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub code_first: TemplateChild<gtk::Box>,
        #[template_child]
        pub code_second: TemplateChild<gtk::Box>,
        #[template_child]
        pub number_label: TemplateChild<gtk::Label>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LoginPage {
        const NAME: &'static str = "ConversationsLoginPage";
        type Type = super::LoginPage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl LoginPage {
        #[template_callback]
        fn on_use_phone_clicked(&self) {
            self.stack.set_visible_child_name("phone");
            self.phone_row.grab_focus();
        }

        #[template_callback]
        fn on_use_qr_clicked(&self) {
            self.stack.set_visible_child_name("qr");
        }

        #[template_callback]
        fn on_phone_changed(&self) {
            self.code_button.set_sensitive(super::phone_digits(&self.phone_row.text()).len() >= 7);
        }

        #[template_callback]
        fn on_get_code_clicked(&self) {
            let digits = super::phone_digits(&self.phone_row.text());
            if digits.len() < 7 {
                return;
            }
            self.code_stack.set_visible_child_name("waiting");
            self.number_label.set_label(&format!("+{digits}"));
            self.stack.set_visible_child_name("code");
            self.obj().whatsapp().pair_with_phone(&digits);
        }
    }

    impl ObjectImpl for LoginPage {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            let client = obj.whatsapp();
            client.connect_qr_code_notify(glib::clone!(
                #[weak]
                obj,
                move |client| obj.show_qr(&client.qr_code())
            ));
            client.connect_pair_code_notify(glib::clone!(
                #[weak]
                obj,
                move |client| obj.show_pair_code(&client.pair_code())
            ));
            obj.show_qr(&client.qr_code());
        }
    }

    impl WidgetImpl for LoginPage {}
    impl BinImpl for LoginPage {}
}

glib::wrapper! {
    pub struct LoginPage(ObjectSubclass<imp::LoginPage>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

fn phone_digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

impl LoginPage {
    fn whatsapp(&self) -> WhatsApp {
        ConversationsApplication::instance().whatsapp()
    }

    fn show_qr(&self, data: &str) {
        let imp = self.imp();
        match crate::components::qr_texture(data) {
            Some(texture) => {
                imp.qr_picture.set_paintable(Some(&texture));
                imp.qr_stack.set_visible_child_name("code");
            }
            None => imp.qr_stack.set_visible_child_name("waiting"),
        }
    }

    fn show_pair_code(&self, code: &str) {
        let imp = self.imp();
        if code.is_empty() {
            imp.code_stack.set_visible_child_name("waiting");
            return;
        }
        for group in [&*imp.code_first, &*imp.code_second] {
            while let Some(child) = group.first_child() {
                group.remove(&child);
            }
        }
        let half = code.chars().count().div_ceil(2);
        for (index, character) in code.chars().enumerate() {
            let label = gtk::Label::builder()
                .label(character.to_string())
                .css_classes(["title-1", "monospace"])
                .hexpand(true)
                .build();
            let cell = gtk::Box::builder()
                .width_request(44)
                .height_request(56)
                .css_classes(["card"])
                .build();
            cell.append(&label);
            if index < half {
                imp.code_first.append(&cell);
            } else {
                imp.code_second.append(&cell);
            }
        }
        imp.code_box.update_property(&[gtk::accessible::Property::Label(code)]);
        imp.code_stack.set_visible_child_name("code");
    }
}
