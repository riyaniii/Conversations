use super::*;
use crate::extras::{StatusEntry, StatusKind};

const STATUS_CHAT: &str = "status@broadcast";

fn quoted_status(status: &StatusEntry) -> wa::Message {
    let caption = status.text.clone().filter(|text| !text.is_empty());
    let thumbnail = || {
        status
            .media_path
            .as_deref()
            .filter(|_| status.kind == StatusKind::Image)
            .and_then(|path| image::open(path).ok())
            .and_then(|image| thumbnail_jpeg(&image))
    };
    let mut message = wa::Message::default();
    match status.kind {
        StatusKind::Text => message.conversation = Some(caption.unwrap_or_default()),
        StatusKind::Image => {
            let mut image = wa::message::ImageMessage::default();
            image.caption = caption;
            image.mimetype = status.mime.clone();
            image.jpeg_thumbnail = thumbnail();
            message.image_message = MessageField::some(image);
        }
        StatusKind::Video => {
            let mut video = wa::message::VideoMessage::default();
            video.caption = caption;
            video.mimetype = status.mime.clone();
            message.video_message = MessageField::some(video);
        }
    }
    message
}

fn status_summary(status: &StatusEntry) -> String {
    let text = status.text.clone().filter(|text| !text.is_empty());
    match status.kind {
        StatusKind::Text => text.unwrap_or_else(|| "Status".to_owned()),
        StatusKind::Image => text.unwrap_or_else(|| "Photo".to_owned()),
        StatusKind::Video => text.unwrap_or_else(|| "Video".to_owned()),
    }
}

impl Worker {
    pub(super) fn reply_to_status(&mut self, status: StatusEntry, text: String) {
        let text = text.trim().to_owned();
        if text.is_empty() || status.id.is_empty() {
            return;
        }
        let chat = self.canonical_str(&status.sender);
        let (Some(client), Some(jid), Some(sender), Some(source)) = (
            self.connected_client(),
            Self::jid_of(&chat),
            Self::jid_of(&status.sender),
            Self::jid_of(STATUS_CHAT),
        ) else {
            self.emit(Event::Error("Not connected to WhatsApp".to_owned()));
            return;
        };
        let original = quoted_status(&status);
        let context = whatsapp_rust::wacore::proto_helpers::build_quote_context_with_info(
            status.id.clone(),
            &sender,
            &source,
            &jid,
            &original,
        );
        let shown = Quoted {
            chat: Some(STATUS_CHAT.to_owned()),
            id: status.id.clone(),
            sender: chat.clone(),
            sender_name: status.sender_name.clone().or_else(|| self.name_for(&chat)),
            summary: status_summary(&status),
            labelled: Some(status.kind != StatusKind::Text),
            mentions: Vec::new(),
        };
        let mut message = outgoing_text(text.clone(), Some(context), &[]);
        let expiration = self.apply_ephemeral(&chat, &mut message);
        let id = client.generate_message_id().into_string();
        let row = Message {
            id: id.clone(),
            chat: chat.clone(),
            sender: self.me(),
            sender_name: None,
            from_me: true,
            timestamp: crate::util::now(),
            content: Content::text(text),
            status: Delivery::Pending,
            delivered_at: None,
            read_at: None,
            quoted: Some(shown),
            reactions: Vec::new(),
            history_order: None,
            edited: false,
            mentions: Vec::new(),
            forwarded: false,
            forwarded_many: false,
            thumbnail: None,
        };
        self.store_message(row, Some(message.encode_to_vec()), None);
        tokio::spawn(send_outgoing(
            client,
            self.commands.clone(),
            chat,
            jid,
            id,
            message,
            expiration,
            None,
        ));
    }

    pub(super) fn subscribe_presence(&mut self, chats: Vec<ChatId>) {
        if self.extras_passive_presence() {
            return;
        }
        let Some(client) = self.connected_client() else {
            return;
        };
        let me = self.me();
        let chats: Vec<String> = chats
            .iter()
            .map(|chat| self.canonical_str(chat))
            .filter(|chat| ChatKind::from_id(chat) == ChatKind::Direct && *chat != me)
            .collect();
        let jids: Vec<Jid> = chats.iter().filter_map(|chat| Self::jid_of(chat)).collect();
        self.presence_subscribed.extend(chats);
        if jids.is_empty() {
            return;
        }
        tokio::spawn(async move {
            for jid in jids {
                if let Err(error) = client.presence().subscribe(jid).await {
                    log::debug!("presence not subscribed: {error}");
                }
            }
        });
    }
}
