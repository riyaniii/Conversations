use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gettextrs::gettext;
use gtk::glib::subclass::Signal;
use gtk::glib::subclass::prelude::*;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use whatsapp::backend::{ArchiveFailure, Backend, Command, Event, LinkStatus, PageKey, Waker};
use whatsapp::calls::{CallPhase, CallUpdate};
use whatsapp::extras::{ExtrasSettings, StatusEntry};
use whatsapp::model::{AccountId, Chat, Contact, Content, Message, ReplyTarget};
use whatsapp::paths::AppDirs;

use super::models::{ChatObject, MessageObject, media};
use super::extras::Extras;
use crate::constants::APPLICATION_ID;

#[derive(Clone, Debug, Default)]
pub struct Stickers {
    pub favorites: Vec<PathBuf>,
    pub recent: Vec<PathBuf>,
    pub packs: Vec<whatsapp::model::StickerPack>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, glib::Enum)]
#[enum_type(name = "ConversationsLinkState")]
pub enum LinkState {
    #[default]
    Starting,
    Unlinked,
    Connecting,
    Connected,
    Disconnected,
    LoggedOut,
    Failed,
}

mod imp {
    use super::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::WhatsApp)]
    pub struct WhatsApp {
        pub backend: RefCell<Option<Backend>>,
        pub settings: gio::Settings,
        pub chats: gio::ListStore,
        pub chat_index: RefCell<HashMap<String, ChatObject>>,
        pub messages: RefCell<HashMap<String, gio::ListStore>>,
        pub uploads: RefCell<Vec<whatsapp::model::Upload>>,
        pub default_timer: Cell<u32>,
        pub message_index: RefCell<HashMap<(String, String), MessageObject>>,
        pub complete: RefCell<HashSet<String>>,
        pub loading_older: RefCell<HashSet<String>>,
        pub contacts: RefCell<HashMap<String, Contact>>,
        pub aliases: RefCell<HashMap<String, String>>,
        pub member_labels: RefCell<HashMap<(String, String), String>>,
        pub avatars: RefCell<HashMap<String, Option<PathBuf>>>,
        pub search_results: gio::ListStore,
        pub open_chat: RefCell<Option<String>>,
        pub extras: Rc<Extras>,
        pub voice: crate::integrations::Voice,
        pub call: RefCell<Option<CallUpdate>>,
        pub call_local: RefCell<Option<gdk::Texture>>,
        pub call_remote: RefCell<Option<gdk::Texture>>,
        pub call_log: RefCell<Vec<Message>>,
        pub online: RefCell<HashMap<String, bool>>,
        pub last_seen: RefCell<std::collections::HashMap<String, i64>>,
        pub shared: RefCell<HashMap<String, whatsapp::model::ChatMedia>>,
        pub shared_requests: RefCell<HashMap<u64, String>>,
        pub requests: Cell<u64>,
        pub blocked: RefCell<Option<HashSet<String>>>,
        pub join_requests: RefCell<HashMap<String, Vec<whatsapp::model::GroupJoinRequest>>>,
        pub stars: RefCell<HashSet<(String, String)>>,
        pub pins: RefCell<HashMap<String, Vec<whatsapp::archive::Pinned>>>,
        pub starred: RefCell<Vec<whatsapp::archive::Starred>>,
        pub receipts: RefCell<Option<whatsapp::model::MessageReceipts>>,
        pub chat_hits: RefCell<HashMap<String, Vec<Message>>>,
        pub link_previews: RefCell<HashMap<String, Option<whatsapp::model::ComposedPreview>>>,
        pub link_previews_disabled: Cell<bool>,
        pub stickers: RefCell<Option<Stickers>>,
        pub labels: RefCell<Vec<whatsapp::model::Label>>,
        pub me_about: RefCell<String>,
        pub me_username: RefCell<Option<(String, Option<String>)>>,
        pub downloads: RefCell<Vec<whatsapp::extras::DownloadItemSnapshot>>,
        pub call_devices: RefCell<Option<whatsapp::calls::DeviceList>>,
        pub communities: RefCell<Option<Result<Vec<whatsapp::model::Community>, String>>>,
        pub communities_asked: Cell<Option<std::time::Instant>>,
        pub phone_only: RefCell<HashSet<(String, String)>>,
        pub status_privacy: RefCell<Option<(whatsapp::model::StatusAudience, Vec<String>)>>,
        pub sticker_pack: RefCell<Option<Result<(whatsapp::model::StickerPack, String), String>>>,
        pub cleanup_preview: RefCell<Option<Result<whatsapp::archive::cleanup::SelectiveCleanupPreview, String>>>,
        pub sticker_source: RefCell<Option<Result<whatsapp::model::StickerSourceInspection, String>>>,
        pub sticker_preview: RefCell<Option<Result<PathBuf, String>>>,
        pub sticker_created: RefCell<Option<Result<PathBuf, String>>>,
        pub picture_edits: RefCell<HashMap<u64, Result<PathBuf, String>>>,
        pub account_privacy: RefCell<Vec<(whatsapp::privacy::PrivacyKind, whatsapp::privacy::PrivacyChoice)>>,
        pub receipts_off: Cell<bool>,
        pub storage: RefCell<Option<whatsapp::model::StorageStats>>,
        pub gifs: RefCell<(u64, Vec<whatsapp::model::Gif>, String)>,

        #[property(get, builder(LinkState::default()))]
        pub link_state: Cell<LinkState>,
        #[property(get)]
        pub qr_code: RefCell<String>,
        #[property(get)]
        pub pair_code: RefCell<String>,
        #[property(get)]
        pub link_error: RefCell<String>,
        pub archive_opened: Cell<bool>,
        #[property(get)]
        pub me_id: RefCell<String>,
        #[property(get)]
        pub me_name: RefCell<String>,
        #[property(get)]
        pub syncing: Cell<bool>,
        #[property(get)]
        pub sync_progress: Cell<u32>,
        #[property(get)]
        pub ready: Cell<bool>,
    }

    impl Default for WhatsApp {
        fn default() -> Self {
            Self {
                backend: RefCell::default(),
                settings: gio::Settings::new(APPLICATION_ID),
                chats: gio::ListStore::new::<ChatObject>(),
                chat_index: RefCell::default(),
                messages: RefCell::default(),
                uploads: RefCell::default(),
                default_timer: Cell::default(),
                message_index: RefCell::default(),
                complete: RefCell::default(),
                loading_older: RefCell::default(),
                contacts: RefCell::default(),
                aliases: RefCell::default(),
                member_labels: RefCell::default(),
                avatars: RefCell::default(),
                search_results: gio::ListStore::new::<MessageObject>(),
                open_chat: RefCell::default(),
                extras: Rc::new(Extras::load(super::WhatsApp::dirs().config)),
                voice: crate::integrations::Voice::default(),
                call: RefCell::default(),
                call_local: RefCell::default(),
                call_remote: RefCell::default(),
                call_log: RefCell::default(),
                online: RefCell::default(),
                last_seen: RefCell::default(),
                shared: RefCell::default(),
                shared_requests: RefCell::default(),
                requests: Cell::new(1),
                blocked: RefCell::default(),
                join_requests: RefCell::default(),
                stars: RefCell::default(),
                pins: RefCell::default(),
                starred: RefCell::default(),
                receipts: RefCell::default(),
                chat_hits: RefCell::default(),
                link_previews: RefCell::default(),
                link_previews_disabled: Cell::new(false),
                stickers: RefCell::default(),
                labels: RefCell::default(),
                me_about: RefCell::default(),
                me_username: RefCell::default(),
                downloads: RefCell::default(),
                call_devices: RefCell::default(),
                communities: RefCell::default(),
                communities_asked: Cell::default(),
                phone_only: RefCell::default(),
                status_privacy: RefCell::default(),
                sticker_pack: RefCell::default(),
                cleanup_preview: RefCell::default(),
                sticker_source: RefCell::default(),
                sticker_preview: RefCell::default(),
                sticker_created: RefCell::default(),
                picture_edits: RefCell::default(),
                account_privacy: RefCell::default(),
                receipts_off: Cell::new(false),
                storage: RefCell::default(),
                gifs: RefCell::default(),
                link_state: Cell::default(),
                qr_code: RefCell::default(),
                pair_code: RefCell::default(),
                link_error: RefCell::default(),
                archive_opened: Cell::new(false),
                me_id: RefCell::default(),
                me_name: RefCell::default(),
                syncing: Cell::default(),
                sync_progress: Cell::default(),
                ready: Cell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for WhatsApp {
        const NAME: &'static str = "ConversationsWhatsApp";
        type Type = super::WhatsApp;
    }

    #[glib::derived_properties]
    impl ObjectImpl for WhatsApp {
        fn signals() -> &'static [Signal] {
            static SIGNALS: std::sync::OnceLock<Vec<Signal>> = std::sync::OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("toast").param_types([String::static_type()]).build(),
                    Signal::builder("incoming")
                        .param_types([ChatObject::static_type(), MessageObject::static_type()])
                        .build(),
                    Signal::builder("messages-loaded")
                        .param_types([String::static_type(), bool::static_type()])
                        .build(),
                    Signal::builder("chat-removed").param_types([String::static_type()]).build(),
                    Signal::builder("changed").build(),
                    Signal::builder("extras-changed").build(),
                    Signal::builder("statuses-changed").build(),
                    Signal::builder("call-log-changed").build(),
                    Signal::builder("call-changed").build(),
                    Signal::builder("call-video").build(),
                    Signal::builder("status-published").build(),
                    Signal::builder("shared-changed").param_types([String::static_type()]).build(),
                    Signal::builder("group-changed").param_types([String::static_type()]).build(),
                    Signal::builder("invite-link")
                        .param_types([String::static_type(), String::static_type()])
                        .build(),
                    Signal::builder("invite-preview")
                        .param_types([
                            String::static_type(),
                            String::static_type(),
                            String::static_type(),
                            u32::static_type(),
                            String::static_type(),
                        ])
                        .build(),
                    Signal::builder("blocklist-changed").build(),
                    Signal::builder("pins-changed").param_types([String::static_type()]).build(),
                    Signal::builder("starred-changed").build(),
                    Signal::builder("receipts-changed").build(),
                    Signal::builder("chat-hits").param_types([String::static_type()]).build(),
                    Signal::builder("link-preview").param_types([String::static_type()]).build(),
                    Signal::builder("stickers-changed").build(),
                    Signal::builder("labels-changed").build(),
                    Signal::builder("account-changed").build(),
                    Signal::builder("downloads-changed").build(),
                    Signal::builder("uploads-changed").build(),
                    Signal::builder("call-link")
                        .param_types([String::static_type(), String::static_type(), bool::static_type()])
                        .build(),
                    Signal::builder("call-devices").build(),
                    Signal::builder("communities-changed").build(),
                    Signal::builder("status-privacy-changed").build(),
                    Signal::builder("full-avatar")
                        .param_types([String::static_type(), String::static_type()])
                        .build(),
                    Signal::builder("sticker-pack").build(),
                    Signal::builder("cleanup-changed").build(),
                    Signal::builder("sticker-maker").build(),
                    Signal::builder("picture-edited").param_types([u64::static_type()]).build(),
                    Signal::builder("storage-changed").build(),
                    Signal::builder("gifs-changed").build(),
                    Signal::builder("downloaded")
                        .param_types([String::static_type(), String::static_type(), String::static_type()])
                        .build(),
                    Signal::builder("username-found")
                        .param_types([String::static_type(), String::static_type(), String::static_type()])
                        .build(),
                    Signal::builder("reacted")
                        .param_types([
                            String::static_type(),
                            String::static_type(),
                            String::static_type(),
                            String::static_type(),
                        ])
                        .build(),
                    Signal::builder("alert")
                        .param_types([String::static_type(), String::static_type(), String::static_type()])
                        .build(),
                ]
            })
        }
    }
}

