use super::*;

const WAITING: &str = "Waiting for this message";
const LOOKBACK: usize = 200;

impl Worker {
    pub(super) fn ask_phone_again(&mut self, chat: &str) {
        let Some(client) = self.connected_client() else {
            return;
        };
        if !self.placeholders_asked.insert(chat.to_owned()) {
            return;
        }
        let (Ok(rows), Some(chat_jid)) = (self.archive.messages(chat, None, LOOKBACK), Self::jid_of(chat)) else {
            return;
        };
        let group = ChatKind::from_id(chat) == ChatKind::Group;
        let infos: Vec<Arc<MessageInfo>> = rows
            .into_iter()
            .filter(|row| match &row.content {
                Content::Unsupported { what } => what.starts_with(WAITING),
                Content::PhoneOnly { view_once: true, .. } => !row.from_me,
                _ => false,
            })
            .filter_map(|row| {
                let sender = Self::jid_of(&row.sender)?;
                let timestamp = whatsapp_rust::wacore::time::from_secs(row.timestamp)?;
                Some(Arc::new(MessageInfo {
                    id: row.id.as_str().into(),
                    source: MessageSource {
                        chat: chat_jid.clone(),
                        sender,
                        is_from_me: row.from_me,
                        is_group: group,
                        ..Default::default()
                    },
                    timestamp,
                    ..Default::default()
                }))
            })
            .collect();
        if infos.is_empty() {
            return;
        }
        log::info!("asking the phone again for {} waiting messages", infos.len());
        tokio::spawn(async move {
            for info in infos {
                if let Err(error) = client.retry_pdo_placeholder_resend_request(&info).await {
                    log::debug!("phone resend not requested: {error}");
                }
            }
        });
    }
}
