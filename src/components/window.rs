use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gio, glib};

use crate::application::ConversationsApplication;
use crate::integrations::{WhatsApp, LinkState};
use crate::pages::calls::CallsPage;
use crate::pages::chats::ChatsPage;
use crate::pages::communities::CommunitiesPage;
use crate::pages::conversation::ConversationPage;
use crate::pages::login::LoginPage;
use crate::pages::updates::UpdatesPage;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/components/window.ui")]
    pub struct ConversationsWindow {
        #[template_child]
        pub toast_overlay: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub login_page: TemplateChild<LoginPage>,
        #[template_child]
        pub split_view: TemplateChild<adw::NavigationSplitView>,
        #[template_child]
        pub sidebar_navigation: TemplateChild<adw::NavigationView>,
        #[template_child]
        pub sidebar_stack: TemplateChild<adw::ViewStack>,
        #[template_child]
        pub content_page: TemplateChild<adw::NavigationPage>,
        #[template_child]
        pub chats_stack_page: TemplateChild<adw::ViewStackPage>,
        #[template_child]
        pub updates_stack_page: TemplateChild<adw::ViewStackPage>,
        #[template_child]
        pub chats_page: TemplateChild<ChatsPage>,
        #[template_child]
        pub updates_page: TemplateChild<UpdatesPage>,
        #[template_child]
        pub conversation_page: TemplateChild<ConversationPage>,
        #[template_child]
        pub content_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub detail_bin: TemplateChild<adw::Bin>,
        #[template_child]
        pub failed_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub start_over_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub unlock_entry: TemplateChild<adw::PasswordEntryRow>,
        pub locked: std::cell::Cell<bool>,
        pub away_since: std::cell::Cell<Option<std::time::Instant>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ConversationsWindow {
        const NAME: &'static str = "ConversationsWindow";
        type Type = super::ConversationsWindow;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            LoginPage::ensure_type();
            ChatsPage::ensure_type();
            UpdatesPage::ensure_type();
            CommunitiesPage::ensure_type();
            CallsPage::ensure_type();
            ConversationPage::ensure_type();
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl ConversationsWindow {
        #[template_callback]
        fn on_chat_activated(&self, chat: String) {
            self.obj().show_chat(&chat);
        }

        #[template_callback]
        fn on_unlock_activated(&self) {
            let obj = self.obj();
            let stored = ConversationsApplication::instance().settings().string("app-lock");
            if crate::app_lock::verify(&stored, &self.unlock_entry.text()) {
                self.unlock_entry.set_text("");
                self.locked.set(false);
                obj.update_page();
            } else {
                self.unlock_entry.add_css_class("error");
                obj.toast(&gettext("Wrong code"));
            }
        }

        #[template_callback]
        fn on_start_over_clicked(&self) {
            let dialog = adw::AlertDialog::new(
                Some(&gettext("Start Over?")),
                Some(&gettext("Your saved chats cannot be unlocked. Starting over sets them aside, without deleting them, and lets you link Conversations again.")),
            );
            dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("start", &gettext("_Start Over"))]);
            dialog.set_response_appearance("start", adw::ResponseAppearance::Destructive);
            dialog.set_close_response("cancel");
            dialog.connect_response(Some("start"), |_, _| {
                ConversationsApplication::instance().whatsapp().start_over_archive();
            });
            dialog.present(Some(&*self.obj()));
        }

        #[template_callback]
        fn on_retry_clicked(&self) {
            let client = self.obj().whatsapp();
            client.send(whatsapp::backend::Command::Reconnect);
        }
    }

    impl ObjectImpl for ConversationsWindow {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.restore_size();
            obj.setup_main();
            let escape = gtk::EventControllerKey::new();
            escape.set_propagation_phase(gtk::PropagationPhase::Capture);
            escape.connect_key_pressed(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, key, _, _| {
                    if key != gtk::gdk::Key::Escape {
                        return glib::Propagation::Proceed;
                    }
                    match obj.visible_dialog() {
                        Some(dialog) if dialog.can_close() => {
                            dialog.close();
                            glib::Propagation::Stop
                        }
                        Some(_) => glib::Propagation::Proceed,
                        None => {
                            if obj.close_any_detail() {
                                glib::Propagation::Stop
                            } else {
                                glib::Propagation::Proceed
                            }
                        }
                    }
                }
            ));
            obj.add_controller(escape);
            let close_dialog = gio::SimpleAction::new("close-dialog", None);
            close_dialog.set_enabled(false);
            close_dialog.connect_activate(glib::clone!(
                #[weak]
                obj,
                move |_, _| {
                    if let Some(dialog) = obj.visible_dialog().filter(|dialog| dialog.can_close()) {
                        dialog.close();
                    }
                }
            ));
            obj.add_action(&close_dialog);
            obj.connect_visible_dialog_notify(glib::clone!(
                #[weak]
                close_dialog,
                move |window| close_dialog.set_enabled(window.visible_dialog().is_some())
            ));
            let client = obj.whatsapp();
            client.connect_link_state_notify(glib::clone!(
                #[weak]
                obj,
                move |_| obj.update_page()
            ));
            client.connect_ready_notify(glib::clone!(
                #[weak]
                obj,
                move |_| obj.update_page()
            ));
            client.connect_link_error_notify(glib::clone!(
                #[weak]
                obj,
                move |client| {
                    let imp = obj.imp();
                    imp.failed_page.set_description(Some(&client.link_error()));
                    imp.start_over_button.set_visible(client.archive_unreadable());
                }
            ));
            let settings = ConversationsApplication::instance().settings();
            self.locked.set(!settings.string("app-lock").is_empty());
            obj.connect_is_active_notify(|window| window.check_lock());
            self.unlock_entry.connect_changed(|entry| entry.remove_css_class("error"));
            obj.update_page();
            let settings = ConversationsApplication::instance().settings();
            settings
                .bind("run-in-background", &*obj, "hide-on-close")
                .get()
                .build();
        }
    }

    impl WidgetImpl for ConversationsWindow {}

    impl WindowImpl for ConversationsWindow {
        fn close_request(&self) -> glib::Propagation {
            self.obj().save_size();
            self.conversation_page.save_draft();
            self.parent_close_request()
        }
    }

    impl ApplicationWindowImpl for ConversationsWindow {}
    impl AdwApplicationWindowImpl for ConversationsWindow {}
}