glib::wrapper! {
    pub struct WhatsApp(ObjectSubclass<imp::WhatsApp>);
}

impl Default for WhatsApp {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl WhatsApp {
    pub(super) fn dirs() -> AppDirs {
        let name = "conversations";
        AppDirs {
            config: glib::user_config_dir().join(name),
            state: glib::user_data_dir().join(name),
            cache: glib::user_cache_dir().join(name),
            runtime: glib::user_runtime_dir().join(name),
        }
    }

    pub fn start(&self) {
        if self.imp().backend.borrow().is_some() {
            return;
        }
        let dirs = Self::dirs().account(&AccountId::first());
        if let Err(error) = dirs.ensure() {
            self.set_failed(&format!("{}: {error}", gettext("Could not create the data folder")));
            return;
        }
        let (wake, woken) = async_channel::bounded::<()>(1);
        let waker = Waker::new(move || {
            let _ = wake.try_send(());
        });
        let mut backend = Backend::spawn_with_extras(dirs, waker, self.extras().settings().worker_config());
        if let Some(startup) = backend.take_startup() {
            let _ = startup.send(());
        }
        self.imp().backend.replace(Some(backend));
        self.apply_engine_settings();
        glib::timeout_add_seconds_local(
            15,
            glib::clone!(
                #[weak(rename_to = client)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    client.run_due();
                    glib::ControlFlow::Continue
                }
            ),
        );
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = client)]
            self,
            async move {
                while woken.recv().await.is_ok() {
                    client.poll();
                }
            }
        ));
    }

    pub fn shutdown(&self) {
        if let Some(mut backend) = self.imp().backend.take() {
            backend.shutdown();
        }
    }

    pub fn send(&self, command: Command) {
        match self.imp().backend.borrow().as_ref() {
            Some(backend) => backend.send(command),
            None => log::warn!("the engine is not running"),
        }
    }

    pub fn voice(&self) -> crate::integrations::Voice {
        self.imp().voice.clone()
    }

    pub fn send_voice(&self, chat: &str, samples: Vec<f32>, quoting: Option<String>) {
        self.send(Command::SendVoice {
            chat: chat.to_owned(),
            samples,
            quoting: quoting.map(ReplyTarget::from),
        });
    }

    pub fn extras(&self) -> Rc<Extras> {
        self.imp().extras.clone()
    }

    fn subscribe_watched(&self) {
        let watched = self.extras().settings().notify_online_contacts.clone();
        if !watched.is_empty() {
            self.send(Command::SubscribePresence(watched));
        }
    }

    pub fn update_extras(&self, change: impl FnOnce(&mut ExtrasSettings)) {
        let watched = self.extras().settings().notify_online_contacts.clone();
        self.extras().update(change);
        if self.extras().settings().notify_online_contacts != watched && self.link_state() == LinkState::Connected {
            self.subscribe_watched();
        }
        let config = self.extras().settings().worker_config();
        if self.imp().backend.borrow().is_some() {
            self.send(Command::SetExtrasConfig(config));
        }
        self.emit_by_name::<()>("extras-changed", &[]);
    }

    pub fn is_me(&self, id: &str) -> bool {
        let me = self.me_id();
        let user = |id: &str| id.split(['@', ':']).next().unwrap_or_default().to_owned();
        !me.is_empty() && id.ends_with("@s.whatsapp.net") && user(id) == user(&me)
    }

    pub fn default_timer(&self) -> u32 {
        self.imp().default_timer.get()
    }

    pub fn uploads(&self, chat: &str) -> Vec<whatsapp::model::Upload> {
        self.imp().uploads.borrow().iter().filter(|upload| upload.chat == chat).cloned().collect()
    }

    pub fn cancel_upload(&self, id: u64) {
        let gate = self.imp().uploads.borrow().iter().find(|upload| upload.id == id).map(|upload| upload.gate.clone());
        if let Some(gate) = gate {
            gate.cancel();
            self.imp().uploads.borrow_mut().retain(|upload| upload.id != id);
            self.emit_by_name::<()>("uploads-changed", &[]);
        }
    }

    pub fn statuses(&self) -> Vec<StatusEntry> {
        self.extras().statuses()
    }

    pub fn call_log(&self) -> Vec<Message> {
        self.imp().call_log.borrow().clone()
    }

    pub fn call(&self) -> Option<CallUpdate> {
        self.imp().call.borrow().clone()
    }

    pub fn call_textures(&self) -> (Option<gdk::Texture>, Option<gdk::Texture>) {
        (self.imp().call_local.borrow().clone(), self.imp().call_remote.borrow().clone())
    }

    pub fn last_seen(&self, id: &str) -> Option<i64> {
        self.imp().last_seen.borrow().get(id).copied()
    }

    pub fn is_online(&self, id: &str) -> bool {
        self.imp().online.borrow().get(id).copied().unwrap_or(false)
    }

    pub fn chats(&self) -> gio::ListStore {
        self.imp().chats.clone()
    }

    pub fn unread_chats(&self) -> usize {
        let now = whatsapp::util::now();
        self.imp()
            .chat_index
            .borrow()
            .values()
            .filter(|chat| {
                let data = chat.chat();
                !data.archived && !data.locked && !data.muted(now) && data.looks_unread()
            })
            .count()
    }

    pub fn search_results(&self) -> gio::ListStore {
        self.imp().search_results.clone()
    }

    pub fn chat(&self, id: &str) -> Option<ChatObject> {
        self.imp().chat_index.borrow().get(id).cloned()
    }

    pub fn settings(&self) -> gio::Settings {
        self.imp().settings.clone()
    }

    pub fn messages(&self, chat: &str) -> gio::ListStore {
        self.imp()
            .messages
            .borrow_mut()
            .entry(chat.to_owned())
            .or_insert_with(gio::ListStore::new::<MessageObject>)
            .clone()
    }

    pub fn message(&self, chat: &str, id: &str) -> Option<MessageObject> {
        self.imp()
            .message_index
            .borrow()
            .get(&(chat.to_owned(), id.to_owned()))
            .cloned()
    }

    pub fn display_name(&self, id: &str) -> String {
        if let Some(name) = self
            .imp()
            .contacts
            .borrow()
            .get(id)
            .and_then(|contact| contact.display_name().map(str::to_owned))
        {
            return name;
        }
        if let Some(chat) = self.chat(id) {
            return chat.name();
        }
        if id.ends_with("@lid") {
            return self.person_name(id, None);
        }
        whatsapp::model::phone_of(id)
            .map(whatsapp::util::phone)
            .unwrap_or_else(|| id.split('@').next().unwrap_or(id).to_owned())
    }

    pub fn avatar(&self, id: &str) -> Option<PathBuf> {
        if let Some(known) = self.imp().avatars.borrow().get(id) {
            return known.clone();
        }
        self.imp().avatars.borrow_mut().insert(id.to_owned(), None);
        self.send(Command::FetchAvatar {
            id: id.to_owned(),
            full: false,
        });
        None
    }

    pub fn fetch_full_avatar(&self, id: &str) {
        self.send(Command::FetchAvatar { id: id.to_owned(), full: true });
    }

    pub fn open(&self, chat: &str) {
        self.imp().open_chat.replace(Some(chat.to_owned()));
        self.settings().set_string("last-chat", chat).ok();
        if self.messages(chat).n_items() == 0 {
            self.send(Command::LoadChat {
                chat: chat.to_owned(),
                before: None,
            });
        }
        self.mark_read(chat);
        self.send(Command::LoadPins(chat.to_owned()));
        if self.settings().boolean("history-prefetch") {
            self.update_history_prefetch();
        }
    }

    pub fn close(&self) {
        self.imp().open_chat.replace(None);
    }

    pub fn open_chat(&self) -> Option<String> {
        self.imp().open_chat.borrow().clone()
    }

    pub fn mark_read(&self, chat: &str) {
        let Some(object) = self.chat(chat) else {
            return;
        };
        if !object.chat().looks_unread() {
            return;
        }
        self.send(Command::MarkRead {
            chat: chat.to_owned(),
            receipts: self.settings().boolean("send-read-receipts"),
            defer_receipts: false,
        });
        object.update(|chat| {
            chat.unread = 0;
            chat.marked_unread = false;
        });
    }

    pub fn archive_exhausted(&self, chat: &str) -> bool {
        self.imp().complete.borrow().contains(chat)
    }

    pub fn load_older(&self, chat: &str) {
        if !self.imp().loading_older.borrow_mut().insert(chat.to_owned()) {
            return;
        }
        if self.imp().complete.borrow().contains(chat) {
            self.send(Command::FetchOlder {
                chat: chat.to_owned(),
                explicit: true,
            });
            return;
        }
        let oldest: Option<PageKey> = self
            .messages(chat)
            .iter::<MessageObject>()
            .flatten()
            .map(|object| (object.timestamp(), object.id()))
            .min();
        self.send(Command::LoadChat {
            chat: chat.to_owned(),
            before: oldest,
        });
    }

    pub fn send_text(&self, chat: &str, text: String, quoting: Option<String>) {
        self.send_text_with(chat, text, quoting, Vec::new(), None);
    }

    pub fn send_text_with(
        &self,
        chat: &str,
        text: String,
        quoting: Option<String>,
        mentions: Vec<String>,
        preview: Option<whatsapp::model::ComposedPreview>,
    ) {
        self.send(Command::SendText {
            chat: chat.to_owned(),
            text,
            quoting: quoting.map(ReplyTarget::from),
            mentions,
            preview,
        });
        self.set_composing(chat, false);
    }

    pub fn send_files(&self, chat: &str, paths: Vec<PathBuf>, caption: Option<String>, quoting: Option<String>) {
        self.send_files_with(chat, paths, caption, quoting, false);
    }

    pub fn send_files_with(&self, chat: &str, paths: Vec<PathBuf>, caption: Option<String>, quoting: Option<String>, view_once: bool) {
        self.send(Command::SendFiles {
            chat: chat.to_owned(),
            paths,
            documents: false,
            view_once,
            caption,
            mentions: Vec::new(),
            quoting: quoting.map(ReplyTarget::from),
        });
    }

    pub fn edit(&self, chat: &str, id: &str, text: String) {
        self.send(Command::EditText {
            chat: chat.to_owned(),
            id: id.to_owned(),
            text,
            mentions: Vec::new(),
        });
    }

    pub fn react(&self, chat: &str, id: &str, emoji: &str) {
        self.send(Command::React {
            chat: chat.to_owned(),
            message: id.to_owned(),
            emoji: emoji.to_owned(),
        });
    }

    pub fn delete_for_everyone(&self, chat: &str, id: &str) {
        self.send(Command::Revoke {
            chat: chat.to_owned(),
            id: id.to_owned(),
        });
    }

    pub fn delete_for_me(&self, chat: &str, id: &str) {
        self.send(Command::DeleteLocal {
            chat: chat.to_owned(),
            id: id.to_owned(),
        });
    }

    pub fn is_phone_only(&self, chat: &str, id: &str) -> bool {
        self.imp().phone_only.borrow().contains(&(chat.to_owned(), id.to_owned()))
    }

    pub fn retry_download(&self, chat: &str, id: &str) {
        self.imp().phone_only.borrow_mut().remove(&(chat.to_owned(), id.to_owned()));
        if let Some(object) = self.message(chat, id) {
            object.set_phone_only(false);
        }
        self.download(chat, id, true);
    }

    pub fn download(&self, chat: &str, id: &str, manual: bool) {
        if self.is_phone_only(chat, id) {
            return;
        }
        if let Some(object) = self.message(chat, id) {
            if object.progress().is_some() {
                return;
            }
            object.set_progress(Some(0));
        }
        self.send(Command::Download {
            manual,
            card: None,
            chat: chat.to_owned(),
            message: id.to_owned(),
        });
    }

    pub fn set_composing(&self, chat: &str, composing: bool) {
        if composing && !self.settings().boolean("send-typing") {
            return;
        }
        self.send(Command::Composing {
            chat: chat.to_owned(),
            composing,
        });
    }

    pub fn save_draft(&self, chat: &str, text: String) {
        if let Some(object) = self.chat(chat) {
            if object.draft() == text {
                return;
            }
            object.set_draft(text.clone());
        }
        self.send(Command::SaveDraft {
            chat: chat.to_owned(),
            text,
        });
    }

    pub fn search(&self, query: &str) {
        self.search_kind(query, None);
    }

    pub fn search_kind(&self, query: &str, kind: Option<&str>) {
        self.imp().search_results.remove_all();
        if !query.trim().is_empty() || kind.is_some() {
            self.send(Command::SearchMessages {
                query: query.trim().to_owned(),
                kind: kind.map(str::to_owned),
            });
        }
    }

    pub fn view_status(&self, status: &StatusEntry) {
        if status.viewed {
            return;
        }
        self.extras().mark_status_viewed(&status.id);
        let anonymous = {
            let plus = self.extras();
            let settings = plus.settings();
            settings.anonymous_status_view
                || settings.ghost_mode
                || settings.chat_privacy_for(&status.sender).hide_status_view
                || settings.chat_privacy_for(&status.sender).ghost_mode
        };
        if !anonymous {
            self.send(Command::MarkStatusViewed {
                id: status.id.clone(),
                sender: status.sender.clone(),
            });
        }
        self.emit_by_name::<()>("statuses-changed", &[]);
    }

    pub fn publish_text_status(&self, text: String, background: u32, font: i32) {
        self.send(Command::PublishStatusText {
            text,
            background_argb: Some(background),
            font,
            recipients_override: None,
        });
    }

    pub fn publish_voice_status(&self, samples: Vec<f32>, background: u32) {
        self.send(Command::PublishStatusVoice {
            samples,
            background_argb: background,
            recipients_override: None,
        });
    }

    pub fn publish_media_status(&self, path: PathBuf, caption: Option<String>) {
        let hd = self.extras().settings().status_hd_quality;
        self.publish_media_status_with(path, caption, hd);
    }

    pub fn publish_media_status_with(&self, path: PathBuf, caption: Option<String>, hd: bool) {
        let segment_secs = self.extras().settings().effective_status_segment_secs();
        self.send(Command::PublishStatusMedia {
            path,
            caption,
            hd,
            segment_secs,
            recipients_override: None,
        });
    }

    pub fn forward(&self, from: &str, messages: Vec<String>, to: Vec<String>, strip_tag: bool) {
        let audio_as_voice = self.extras().settings().forward_audio_as_voice;
        self.send(Command::ForwardWithOptions {
            from_chat: from.to_owned(),
            messages,
            to_chats: to,
            strip_tag,
            audio_as_voice,
        });
    }

    pub fn broadcast(&self, text: &str, chats: &[String]) {
        let mut delay = 0u32;
        for chat in chats.iter().take(BROADCAST_LIMIT) {
            let (client, chat, text) = (self.clone(), chat.clone(), text.to_owned());
            glib::timeout_add_local_once(std::time::Duration::from_millis(u64::from(delay)), move || {
                client.send_text(&chat, text, None);
            });
            delay += glib::random_int_range(2_000, 5_000) as u32;
        }
    }

    pub fn chat_with_number(&self, number: &str) -> Option<String> {
        let id = whatsapp::extras::normalize_phone_jid(number)?;
        self.ensure_chat(&id, "");
        Some(id)
    }

    pub fn ensure_chat(&self, id: &str, name: &str) {
        if self.chat(id).is_none() {
            self.send(Command::EnsureChat {
                chat: id.to_owned(),
                name: name.to_owned(),
            });
            self.upsert_chat(Chat::new(id.to_owned(), name.to_owned()));
        }
    }

    pub fn find_username(&self, username: &str, key: Option<String>) {
        self.send(Command::FindUsername {
            username: username.trim().trim_start_matches('@').to_owned(),
            key,
        });
    }

    pub fn start_call(&self, chat: &str, video: bool) {
        self.send(Command::StartCall {
            chat: chat.to_owned(),
            video,
            generation: whatsapp::calls::next_generation(),
            cancel: Arc::new(AtomicBool::new(false)),
        });
    }

    pub fn start_people_call(&self, people: Vec<String>, video: bool) {
        self.send(Command::StartPeopleCall {
            people,
            video,
            generation: whatsapp::calls::next_generation(),
            cancel: Arc::new(AtomicBool::new(false)),
        });
    }

    pub fn load_call_log(&self) {
        self.send(Command::LoadCallLog);
    }

    fn run_due(&self) {
        let now = whatsapp::util::now();
        let reminders: Vec<_> = self
            .extras()
            .settings()
            .reminders
            .iter()
            .filter(|reminder| reminder.remind_at <= now)
            .cloned()
            .collect();
        if reminders.is_empty() {
            return;
        }
        for reminder in &reminders {
            self.emit_by_name::<()>(
                "alert",
                &[
                    &format!("reminder-{}", reminder.id),
                    &gettext("Reminder: {}").replace("{}", &reminder.chat_label),
                    &reminder.preview,
                ],
            );
        }
        self.update_extras(|settings| {
            settings.reminders.retain(|reminder| !reminders.iter().any(|done| done.id == reminder.id));
        });
    }

    pub fn is_starred(&self, chat: &str, id: &str) -> bool {
        self.imp().stars.borrow().contains(&(chat.to_owned(), id.to_owned()))
    }

    pub fn set_starred(&self, chat: &str, id: &str, starred: bool) {
        self.send(Command::SetStar { chat: chat.to_owned(), message: id.to_owned(), starred });
    }

    pub fn starred(&self) -> Vec<whatsapp::archive::Starred> {
        self.imp().starred.borrow().clone()
    }

    pub fn pins(&self, chat: &str) -> Vec<whatsapp::archive::Pinned> {
        self.imp().pins.borrow().get(chat).cloned().unwrap_or_default()
    }

    pub fn receipts(&self) -> Option<whatsapp::model::MessageReceipts> {
        self.imp().receipts.borrow().clone()
    }

    pub fn watch_receipts(&self, message: Option<(String, String)>) {
        self.imp().receipts.replace(None);
        self.send(Command::WatchReceipts(message));
    }

    pub fn search_chat(&self, chat: &str, query: &str) {
        self.imp().chat_hits.borrow_mut().remove(chat);
        if !query.trim().is_empty() {
            self.send(Command::SearchChatMessages {
                chat: chat.to_owned(),
                query: query.trim().to_owned(),
                from: None,
                until: None,
            });
        }
    }

    pub fn communities(&self) -> Option<Result<Vec<whatsapp::model::Community>, String>> {
        self.imp().communities.borrow().clone()
    }

    pub fn load_communities(&self) {
        let fresh = self
            .imp()
            .communities_asked
            .get()
            .is_some_and(|asked| asked.elapsed() < std::time::Duration::from_secs(600));
        if fresh && matches!(*self.imp().communities.borrow(), Some(Ok(_))) {
            return;
        }
        self.imp().communities_asked.set(Some(std::time::Instant::now()));
        self.send(Command::LoadCommunities);
    }

    pub fn create_community(&self, name: String, description: String) {
        self.imp().communities_asked.set(None);
        self.send(Command::CreateCommunity { name, description });
    }

    pub fn join_community_group(&self, community: &str, group: &str) {
        self.send(Command::JoinCommunityGroup { community: community.to_owned(), group: group.to_owned() });
    }

    pub fn status_privacy(&self) -> Option<(whatsapp::model::StatusAudience, Vec<String>)> {
        self.imp().status_privacy.borrow().clone()
    }

    pub fn call_devices(&self) -> Option<whatsapp::calls::DeviceList> {
        self.imp().call_devices.borrow().clone()
    }

    pub fn sticker_pack(&self) -> Option<Result<(whatsapp::model::StickerPack, String), String>> {
        self.imp().sticker_pack.borrow().clone()
    }

    pub fn view_sticker_pack(&self, chat: &str, message: &str) {
        self.imp().sticker_pack.replace(None);
        self.send(Command::ViewStickerPack { chat: chat.to_owned(), message: message.to_owned() });
    }

    pub fn update_history_prefetch(&self) {
        self.send(Command::SetHistoryPrefetch {
            on: self.settings().boolean("history-prefetch"),
            focused: self.open_chat(),
        });
    }

    pub fn join_call_link(&self, token: &str, video: bool) {
        self.send(Command::JoinCallLink {
            token: token.to_owned(),
            video,
            generation: whatsapp::calls::next_generation(),
            cancel: Arc::new(AtomicBool::new(false)),
        });
    }

    pub fn downloads(&self) -> Vec<whatsapp::extras::DownloadItemSnapshot> {
        self.imp().downloads.borrow().clone()
    }

    pub fn cleanup_preview(&self) -> Option<Result<whatsapp::archive::cleanup::SelectiveCleanupPreview, String>> {
        self.imp().cleanup_preview.borrow().clone()
    }

    pub fn clear_cleanup_preview(&self) {
        self.imp().cleanup_preview.replace(None);
    }

    pub fn sticker_source(&self) -> Option<Result<whatsapp::model::StickerSourceInspection, String>> {
        self.imp().sticker_source.borrow().clone()
    }

    pub fn sticker_preview(&self) -> Option<Result<PathBuf, String>> {
        self.imp().sticker_preview.borrow().clone()
    }

    pub fn sticker_created(&self) -> Option<Result<PathBuf, String>> {
        self.imp().sticker_created.borrow().clone()
    }

    pub fn reset_sticker_maker(&self) {
        self.imp().sticker_source.replace(None);
        self.imp().sticker_preview.replace(None);
        self.imp().sticker_created.replace(None);
    }

    pub fn take_picture_edit(&self, target: u64) -> Option<Result<PathBuf, String>> {
        self.imp().picture_edits.borrow_mut().remove(&target)
    }

    pub fn sticker_maker_dir(&self) -> PathBuf {
        Self::dirs().account(&AccountId::first()).sticker_cache_dir().join("maker-previews")
    }

    pub fn next_id(&self) -> u64 {
        self.next_request()
    }

    pub fn me_username(&self) -> Option<(String, Option<String>)> {
        self.imp().me_username.borrow().clone()
    }

    pub fn me_about(&self) -> String {
        self.imp().me_about.borrow().clone()
    }

    pub fn account_privacy(&self) -> Vec<(whatsapp::privacy::PrivacyKind, whatsapp::privacy::PrivacyChoice)> {
        self.imp().account_privacy.borrow().clone()
    }

    pub fn receipts_off(&self) -> bool {
        self.imp().receipts_off.get()
    }

    pub fn storage(&self) -> Option<whatsapp::model::StorageStats> {
        self.imp().storage.borrow().clone()
    }

    pub fn load_storage(&self) {
        let token = self.next_request();
        self.send(Command::LoadStorageStats { token });
    }

    pub fn clear_media_cache(&self) {
        let token = self.next_request();
        self.send(Command::ClearMediaCache { token });
    }

    fn apply_engine_settings(&self) {
        let settings = self.settings();
        self.send(Command::SetKeepChatsArchived(settings.boolean("keep-chats-archived")));
        self.update_history_prefetch();
        let folder = settings.string("download-folder");
        if !folder.is_empty() {
            self.send(Command::SetDownloadFolder(Some(PathBuf::from(folder.as_str()))));
        }
    }

    pub fn labels(&self) -> Vec<whatsapp::model::Label> {
        self.imp().labels.borrow().clone()
    }

    pub fn stickers(&self) -> Option<Stickers> {
        self.imp().stickers.borrow().clone()
    }

    pub fn load_stickers(&self) {
        self.send(Command::RecentStickers);
    }

    pub fn send_video_note(&self, chat: &str, path: PathBuf, quoting: Option<String>) {
        self.send(Command::SendVideoNote { chat: chat.to_owned(), path, quoting: quoting.map(ReplyTarget::from) });
    }

    pub fn send_sticker(&self, chat: &str, path: PathBuf, quoting: Option<String>) {
        self.send(Command::SendSticker { chat: chat.to_owned(), path, quoting: quoting.map(ReplyTarget::from) });
    }

    pub fn search_gifs(&self, query: &str) -> bool {
        let key = self.settings().string("giphy-key").to_string();
        let key = if key.is_empty() { option_env!("GIPHY_KEY").unwrap_or_default().to_owned() } else { key };
        if key.is_empty() {
            return false;
        }
        let request = self.next_request();
        self.imp().gifs.replace((request, Vec::new(), String::new()));
        self.send(Command::SearchGifs { query: query.trim().to_owned(), key, offset: 0, request });
        true
    }

    pub fn gifs(&self) -> (Vec<whatsapp::model::Gif>, String) {
        let gifs = self.imp().gifs.borrow();
        (gifs.1.clone(), gifs.2.clone())
    }

    pub fn send_gif(&self, chat: &str, gif: whatsapp::model::Gif, quoting: Option<String>) {
        self.send(Command::SendGif { chat: chat.to_owned(), gif, quoting: quoting.map(ReplyTarget::from) });
    }

    pub fn fetch_link_preview(&self, url: &str) {
        if self.imp().link_previews_disabled.get() || self.imp().link_previews.borrow().contains_key(url) {
            return;
        }
        self.send(Command::FetchLinkPreview { url: url.to_owned() });
    }

    pub fn link_preview(&self, url: &str) -> Option<whatsapp::model::ComposedPreview> {
        self.imp().link_previews.borrow().get(url).cloned().flatten()
    }

    pub fn chat_hits(&self, chat: &str) -> Vec<Message> {
        self.imp().chat_hits.borrow().get(chat).cloned().unwrap_or_default()
    }

    fn next_request(&self) -> u64 {
        let request = self.imp().requests.get();
        self.imp().requests.set(request + 1);
        request
    }

    pub fn list_shared(&self, chat: &str) {
        let request = self.next_request();
        self.imp().shared_requests.borrow_mut().insert(request, chat.to_owned());
        self.send(Command::ListChatShared {
            chat: chat.to_owned(),
            request,
        });
    }

    pub fn shared(&self, chat: &str) -> Option<whatsapp::model::ChatMedia> {
        self.imp().shared.borrow().get(chat).cloned()
    }

    pub fn create_group(&self, subject: String, members: Vec<String>, picture: Option<PathBuf>) {
        let request = self.next_request();
        self.send(Command::CreateGroup {
            request,
            subject,
            members,
            picture,
        });
    }

    pub fn export_chat(&self, chat: &str, include_media: bool) {
        let request = self.next_request();
        self.send(Command::ExportChat {
            request,
            chat: chat.to_owned(),
            include_media,
        });
    }

    pub fn is_blocked(&self, chat: &str) -> Option<bool> {
        self.imp().blocked.borrow().as_ref().map(|blocked| blocked.contains(chat))
    }

    pub fn blocked(&self) -> Option<Vec<String>> {
        self.imp().blocked.borrow().as_ref().map(|blocked| blocked.iter().cloned().collect())
    }

    pub fn join_requests(&self, chat: &str) -> Vec<whatsapp::model::GroupJoinRequest> {
        self.imp().join_requests.borrow().get(chat).cloned().unwrap_or_default()
    }

    pub fn contacts(&self) -> Vec<(String, String)> {
        let mut people: Vec<(String, String)> = self
            .imp()
            .contacts
            .borrow()
            .values()
            .filter(|contact| contact.id.ends_with("@s.whatsapp.net") || contact.id.ends_with("@lid"))
            .filter(|contact| !contact.id.starts_with("0@"))
            .filter_map(|contact| contact.display_name().map(|name| (contact.id.clone(), name.to_owned())))
            .filter(|(_, name)| name != "WhatsApp")
            .collect();
        people.sort_by_key(|(_, name)| name.to_lowercase());
        people.dedup_by(|a, b| a.0 == b.0);
        people
    }

    pub fn is_admin(&self, chat: &str) -> bool {
        self.chat(chat).is_some_and(|chat| chat.chat().admin)
    }

    pub fn pair_with_phone(&self, phone: &str) {
        let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
        self.send(Command::PairWithPhone(digits));
    }

    pub fn poll(&self) {
        let events = match self.imp().backend.borrow().as_ref() {
            Some(backend) => backend.poll(),
            None => return,
        };
        if events.is_empty() {
            return;
        }
        for event in events {
            self.handle(event);
        }
        self.emit_by_name::<()>("changed", &[]);
    }

    fn handle(&self, event: Event) {
        if !matches!(event, Event::Link(LinkStatus::Failed(_))) {
            self.imp().archive_opened.set(true);
        }
        match event {
            Event::Link(status) => self.set_link(status),
            Event::Me { id, name, about, .. } => {
                self.imp().me_about.replace(about.unwrap_or_default());
                self.emit_by_name::<()>("account-changed", &[]);
                self.imp().me_id.replace(id);
                self.notify_me_id();
                self.imp().me_name.replace(name.unwrap_or_default());
                self.notify_me_name();
            }
            Event::Chats(chats) => self.set_chats(chats),
            Event::ChatUpdated(chat) => {
                self.upsert_chat(*chat);
            }
            Event::ChatRemoved { chat } => self.remove_chat(&chat),
            Event::Drafts(drafts) => {
                for (chat, text) in drafts {
                    if let Some(object) = self.chat(&chat) {
                        object.set_draft(text);
                    }
                }
            }
            Event::MemberLabels(labels) => {
                let mut known = self.imp().member_labels.borrow_mut();
                for (chat, member, label) in labels {
                    if label.is_empty() {
                        known.remove(&(chat, member));
                    } else {
                        known.insert((chat, member), label);
                    }
                }
                drop(known);
                self.emit_by_name::<()>("changed", &[]);
            }
            Event::IdAliases(aliases) => {
                self.imp().aliases.borrow_mut().extend(aliases);
                self.emit_by_name::<()>("changed", &[]);
            }
            Event::Contacts(contacts) => {
                let mut known = self.imp().contacts.borrow_mut();
                for contact in contacts {
                    known.insert(contact.id.clone(), contact);
                }
            }
            Event::Messages {
                chat,
                messages,
                older,
                complete,
            } => {
                if complete {
                    self.imp().complete.borrow_mut().insert(chat.clone());
                }
                self.imp().loading_older.borrow_mut().remove(&chat);
                self.add_messages(&chat, messages);
                self.emit_by_name::<()>("messages-loaded", &[&chat, &older]);
            }
            Event::OlderFetched { chat, .. } | Event::HistoryUnavailable { chat, .. } => {
                self.imp().loading_older.borrow_mut().remove(&chat);
            }
            Event::MessageUpdated(message) => {
                let chat = message.chat.clone();
                self.add_messages(&chat, vec![*message]);
            }
            Event::Incoming { chat, message } => self.incoming(&chat, *message),
            Event::Reacted { chat, id, sender, emoji } => {
                self.emit_by_name::<()>("reacted", &[&chat, &id, &sender, &emoji]);
            }
            Event::MessageDeleted { chat, id } => self.remove_message(&chat, &id),
            Event::ChatCleared { chat, .. } => {
                self.messages(&chat).remove_all();
                self.imp()
                    .message_index
                    .borrow_mut()
                    .retain(|(owner, _), _| owner != &chat);
            }
            Event::Media {
                chat,
                message,
                result,
                ..
            } => self.media_downloaded(&chat, &message, result),
            Event::DownloadProgress {
                chat,
                message,
                percent,
            } => {
                if let Some(object) = self.message(&chat, &message) {
                    object.set_progress(Some(percent));
                }
            }
            Event::Avatar { id, path, full: true } => {
                let path = path.map(|path| path.display().to_string()).unwrap_or_default();
                self.emit_by_name::<()>("full-avatar", &[&id, &path]);
            }
            Event::Avatar { id, path, full: false } => {
                self.imp().avatars.borrow_mut().insert(id.clone(), path.clone());
                if let Some(chat) = self.chat(&id) {
                    chat.set_avatar(path);
                }
            }
            Event::Typing {
                chat,
                sender,
                activity,
            } => self.typing(&chat, &sender, activity.is_some()),
            Event::SearchHits { messages, .. } => {
                let objects: Vec<MessageObject> = messages
                    .into_iter()
                    .map(|message| {
                        let sender = self.sender_label(&message);
                        MessageObject::new(message, sender)
                    })
                    .collect();
                self.imp().search_results.splice(0, self.imp().search_results.n_items(), &objects);
            }
            Event::Syncing(syncing) => {
                self.imp().syncing.set(syncing);
                self.notify_syncing();
            }
            Event::SyncProgress(percent) => {
                self.imp().sync_progress.set(percent);
                self.notify_sync_progress();
            }
            Event::Error(message) | Event::Info(message) => self.toast(&message),
            Event::StatusUpdate(entry) => {
                let new = !self.statuses().iter().any(|known| known.id == entry.id);
                let notify = new && self.extras().settings().should_notify_status(&entry.sender);
                let sender = entry
                    .sender_name
                    .clone()
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| self.display_name(&entry.sender));
                let id = entry.id.clone();
                self.extras().add_status(entry);
                self.emit_by_name::<()>("statuses-changed", &[]);
                if notify {
                    self.emit_by_name::<()>(
                        "alert",
                        &[&format!("status-{id}"), &gettext("New Status Update"), &sender],
                    );
                }
            }
            Event::StatusesSeen(ids) => {
                for id in &ids {
                    self.extras().mark_status_viewed(id);
                }
                self.emit_by_name::<()>("statuses-changed", &[]);
            }
            Event::StatusViewed { ids, viewer, at } => {
                let mut changed = false;
                for id in &ids {
                    changed |= self.extras().add_status_view(id, &viewer, at);
                }
                if changed {
                    self.emit_by_name::<()>("statuses-changed", &[]);
                }
            }
            Event::StatusRevoked { id } => {
                self.extras().revoke_status(&id);
                self.emit_by_name::<()>("statuses-changed", &[]);
            }
            Event::StatusPublished(result) => match result {
                Ok(_) => {
                    self.toast(&gettext("Status posted"));
                    self.emit_by_name::<()>("status-published", &[]);
                }
                Err(error) => self.toast(&format!("{}: {error}", gettext("Could not post the status"))),
            },
            Event::MessageRevokeBlocked { chat, id } => {
                self.extras().keep_deleted(&chat, &id);
                if self.settings().boolean("alert-deleted") {
                    let who = self
                        .message(&chat, &id)
                        .map(|object| object.message().sender.clone())
                        .map(|sender| self.display_name(&sender))
                        .unwrap_or_else(|| self.display_name(&chat));
                    let text = self
                        .message(&chat, &id)
                        .map(|object| super::summary::one_line(&super::summary::message_text(&object.message())))
                        .unwrap_or_default();
                    self.emit_by_name::<()>(
                        "alert",
                        &[&format!("deleted-{chat}-{id}"), &gettext("{} deleted a message").replace("{}", &who), &text],
                    );
                }
                if let Some(object) = self.message(&chat, &id) {
                    object.update(|_| {});
                }
            }
            Event::CallLog(log) => {
                self.imp().call_log.replace(log);
                self.emit_by_name::<()>("call-log-changed", &[]);
            }
            Event::Call(update) | Event::PhoneOnlyCall(update) => self.set_call(*update),
            Event::CallVideo { local, remote, .. } => {
                let texture = |image: Option<Arc<whatsapp::pixels::ColorImage>>| {
                    image.map(|image| {
                        gdk::MemoryTexture::new(
                            image.width() as i32,
                            image.height() as i32,
                            gdk::MemoryFormat::R8g8b8a8Premultiplied,
                            &glib::Bytes::from(image.as_raw()),
                            image.width() * 4,
                        )
                        .upcast::<gdk::Texture>()
                    })
                };
                if let Some(local) = texture(local) {
                    self.imp().call_local.replace(Some(local));
                }
                if let Some(remote) = texture(remote) {
                    self.imp().call_remote.replace(Some(remote));
                }
                self.emit_by_name::<()>("call-video", &[]);
            }
            Event::Presence { id, online, last_seen } => {
                if let Some(at) = last_seen.filter(|at| *at > 0) {
                    self.imp().last_seen.borrow_mut().insert(id.clone(), at);
                }
                let was = self.imp().online.borrow_mut().insert(id.clone(), online).unwrap_or(false);
                if let Some(chat) = self.chat(&id) {
                    chat.update(|_| {});
                }
                if online && !was && self.extras().settings().is_watching_online(&id) {
                    self.emit_by_name::<()>(
                        "alert",
                        &[
                            &format!("online-{id}"),
                            &gettext("{} is online").replace("{}", &self.display_name(&id)),
                            &String::new(),
                        ],
                    );
                }
            }
            Event::AccountPrivacy { values, failed } => {
                if !failed {
                    self.imp().account_privacy.replace(values);
                }
                self.emit_by_name::<()>("account-changed", &[]);
            }
            Event::AccountPrivacyFailed { .. } => {
                self.toast(&gettext("Could not change the privacy setting"));
                self.send(Command::FetchAccountPrivacy);
            }
            Event::AccountPrivacySaved { .. } => self.send(Command::FetchAccountPrivacy),
            Event::ReceiptsPrivacy { disabled } => {
                self.imp().receipts_off.set(disabled);
                self.emit_by_name::<()>("account-changed", &[]);
            }
            Event::StorageStats { stats, cleared, .. } => {
                self.imp().storage.replace(stats);
                if cleared {
                    self.toast(&gettext("Media cache cleared"));
                }
                self.emit_by_name::<()>("storage-changed", &[]);
            }
            Event::Labels(labels) => {
                self.imp().labels.replace(labels);
                self.emit_by_name::<()>("labels-changed", &[]);
            }
            Event::Stickers { favorites, packs, recent, .. } => {
                self.imp().stickers.replace(Some(Stickers { favorites, recent, packs }));
                self.emit_by_name::<()>("stickers-changed", &[]);
            }
            Event::Gifs { request, results, .. } => {
                let mut gifs = self.imp().gifs.borrow_mut();
                if gifs.0 != request {
                    return;
                }
                match results {
                    Ok(page) => {
                        gifs.1 = page.gifs;
                        gifs.2 = String::new();
                    }
                    Err(error) => {
                        gifs.1.clear();
                        gifs.2 = if error.bad_key { gettext("GIPHY refused the API key in Preferences") } else { error.message };
                    }
                }
                drop(gifs);
                self.emit_by_name::<()>("gifs-changed", &[]);
            }
            Event::CallDevices(devices) => {
                self.imp().call_devices.replace(Some(*devices));
                self.emit_by_name::<()>("call-devices", &[]);
            }
            Event::StickerPackPreview(result) => {
                self.imp().sticker_pack.replace(Some(result));
                self.emit_by_name::<()>("sticker-pack", &[]);
            }
            Event::DownloadsSnapshot(items) => {
                self.imp().downloads.replace(items);
                self.emit_by_name::<()>("downloads-changed", &[]);
            }
            Event::SelectiveCleanupPreview(result) => {
                self.imp().cleanup_preview.replace(Some(result.map_err(|error| error.to_string())));
                self.emit_by_name::<()>("cleanup-changed", &[]);
            }
            Event::SelectiveCleanupDone(result) => match result {
                Ok(done) => self.toast(&gettext("Removed {} messages and freed {}")
                    .replacen("{}", &done.deleted_messages.to_string(), 1)
                    .replacen("{}", &glib::format_size(done.freed_bytes), 1)),
                Err(error) => self.toast(&format!("{}: {error}", gettext("Cleanup failed"))),
            },
            Event::StickerSourcePicked(result) => {
                self.imp().sticker_source.replace(Some(result));
                self.emit_by_name::<()>("sticker-maker", &[]);
            }
            Event::StickerLivePreview(result) => {
                self.imp().sticker_preview.replace(Some(result.map(|(path, _)| path)));
                self.emit_by_name::<()>("sticker-maker", &[]);
            }
            Event::StickerCreated(result) => {
                self.imp().sticker_created.replace(Some(result.map(|(path, ..)| path)));
                self.emit_by_name::<()>("sticker-maker", &[]);
            }
            Event::PictureEdited { target, result } => {
                self.imp().picture_edits.borrow_mut().insert(target, result);
                self.emit_by_name::<()>("picture-edited", &[&target]);
            }
            Event::LinkPreview { url, preview } => {
                self.imp().link_previews.borrow_mut().insert(url.clone(), preview);
                self.emit_by_name::<()>("link-preview", &[&url]);
            }
            Event::LinkPreviewsDisabled(disabled) => self.imp().link_previews_disabled.set(disabled),
            Event::Stars { chat, ids } => {
                {
                    let mut stars = self.imp().stars.borrow_mut();
                    stars.retain(|(owner, _)| owner != &chat);
                    stars.extend(ids.iter().map(|id| (chat.clone(), id.clone())));
                }
                for id in ids {
                    if let Some(object) = self.message(&chat, &id) {
                        object.update(|_| {});
                    }
                }
            }
            Event::StarChanged { chat, message, starred, .. } => {
                let key = (chat.clone(), message.clone());
                if starred {
                    self.imp().stars.borrow_mut().insert(key);
                } else {
                    self.imp().stars.borrow_mut().remove(&key);
                }
                if let Some(object) = self.message(&chat, &message) {
                    object.update(|_| {});
                }
            }
            Event::StarredList(list) => {
                self.imp().starred.replace(list);
                self.emit_by_name::<()>("starred-changed", &[]);
            }
            Event::Pins { chat, items } => {
                self.imp().pins.borrow_mut().insert(chat.clone(), items);
                self.emit_by_name::<()>("pins-changed", &[&chat]);
            }
            Event::PinChanged { chat, .. } => {
                self.send(Command::LoadPins(chat));
            }
            Event::Receipts(receipts) => {
                self.imp().receipts.replace(Some(receipts));
                self.emit_by_name::<()>("receipts-changed", &[]);
            }
            Event::ChatHits { chat, messages, .. } => {
                self.imp().chat_hits.borrow_mut().insert(chat.clone(), messages);
                self.emit_by_name::<()>("chat-hits", &[&chat]);
            }
            Event::ChatShared { request, result } => {
                let Some(chat) = self.imp().shared_requests.borrow_mut().remove(&request) else {
                    return;
                };
                match result {
                    Ok(media) => {
                        self.imp().shared.borrow_mut().insert(chat.clone(), media);
                    }
                    Err(error) => log::warn!("could not list shared media: {error}"),
                }
                self.emit_by_name::<()>("shared-changed", &[&chat]);
            }
            Event::ChatSharedChanged(chat) => {
                if self.imp().shared.borrow().contains_key(&chat) {
                    self.list_shared(&chat);
                }
            }
            Event::GroupInviteLink { chat, result, .. } => {
                let link = match result {
                    Ok(link) => link.as_str().to_owned(),
                    Err(error) => {
                        self.toast(&error.message(whatsapp::i18n::Locale::default()));
                        String::new()
                    }
                };
                self.emit_by_name::<()>("invite-link", &[&chat, &link]);
            }
            Event::GroupMembersAdded { chat, result } => {
                match result {
                    Ok(added) if !added.refused.is_empty() => {
                        let refused: Vec<(String, _)> = added
                            .refused
                            .iter()
                            .map(|(id, why)| (self.display_name(id), *why))
                            .collect();
                        for message in whatsapp::group_admin::refused_messages(whatsapp::i18n::Locale::default(), &refused) {
                            self.toast(&message);
                        }
                    }
                    Ok(_) => {}
                    Err(error) => self.toast(&error.message(whatsapp::i18n::Locale::default())),
                }
                self.emit_by_name::<()>("group-changed", &[&chat]);
            }
            Event::GroupMemberChanged { chat, result, .. } | Event::GroupPermissionSaved { chat, result, .. } => {
                if let Err(error) = result {
                    self.toast(&error.message(whatsapp::i18n::Locale::default()));
                }
                self.emit_by_name::<()>("group-changed", &[&chat]);
            }
            Event::GroupJoinRequests { chat, result } => {
                match result {
                    Ok(requests) => {
                        self.imp().join_requests.borrow_mut().insert(chat.clone(), requests);
                    }
                    Err(error) => self.toast(&error),
                }
                self.emit_by_name::<()>("group-changed", &[&chat]);
            }
            Event::GroupCreated { result, .. } => match result {
                Ok(created) => {
                    self.toast(&gettext("Group created"));
                    if let Some(window) = crate::application::ConversationsApplication::instance().window() {
                        window.show_chat(&created.chat);
                    }
                }
                Err(error) => self.toast(&error.message(whatsapp::i18n::Locale::default())),
            },
            Event::InvitePreview { code, result } => {
                let (subject, description, members, error) = match result {
                    Ok(info) => (info.subject, info.description.unwrap_or_default(), info.members as u32, String::new()),
                    Err(error) => (String::new(), String::new(), 0, error),
                };
                self.emit_by_name::<()>("invite-preview", &[&code, &subject, &description, &members, &error]);
            }
            Event::StatusPrivacy { audience, people } => {
                self.imp().status_privacy.replace(Some((audience, people)));
                self.emit_by_name::<()>("status-privacy-changed", &[]);
            }
            Event::Communities(result) => {
                self.imp().communities.replace(Some(result));
                self.emit_by_name::<()>("communities-changed", &[]);
            }
            Event::CommunityGroupJoined { group, result } => match result {
                Ok(()) => {
                    self.imp().communities_asked.set(None);
                    self.load_communities();
                    if let Some(window) = crate::application::ConversationsApplication::instance().window() {
                        window.show_chat(&group);
                    }
                }
                Err(error) => self.toast(&format!("{}: {error}", gettext("Could not join the group"))),
            },
            Event::InviteJoined { result, .. } => match result {
                Ok((chat, _)) => {
                    if let Some(window) = crate::application::ConversationsApplication::instance().window() {
                        window.show_chat(&chat);
                    }
                }
                Err(error) => self.toast(&error),
            },
            Event::Blocklist { state, error } => {
                if let Some(ids) = state.ids {
                    self.imp().blocked.replace(Some(ids.into_iter().collect()));
                }
                if let Some(error) = error {
                    self.toast(&error.message(whatsapp::i18n::Locale::default()));
                }
                self.emit_by_name::<()>("blocklist-changed", &[]);
            }
            Event::ChatExportFinished { result, .. } => match result {
                Ok(Some((path, _))) => self.toast(&gettext("Chat exported to {}").replace("{}", &path.display().to_string())),
                Ok(None) => {}
                Err(error) => self.toast(&format!("{}: {error}", gettext("Could not export the chat"))),
            },
            Event::SendRefused { .. } => {
                self.toast(&gettext("The message could not be sent"));
            }
            Event::UploadProgress {
                id,
                gate,
                chat,
                name,
                percent,
                seconds_left,
            } => {
                {
                    let mut uploads = self.imp().uploads.borrow_mut();
                    let upload = whatsapp::model::Upload {
                        id,
                        gate,
                        chat,
                        name,
                        percent,
                        seconds_left,
                    };
                    match uploads.iter_mut().find(|known| known.id == id) {
                        Some(known) => *known = upload,
                        None => uploads.push(upload),
                    }
                }
                self.emit_by_name::<()>("uploads-changed", &[]);
            }
            Event::DefaultTimer(seconds) => {
                self.imp().default_timer.set(seconds);
                self.emit_by_name::<()>("account-changed", &[]);
            }
            Event::OwnUsername { username, key } => {
                self.imp().me_username.replace(username.map(|username| (username, key)));
                self.emit_by_name::<()>("account-changed", &[]);
            }
            Event::ChannelCreated { chat } => {
                self.emit_by_name::<()>("username-found", &[&String::new(), &"found".to_owned(), &chat]);
            }
            Event::UsernameFound { username, result } => {
                use whatsapp::backend::UsernameResult;
                let (outcome, chat) = match result {
                    UsernameResult::Found { chat, name } => {
                        self.ensure_chat(&chat, &name);
                        ("found", chat)
                    }
                    UsernameResult::KeyRequired => ("key", String::new()),
                    UsernameResult::NotFound => ("missing", String::new()),
                    UsernameResult::Failed(error) => {
                        log::warn!("username lookup failed: {error}");
                        ("failed", String::new())
                    }
                };
                self.emit_by_name::<()>("username-found", &[&username, &outcome.to_owned(), &chat]);
            }
            Event::CallLinkCreated { url, token, video } => {
                self.emit_by_name::<()>("call-link", &[&url, &token, &video]);
            }
            Event::UploadEnded { id } => {
                self.imp().uploads.borrow_mut().retain(|upload| upload.id != id);
                self.emit_by_name::<()>("uploads-changed", &[]);
            }
            Event::ArchiveFailed { archived, failure } => {
                let message = match (archived, failure) {
                    (_, ArchiveFailure::Offline) => gettext("Connect to WhatsApp to change archived chats"),
                    (true, _) => gettext("Could not archive the chat"),
                    (false, _) => gettext("Could not unarchive the chat"),
                };
                self.toast(&message);
            }
            Event::PinLimit(limit) => {
                self.toast(&gettext("You can only pin {} chats").replace("{}", &limit.to_string()));
            }
            Event::ForwardLimit { limit, .. } => {
                self.toast(&gettext("You can forward up to {} messages at a time").replace("{}", &limit.to_string()));
            }
            Event::PollCreated { error: Some(error), .. } => {
                self.toast(&format!("{}: {error}", gettext("Could not send the poll")));
            }
            Event::PollVoted { error: Some(error), .. } => {
                self.toast(&format!("{}: {error}", gettext("Could not vote")));
            }
            Event::GroupJoinRequestHandled { result: Err(error), .. } => {
                self.toast(&format!("{}: {error}", gettext("Could not handle the join request")));
            }
            Event::GroupMembersChanged { failed, .. } if !failed.is_empty() => {
                let names = failed.iter().map(|(id, _)| self.display_name(id)).collect::<Vec<_>>().join(", ");
                self.toast(&format!("{}: {names}", gettext("Could not change some members")));
            }
            _ => {}
        }
    }

    fn set_call(&self, update: CallUpdate) {
        let over = matches!(update.phase, CallPhase::Ended | CallPhase::Failed);
        if over {
            self.imp().call_local.replace(None);
            self.imp().call_remote.replace(None);
            self.load_call_log();
        }
        self.imp().call.replace(Some(update));
        self.emit_by_name::<()>("call-changed", &[]);
        if over {
            self.imp().call.replace(None);
        }
    }

    fn toast(&self, message: &str) {
        self.emit_by_name::<()>("toast", &[&message.to_owned()]);
    }

    pub fn archive_unreadable(&self) -> bool {
        !self.imp().archive_opened.get()
    }

    pub fn start_over_archive(&self) {
        self.send(Command::StartOverArchive);
    }

    fn set_failed(&self, error: &str) {
        self.imp().link_error.replace(error.to_owned());
        self.notify_link_error();
        self.imp().link_state.set(LinkState::Failed);
        self.notify_link_state();
    }

    fn set_link(&self, status: LinkStatus) {
        let state = match &status {
            LinkStatus::Starting => LinkState::Starting,
            LinkStatus::Unlinked { qr, pair_code, .. } => {
                let qr = qr.clone().unwrap_or_default();
                if *self.imp().qr_code.borrow() != qr {
                    self.imp().qr_code.replace(qr);
                    self.notify_qr_code();
                }
                let code = pair_code.clone().unwrap_or_default();
                if *self.imp().pair_code.borrow() != code {
                    self.imp().pair_code.replace(code);
                    self.notify_pair_code();
                }
                LinkState::Unlinked
            }
            LinkStatus::Connecting => LinkState::Connecting,
            LinkStatus::Connected => LinkState::Connected,
            LinkStatus::Disconnected { .. } | LinkStatus::PausedDnd => LinkState::Disconnected,
            LinkStatus::LoggedOut => LinkState::LoggedOut,
            LinkStatus::Failed(error) => {
                self.imp().link_error.replace(error.clone());
                self.notify_link_error();
                LinkState::Failed
            }
        };
        if state == LinkState::Connected {
            self.send(Command::SetOnline(true));
            self.load_call_log();
            self.subscribe_watched();
        }
        if state == LinkState::LoggedOut {
            self.forget_everything();
        }
        if self.imp().link_state.get() != state {
            self.imp().link_state.set(state);
            self.notify_link_state();
        }
    }

    fn forget_everything(&self) {
        self.imp().chats.remove_all();
        self.imp().chat_index.borrow_mut().clear();
        self.imp().messages.borrow_mut().clear();
        self.imp().message_index.borrow_mut().clear();
        self.imp().complete.borrow_mut().clear();
        self.imp().avatars.borrow_mut().clear();
        self.imp().open_chat.replace(None);
    }

    fn set_chats(&self, chats: Vec<Chat>) {
        let mut fresh = Vec::new();
        let seen: HashSet<String> = chats.iter().map(|chat| chat.id.clone()).collect();
        for chat in chats {
            let existing = self.chat(&chat.id);
            match existing {
                Some(object) => object.replace(chat),
                None => {
                    let object = ChatObject::new(chat);
                    self.imp().chat_index.borrow_mut().insert(object.id(), object.clone());
                    fresh.push(object);
                }
            }
        }
        let gone: Vec<String> = self
            .imp()
            .chat_index
            .borrow()
            .keys()
            .filter(|id| !seen.contains(*id))
            .cloned()
            .collect();
        for id in gone {
            self.remove_chat(&id);
        }
        if !fresh.is_empty() {
            self.imp().chats.extend_from_slice(&fresh);
        }
        if !self.imp().ready.get() {
            self.imp().ready.set(true);
            self.notify_ready();
        }
    }

    fn upsert_chat(&self, chat: Chat) -> ChatObject {
        if let Some(object) = self.chat(&chat.id) {
            object.replace(chat);
            return object;
        }
        let object = ChatObject::new(chat);
        self.imp().chat_index.borrow_mut().insert(object.id(), object.clone());
        self.imp().chats.append(&object);
        object
    }

    fn remove_chat(&self, id: &str) {
        let Some(object) = self.imp().chat_index.borrow_mut().remove(id) else {
            return;
        };
        if let Some(position) = self.imp().chats.find(&object) {
            self.imp().chats.remove(position);
        }
        self.emit_by_name::<()>("chat-removed", &[&id.to_owned()]);
    }

    fn sender_label(&self, message: &Message) -> Option<String> {
        if message.from_me || !message.chat.ends_with("@g.us") {
            return None;
        }
        Some(self.person_name(&message.sender, message.sender_name.as_deref()))
    }

    pub fn person_name(&self, id: &str, push_name: Option<&str>) -> String {
        if id.ends_with("@lid")
            && let Some(phone) = self.imp().aliases.borrow().get(id).cloned()
        {
            return self.person_name(&phone, push_name);
        }
        let contact = self.imp().contacts.borrow().get(id).cloned();
        if let Some(saved) = contact.as_ref().and_then(|contact| contact.full_name.clone()).filter(|name| !name.trim().is_empty()) {
            return saved;
        }
        if let Some(name) = self.chat(id).map(|chat| chat.chat().name.clone()).filter(|name| !name.trim().is_empty() && !looks_numeric(name)) {
            return name;
        }
        if let Some(push) = push_name
            .map(str::to_owned)
            .or_else(|| contact.and_then(|contact| contact.push_name))
            .filter(|name| !name.trim().is_empty() && !looks_numeric(name))
        {
            return push;
        }
        match whatsapp::model::phone_of(id) {
            Some(phone) => whatsapp::util::phone(phone),
            None => gettext("Unknown"),
        }
    }

    pub fn member_label(&self, chat: &str, member: &str) -> Option<String> {
        self.imp().member_labels.borrow().get(&(chat.to_owned(), member.to_owned())).cloned()
    }

    pub fn seen_name(&self, chat: &str, id: &str) -> Option<String> {
        let store = self.imp().messages.borrow().get(chat).cloned()?;
        store
            .iter::<MessageObject>()
            .flatten()
            .filter_map(|object| {
                let message = object.message();
                (message.sender == id).then(|| message.sender_name.clone()).flatten()
            })
            .find(|name| !name.trim().is_empty() && !looks_numeric(name))
    }

    fn add_messages(&self, chat: &str, messages: Vec<Message>) {
        let store = self.messages(chat);
        let mut fresh = Vec::new();
        let auto_download = self.settings().boolean("auto-download");
        for message in messages {
            let key = (chat.to_owned(), message.id.clone());
            let wants_download = self.wants_auto_download(auto_download, &message);
            let id = message.id.clone();
            let existing = self.imp().message_index.borrow().get(&key).cloned();
            match existing {
                Some(object) => {
                    let before = {
                        let old = object.message();
                        match (&old.content, &message.content) {
                            (Content::Text { text: old_text, .. }, Content::Text { text: new_text, .. })
                                if message.edited && old_text != new_text =>
                            {
                                Some((old.timestamp, old_text.clone()))
                            }
                            _ => None,
                        }
                    };
                    if let Some((at, text)) = before {
                        self.extras().remember_edit(chat, &message.id, at, text);
                    }
                    object.replace(message)
                }
                None => {
                    let sender = self.sender_label(&message);
                    let phone_only = self.imp().phone_only.borrow().contains(&(chat.to_owned(), message.id.clone()));
                    let object = MessageObject::new(message, sender);
                    object.set_phone_only(phone_only);
                    self.imp().message_index.borrow_mut().insert(key, object.clone());
                    fresh.push(object);
                }
            }
            if wants_download {
                self.download(chat, &id, false);
            }
        }
        if !fresh.is_empty() {
            store.extend_from_slice(&fresh);
        }
    }

    fn remove_message(&self, chat: &str, id: &str) {
        let Some(object) = self
            .imp()
            .message_index
            .borrow_mut()
            .remove(&(chat.to_owned(), id.to_owned()))
        else {
            return;
        };
        let store = self.messages(chat);
        if let Some(position) = store.find(&object) {
            store.remove(position);
        }
    }

    fn incoming(&self, chat: &str, message: Message) {
        let id = message.id.clone();
        let from_me = message.from_me;
        self.add_messages(chat, vec![message]);
        let (Some(chat_object), Some(message_object)) = (self.chat(chat), self.message(chat, &id)) else {
            return;
        };
        chat_object.set_typing(None);
        if !from_me {
            self.emit_by_name::<()>("incoming", &[&chat_object, &message_object]);
        }
    }

    fn media_downloaded(&self, chat: &str, message: &str, result: Result<PathBuf, String>) {
        if let Ok(path) = &result {
            self.emit_by_name::<()>("downloaded", &[&chat.to_owned(), &message.to_owned(), &path.display().to_string()]);
        }
        let key = (chat.to_owned(), message.to_owned());
        match &result {
            Err(error) if error == whatsapp::model::PHONE_ONLY_MEDIA => {
                self.imp().phone_only.borrow_mut().insert(key);
            }
            Ok(_) => {
                self.imp().phone_only.borrow_mut().remove(&key);
            }
            Err(_) => {}
        }
        let Some(object) = self.message(chat, message) else {
            return;
        };
        match result {
            Ok(path) => object.update(|message| {
                if let Some(media) = media_mut(message) {
                    media.path = Some(path);
                }
            }),
            Err(error) => {
                log::debug!("download failed: {error}");
                object.set_phone_only(error == whatsapp::model::PHONE_ONLY_MEDIA);
                object.update(|_| {});
            }
        }
        object.set_progress(None);
    }

    fn wants_auto_download(&self, global: bool, message: &Message) -> bool {
        use whatsapp::extras::DownloadMediaKind as Kind;
        let Some(media) = media(message) else {
            return false;
        };
        if media.path.is_some() || !media.is_within_download_limit() {
            return false;
        }
        let kind = match &message.content {
            Content::Image { .. } => Kind::Photo,
            Content::Sticker { .. } => Kind::Sticker,
            Content::Audio { .. } => Kind::Audio,
            Content::Video { .. } => Kind::Video,
            Content::Document { .. } => Kind::Document,
            _ => return false,
        };
        self.extras().settings().download_rules.allows_auto(global, &message.chat, kind, media.size)
    }

    fn typing(&self, chat: &str, sender: &str, typing: bool) {
        let Some(object) = self.chat(chat) else {
            return;
        };
        let label = typing.then(|| {
            if object.is_group() {
                gettext("{} is typing…").replace("{}", &self.display_name(sender))
            } else {
                gettext("typing…")
            }
        });
        object.set_typing(label);
    }
}

fn media_mut(message: &mut Message) -> Option<&mut whatsapp::model::Media> {
    match &mut message.content {
        Content::Image { media, .. }
        | Content::Video { media, .. }
        | Content::Audio { media, .. }
        | Content::Document { media, .. }
        | Content::Sticker { media, .. } => Some(media),
        _ => None,
    }
}

const BROADCAST_LIMIT: usize = 256;

fn looks_numeric(name: &str) -> bool {
    let digits = name.chars().filter(char::is_ascii_digit).count();
    digits >= 6 && name.chars().all(|c| c.is_ascii_digit() || " +-()~".contains(c))
}
