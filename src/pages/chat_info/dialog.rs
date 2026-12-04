use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use whatsapp::backend::Command;

use crate::application::ConversationsApplication;
use crate::components::set_avatar_image;
use crate::integrations::{ChatObject, WhatsApp, summary};

const MUTE_FOR: [Option<i64>; 4] = [None, Some(8 * 60 * 60), Some(7 * 24 * 60 * 60), Some(0)];
const TIMERS: [u32; 4] = [0, 24 * 60 * 60, 7 * 24 * 60 * 60, 90 * 24 * 60 * 60];
const MEMBERS_SHOWN: usize = 8;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/pages/chat_info/dialog.ui")]
    pub struct ChatInfoDialog {
        #[template_child]
        pub navigation: TemplateChild<adw::NavigationView>,
        #[template_child]
        pub avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub name_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub subtitle_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub description_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub voice_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub video_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub edit_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub media_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub files_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub links_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub mute_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub timer_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub sound_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub online_alert_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub report_row: TemplateChild<adw::ButtonRow>,
        #[template_child]
        pub privacy_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub status_alert_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub members_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub add_members_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub admin_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub invite_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub permissions_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub requests_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub block_row: TemplateChild<adw::ButtonRow>,
        #[template_child]
        pub save_contact_row: TemplateChild<adw::ButtonRow>,
        #[template_child]
        pub leave_row: TemplateChild<adw::ButtonRow>,
        pub chat: RefCell<Option<ChatObject>>,
        pub handlers: RefCell<Vec<glib::SignalHandlerId>>,
        pub chat_handler: RefCell<Option<glib::SignalHandlerId>>,
        pub member_rows: RefCell<Vec<gtk::Widget>>,
        pub syncing: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ChatInfoDialog {
        const NAME: &'static str = "ConversationsChatInfoDialog";
        type Type = super::ChatInfoDialog;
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
    impl ChatInfoDialog {
        #[template_callback]
        fn on_voice_clicked(&self) {
            let obj = self.obj();
            crate::actions::start_call(obj.upcast_ref(), &obj.id(), false);
        }

        #[template_callback]
        fn on_video_clicked(&self) {
            let obj = self.obj();
            crate::actions::start_call(obj.upcast_ref(), &obj.id(), true);
        }

        #[template_callback]
        fn on_edit_clicked(&self) {
            let obj = self.obj();
            if obj.id().ends_with("@newsletter") {
                obj.edit_channel();
            } else {
                obj.edit_group();
            }
        }

        #[template_callback]
        fn on_media_activated(&self) {
            crate::pages::chat_info::media::media(&self.obj());
        }

        #[template_callback]
        fn on_files_activated(&self) {
            crate::pages::chat_info::media::files(&self.obj());
        }

        #[template_callback]
        fn on_links_activated(&self) {
            crate::pages::chat_info::media::links(&self.obj());
        }

        #[template_callback]
        fn on_mute_changed(&self) {
            if self.syncing.get() {
                return;
            }
            let obj = self.obj();
            let until = MUTE_FOR[self.mute_row.selected() as usize % MUTE_FOR.len()].map(|seconds| {
                if seconds == 0 { 0 } else { whatsapp::util::now() + seconds }
            });
            obj.whatsapp().send(Command::SetMuted(obj.id(), until));
        }

        #[template_callback]
        fn on_timer_changed(&self) {
            if self.syncing.get() {
                return;
            }
            let obj = self.obj();
            let seconds = TIMERS[self.timer_row.selected() as usize % TIMERS.len()];
            obj.whatsapp().send(Command::SetDisappearingTimer { chat: obj.id(), seconds });
        }

        #[template_callback]
        fn on_sound_changed(&self) {
            if self.syncing.get() {
                return;
            }
            use whatsapp::settings::NotificationSound as Sound;
            let obj = self.obj();
            let sound = match self.sound_row.selected() {
                1 => Some(Sound::Receive),
                2 => Some(Sound::Alert),
                3 => Some(Sound::None),
                _ => None,
            };
            obj.whatsapp().send(Command::SetChatSound { chat: obj.id(), sound });
        }

        #[template_callback]
        fn on_online_alert_changed(&self) {
            if self.syncing.get() {
                return;
            }
            let obj = self.obj();
            let (id, active) = (obj.id(), self.online_alert_row.is_active());
            let client = obj.whatsapp();
            if client.extras().settings().is_watching_online(&id) != active {
                client.update_extras(|settings| {
                    settings.toggle_watch_online(&id);
                });
            }
        }

        #[template_callback]
        fn on_status_alert_changed(&self) {
            if self.syncing.get() {
                return;
            }
            let obj = self.obj();
            let (id, active) = (obj.id(), self.status_alert_row.is_active());
            let client = obj.whatsapp();
            let watching = client.extras().settings().notify_status_contacts.iter().any(|known| *known == id);
            if watching != active {
                client.update_extras(|settings| {
                    settings.toggle_watch_status(&id);
                });
            }
        }

        #[template_callback]
        fn on_report_activated(&self) {
            let obj = self.obj();
            crate::actions::report(obj.upcast_ref(), &obj.id(), None);
        }

        #[template_callback]
        fn on_save_media_activated(&self) {
            self.obj().save_all_media();
        }

        #[template_callback]
        fn on_privacy_activated(&self) {
            let obj = self.obj();
            crate::actions::chat_privacy(obj.upcast_ref(), &obj.id());
        }

        #[template_callback]
        fn on_add_members_clicked(&self) {
            crate::pages::chat_info::members::add_members(&self.obj());
        }

        #[template_callback]
        fn on_invite_activated(&self) {
            crate::pages::chat_info::invite::invite_link(&self.obj());
        }

        #[template_callback]
        fn on_permissions_activated(&self) {
            crate::pages::chat_info::admin::permissions(&self.obj());
        }

        #[template_callback]
        fn on_requests_activated(&self) {
            crate::pages::chat_info::admin::join_requests(&self.obj());
        }

        #[template_callback]
        fn on_save_contact_activated(&self) {
            let obj = self.obj();
            let dialog = adw::AlertDialog::new(Some(&gettext("Save Contact")), None);
            let list = gtk::ListBox::new();
            list.add_css_class("boxed-list");
            list.set_selection_mode(gtk::SelectionMode::None);
            let name = adw::EntryRow::new();
            name.set_title(&gettext("Name"));
            name.set_activates_default(true);
            list.append(&name);
            let phone = adw::SwitchRow::new();
            phone.set_title(&gettext("Also Save on the Phone"));
            phone.set_active(true);
            list.append(&phone);
            dialog.set_extra_child(Some(&list));
            dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("save", &gettext("_Save"))]);
            dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
            dialog.set_default_response(Some("save"));
            dialog.set_close_response("cancel");
            let id = obj.id();
            dialog.connect_response(Some("save"), move |_, _| {
                let full_name = name.text().trim().to_owned();
                if full_name.is_empty() {
                    return;
                }
                ConversationsApplication::instance().whatsapp().send(Command::SaveContact {
                    id: id.clone(),
                    full_name,
                    first_name: None,
                    to_phone: phone.is_active(),
                });
            });
            dialog.present(Some(&*obj));
        }

        #[template_callback]
        fn on_export_activated(&self) {
            self.obj().export();
        }

        #[template_callback]
        fn on_clear_activated(&self) {
            let obj = self.obj();
            let id = obj.id();
            obj.confirm(
                gettext("Clear Chat?"),
                gettext("All messages in this chat are removed from this computer. The chat stays in your list."),
                gettext("_Clear"),
                move |client| client.send(Command::ClearChat(id.clone())),
            );
        }

        #[template_callback]
        fn on_block_activated(&self) {
            let obj = self.obj();
            let id = obj.id();
            let blocked = obj.whatsapp().is_blocked(&id).unwrap_or(false);
            if blocked {
                obj.whatsapp().send(Command::SetBlocked { chat: id, blocked: false });
                return;
            }
            obj.confirm(
                gettext("Block {}?").replace("{}", &obj.name()),
                gettext("Blocked contacts cannot call you or send you messages."),
                gettext("_Block"),
                move |client| client.send(Command::SetBlocked { chat: id.clone(), blocked: true }),
            );
        }

        #[template_callback]
        fn on_leave_activated(&self) {
            let obj = self.obj();
            let id = obj.id();
            let channel = id.ends_with("@newsletter");
            if channel && obj.chat().chat().can_send() {
                obj.confirm(
                    gettext("Delete {}?").replace("{}", &obj.name()),
                    gettext("The channel and its updates are deleted for all followers. This can’t be undone."),
                    gettext("_Delete"),
                    move |client| client.send(Command::DeleteChannel(id.clone())),
                );
                return;
            }
            obj.confirm(
                if channel {
                    gettext("Unfollow {}?").replace("{}", &obj.name())
                } else {
                    gettext("Leave {}?").replace("{}", &obj.name())
                },
                if channel {
                    gettext("You will no longer get updates from this channel.")
                } else {
                    gettext("You will no longer get messages from this group.")
                },
                if channel { gettext("_Unfollow") } else { gettext("_Leave") },
                move |client| client.send(Command::LeaveGroup { chat: id.clone(), archive: false }),
            );
        }

        #[template_callback]
        fn on_delete_activated(&self) {
            let obj = self.obj();
            let id = obj.id();
            obj.confirm(
                gettext("Delete Chat?"),
                gettext("The chat and its messages are removed from this computer and your phone."),
                gettext("_Delete"),
                glib::clone!(
                    #[weak]
                    obj,
                    move |client| {
                        client.send(Command::DeleteChat(id.clone()));
                        obj.close();
                    }
                ),
            );
        }
    }

    impl ObjectImpl for ChatInfoDialog {
        fn dispose(&self) {
            let client = ConversationsApplication::instance().whatsapp();
            for handler in self.handlers.take() {
                client.disconnect(handler);
            }
            if let (Some(chat), Some(handler)) = (self.chat.take(), self.chat_handler.take()) {
                chat.disconnect(handler);
            }
        }
    }

    impl WidgetImpl for ChatInfoDialog {}
    impl AdwDialogImpl for ChatInfoDialog {}
}

