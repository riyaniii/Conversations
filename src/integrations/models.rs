use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use gtk::glib;
use gtk::glib::prelude::*;
use gtk::glib::subclass::prelude::*;
use whatsapp::model::{Chat, ChatKind, Content, Delivery, Message};

mod chat_imp {
    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::ChatObject)]
    pub struct ChatObject {
        pub chat: RefCell<Option<Chat>>,
        pub avatar: RefCell<Option<PathBuf>>,
        pub typing: RefCell<Option<String>>,
        pub draft: RefCell<String>,
        #[property(get, set)]
        pub revision: Cell<u64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ChatObject {
        const NAME: &'static str = "ConversationsChatObject";
        type Type = super::ChatObject;
    }

    #[glib::derived_properties]
    impl ObjectImpl for ChatObject {}
}

glib::wrapper! {
    pub struct ChatObject(ObjectSubclass<chat_imp::ChatObject>);
}

impl ChatObject {
    pub fn new(chat: Chat) -> Self {
        let object: Self = glib::Object::new();
        object.imp().chat.replace(Some(chat));
        object
    }

    pub fn chat(&self) -> std::cell::Ref<'_, Chat> {
        std::cell::Ref::map(self.imp().chat.borrow(), |chat| chat.as_ref().expect("chat is set at construction"))
    }

    pub fn id(&self) -> String {
        self.chat().id.clone()
    }

    pub fn name(&self) -> String {
        let chat = self.chat();
        if chat.name.is_empty() {
            whatsapp::model::phone_of(&chat.id)
                .map(whatsapp::util::phone)
                .unwrap_or_else(|| chat.id.clone())
        } else {
            chat.name.clone()
        }
    }

    pub fn is_group(&self) -> bool {
        self.chat().kind == ChatKind::Group
    }

    pub fn muted(&self) -> bool {
        self.chat().muted(whatsapp::util::now())
    }

    pub fn replace(&self, chat: Chat) {
        self.imp().chat.replace(Some(chat));
        self.changed();
    }

    pub fn update(&self, change: impl FnOnce(&mut Chat)) {
        if let Some(chat) = self.imp().chat.borrow_mut().as_mut() {
            change(chat);
        }
        self.changed();
    }

    pub fn avatar(&self) -> Option<PathBuf> {
        self.imp().avatar.borrow().clone()
    }

    pub fn set_avatar(&self, path: Option<PathBuf>) {
        self.imp().avatar.replace(path);
        self.changed();
    }

    pub fn typing(&self) -> Option<String> {
        self.imp().typing.borrow().clone()
    }

    pub fn set_typing(&self, typing: Option<String>) {
        if *self.imp().typing.borrow() != typing {
            self.imp().typing.replace(typing);
            self.changed();
        }
    }

    pub fn draft(&self) -> String {
        self.imp().draft.borrow().clone()
    }

    pub fn set_draft(&self, draft: String) {
        if *self.imp().draft.borrow() != draft {
            self.imp().draft.replace(draft);
            self.changed();
        }
    }

    fn changed(&self) {
        self.set_revision(self.revision().wrapping_add(1));
    }
}

mod message_imp {
    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::MessageObject)]
    pub struct MessageObject {
        pub message: RefCell<Option<Message>>,
        pub progress: Cell<Option<u8>>,
        pub phone_only: Cell<bool>,
        pub sender_label: RefCell<Option<String>>,
        pub album: RefCell<Vec<super::MessageObject>>,
        pub in_album: Cell<bool>,
        pub starts_run: Cell<bool>,
        #[property(get, set)]
        pub revision: Cell<u64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MessageObject {
        const NAME: &'static str = "ConversationsMessageObject";
        type Type = super::MessageObject;
    }

    #[glib::derived_properties]
    impl ObjectImpl for MessageObject {}
}

glib::wrapper! {
    pub struct MessageObject(ObjectSubclass<message_imp::MessageObject>);
}

impl MessageObject {
    pub fn new(message: Message, sender_label: Option<String>) -> Self {
        let object: Self = glib::Object::new();
        object.imp().message.replace(Some(message));
        object.imp().sender_label.replace(sender_label);
        object
    }

    pub fn message(&self) -> std::cell::Ref<'_, Message> {
        std::cell::Ref::map(self.imp().message.borrow(), |message| {
            message.as_ref().expect("message is set at construction")
        })
    }

    pub fn id(&self) -> String {
        self.message().id.clone()
    }

    pub fn timestamp(&self) -> i64 {
        self.message().timestamp
    }

    pub fn sender_label(&self) -> Option<String> {
        self.imp().sender_label.borrow().clone()
    }

    pub fn progress(&self) -> Option<u8> {
        self.imp().progress.get()
    }

    pub fn phone_only(&self) -> bool {
        self.imp().phone_only.get()
    }

    pub fn set_phone_only(&self, phone_only: bool) {
        self.imp().phone_only.set(phone_only);
    }

    pub fn set_progress(&self, progress: Option<u8>) {
        self.imp().progress.set(progress);
        self.changed();
    }

    pub fn replace(&self, message: Message) {
        let mut message = message;
        if let (Some(new), Some(old)) = (media_mut(&mut message), self.media_path()) {
            if new.path.is_none() {
                new.path = Some(old);
            }
        }
        self.imp().message.replace(Some(message));
        self.imp().progress.set(None);
        self.changed();
    }

    pub fn update(&self, change: impl FnOnce(&mut Message)) {
        if let Some(message) = self.imp().message.borrow_mut().as_mut() {
            change(message);
        }
        self.changed();
    }

    pub fn media_path(&self) -> Option<PathBuf> {
        media(&self.message()).and_then(|media| media.path.clone())
    }

    pub fn is_notice(&self) -> bool {
        matches!(
            self.message().content,
            Content::DisappearingTimer { .. } | Content::Call { .. } | Content::GroupNotice { .. }
        )
    }

    pub fn album(&self) -> Vec<MessageObject> {
        self.imp().album.borrow().clone()
    }

    pub fn set_album(&self, album: Vec<MessageObject>) {
        let same = {
            let current = self.imp().album.borrow();
            current.len() == album.len() && current.iter().zip(&album).all(|(a, b)| a == b)
        };
        if !same {
            self.imp().album.replace(album);
            self.changed();
        }
    }

    pub fn starts_run(&self) -> bool {
        self.imp().starts_run.get()
    }

    pub fn set_starts_run(&self, starts: bool) {
        if self.imp().starts_run.replace(starts) != starts {
            self.changed();
        }
    }

    pub fn in_album(&self) -> bool {
        self.imp().in_album.get()
    }

    pub fn set_in_album(&self, in_album: bool) {
        self.imp().in_album.set(in_album);
    }

    pub fn is_pending(&self) -> bool {
        matches!(self.message().status, Delivery::Pending)
    }

    fn changed(&self) {
        self.set_revision(self.revision().wrapping_add(1));
    }
}

pub fn media(message: &Message) -> Option<&whatsapp::model::Media> {
    match &message.content {
        Content::Image { media, .. }
        | Content::Video { media, .. }
        | Content::Audio { media, .. }
        | Content::Document { media, .. }
        | Content::Sticker { media, .. } => Some(media),
        _ => None,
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
