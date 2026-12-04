use super::*;
use whatsapp_rust::spam_report::{SpamFlow, SpamReportRequest};

const REPORT_LOOKBACK: usize = 50;

impl Worker {
    pub(super) fn report(&mut self, chat: ChatId, message: Option<String>) {
        let chat = self.canonical_str(&chat);
        let group = ChatKind::from_id(&chat) == ChatKind::Group;
        let target = match &message {
            Some(id) => self.archive.message(&chat, id).ok().flatten(),
            None => self
                .archive
                .messages(&chat, None, REPORT_LOOKBACK)
                .ok()
                .and_then(|rows| rows.into_iter().rev().find(|row| !row.from_me && !matches!(row.content, Content::Revoked))),
        };
        let Some(target) = target else {
            self.emit(Event::Error("There is no message from this chat to report".to_owned()));
            return;
        };
        let (Some(client), Some(jid)) = (self.connected_client(), Self::jid_of(&chat)) else {
            self.emit(Event::Error("Not connected to WhatsApp".to_owned()));
            return;
        };
        let raw = self.archive.raw(&chat, &target.id).ok().flatten();
        let subject = group
            .then(|| self.archive.chat(&chat).ok().flatten().map(|row| row.name))
            .flatten()
            .filter(|name| !name.is_empty());
        let request = SpamReportRequest {
            message_id: target.id.clone(),
            message_timestamp: u64::try_from(target.timestamp).unwrap_or_default(),
            from_jid: Some(jid.clone()),
            participant_jid: if group { Self::jid_of(&target.sender) } else { None },
            group_jid: group.then_some(jid),
            group_subject: subject,
            spam_flow: match (message.is_some(), group) {
                (true, _) => SpamFlow::MessageMenu,
                (false, true) => SpamFlow::GroupInfoReport,
                (false, false) => SpamFlow::ContactInfo,
            },
            raw_message: raw,
            ..Default::default()
        };
        let events = self.events.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            let event = match client.send_spam_report(request).await {
                Ok(_) => Event::Info("Reported to WhatsApp".to_owned()),
                Err(error) => Event::Error(format!("Could not report: {error}")),
            };
            let _ = events.send(event);
            waker.wake();
        });
    }
}