glib::wrapper! {
    pub struct ChatInfoDialog(ObjectSubclass<imp::ChatInfoDialog>)
        @extends gtk::Widget, adw::Dialog,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl ChatInfoDialog {
    pub fn new(chat: &ChatObject) -> Self {
        let dialog: Self = glib::Object::new();
        let imp = dialog.imp();
        imp.chat.replace(Some(chat.clone()));
        let handler = chat.connect_revision_notify(glib::clone!(
            #[weak]
            dialog,
            move |_| dialog.update()
        ));
        imp.chat_handler.replace(Some(handler));

        let photo = gtk::GestureClick::new();
        photo.connect_released(glib::clone!(
            #[weak]
            dialog,
            move |_, _, _, _| crate::components::MediaViewer::avatar(&dialog, &dialog.id())
        ));
        imp.avatar.add_controller(photo);
        imp.avatar.set_cursor_from_name(Some("pointer"));
        imp.avatar.set_tooltip_text(Some(&gettext("View Photo")));

        let client = dialog.whatsapp();
        let id = chat.id();
        let mut handlers = Vec::new();
        for signal in ["group-changed", "shared-changed"] {
            let id = id.clone();
            handlers.push(client.connect_closure(
                signal,
                false,
                glib::closure_local!(
                    #[weak]
                    dialog,
                    move |_: WhatsApp, chat: String| {
                        if chat == id {
                            dialog.update();
                        }
                    }
                ),
            ));
        }
        handlers.push(client.connect_closure(
            "blocklist-changed",
            false,
            glib::closure_local!(
                #[weak]
                dialog,
                move |_: WhatsApp| dialog.update()
            ),
        ));
        imp.handlers.replace(handlers);

        client.list_shared(&id);
        if chat.is_group() {
            client.send(Command::RefreshGroupInfo(id.clone()));
        } else {
            client.send(Command::FetchBlocklist);
        }
        dialog.update();
        dialog
    }

    pub fn whatsapp(&self) -> WhatsApp {
        ConversationsApplication::instance().whatsapp()
    }

    pub fn chat(&self) -> ChatObject {
        self.imp().chat.borrow().clone().expect("the dialog has a chat")
    }

    pub fn id(&self) -> String {
        self.chat().id()
    }

    pub fn name(&self) -> String {
        self.chat().name()
    }

    pub fn push(&self, page: &adw::NavigationPage) {
        self.imp().navigation.push(page);
    }

    pub fn pop(&self) {
        self.imp().navigation.pop();
    }

    pub fn may_edit_info(&self) -> bool {
        let chat = self.chat();
        let data = chat.chat();
        data.admin || data.info_locked == Some(false)
    }

    fn update(&self) {
        let imp = self.imp();
        let client = self.whatsapp();
        let chat = self.chat();
        let id = chat.id();
        let name = chat.name();
        let group = chat.is_group();
        self.set_title(&name);
        imp.avatar.set_text(Some(&name));
        set_avatar_image(&imp.avatar, chat.avatar().or_else(|| client.avatar(&id)).as_deref());
        imp.name_label.set_label(&name);

        let data = chat.chat().clone();
        let subtitle = if group {
            gettext("Group · {} members").replace("{}", &data.participants.len().to_string())
        } else {
            whatsapp::model::phone_of(&id).map(whatsapp::util::phone).unwrap_or_default()
        };
        imp.subtitle_label.set_label(&subtitle);
        let description = data.group_description.clone().filter(|text| !text.trim().is_empty());
        imp.description_label.set_visible(description.is_some());
        imp.description_label
            .set_label(&summary::pango_markup(&description.unwrap_or_default(), &[]));

        let own = client.is_me(&id);
        let calls = !data.left && !data.is_channel() && !own && !client.extras().settings().hide_call_buttons;
        imp.voice_button.set_visible(calls);
        imp.video_button.set_visible(calls);
        let runs_channel = data.is_channel() && data.can_send();
        imp.edit_button.set_visible((group && self.may_edit_info() && !data.left) || runs_channel);

        let shared = client.shared(&id);
        let count = |list: Option<usize>, truncated: bool| match list {
            Some(count) if truncated => format!("{count}+"),
            Some(count) => count.to_string(),
            None => String::new(),
        };
        imp.media_row.set_subtitle(&count(shared.as_ref().map(|s| s.media.len()), shared.as_ref().is_some_and(|s| s.media_truncated)));
        imp.files_row.set_subtitle(&count(shared.as_ref().map(|s| s.docs.len()), shared.as_ref().is_some_and(|s| s.docs_truncated)));
        imp.links_row.set_subtitle(&count(shared.as_ref().map(|s| s.links.len()), shared.as_ref().is_some_and(|s| s.links_truncated)));

        imp.syncing.set(true);
        let now = whatsapp::util::now();
        let mute = match data.muted_until {
            Some(0) => 3,
            Some(until) if until > now && until - now <= 8 * 60 * 60 => 1,
            Some(until) if until > now => 2,
            _ => 0,
        };
        imp.mute_row.set_selected(mute);
        imp.mute_row.set_subtitle(&match data.muted_until {
            Some(until) if until > now => gettext("Until {}").replace("{}", &summary::chat_time(until)),
            _ => String::new(),
        });
        let timer = data.ephemeral_expiration.unwrap_or(0);
        let timer_index = TIMERS.iter().position(|seconds| *seconds == timer).unwrap_or(0);
        imp.timer_row.set_selected(timer_index as u32);
        {
            use whatsapp::settings::NotificationSound as Sound;
            imp.sound_row.set_selected(match data.notification_sound {
                Some(Sound::Receive) => 1,
                Some(Sound::Alert) => 2,
                Some(Sound::None) => 3,
                _ => 0,
            });
        }
        {
            let extras = client.extras();
            let settings = extras.settings();
            let person = !group && !data.is_channel() && !own;
            imp.online_alert_row.set_visible(person);
            imp.online_alert_row.set_active(settings.is_watching_online(&id));
            imp.status_alert_row.set_visible(person && settings.notify_new_status);
            imp.status_alert_row.set_active(settings.notify_status_contacts.iter().any(|known| *known == id));
        }
        imp.syncing.set(false);
        imp.timer_row.set_sensitive(!group || self.may_edit_info());

        imp.members_group.set_visible(group);
        imp.admin_group.set_visible(group && !data.left);
        let channel = data.is_channel();
        imp.leave_row.set_visible((group || channel) && !data.left);
        imp.leave_row.set_title(&if channel && data.can_send() {
            gettext("_Delete Channel…")
        } else if channel {
            gettext("_Unfollow Channel…")
        } else {
            gettext("_Leave Group…")
        });
        imp.block_row.set_visible(!group && !own);
        imp.report_row.set_visible(!data.is_channel() && !own);
        let unsaved = !group && !data.is_channel() && whatsapp::model::phone_of(&id).is_some_and(|phone| data.name.is_empty() || data.name.chars().filter(char::is_ascii_digit).count() >= phone.len().saturating_sub(2));
        imp.save_contact_row.set_visible(unsaved && !own);
        imp.privacy_row.set_visible(!own && !data.is_channel());
        let blocked = client.is_blocked(&id).unwrap_or(false);
        imp.block_row.set_title(&if blocked { gettext("_Unblock") } else { gettext("_Block…") });
        if group {
            self.fill_members(&data);
            let admin = data.admin;
            let settings = data.group_settings.clone().unwrap_or_default();
            imp.add_members_button.set_visible(!data.left && (admin || settings.members_add));
            imp.invite_row.set_visible(admin || settings.members_share_link);
            imp.permissions_row.set_visible(admin);
            imp.requests_row.set_visible(admin && settings.approval);
            let requests = client.join_requests(&id).len();
            imp.requests_row.set_subtitle(&if requests > 0 { requests.to_string() } else { String::new() });
        }
    }

    fn fill_members(&self, data: &whatsapp::model::Chat) {
        let imp = self.imp();
        for row in imp.member_rows.take() {
            imp.members_group.remove(&row);
        }
        let members = crate::pages::chat_info::members::sorted_members(&self.whatsapp(), data);
        let mut rows = Vec::new();
        for member in members.iter().take(MEMBERS_SHOWN) {
            let row = crate::pages::chat_info::members::member_row(self, data, member);
            imp.members_group.add(&row);
            rows.push(row.upcast::<gtk::Widget>());
        }
        if members.len() > MEMBERS_SHOWN {
            let all = adw::ButtonRow::new();
            all.set_title(&gettext("See All {} Members").replace("{}", &members.len().to_string()));
            all.set_end_icon_name(Some("go-next-symbolic"));
            all.connect_activated(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |_| crate::pages::chat_info::members::all_members(&dialog)
            ));
            imp.members_group.add(&all);
            rows.push(all.upcast());
        }
        imp.member_rows.replace(rows);
    }

    fn save_all_media(&self) {
        let client = self.whatsapp();
        let id = self.id();
        let Some(shared) = client.shared(&id) else {
            client.list_shared(&id);
            if let Some(window) = ConversationsApplication::instance().window() {
                window.toast(&gettext("Still listing this chat’s media. Try again in a moment."));
            }
            return;
        };
        let messages: Vec<whatsapp::model::Message> = shared.media.into_iter().chain(shared.docs).collect();
        let missing: Vec<&whatsapp::model::Message> = messages
            .iter()
            .filter(|message| crate::integrations::media(message).is_some_and(|media| media.path.is_none()))
            .collect();
        for message in &missing {
            client.download(&message.chat, &message.id, false);
        }
        let waiting = missing.len();
        let name = self.name();
        let dialog = gtk::FileDialog::new();
        dialog.set_title(&gettext("Save All Media"));
        dialog.select_folder(
            self.root().and_downcast_ref::<gtk::Window>(),
            gtk::gio::Cancellable::NONE,
            move |result| {
                let Some(folder) = result.ok().and_then(|folder| folder.path()) else {
                    return;
                };
                glib::spawn_future_local(async move {
                    let saved = gtk::gio::spawn_blocking(move || whatsapp::extras::export_chat_media(&name, &messages, &folder)).await;
                    let Some(window) = ConversationsApplication::instance().window() else {
                        return;
                    };
                    match saved {
                        Ok(Ok((count, _, path))) => {
                            let mut text = gettext("Saved {} files to {}")
                                .replacen("{}", &count.to_string(), 1)
                                .replacen("{}", &path.display().to_string(), 1);
                            if waiting > 0 {
                                text = format!("{text}. {}", gettext("{} more are downloading; save again when they finish").replace("{}", &waiting.to_string()));
                            }
                            window.toast(&text);
                        }
                        Ok(Err(error)) => window.toast(&format!("{}: {error}", gettext("Could not save the media"))),
                        Err(_) => {}
                    }
                });
            },
        );
    }

    fn change_group_picture(&self) {
        let id = self.id();
        self.pick_picture(move |jpeg| Command::SetGroupPicture { chat: id.clone(), jpeg: Some(jpeg) });
    }

    fn pick_picture(&self, command: impl Fn(Vec<u8>) -> Command + 'static) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("Pictures")));
        filter.add_mime_type("image/*");
        let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::new();
        dialog.set_title(&gettext("Group Picture"));
        dialog.set_filters(Some(&filters));
        let command = std::rc::Rc::new(command);
        dialog.open(self.root().and_downcast_ref::<gtk::Window>(), gtk::gio::Cancellable::NONE, move |result| {
            let Some(path) = result.ok().and_then(|file| file.path()) else {
                return;
            };
            let command = command.clone();
            glib::spawn_future_local(async move {
                let jpeg = gtk::gio::spawn_blocking(move || crate::components::square_jpeg(&path)).await.ok().flatten();
                match jpeg {
                    Some(jpeg) => ConversationsApplication::instance().whatsapp().send(command(jpeg)),
                    None => {
                        if let Some(window) = ConversationsApplication::instance().window() {
                            window.toast(&gettext("Could not read that picture"));
                        }
                    }
                }
            });
        });
    }

    fn edit_channel(&self) {
        let data = self.chat().chat().clone();
        let dialog = adw::AlertDialog::new(Some(&gettext("Edit Channel")), None);
        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        let name = adw::EntryRow::new();
        name.set_title(&gettext("Name"));
        name.set_text(&data.name);
        list.append(&name);
        let description = adw::EntryRow::new();
        description.set_title(&gettext("Description"));
        description.set_text(data.group_description.as_deref().unwrap_or_default());
        list.append(&description);
        dialog.set_extra_child(Some(&list));
        dialog.add_responses(&[
            ("cancel", &gettext("_Cancel")),
            ("picture", &gettext("Change _Picture…")),
            ("save", &gettext("_Save")),
        ]);
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        let id = data.id.clone();
        dialog.connect_response(
            Some("picture"),
            glib::clone!(
                #[weak(rename_to = details)]
                self,
                #[strong]
                id,
                move |_, _| {
                    let id = id.clone();
                    details.pick_picture(move |jpeg| Command::UpdateChannel {
                    chat: id.clone(),
                    name: None,
                    description: None,
                    picture: Some(jpeg),
                    })
                }
            ),
        );
        let client = self.whatsapp();
        dialog.connect_response(Some("save"), move |_, _| {
            let new_name = name.text().trim().to_owned();
            let new_description = description.text().trim().to_owned();
            let name = (!new_name.is_empty() && new_name != data.name).then_some(new_name);
            let description = (new_description != data.group_description.clone().unwrap_or_default()).then_some(new_description);
            if name.is_some() || description.is_some() {
                client.send(Command::UpdateChannel { chat: id.clone(), name, description, picture: None });
            }
        });
        dialog.present(Some(self));
    }

    fn edit_group(&self) {
        let chat = self.chat();
        let data = chat.chat().clone();
        let dialog = adw::AlertDialog::new(Some(&gettext("Edit Group Info")), None);
        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        let name = adw::EntryRow::new();
        name.set_title(&gettext("Name"));
        name.set_text(&data.name);
        name.set_max_length(whatsapp::model::GROUP_NAME_LIMIT as i32);
        list.append(&name);
        let description = adw::EntryRow::new();
        description.set_title(&gettext("Description"));
        description.set_text(data.group_description.as_deref().unwrap_or_default());
        list.append(&description);
        dialog.set_extra_child(Some(&list));
        dialog.add_responses(&[
            ("cancel", &gettext("_Cancel")),
            ("picture", &gettext("Change _Picture…")),
            ("save", &gettext("_Save")),
        ]);
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        dialog.connect_response(
            Some("picture"),
            glib::clone!(
                #[weak(rename_to = details)]
                self,
                move |_, _| details.change_group_picture()
            ),
        );
        let id = chat.id();
        let client = self.whatsapp();
        dialog.connect_response(Some("save"), move |_, _| {
            let new_name = name.text().trim().to_owned();
            if !new_name.is_empty() && new_name != data.name {
                client.send(Command::SetGroupName { chat: id.clone(), name: new_name });
            }
            let new_description = description.text().trim().to_owned();
            if new_description != data.group_description.clone().unwrap_or_default() {
                client.send(Command::SetGroupDescription { chat: id.clone(), description: new_description });
            }
        });
        dialog.present(Some(self));
    }

    fn export(&self) {
        let dialog = adw::AlertDialog::new(
            Some(&gettext("Export Chat")),
            Some(&gettext("Save the messages of this chat as a text file you can keep or share.")),
        );
        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        let media = adw::SwitchRow::new();
        media.set_title(&gettext("Include Media"));
        list.append(&media);
        dialog.set_extra_child(Some(&list));
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("export", &gettext("_Export…"))]);
        dialog.set_response_appearance("export", adw::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        let id = self.id();
        let client = self.whatsapp();
        client.send(Command::SetChatExportAllowed(true));
        dialog.connect_response(Some("export"), move |_, _| client.export_chat(&id, media.is_active()));
        dialog.present(Some(self));
    }

    pub fn confirm(&self, heading: String, body: String, action: String, confirmed: impl Fn(WhatsApp) + 'static) {
        let dialog = adw::AlertDialog::new(Some(&heading), Some(&body));
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("confirm", &action)]);
        dialog.set_response_appearance("confirm", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let client = self.whatsapp();
        dialog.connect_response(Some("confirm"), move |_, _| confirmed(client.clone()));
        dialog.present(Some(self));
    }
}
