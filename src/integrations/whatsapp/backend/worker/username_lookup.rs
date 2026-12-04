use super::*;
use crate::backend::UsernameResult;
use whatsapp_rust::wacore::iq::usync::UsernameLookup;

impl Worker {
    pub(super) fn find_username(&mut self, username: String, key: Option<String>) {
        let Some(client) = self.connected_client() else {
            self.emit(Event::Error("Not connected to WhatsApp".to_owned()));
            return;
        };
        let events = self.events.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            let key = key.filter(|key| !key.trim().is_empty());
            let result = match client.contacts().find_by_username(&username, key.as_deref()).await {
                Ok(UsernameLookup::Found(user)) => {
                    let chat = user.pn_jid.as_ref().unwrap_or(&user.jid).to_non_ad().to_string();
                    let name = user
                        .verified_name
                        .as_ref()
                        .and_then(|verified| verified.name.clone())
                        .map(|name| name.to_string())
                        .or_else(|| user.username.as_ref().map(|name| format!("@{name}")))
                        .unwrap_or_else(|| format!("@{username}"));
                    UsernameResult::Found { chat, name }
                }
                Ok(UsernameLookup::KeyRequired { .. }) => UsernameResult::KeyRequired,
                Ok(_) => UsernameResult::NotFound,
                Err(error) => UsernameResult::Failed(error.to_string()),
            };
            let _ = events.send(Event::UsernameFound { username, result });
            waker.wake();
        });
    }
}
