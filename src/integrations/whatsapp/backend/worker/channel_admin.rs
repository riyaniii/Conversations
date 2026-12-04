use super::*;

impl Worker {
    pub(super) fn default_channels_read_only(&mut self) {
        const KEY: &str = "channels_read_only";
        if self.archive.meta(KEY).ok().flatten().as_deref() == Some("1") {
            return;
        }
        match self.archive.mark_channels_read_only() {
            Ok(_) => {
                let _ = self.archive.set_meta(KEY, "1");
            }
            Err(error) => log::warn!("could not mark channels read-only: {error}"),
        }
    }

    pub(super) fn update_channel(
        &mut self,
        chat: ChatId,
        name: Option<String>,
        description: Option<String>,
        picture: Option<Vec<u8>>,
    ) {
        let (Some(client), Some(jid)) = (self.connected_client(), Self::jid_of(&chat)) else {
            self.emit(Event::Error("Not connected to WhatsApp".to_owned()));
            return;
        };
        let commands = self.commands.clone();
        let events = self.events.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            let mut failed = None;
            if name.is_some() || description.is_some() {
                match crate::mex::rename(&client, &jid, name.as_deref(), description.as_deref()).await {
                    Ok(channel) => {
                        let _ = commands.send(Command::ChannelEdited {
                            chat: chat.clone(),
                            name: Some(channel.name.clone()),
                            description: Some(channel.description.clone().unwrap_or_default()),
                        });
                    }
                    Err(error) => failed = Some(error.to_string()),
                }
            }
            if let Some(jpeg) = picture.filter(|_| failed.is_none()) {
                match crate::mex::set_picture(&client, &jid, &jpeg).await {
                    Ok(channel) => {
                        let picture = crate::backend::ChannelPicture::of(&channel);
                        let _ = commands.send(Command::ChannelPictures(Some(vec![(chat.clone(), picture)])));
                    }
                    Err(error) => failed = Some(error.to_string()),
                }
            }
            let event = match failed {
                Some(error) => Event::Error(format!("Could not change the channel: {error}")),
                None => Event::Info("Channel updated".to_owned()),
            };
            let _ = events.send(event);
            waker.wake();
        });
    }

    pub(super) fn channel_edited(&mut self, chat: &str, name: Option<String>, description: Option<String>) {
        if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
            let _ = self.archive.rename_chat(chat, &name);
        }
        if let Some(description) = description {
            let _ = self.archive.set_group_description(chat, &description);
        }
        self.emit_chat(chat);
    }

    pub(super) fn delete_channel(&mut self, chat: ChatId) {
        let (Some(client), Some(jid)) = (self.connected_client(), Self::jid_of(&chat)) else {
            self.emit(Event::Error("Not connected to WhatsApp".to_owned()));
            return;
        };
        let commands = self.commands.clone();
        let events = self.events.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            match crate::mex::delete(&client, &jid).await {
                Ok(()) => {
                    let _ = commands.send(Command::ChannelDeleted(chat));
                    let _ = events.send(Event::Info("Channel deleted".to_owned()));
                }
                Err(error) => {
                    let _ = events.send(Event::Error(format!("Could not delete the channel: {error}")));
                }
            }
            waker.wake();
        });
    }
}