glib::wrapper! {
    pub struct ConversationsWindow(ObjectSubclass<imp::ConversationsWindow>)
        @extends gtk::Widget, gtk::Window, gtk::ApplicationWindow, adw::ApplicationWindow,
        @implements gtk::gio::ActionGroup, gtk::gio::ActionMap, gtk::Accessible, gtk::Buildable,
            gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl ConversationsWindow {
    pub fn new(application: &ConversationsApplication) -> Self {
        glib::Object::builder().property("application", application).build()
    }

    pub fn whatsapp(&self) -> WhatsApp {
        ConversationsApplication::instance().whatsapp()
    }

    pub fn toast(&self, message: &str) {
        let toast = adw::Toast::new(message);
        toast.set_use_markup(false);
        self.imp().toast_overlay.add_toast(toast);
    }

    pub fn show_detail(&self, widget: &gtk::Widget) {
        let imp = self.imp();
        imp.detail_bin.set_child(Some(widget));
        imp.content_stack.set_visible_child_name("detail");
        imp.split_view.set_show_content(true);
        widget.grab_focus();
    }

    fn close_any_detail(&self) -> bool {
        let imp = self.imp();
        if imp.content_stack.visible_child_name().as_deref() != Some("detail") {
            return false;
        }
        match imp.detail_bin.child() {
            Some(child) => {
                if let Some(sheet) = child.downcast_ref::<crate::pages::updates::composer::StatusSheet>() {
                    sheet.close();
                } else {
                    self.close_detail(&child);
                }
                true
            }
            None => false,
        }
    }

    pub fn close_detail(&self, widget: &gtk::Widget) {
        let imp = self.imp();
        if imp.detail_bin.child().as_ref() != Some(widget) {
            return;
        }
        imp.content_stack.set_visible_child_name("conversation");
        imp.detail_bin.set_child(gtk::Widget::NONE);
        if imp.split_view.is_collapsed() {
            imp.split_view.set_show_content(false);
        }
    }

    pub fn show_chat(&self, chat: &str) {
        let imp = self.imp();
        imp.content_stack.set_visible_child_name("conversation");
        imp.detail_bin.set_child(gtk::Widget::NONE);
        imp.conversation_page.set_chat(Some(chat));
        imp.chats_page.select(chat);
        imp.split_view.set_show_content(true);
    }

    pub fn reply_to(&self, chat: &str, id: &str) {
        self.show_chat(chat);
        let _ = self.imp().conversation_page.activate_action("conversation.reply", Some(&id.to_variant()));
    }

    pub fn new_chat(&self) {
        let imp = self.imp();
        imp.sidebar_stack.set_visible_child_name("chats");
        imp.split_view.set_show_content(false);
        let _ = imp.chats_page.activate_action("chats.new-chat", None);
    }

    pub fn show_calls(&self) {
        let imp = self.imp();
        imp.sidebar_stack.set_visible_child_name("calls");
        imp.split_view.set_show_content(false);
    }

    pub fn search_chats(&self, text: &str) {
        let imp = self.imp();
        imp.sidebar_stack.set_visible_child_name("chats");
        imp.split_view.set_show_content(false);
        imp.chats_page.search_for(text);
    }

    pub fn jump_to(&self, id: &str) {
        let _ = self.imp().conversation_page.activate_action("conversation.jump-to", Some(&id.to_variant()));
    }

    pub fn update_badges(&self) {
        let imp = self.imp();
        let unread = ConversationsApplication::instance().whatsapp().unread_chats();
        imp.chats_stack_page.set_badge_number(unread as u32);
        imp.updates_stack_page.set_needs_attention(imp.updates_page.unseen() > 0);
    }

    fn shows_chat(&self, chat: &str) -> bool {
        let imp = self.imp();
        imp.conversation_page.chat().as_deref() == Some(chat)
            && (!imp.split_view.is_collapsed() || imp.split_view.shows_content())
    }

    fn setup_main(&self) {
        let obj = self.clone();
        obj.imp().conversation_page.connect_notify_local(
            Some("title"),
            glib::clone!(
                #[weak]
                obj,
                move |page, _| {
                    let title: String = page.property("title");
                    obj.imp().content_page.set_title(&title);
                }
            ),
        );
        obj.imp().split_view.connect_show_content_notify(glib::clone!(
            #[weak]
            obj,
            move |split_view| {
                if split_view.is_collapsed() && !split_view.shows_content() {
                    obj.imp().chats_page.unselect();
                }
            }
        ));
        let client = ConversationsApplication::instance().whatsapp();
        let reopen = glib::clone!(
            #[weak]
            obj,
            move |client: &crate::integrations::WhatsApp| {
                if !client.ready() || obj.imp().conversation_page.chat().is_some() {
                    return;
                }
                let last = client.settings().string("last-chat");
                if !last.is_empty() && client.chat(&last).is_some() && !obj.imp().split_view.is_collapsed() {
                    obj.show_chat(&last);
                }
            }
        );
        reopen(&client);
        client.connect_ready_notify(reopen);
        client.connect_closure(
            "changed",
            false,
            glib::closure_local!(
                #[weak]
                obj,
                move |_: crate::integrations::WhatsApp| obj.update_badges()
            ),
        );
        client.connect_closure(
            "chat-removed",
            false,
            glib::closure_local!(
                #[weak]
                obj,
                move |_: crate::integrations::WhatsApp, chat: String| {
                    if obj.imp().conversation_page.chat().as_deref() == Some(chat.as_str()) {
                        obj.imp().conversation_page.set_chat(None);
                        obj.imp().split_view.set_show_content(false);
                    }
                }
            ),
        );
    }

    pub fn is_showing_chat(&self, chat: &str) -> bool {
        self.imp().stack.visible_child_name().as_deref() == Some("main")
            && self.shows_chat(chat)
    }

    pub fn is_locked(&self) -> bool {
        self.imp().locked.get()
    }

    pub fn lock(&self) {
        if ConversationsApplication::instance().settings().string("app-lock").is_empty() {
            return;
        }
        self.imp().locked.set(true);
        self.update_page();
    }

    fn check_lock(&self) {
        let imp = self.imp();
        if !self.is_active() {
            imp.away_since.set(Some(std::time::Instant::now()));
            return;
        }
        let settings = ConversationsApplication::instance().settings();
        let minutes = settings.int("app-lock-after");
        if let Some(since) = imp.away_since.take() {
            if minutes > 0 && since.elapsed().as_secs() >= minutes as u64 * 60 {
                self.lock();
            }
        }
    }

    fn update_page(&self) {
        let client = self.whatsapp();
        if self.imp().locked.get() {
            self.imp().stack.set_visible_child_name("locked");
            self.imp().unlock_entry.grab_focus();
            return;
        }
        let page = match client.link_state() {
            LinkState::Unlinked | LinkState::LoggedOut => "login",
            LinkState::Failed => "failed",
            LinkState::Starting if !client.ready() => "loading",
            _ => "main",
        };
        let stack = &self.imp().stack;
        if stack.visible_child_name().as_deref() == Some("main") && page == "login" {
            self.toast(&gettext("This computer was unlinked from WhatsApp"));
        }
        stack.set_visible_child_name(page);
    }

    fn restore_size(&self) {
        let settings = ConversationsApplication::instance().settings();
        self.set_default_size(settings.int("window-width"), settings.int("window-height"));
        if settings.boolean("window-maximized") {
            self.maximize();
        }
    }

    fn save_size(&self) {
        let settings = ConversationsApplication::instance().settings();
        let (width, height) = self.default_size();
        let _ = settings.set_int("window-width", width);
        let _ = settings.set_int("window-height", height);
        let _ = settings.set_boolean("window-maximized", self.is_maximized());
    }
}
