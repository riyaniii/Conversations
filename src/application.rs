use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gio, glib};

use crate::background::Background;
use crate::components::{CallDialog, ConversationsWindow, donate};
use crate::inline_reply::{self, InlineReply};
use crate::launcher::Launcher;
use crate::config::VERSION;
use crate::constants::{APPLICATION_ID, DONATE_URL, RESOURCE_PATH, WEBSITE};
use crate::integrations::{ChatObject, WhatsApp, LinkState, MessageObject, summary};

mod imp {
    use super::*;

    pub struct ConversationsApplication {
        pub settings: gio::Settings,
        pub client: WhatsApp,
        pub window: glib::WeakRef<ConversationsWindow>,
        pub hold: RefCell<Option<gio::ApplicationHoldGuard>>,
        pub call_dialog: glib::WeakRef<CallDialog>,
        pub inline_reply: InlineReply,
        pub background: Background,
        pub launcher: Launcher,
        pub call_inhibit: Cell<u32>,
        pub search_provider: RefCell<Option<gio::RegistrationId>>,
        pub background_start: Cell<bool>,
    }

    impl Default for ConversationsApplication {
        fn default() -> Self {
            Self {
                settings: gio::Settings::new(APPLICATION_ID),
                client: WhatsApp::default(),
                window: glib::WeakRef::new(),
                hold: RefCell::default(),
                call_dialog: glib::WeakRef::new(),
                inline_reply: InlineReply::default(),
                background: Background::default(),
                launcher: Launcher::default(),
                call_inhibit: Cell::default(),
                search_provider: RefCell::default(),
                background_start: Cell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ConversationsApplication {
        const NAME: &'static str = "ConversationsApplication";
        type Type = super::ConversationsApplication;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for ConversationsApplication {
        fn constructed(&self) {
            self.parent_constructed();
            let app = self.obj();
            app.setup_actions();
            app.watch_client();
            app.add_main_option(
                "background",
                glib::Char::from(0),
                glib::OptionFlags::NONE,
                glib::OptionArg::None,
                &gettext("Start without opening a window"),
                None,
            );
            for key in ["run-in-background", "run-on-startup"] {
                self.settings.connect_changed(
                    Some(key),
                    glib::clone!(
                        #[weak]
                        app,
                        move |_, _| {
                            app.update_background();
                            app.request_background();
                        }
                    ),
                );
            }
        }
    }

    impl ApplicationImpl for ConversationsApplication {
        fn startup(&self) {
            self.parent_startup();
            self.client.start();
            let app = self.obj();
            app.update_background();
            if self.settings.boolean("run-in-background") {
                app.request_background();
            }
            self.inline_reply.start(|chat, id, text| {
                let app = super::ConversationsApplication::instance();
                app.whatsapp().send_text(&chat, text, Some(id));
                app.whatsapp().mark_read(&chat);
                app.withdraw_notification(&chat);
            });
            app.update_status();
            app.install_text_scale();
        }

        fn activate(&self) {
            if self.background_start.replace(false) && self.settings.boolean("run-in-background") {
                return;
            }
            self.obj().open_window();
        }

        fn handle_local_options(&self, options: &glib::VariantDict) -> std::ops::ControlFlow<glib::ExitCode> {
            if options.contains("background") {
                self.background_start.set(true);
            }
            self.parent_handle_local_options(options)
        }

        fn dbus_register(&self, connection: &gio::DBusConnection, object_path: &str) -> Result<(), glib::Error> {
            self.parent_dbus_register(connection, object_path)?;
            match crate::search_provider::register(connection, object_path) {
                Ok(id) => {
                    self.search_provider.replace(Some(id));
                }
                Err(error) => log::warn!("could not register the search provider: {error}"),
            }
            Ok(())
        }

        fn dbus_unregister(&self, connection: &gio::DBusConnection, object_path: &str) {
            if let Some(id) = self.search_provider.take() {
                let _ = connection.unregister_object(id);
            }
            self.parent_dbus_unregister(connection, object_path);
        }

        fn shutdown(&self) {
            self.client.shutdown();
            self.parent_shutdown();
        }
    }

    impl GtkApplicationImpl for ConversationsApplication {}
    impl AdwApplicationImpl for ConversationsApplication {}
}

glib::wrapper! {
    pub struct ConversationsApplication(ObjectSubclass<imp::ConversationsApplication>)
        @extends gio::Application, gtk::Application, adw::Application,
        @implements gio::ActionGroup, gio::ActionMap;
}

impl ConversationsApplication {
    pub fn new() -> Self {
        glib::Object::builder()
            .property("application-id", APPLICATION_ID)
            .property("flags", gio::ApplicationFlags::empty())
            .property("resource-base-path", RESOURCE_PATH)
            .build()
    }

    pub fn instance() -> Self {
        gio::Application::default()
            .and_downcast::<Self>()
            .expect("the application is a ConversationsApplication")
    }

    pub fn whatsapp(&self) -> WhatsApp {
        self.imp().client.clone()
    }

    pub fn settings(&self) -> gio::Settings {
        self.imp().settings.clone()
    }

    pub fn window(&self) -> Option<ConversationsWindow> {
        self.imp().window.upgrade()
    }

    pub fn open_window(&self) -> ConversationsWindow {
        if let Some(window) = self.window() {
            window.present();
            return window;
        }
        let window = ConversationsWindow::new(self);
        self.imp().window.set(Some(&window));
        window.present();
        self.remind_to_donate();
        window
    }

    fn update_background(&self) {
        let background = self.imp().settings.boolean("run-in-background");
        if background {
            if self.imp().hold.borrow().is_none() {
                self.imp().hold.replace(Some(self.hold()));
            }
        } else {
            self.imp().hold.take();
        }
    }

    fn install_text_scale(&self) {
        let Some(gtk_settings) = gtk::Settings::default() else {
            return;
        };
        let base = gtk_settings.property::<i32>("gtk-xft-dpi");
        let base = if base <= 0 { 96 * 1024 } else { base };
        apply_text_scale(&self.imp().settings, &gtk_settings, base);
        self.imp().settings.connect_changed(
            Some("text-scale"),
            glib::clone!(
                #[weak]
                gtk_settings,
                move |settings, _| apply_text_scale(settings, &gtk_settings, base)
            ),
        );
    }

    fn setup_actions(&self) {
        let quit = gio::ActionEntry::builder("quit")
            .activate(|app: &Self, _, _| {
                app.imp().hold.take();
                app.quit();
            })
            .build();
        let about = gio::ActionEntry::builder("about")
            .activate(|app: &Self, _, _| app.show_about())
            .build();
        let preferences = gio::ActionEntry::builder("preferences")
            .activate(|app: &Self, _, _| {
                if let Some(window) = app.window() {
                    crate::pages::preferences::PreferencesDialog::new().present(Some(&window));
                }
            })
            .build();
        let shortcuts = gio::ActionEntry::builder("shortcuts")
            .activate(|app: &Self, _, _| {
                crate::components::build_shortcuts().present(app.active_window().as_ref());
            })
            .build();
        let donate = gio::ActionEntry::builder("donate")
            .activate(|app: &Self, _, _| app.show_donate())
            .build();
        let open_chat = gio::ActionEntry::builder("open-chat")
            .parameter_type(Some(glib::VariantTy::STRING))
            .activate(|app: &Self, _, parameter| {
                let Some(chat) = parameter.and_then(|value| value.get::<String>()) else {
                    return;
                };
                app.open_window().show_chat(&chat);
            })
            .build();
        let mark_read = gio::ActionEntry::builder("mark-read")
            .parameter_type(Some(glib::VariantTy::STRING))
            .activate(|app: &Self, _, parameter| {
                let Some(chat) = parameter.and_then(|value| value.get::<String>()) else {
                    return;
                };
                app.whatsapp().mark_read(&chat);
                app.withdraw_notification(&chat);
                app.withdraw_notification(&format!("{chat}:reaction"));
            })
            .build();
        let reply_to = gio::ActionEntry::builder("reply-to")
            .parameter_type(Some(glib::VariantTy::new("(ss)").expect("a valid type")))
            .activate(|app: &Self, _, parameter| {
                let Some((chat, id)) = parameter.and_then(|value| value.get::<(String, String)>()) else {
                    return;
                };
                app.withdraw_notification(&chat);
                app.open_window().reply_to(&chat, &id);
            })
            .build();
        let new_chat = gio::ActionEntry::builder("new-chat")
            .activate(|app: &Self, _, _| app.open_window().new_chat())
            .build();
        let show_calls = gio::ActionEntry::builder("show-calls")
            .activate(|app: &Self, _, _| app.open_window().show_calls())
            .build();
        let answer = gio::ActionEntry::builder("answer-call")
            .activate(|app: &Self, _, _| {
                app.open_window();
                app.whatsapp().send(whatsapp::backend::Command::AnswerCall);
            })
            .build();
        let decline = gio::ActionEntry::builder("decline-call")
            .activate(|app: &Self, _, _| app.whatsapp().send(whatsapp::backend::Command::DeclineCall))
            .build();
        let lock = gio::ActionEntry::builder("lock")
            .activate(|app: &Self, _, _| {
                if let Some(window) = app.window() {
                    window.lock();
                }
            })
            .build();
        self.add_action_entries([quit, about, preferences, shortcuts, donate, open_chat, mark_read, reply_to, new_chat, show_calls, answer, decline, lock]);
        self.set_accels_for_action("app.lock", &["<Control>l"]);
        self.set_accels_for_action("app.quit", &["<Control>q"]);
        self.set_accels_for_action("app.preferences", &["<Control>comma"]);
        self.set_accels_for_action("app.shortcuts", &["<Control>question"]);
        self.set_accels_for_action("window.close", &["<Control>w"]);
        self.set_accels_for_action("win.close-dialog", &["Escape"]);
    }

    fn watch_client(&self) {
        let client = self.whatsapp();
        client.connect_closure(
            "incoming",
            false,
            glib::closure_local!(
                #[weak(rename_to = app)]
                self,
                move |_: WhatsApp, chat: ChatObject, message: MessageObject| app.notify_message(&chat, &message)
            ),
        );
        client.connect_closure(
            "username-found",
            false,
            glib::closure_local!(
                #[weak(rename_to = app)]
                self,
                move |_: WhatsApp, username: String, outcome: String, chat: String| {
                    let Some(window) = app.window() else {
                        return;
                    };
                    match outcome.as_str() {
                        "found" => window.show_chat(&chat),
                        "key" => crate::actions::username_key(window.upcast_ref(), &username),
                        "missing" => window.toast(&gettext("No one on WhatsApp has the username @{}").replace("{}", &username)),
                        _ => window.toast(&gettext("Could not look up @{}").replace("{}", &username)),
                    }
                }
            ),
        );
        client.connect_closure(
            "reacted",
            false,
            glib::closure_local!(
                #[weak(rename_to = app)]
                self,
                move |_: WhatsApp, chat: String, id: String, sender: String, emoji: String| {
                    app.notify_reaction(&chat, &id, &sender, &emoji)
                }
            ),
        );
        client.connect_closure(
            "toast",
            false,
            glib::closure_local!(
                #[weak(rename_to = app)]
                self,
                move |_: WhatsApp, message: String| {
                    if let Some(window) = app.window() {
                        window.toast(&message);
                    }
                }
            ),
        );
        client.connect_closure(
            "call-changed",
            false,
            glib::closure_local!(
                #[weak(rename_to = app)]
                self,
                move |_: WhatsApp| app.show_call()
            ),
        );
        client.connect_closure(
            "call-video",
            false,
            glib::closure_local!(
                #[weak(rename_to = app)]
                self,
                move |_: WhatsApp| {
                    if let Some(dialog) = app.imp().call_dialog.upgrade() {
                        dialog.update_video();
                    }
                }
            ),
        );
        client.connect_closure(
            "alert",
            false,
            glib::closure_local!(
                #[weak(rename_to = app)]
                self,
                move |_: WhatsApp, id: String, title: String, body: String| app.alert(&id, &title, &body)
            ),
        );
        client.connect_link_state_notify(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |client| {
                if client.link_state() == LinkState::LoggedOut {
                    app.withdraw_all_notifications();
                }
                app.update_status();
            }
        ));
        client.connect_closure(
            "changed",
            false,
            glib::closure_local!(
                #[weak(rename_to = app)]
                self,
                move |_: WhatsApp| app.update_status()
            ),
        );
    }

    fn show_call(&self) {
        let call = self.whatsapp().call();
        self.inhibit_for_call(call.as_ref().is_some_and(|call| call.phase.is_live()));
        let Some(call) = call else {
            return;
        };
        let incoming = call.phase == whatsapp::calls::CallPhase::Incoming;
        let dialog = match self.imp().call_dialog.upgrade() {
            Some(dialog) if !dialog.is_ended() => dialog,
            _ => {
                if matches!(call.phase, whatsapp::calls::CallPhase::Ended | whatsapp::calls::CallPhase::Failed) {
                    return;
                }
                let dialog = CallDialog::default();
                dialog.set_application(Some(self));
                dialog.present();
                self.imp().call_dialog.set(Some(&dialog));
                dialog
            }
        };
        dialog.update(&call);
        if incoming && !self.window().is_some_and(|window| window.is_active()) && !self.plus_dnd() {
            let hide = self.whatsapp().extras().settings().notify_hide_caller;
            let title = if call.video { gettext("Incoming Video Call") } else { gettext("Incoming Voice Call") };
            let notification = gio::Notification::new(&title);
            if !hide {
                notification.set_body(Some(&self.whatsapp().display_name(&call.chat)));
            }
            notification.set_category(Some("call.incoming"));
            notification.set_priority(gio::NotificationPriority::Urgent);
            notification.add_button(&gettext("Decline"), "app.decline-call");
            notification.add_button(&gettext("Answer"), "app.answer-call");
            self.send_notification(Some("call"), &notification);
        } else if !incoming {
            self.withdraw_notification("call");
        }
    }

    fn play_sound(&self, sound: &str) {
        let path = match sound {
            "none" | "" => return,
            "receive" | "alert" => std::path::PathBuf::from(crate::config::PKGDATADIR).join("sounds").join(format!("{sound}.wav")),
            file => std::path::PathBuf::from(file),
        };
        if !path.is_file() {
            return;
        }
        thread_local! {
            static PLAYING: std::cell::RefCell<Option<gtk::MediaFile>> = Default::default();
        }
        let busy = PLAYING.with(|playing| {
            playing
                .borrow()
                .as_ref()
                .is_some_and(|media| media.error().is_none() && !media.is_ended())
        });
        if busy {
            return;
        }
        let media = gtk::MediaFile::for_filename(&path);
        media.play();
        if let Some(old) = PLAYING.with(|playing| playing.replace(Some(media))) {
            glib::timeout_add_seconds_local_once(3, move || drop(old));
        }
    }

    fn message_sound(&self, chat: &ChatObject, message: &MessageObject) -> String {
        use whatsapp::settings::NotificationSound as Sound;
        let named = |sound: &Sound| match sound {
            Sound::Receive => "receive".to_owned(),
            Sound::Alert => "alert".to_owned(),
            Sound::System => "receive".to_owned(),
            Sound::None => "none".to_owned(),
            Sound::Custom(path) => path.display().to_string(),
        };
        if let Some(sound) = chat.chat().notification_sound.as_ref() {
            return named(sound);
        }
        let global = self.settings().string("notification-sound").to_string();
        let me = self.whatsapp().me_id();
        let user = |id: &str| id.split(['@', ':']).next().unwrap_or_default().to_owned();
        let data = message.message();
        let mentioned = !me.is_empty() && data.mentions.iter().any(|mention| user(&mention.id) == user(&me));
        let replied = data.quoted.as_ref().is_some_and(|quoted| !me.is_empty() && user(&quoted.sender) == user(&me));
        if (mentioned || replied) && global == "receive" {
            return "alert".to_owned();
        }
        global
    }

    fn plus_dnd(&self) -> bool {
        self.whatsapp().extras().settings().dnd_mode
    }

    fn alert(&self, id: &str, title: &str, body: &str) {
        if self.plus_dnd() || !self.settings().boolean("notifications") {
            return;
        }
        let notification = gio::Notification::new(title);
        if !body.is_empty() && !self.whatsapp().extras().settings().notify_hide_preview {
            notification.set_body(Some(body));
        }
        self.send_notification(Some(id), &notification);
        if let Some(window) = self.window() {
            if window.is_active() {
                window.toast(title);
            }
        }
    }

    fn notify_message(&self, chat: &ChatObject, message: &MessageObject) {
        let settings = self.settings();
        if !settings.boolean("notifications") || chat.muted() || chat.chat().archived || self.plus_dnd() {
            return;
        }
        let (hide_sender, hide_preview) = {
            let plus = self.whatsapp().extras();
            let plus = plus.settings();
            (plus.notify_hide_sender, plus.notify_hide_preview)
        };
        let id = chat.id();
        if let Some(window) = self.window() {
            if window.is_active() && window.is_showing_chat(&id) {
                return;
            }
        }
        let locked = self.window().is_some_and(|window| window.is_locked());
        let previews = settings.boolean("notification-previews") && !locked;
        let title = if previews && !hide_sender { chat.name() } else { gettext("New Message") };
        let notification = gio::Notification::new(&title);
        let body = (previews && !hide_preview).then(|| {
            let body = summary::one_line(&summary::message_text(&message.message()));
            match (message.sender_label(), hide_sender) {
                (Some(sender), false) => format!("{sender}: {body}"),
                _ => body,
            }
        });
        notification.set_body(body.as_deref());
        notification.set_category(Some("im.received"));
        let sound = self.message_sound(chat, message);
        self.play_sound(&sound);
        notification.set_default_action_and_target_value("app.open-chat", Some(&id.to_variant()));
        notification.add_button_with_target_value(&gettext("Mark as Read"), "app.mark-read", Some(&id.to_variant()));
        if locked {
            self.send_notification(Some(&id), &notification);
            return;
        }
        let reply = inline_reply::Message { chat: id, id: message.id(), title, body };
        self.imp().inline_reply.send(self.upcast_ref(), reply, &notification);
    }

    fn inhibit_for_call(&self, live: bool) {
        let cookie = self.imp().call_inhibit.get();
        if live && cookie == 0 {
            let flags = gtk::ApplicationInhibitFlags::IDLE
                | gtk::ApplicationInhibitFlags::SUSPEND
                | gtk::ApplicationInhibitFlags::LOGOUT;
            let cookie = self.inhibit(self.window().as_ref(), flags, Some(&gettext("A call is in progress")));
            self.imp().call_inhibit.set(cookie);
        } else if !live && cookie != 0 {
            self.uninhibit(cookie);
            self.imp().call_inhibit.set(0);
        }
    }

    fn request_background(&self) {
        let settings = self.settings();
        let autostart = settings.boolean("run-in-background") && settings.boolean("run-on-startup");
        self.imp().background.request(autostart);
    }

    fn update_status(&self) {
        let client = self.whatsapp();
        let unread = client.unread_chats();
        self.imp().launcher.set_unread(unread);
        let status = match client.link_state() {
            LinkState::Connected if unread > 0 => {
                gettextrs::ngettext("{} unread chat", "{} unread chats", unread as u32).replace("{}", &unread.to_string())
            }
            LinkState::Connected => gettext("Connected"),
            LinkState::Starting | LinkState::Connecting => gettext("Connecting…"),
            LinkState::Disconnected => gettext("Waiting for network"),
            LinkState::Unlinked | LinkState::LoggedOut => gettext("Not linked to WhatsApp"),
            LinkState::Failed => gettext("Could not open your chats"),
        };
        self.imp().background.set_status(&status);
    }

    fn notify_reaction(&self, chat_id: &str, id: &str, sender: &str, emoji: &str) {
        let settings = self.settings();
        if !settings.boolean("notifications") || !settings.boolean("notify-reactions") || self.plus_dnd() {
            return;
        }
        let client = self.whatsapp();
        let Some(chat) = client.chat(chat_id) else {
            return;
        };
        if chat.muted() || chat.chat().archived {
            return;
        }
        if let Some(window) = self.window() {
            if window.is_active() && window.is_showing_chat(chat_id) {
                return;
            }
        }
        let (hide_sender, hide_preview) = {
            let extras = client.extras();
            let extras = extras.settings();
            (extras.notify_hide_sender, extras.notify_hide_preview)
        };
        let locked = self.window().is_some_and(|window| window.is_locked());
        let previews = settings.boolean("notification-previews") && !locked;
        let notification = if previews && !hide_sender {
            let who = client.display_name(sender);
            let title = if who == chat.name() { who } else { format!("{who} @ {}", chat.name()) };
            gio::Notification::new(&title)
        } else {
            gio::Notification::new(&gettext("New Reaction"))
        };
        if previews && !hide_preview {
            let text = client
                .message(chat_id, id)
                .map(|message| summary::one_line(&summary::message_text(&message.message())))
                .unwrap_or_default();
            let body = if text.is_empty() {
                gettext("Reacted {emoji} to your message").replace("{emoji}", emoji)
            } else {
                gettext("Reacted {emoji} to: {text}").replace("{emoji}", emoji).replace("{text}", &text)
            };
            notification.set_body(Some(&body));
        }
        notification.set_category(Some("im.received"));
        notification.set_default_action_and_target_value("app.open-chat", Some(&chat_id.to_variant()));
        self.send_notification(Some(&format!("{chat_id}:reaction")), &notification);
    }

    fn withdraw_all_notifications(&self) {
        for object in self.whatsapp().chats().iter::<ChatObject>().flatten() {
            self.withdraw_notification(&object.id());
            self.withdraw_notification(&format!("{}:reaction", object.id()));
        }
    }

    fn show_donate(&self) {
        if let Some(window) = self.window() {
            donate::DonateDialog::new().present(Some(&window));
        }
    }

    fn remind_to_donate(&self) {
        if !donate::reminder_due(&self.settings()) {
            return;
        }
        if self.whatsapp().link_state() != LinkState::Connected && !self.whatsapp().ready() {
            return;
        }
        glib::timeout_add_seconds_local_once(
            3,
            glib::clone!(
                #[weak(rename_to = app)]
                self,
                move || {
                    if let Some(window) = app.window() {
                        if window.visible_dialog().is_none() {
                            app.show_donate();
                        }
                    }
                }
            ),
        );
    }

    fn show_about(&self) {
        let dialog = adw::AboutDialog::from_appdata(
            &format!("{RESOURCE_PATH}/{APPLICATION_ID}.metainfo.xml"),
            Some(VERSION),
        );
        dialog.set_version(VERSION);
        dialog.set_developer_name("Riyan Parvez");
        dialog.set_website(WEBSITE);
        dialog.set_issue_url(&format!("{WEBSITE}/issues"));
        dialog.set_developers(&[&format!("Riyan Parvez {WEBSITE}")]);
        dialog.set_designers(&[&format!("Riyan Parvez {WEBSITE}")]);
        dialog.set_translator_credits(&gettext("translator-credits"));
        dialog.set_copyright("© 2026 Riyan Parvez");
        dialog.add_link(&gettext("Buy Me a Coffee"), DONATE_URL);
        dialog.add_other_app("io.github.riyaniii.Chelsea", "Chelsea", &gettext("A home for your shows."));
        dialog.add_other_app("io.github.riyaniii.Kaori", "Kaori", &gettext("Read and discover comics."));
        dialog.add_legal_section("whatsapp-rust", Some("© whatsapp-rust contributors"), gtk::License::MitX11, None);
        dialog.add_legal_section(
            "Paper Plane",
            Some("© Paper Plane contributors. The message bubbles are based on Paper Plane."),
            gtk::License::Gpl30,
            None,
        );
        dialog.present(self.active_window().as_ref());
    }
}

fn apply_text_scale(settings: &gio::Settings, gtk_settings: &gtk::Settings, base: i32) {
    let percent = f64::from(settings.int("text-scale").clamp(75, 200));
    let dpi = (f64::from(base) * percent / 100.0).round() as i32;
    gtk_settings.set_property("gtk-xft-dpi", dpi);
}
