use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use whatsapp::backend::Command;

use crate::application::ConversationsApplication;
use crate::integrations::{LinkState, WhatsApp};

const DEFAULT_TIMERS: [u32; 4] = [0, 24 * 60 * 60, 7 * 24 * 60 * 60, 90 * 24 * 60 * 60];

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/pages/preferences/dialog.ui")]
    pub struct PreferencesDialog {
        #[template_child]
        pub theme_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub accent_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub background_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub startup_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub enter_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub download_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub notifications_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub previews_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub reactions_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub receipts_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub typing_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub map_previews_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub preview_links_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub ghost_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub freeze_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub reply_receipts_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub dnd_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub anti_delete_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub anti_delete_status_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub anonymous_status_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub view_once_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub view_once_mask_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub hide_sender_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub hide_preview_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub hide_caller_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub status_alerts_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub block_unknown_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub confirm_call_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub hide_calls_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub strip_forward_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub forward_voice_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub hd_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub tabs_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub local_pins_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub giphy_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub keep_archived_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub history_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub sound_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub alert_deleted_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub quick_reactions_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub stamp_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub who_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub default_timer_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub lock_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub lock_after_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub profile_avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub profile_name_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub profile_about_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub username_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub username_key_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub photos_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub videos_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub stickers_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub other_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub folder_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub auto_photos_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub auto_audio_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub auto_videos_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub auto_documents_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub auto_stickers_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub max_size_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub concurrent_row: TemplateChild<adw::SpinRow>,
        pub who_rows: std::cell::RefCell<Vec<adw::ComboRow>>,
        pub handlers: std::cell::RefCell<Vec<glib::SignalHandlerId>>,
        pub syncing: std::cell::Cell<bool>,
        #[template_child]
        pub name_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub number_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub unlink_row: TemplateChild<adw::ButtonRow>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PreferencesDialog {
        const NAME: &'static str = "ConversationsPreferencesDialog";
        type Type = super::PreferencesDialog;
        type ParentType = adw::PreferencesDialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl PreferencesDialog {
        #[template_callback]
        fn on_qr_clicked(&self) {
            self.obj().show_qr();
        }

        #[template_callback]
        fn on_unlink_activated(&self) {
            self.obj().confirm_unlink();
        }

        #[template_callback]
        fn on_name_applied(&self) {
            let name = self.profile_name_row.text().trim().to_owned();
            if !name.is_empty() {
                whatsapp().send(Command::SetProfile { name: Some(name), about: None });
            }
        }

        #[template_callback]
        fn on_about_applied(&self) {
            let about = self.profile_about_row.text().trim().to_owned();
            whatsapp().send(Command::SetProfile { name: None, about: Some(about) });
        }

        #[template_callback]
        fn on_picture_clicked(&self) {
            self.obj().pick_picture();
        }

        #[template_callback]
        fn on_clear_cache_activated(&self) {
            let dialog = adw::AlertDialog::new(
                Some(&gettext("Clear Media Cache?")),
                Some(&gettext("Downloaded photos, videos and files are removed from this computer. They download again when you open them.")),
            );
            dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("clear", &gettext("_Clear"))]);
            dialog.set_response_appearance("clear", adw::ResponseAppearance::Destructive);
            dialog.set_close_response("cancel");
            dialog.connect_response(Some("clear"), |_, _| whatsapp().clear_media_cache());
            dialog.present(Some(&*self.obj()));
        }

        #[template_callback]
        fn on_folder_activated(&self) {
            let obj = self.obj();
            let dialog = gtk::FileDialog::new();
            dialog.set_title(&gettext("Download Folder"));
            dialog.select_folder(
                obj.root().and_downcast_ref::<gtk::Window>(),
                gtk::gio::Cancellable::NONE,
                glib::clone!(
                    #[weak]
                    obj,
                    move |result| {
                        if let Some(path) = result.ok().and_then(|folder| folder.path()) {
                            let _ = ConversationsApplication::instance()
                                .settings()
                                .set_string("download-folder", &path.to_string_lossy());
                            whatsapp().send(Command::SetDownloadFolder(Some(path)));
                            obj.update_storage();
                        }
                    }
                ),
            );
        }

        #[template_callback]
        fn on_cleanup_activated(&self) {
            crate::pages::tools::cleanup(self.obj().upcast_ref());
        }

        #[template_callback]
        fn on_queue_activated(&self) {
            crate::pages::tools::download_queue(self.obj().upcast_ref());
        }

        #[template_callback]
        fn on_quick_reactions_applied(&self) {
            let emoji: String = self.quick_reactions_row.text().split_whitespace().collect();
            let _ = ConversationsApplication::instance().settings().set_string("quick-reactions", &emoji);
        }

        #[template_callback]
        fn on_giphy_applied(&self) {
            let key = self.giphy_row.text().trim().to_owned();
            let _ = ConversationsApplication::instance().settings().set_string("giphy-key", &key);
        }

        #[template_callback]
        fn on_quick_replies_activated(&self) {
            crate::pages::preferences::lists::quick_replies(&self.obj());
        }

        #[template_callback]
        fn on_kept_activated(&self) {
            crate::pages::preferences::lists::kept(&self.obj());
        }

        #[template_callback]
        fn on_blocked_activated(&self) {
            crate::pages::preferences::lists::blocked(&self.obj());
        }

        #[template_callback]
        fn on_scheduled_activated(&self) {
            crate::pages::preferences::lists::scheduled(&self.obj());
        }
    }

    impl ObjectImpl for PreferencesDialog {
        fn constructed(&self) {
            self.parent_constructed();
            let settings = ConversationsApplication::instance().settings();
            let bind = |key: &str, row: &adw::SwitchRow| {
                settings.bind(key, row, "active").build();
            };
            self.theme_row.set_selected(crate::theme::theme_index(&settings.string("theme")));
            self.theme_row.connect_selected_notify(|row| {
                let key = crate::theme::THEME_KEYS
                    .get(row.selected() as usize)
                    .copied()
                    .unwrap_or("system");
                let _ = ConversationsApplication::instance().settings().set_string("theme", key);
            });
            self.accent_row.set_selected(crate::theme::accent_index(&settings.string("accent-color")));
            self.accent_row.connect_selected_notify(|row| {
                let _ = ConversationsApplication::instance()
                    .settings()
                    .set_string("accent-color", crate::theme::accent_key(row.selected()));
            });
            bind("run-in-background", &self.background_row);
            bind("run-on-startup", &self.startup_row);
            bind("enter-sends", &self.enter_row);
            bind("auto-download", &self.download_row);
            bind("notifications", &self.notifications_row);
            bind("notification-previews", &self.previews_row);
            bind("notify-reactions", &self.reactions_row);
            bind("send-read-receipts", &self.receipts_row);
            bind("send-typing", &self.typing_row);
            bind("map-previews", &self.map_previews_row);
            let client = whatsapp();
            self.preview_links_row.set_active(!client.link_previews_disabled());
            self.preview_links_row.connect_active_notify(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |row| {
                    if dialog.syncing.get() {
                        return;
                    }
                    whatsapp().set_link_previews_disabled(!row.is_active());
                }
            ));
            let handler = client.connect_closure(
                "link-previews-disabled",
                false,
                glib::closure_local!(
                    #[weak(rename_to = dialog)]
                    self,
                    move |_: WhatsApp| {
                        let disabled = whatsapp().link_previews_disabled();
                        if dialog.preview_links_row.is_active() == disabled {
                            dialog.syncing.set(true);
                            dialog.preview_links_row.set_active(!disabled);
                            dialog.syncing.set(false);
                        }
                    }
                ),
            );
            self.handlers.borrow_mut().push(handler);
            self.giphy_row.set_text(&settings.string("giphy-key"));
            bind("alert-deleted", &self.alert_deleted_row);
            bind("keep-chats-archived", &self.keep_archived_row);
            bind("history-prefetch", &self.history_row);
            self.keep_archived_row.connect_active_notify(|row| {
                whatsapp().send(Command::SetKeepChatsArchived(row.is_active()));
            });
            self.history_row.connect_active_notify(|_| whatsapp().update_history_prefetch());
            let sound = settings.string("notification-sound");
            self.sound_row.set_selected(match sound.as_str() {
                "receive" => 0,
                "alert" => 1,
                "none" => 2,
                _ => 3,
            });
            if sound.starts_with('/') {
                self.sound_row.set_subtitle(&glib::markup_escape_text(sound.rsplit('/').next().unwrap_or_default()));
            }
            self.sound_row.connect_selected_notify(glib::clone!(
                #[weak(rename_to = imp)]
                self,
                move |row| {
                    let settings = ConversationsApplication::instance().settings();
                    match row.selected() {
                        0 => { let _ = settings.set_string("notification-sound", "receive"); }
                        1 => { let _ = settings.set_string("notification-sound", "alert"); }
                        2 => { let _ = settings.set_string("notification-sound", "none"); }
                        _ => imp.obj().pick_sound(),
                    }
                }
            ));
            bind("stamp-copies", &self.stamp_row);
            self.quick_reactions_row.set_text(&settings.string("quick-reactions"));

            macro_rules! extras_switch {
                ($row:expr, $field:ident) => {
                    $row.set_active(whatsapp().extras().settings().$field);
                    $row.connect_active_notify(|row| {
                        let active = row.is_active();
                        if whatsapp().extras().settings().$field != active {
                            whatsapp().update_extras(|settings| settings.$field = active);
                        }
                    });
                };
            }
            extras_switch!(self.ghost_row, ghost_mode);
            extras_switch!(self.freeze_row, freeze_last_seen);
            extras_switch!(self.reply_receipts_row, read_receipts_on_reply);
            extras_switch!(self.dnd_row, dnd_mode);
            extras_switch!(self.anti_delete_row, anti_delete_messages);
            extras_switch!(self.anti_delete_status_row, anti_delete_status);
            extras_switch!(self.anonymous_status_row, anonymous_status_view);
            extras_switch!(self.view_once_row, preserve_view_once);
            extras_switch!(self.view_once_mask_row, view_once_reveal_on_click);
            extras_switch!(self.hide_sender_row, notify_hide_sender);
            extras_switch!(self.hide_preview_row, notify_hide_preview);
            extras_switch!(self.hide_caller_row, notify_hide_caller);
            extras_switch!(self.status_alerts_row, notify_new_status);
            extras_switch!(self.block_unknown_row, block_unknown_callers);
            extras_switch!(self.confirm_call_row, confirm_before_call);
            extras_switch!(self.hide_calls_row, hide_call_buttons);
            extras_switch!(self.strip_forward_row, strip_forward_tag);
            extras_switch!(self.forward_voice_row, forward_audio_as_voice);
            extras_switch!(self.hd_row, send_images_hd);
            extras_switch!(self.tabs_row, classic_chat_tabs);
            extras_switch!(self.local_pins_row, unlimited_local_pins);
            macro_rules! rule_switch {
                ($row:expr, $field:ident) => {
                    $row.set_active(whatsapp().extras().settings().download_rules.$field);
                    $row.connect_active_notify(|row| {
                        let active = row.is_active();
                        whatsapp().update_extras(|settings| settings.download_rules.$field = active);
                    });
                };
            }
            rule_switch!(self.auto_photos_row, auto_photos);
            rule_switch!(self.auto_audio_row, auto_audio);
            rule_switch!(self.auto_videos_row, auto_videos);
            rule_switch!(self.auto_documents_row, auto_documents);
            rule_switch!(self.auto_stickers_row, auto_stickers);
            {
                let plus = whatsapp().extras();
                let rules = &plus.settings().download_rules;
                self.max_size_row.set_value(f64::from(rules.max_auto_mb.max(1)));
                self.concurrent_row.set_value(f64::from(rules.max_concurrent.max(1)));
            }
            self.max_size_row.connect_value_notify(|row| {
                let value = row.value() as u32;
                whatsapp().update_extras(|settings| settings.download_rules.max_auto_mb = value);
            });
            self.concurrent_row.connect_value_notify(|row| {
                let value = row.value() as u8;
                whatsapp().update_extras(|settings| settings.download_rules.max_concurrent = value);
            });

            let obj = self.obj();
            obj.setup_account();

            let client = ConversationsApplication::instance().whatsapp();
            let linked = !matches!(client.link_state(), LinkState::Unlinked | LinkState::LoggedOut);
            self.unlink_row.set_sensitive(linked);
            let name = client.me_name();
            self.name_row.set_subtitle(if name.is_empty() { "—" } else { &name });
            let me = client.me_id();
            let number = whatsapp::model::phone_of(&me)
                .map(|digits| whatsapp::util::phone(digits.split(':').next().unwrap_or(digits)))
                .unwrap_or_else(|| "—".to_owned());
            self.number_row.set_subtitle(&number);
        }
    }

    impl WidgetImpl for PreferencesDialog {}

    impl Drop for PreferencesDialog {
        fn drop(&mut self) {
            let client = ConversationsApplication::instance().whatsapp();
            for handler in self.handlers.take() {
                client.disconnect(handler);
            }
        }
    }
    impl AdwDialogImpl for PreferencesDialog {}
    impl PreferencesDialogImpl for PreferencesDialog {}
}

fn gettext_default_folder() -> String {
    gettext("The app’s own folder")
}

fn whatsapp() -> crate::integrations::WhatsApp {
    ConversationsApplication::instance().whatsapp()
}

glib::wrapper! {
    pub struct PreferencesDialog(ObjectSubclass<imp::PreferencesDialog>)
        @extends gtk::Widget, adw::Dialog, adw::PreferencesDialog,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl PreferencesDialog {
    pub fn new() -> Self {
        glib::Object::new()
    }

    fn show_username(&self) {
        let imp = self.imp();
        let own = whatsapp().me_username();
        imp.username_row.set_visible(own.is_some());
        imp.username_key_row.set_visible(own.as_ref().is_some_and(|(_, key)| key.is_some()));
        if let Some((username, key)) = own {
            imp.username_row.set_subtitle(&format!("@{username}"));
            imp.username_key_row.set_subtitle(&key.unwrap_or_default());
        }
    }

    fn setup_account(&self) {
        let imp = self.imp();
        let client = whatsapp();
        let settings = ConversationsApplication::instance().settings();

        let me = client.me_id();
        imp.profile_name_row.set_text(&client.me_name());
        imp.profile_about_row.set_text(&client.me_about());
        self.show_username();
        imp.profile_avatar.set_text(Some(&client.me_name()));
        crate::components::set_avatar_image(&imp.profile_avatar, client.avatar(&me).as_deref());

        for kind in whatsapp::privacy::PrivacyKind::ALL {
            let row = adw::ComboRow::new();
            row.set_title(&kind.label(whatsapp::i18n::Locale::default()));
            let choices = kind.choices();
            let labels: Vec<String> = choices.iter().map(|choice| choice.label(whatsapp::i18n::Locale::default()).into_owned()).collect();
            row.set_model(Some(&gtk::StringList::new(&labels.iter().map(String::as_str).collect::<Vec<_>>())));
            row.set_sensitive(false);
            row.connect_selected_notify(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |row| {
                    if dialog.imp().syncing.get() {
                        return;
                    }
                    if let Some(choice) = choices.get(row.selected() as usize) {
                        ConversationsApplication::instance()
                            .whatsapp()
                            .send(Command::SetAccountPrivacy { kind, choice: *choice });
                    }
                }
            ));
            imp.who_group.add(&row);
            imp.who_rows.borrow_mut().push(row);
        }
        imp.default_timer_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                if dialog.imp().syncing.get() {
                    return;
                }
                if let Some(seconds) = DEFAULT_TIMERS.get(row.selected() as usize) {
                    ConversationsApplication::instance().whatsapp().send(Command::SetDefaultTimer(*seconds));
                }
            }
        ));
        let mut handlers = Vec::new();
        handlers.push(client.connect_closure(
            "account-changed",
            false,
            glib::closure_local!(
                #[weak(rename_to = dialog)]
                self,
                move |_: crate::integrations::WhatsApp| dialog.update_account()
            ),
        ));
        handlers.push(client.connect_closure(
            "storage-changed",
            false,
            glib::closure_local!(
                #[weak(rename_to = dialog)]
                self,
                move |_: crate::integrations::WhatsApp| dialog.update_storage()
            ),
        ));
        imp.handlers.replace(handlers);
        client.send(Command::FetchAccountPrivacy);
        client.load_storage();
        self.update_account();
        self.update_storage();

        let locked = !settings.string("app-lock").is_empty();
        imp.lock_row.set_active(locked);
        let after = crate::app_lock::AFTER.iter().position(|minutes| *minutes == settings.int("app-lock-after")).unwrap_or(2);
        imp.lock_after_row.set_selected(after as u32);
        imp.lock_after_row.connect_selected_notify(|row| {
            let minutes = crate::app_lock::AFTER[row.selected() as usize % crate::app_lock::AFTER.len()];
            let _ = ConversationsApplication::instance().settings().set_int("app-lock-after", minutes);
        });
        imp.lock_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                if dialog.imp().syncing.get() {
                    return;
                }
                let set = !ConversationsApplication::instance().settings().string("app-lock").is_empty();
                if row.is_active() && !set {
                    dialog.set_lock_code();
                } else if !row.is_active() && set {
                    dialog.remove_lock_code();
                }
            }
        ));

    }

    fn update_account(&self) {
        self.show_username();
        let imp = self.imp();
        {
            let timer = ConversationsApplication::instance().whatsapp().default_timer();
            let index = DEFAULT_TIMERS.iter().position(|seconds| *seconds == timer).unwrap_or(0);
            imp.syncing.set(true);
            imp.default_timer_row.set_selected(index as u32);
            imp.syncing.set(false);
        }
        let values = whatsapp().account_privacy();
        imp.syncing.set(true);
        for (kind, row) in whatsapp::privacy::PrivacyKind::ALL.iter().zip(imp.who_rows.borrow().iter()) {
            match values.iter().find(|(known, _)| known == kind) {
                Some((_, choice)) => {
                    let index = kind.choices().iter().position(|option| option == choice).unwrap_or(0);
                    row.set_selected(index as u32);
                    row.set_sensitive(true);
                }
                None => row.set_sensitive(false),
            }
        }
        imp.syncing.set(false);
    }

    fn update_storage(&self) {
        let imp = self.imp();
        let stats = whatsapp().storage();
        let line = |count: Option<(u64, u64)>| match count {
            Some((items, bytes)) => format!("{items} · {}", glib::format_size(bytes)),
            None => "…".to_owned(),
        };
        imp.photos_row.set_subtitle(&line(stats.as_ref().map(|s| (s.images, s.image_bytes))));
        imp.videos_row.set_subtitle(&line(stats.as_ref().map(|s| (s.videos, s.video_bytes))));
        imp.stickers_row.set_subtitle(&line(stats.as_ref().map(|s| (s.stickers, s.sticker_bytes))));
        imp.other_row.set_subtitle(&line(stats.as_ref().map(|s| (s.other, s.other_bytes))));
        let folder = ConversationsApplication::instance().settings().string("download-folder");
        let folder = if folder.is_empty() { gettext_default_folder() } else { folder.to_string() };
        imp.folder_row.set_subtitle(&folder);
    }

    fn pick_sound(&self) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("Sounds")));
        filter.add_mime_type("audio/*");
        let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::new();
        dialog.set_title(&gettext("Notification Sound"));
        dialog.set_filters(Some(&filters));
        dialog.open(
            self.root().and_downcast_ref::<gtk::Window>(),
            gtk::gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = preferences)]
                self,
                move |result| {
                    let row = &preferences.imp().sound_row;
                    match result.ok().and_then(|file| file.path()) {
                        Some(path) => {
                            let _ = ConversationsApplication::instance()
                                .settings()
                                .set_string("notification-sound", &path.to_string_lossy());
                            row.set_subtitle(&glib::markup_escape_text(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
                        }
                        None => row.set_selected(0),
                    }
                }
            ),
        );
    }

    fn pick_picture(&self) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("Pictures")));
        filter.add_mime_type("image/*");
        let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::new();
        dialog.set_title(&gettext("Profile Picture"));
        dialog.set_filters(Some(&filters));
        dialog.open(
            self.root().and_downcast_ref::<gtk::Window>(),
            gtk::gio::Cancellable::NONE,
            |result| {
                let Some(path) = result.ok().and_then(|file| file.path()) else {
                    return;
                };
                glib::spawn_future_local(async move {
                    let jpeg = gtk::gio::spawn_blocking(move || -> Option<Vec<u8>> {
                        let image = image::ImageReader::open(&path).ok()?.with_guessed_format().ok()?.decode().ok()?;
                        let side = image.width().min(image.height());
                        let square = image.crop_imm((image.width() - side) / 2, (image.height() - side) / 2, side, side);
                        let square = square.resize_exact(640, 640, image::imageops::FilterType::Triangle).to_rgb8();
                        let mut bytes = Vec::new();
                        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(&square).ok()?;
                        Some(bytes)
                    })
                    .await
                    .ok()
                    .flatten();
                    match jpeg {
                        Some(jpeg) => whatsapp().send(Command::SetProfilePicture(jpeg)),
                        None => {
                            if let Some(window) = ConversationsApplication::instance().window() {
                                window.toast(&gettext("Could not read that picture"));
                            }
                        }
                    }
                });
            },
        );
    }

    fn set_lock_code(&self) {
        let dialog = adw::AlertDialog::new(
            Some(&gettext("Set Lock Code")),
            Some(&gettext("Use a PIN of 4 to 8 digits, or a password of at least 4 characters.")),
        );
        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        let kind = adw::ComboRow::new();
        kind.set_title(&gettext("Kind"));
        kind.set_model(Some(&gtk::StringList::new(&[&gettext("PIN"), &gettext("Password")])));
        let first = adw::PasswordEntryRow::new();
        first.set_title(&gettext("Code"));
        let second = adw::PasswordEntryRow::new();
        second.set_title(&gettext("Repeat Code"));
        list.append(&kind);
        list.append(&first);
        list.append(&second);
        dialog.set_extra_child(Some(&list));
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("set", &gettext("_Set Code"))]);
        dialog.set_response_appearance("set", adw::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        dialog.set_response_enabled("set", false);
        let check = glib::clone!(
            #[weak]
            dialog,
            #[weak]
            kind,
            #[weak]
            first,
            #[weak]
            second,
            move || {
                let pin = kind.selected() == 0;
                let ok = crate::app_lock::acceptable(&first.text(), pin) && first.text() == second.text();
                dialog.set_response_enabled("set", ok);
            }
        );
        let (c1, c2, c3) = (check.clone(), check.clone(), check);
        first.connect_changed(move |_| c1());
        second.connect_changed(move |_| c2());
        kind.connect_selected_notify(move |_| c3());
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = preferences)]
                self,
                move |_, response| {
                    let settings = ConversationsApplication::instance().settings();
                    if response == "set" {
                        let _ = settings.set_string("app-lock", &crate::app_lock::hash(&first.text()));
                        let _ = settings.set_string("app-lock-kind", if kind.selected() == 0 { "pin" } else { "password" });
                    } else {
                        preferences.imp().syncing.set(true);
                        preferences.imp().lock_row.set_active(false);
                        preferences.imp().syncing.set(false);
                    }
                }
            ),
        );
        dialog.present(Some(self));
    }

    fn remove_lock_code(&self) {
        let dialog = adw::AlertDialog::new(Some(&gettext("Turn Off App Lock?")), Some(&gettext("Enter the current code.")));
        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        let entry = adw::PasswordEntryRow::new();
        entry.set_title(&gettext("Code"));
        list.append(&entry);
        dialog.set_extra_child(Some(&list));
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("off", &gettext("_Turn Off"))]);
        dialog.set_response_appearance("off", adw::ResponseAppearance::Destructive);
        dialog.set_close_response("cancel");
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = preferences)]
                self,
                move |_, response| {
                    let settings = ConversationsApplication::instance().settings();
                    let stored = settings.string("app-lock");
                    if response == "off" && crate::app_lock::verify(&stored, &entry.text()) {
                        let _ = settings.set_string("app-lock", "");
                        return;
                    }
                    if response == "off" {
                        if let Some(window) = ConversationsApplication::instance().window() {
                            window.toast(&gettext("Wrong code"));
                        }
                    }
                    preferences.imp().syncing.set(true);
                    preferences.imp().lock_row.set_active(true);
                    preferences.imp().syncing.set(false);
                }
            ),
        );
        dialog.present(Some(self));
    }

    fn show_qr(&self) {
        let me = whatsapp().me_id();
        let Some(number) = me
            .split(['@', ':'])
            .next()
            .filter(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
        else {
            return;
        };
        let link = format!("https://wa.me/{number}");
        let Some(texture) = crate::components::qr_texture(&link) else {
            return;
        };
        let picture = gtk::Picture::for_paintable(&texture);
        picture.add_css_class("qr-code");
        picture.set_size_request(240, 240);
        picture.set_can_shrink(false);
        let dialog = adw::AlertDialog::new(
            Some(&gettext("My QR Code")),
            Some(&gettext("Anyone who scans this can start a chat with you")),
        );
        dialog.set_extra_child(Some(&picture));
        dialog.add_responses(&[("close", &gettext("_Close")), ("copy", &gettext("_Copy Link"))]);
        dialog.set_close_response("close");
        dialog.connect_response(
            Some("copy"),
            glib::clone!(
                #[weak(rename_to = prefs)]
                self,
                move |_, _| {
                    prefs.clipboard().set_text(&link);
                    prefs.add_toast(adw::Toast::new(&gettext("Link copied")));
                }
            ),
        );
        dialog.present(Some(self));
    }

    fn confirm_unlink(&self) {
        let dialog = adw::AlertDialog::new(
            Some(&gettext("Unlink This Computer?")),
            Some(&gettext("Your chats will be removed from this computer. They stay on your phone, and you can link again at any time.")),
        );
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("unlink", &gettext("_Unlink"))]);
        dialog.set_response_appearance("unlink", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            Some("unlink"),
            glib::clone!(
                #[weak(rename_to = preferences)]
                self,
                move |_, _| {
                    ConversationsApplication::instance().whatsapp().send(Command::Unlink);
                    preferences.close();
                }
            ),
        );
        dialog.present(Some(self));
    }
}

