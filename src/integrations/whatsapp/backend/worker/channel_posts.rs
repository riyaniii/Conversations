use super::*;

const POSTS: u32 = 50;

impl Worker {
    pub(super) fn fetch_channel_posts(&mut self, chat: &str) {
        if !chat.ends_with("@newsletter") || !self.channels_fetched.insert(chat.to_owned()) {
            return;
        }
        let (Some(client), Some(jid)) = (self.connected_client(), Self::jid_of(chat)) else {
            self.channels_fetched.remove(chat);
            return;
        };
        let commands = self.commands.clone();
        let chat = chat.to_owned();
        tokio::spawn(async move {
            let posts = match client.newsletter().get_messages(jid, POSTS, None).await {
                Ok(posts) => posts,
                Err(error) => {
                    log::debug!("channel posts not fetched: {error}");
                    return;
                }
            };
            let posts = posts
                .into_iter()
                .filter_map(|post| {
                    let message = post.message?;
                    let id = post
                        .message_id
                        .map(|id| id.to_string())
                        .unwrap_or_else(|| post.server_id.to_string());
                    Some((
                        id,
                        post.server_id,
                        i64::try_from(post.timestamp).unwrap_or_default(),
                        post.is_sender,
                        message.encode_to_vec(),
                    ))
                })
                .collect();
            let _ = commands.send(Command::ChannelPosts { chat, posts });
        });
    }

    pub(super) fn store_channel_posts(&mut self, chat: ChatId, posts: Vec<(String, u64, i64, bool, Vec<u8>)>) {
        let mut added = 0;
        for (id, server_id, timestamp, from_me, raw) in posts {
            self.channel_server_ids.insert((chat.clone(), id.clone()), server_id);
            if self.archive.message(&chat, &id).ok().flatten().is_some() {
                continue;
            }
            let Ok(message) = wa::Message::decode_from_slice(&raw) else {
                continue;
            };
            let Some(content) = classify(&message) else {
                continue;
            };
            let row = Message {
                id,
                chat: chat.clone(),
                sender: chat.clone(),
                sender_name: None,
                from_me,
                timestamp,
                content,
                status: if from_me { Delivery::Sent } else { Delivery::Read },
                delivered_at: None,
                read_at: None,
                quoted: None,
                reactions: Vec::new(),
                history_order: None,
                edited: false,
                mentions: Vec::new(),
                forwarded: false,
                forwarded_many: false,
                thumbnail: thumbnail_of(message.get_base_message()),
            };
            if self.archive.insert_message(&row, Some(&raw)).is_ok() {
                added += 1;
            }
        }
        if added > 0 {
            self.emit_chat(&chat);
            self.send_page(&chat, None);
        }
    }

    pub(super) fn follow_channel(&mut self, code: String) {
        let Some(client) = self.connected_client() else {
            self.emit(Event::Error("Not connected to WhatsApp".to_owned()));
            return;
        };
        let commands = self.commands.clone();
        let events = self.events.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            let followed = async {
                let channel = crate::mex::channel_by_invite(&client, &code).await?;
                crate::mex::join(&client, &channel.jid).await?;
                Ok::<_, crate::mex::MexFailure>(channel)
            }
            .await;
            match followed {
                Ok(channel) => {
                    let chat = channel.jid.to_string();
                    let _ = commands.send(Command::EnsureChat {
                        chat: chat.clone(),
                        name: channel.name.clone(),
                    });
                    let _ = commands.send(Command::ChannelRoles(vec![(chat.clone(), channel_can_post(&channel))]));
                    let _ = events.send(Event::Info(format!("Following {}", channel.name)));
                }
                Err(error) => {
                    let _ = events.send(Event::Error(format!("Could not follow the channel: {error}")));
                }
            }
            waker.wake();
        });
    }

    pub(super) fn check_unlisted_channels(&mut self, listed: &[(String, String)]) {
        let Some(client) = self.connected_client() else {
            return;
        };
        let Ok(chats) = self.archive.chats() else {
            return;
        };
        let unlisted: Vec<String> = chats
            .into_iter()
            .filter(|chat| chat.is_channel() && !listed.iter().any(|(id, _)| *id == chat.id))
            .map(|chat| chat.id)
            .collect();
        if unlisted.is_empty() {
            return;
        }
        let commands = self.commands.clone();
        tokio::spawn(async move {
            for chat in unlisted {
                let Ok(jid) = chat.parse::<whatsapp_rust::Jid>() else {
                    continue;
                };
                if let Err(crate::mex::MexFailure::Code(404, _)) = crate::mex::channel(&client, &jid).await {
                    let _ = commands.send(Command::ChannelGone(chat));
                }
            }
        });
    }

    pub(super) fn channel_gone(&mut self, chat: &str) {
        if self.archive.delete_chat(chat).is_ok_and(|removed| removed.existed) {
            log::info!("a deleted channel was removed");
            self.cancel_archive(chat);
            self.emit(Event::ChatRemoved { chat: chat.to_owned() });
        }
    }

    pub(super) fn learn_channel(&mut self, chat: &str) {
        let (Some(client), Ok(jid)) = (self.connected_client(), chat.parse::<whatsapp_rust::Jid>()) else {
            return;
        };
        let commands = self.commands.clone();
        let chat = chat.to_owned();
        tokio::spawn(async move {
            match crate::mex::channel(&client, &jid).await {
                Ok(channel) => {
                    let can_post = channel_can_post(&channel);
                    let _ = commands.send(Command::ChannelLearned { chat, name: channel.name, can_post });
                }
                Err(crate::mex::MexFailure::Code(404, _)) => {
                    let _ = commands.send(Command::ChannelGone(chat));
                }
                Err(error) => log::debug!("a new channel was not looked up: {error}"),
            }
        });
    }

    pub(super) fn channel_learned(&mut self, chat: &str, name: &str, can_post: bool) {
        let Ok(Some(known)) = self.archive.chat(chat) else {
            return;
        };
        let mut changed = false;
        if !name.trim().is_empty() && name != known.name {
            changed |= self.archive.rename_chat(chat, name).is_ok();
        }
        changed |= matches!(self.archive.set_read_only(chat, !can_post), Ok(true));
        if changed {
            self.emit_chat(chat);
        }
    }

    pub(super) fn set_channel_roles(&mut self, roles: Vec<(String, bool)>) {
        for (chat, can_post) in roles {
            if matches!(self.archive.set_read_only(&chat, !can_post), Ok(true)) {
                self.emit_chat(&chat);
            }
        }
    }

    pub(super) fn create_channel(&mut self, name: String, description: String) {
        let Some(client) = self.connected_client() else {
            self.emit(Event::Error("Not connected to WhatsApp".to_owned()));
            return;
        };
        let commands = self.commands.clone();
        let events = self.events.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            let description = Some(description.trim()).filter(|text| !text.is_empty());
            match crate::mex::create(&client, name.trim(), description).await {
                Ok(channel) => {
                    let chat = channel.jid.to_string();
                    let _ = commands.send(Command::EnsureChat {
                        chat: chat.clone(),
                        name: channel.name.clone(),
                    });
                    let _ = commands.send(Command::ChannelRoles(vec![(chat.clone(), true)]));
                    let _ = events.send(Event::ChannelCreated { chat });
                }
                Err(error) => {
                    log::warn!("channel creation failed: {error}");
                    let _ = events.send(Event::Error(format!("Could not create the channel: {error}")));
                }
            }
            waker.wake();
        });
    }

    pub(super) fn create_call_link(&mut self, video: bool) {
        use whatsapp_rust::types::group_call::CallLinkMedia;
        let Some(client) = self.connected_client() else {
            self.emit(Event::Error("Not connected to WhatsApp".to_owned()));
            return;
        };
        let events = self.events.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            let media = if video { CallLinkMedia::Video } else { CallLinkMedia::Audio };
            let event = match client.voip().create_call_link(media).await {
                Ok(link) => Event::CallLinkCreated {
                    url: link.url(),
                    token: link.token.clone(),
                    video,
                },
                Err(error) => Event::Error(format!("Could not create a call link: {error}")),
            };
            let _ = events.send(event);
            waker.wake();
        });
    }

    pub(super) fn set_default_timer(&mut self, seconds: u32) {
        let Some(client) = self.connected_client() else {
            self.emit(Event::Error("Not connected to WhatsApp".to_owned()));
            return;
        };
        let _ = self.archive.set_meta("default_ephemeral_expiration", &seconds.to_string());
        let _ = self
            .archive
            .set_meta("default_ephemeral_setting_timestamp", &crate::util::now().to_string());
        self.emit(Event::DefaultTimer(seconds));
        let events = self.events.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            if let Err(error) = client.set_default_disappearing_mode(seconds).await {
                let _ = events.send(Event::Error(format!("Could not change the default message timer: {error}")));
                waker.wake();
            }
        });
    }
}

pub(super) fn channel_can_post(channel: &whatsapp_rust::NewsletterMetadata) -> bool {
    use whatsapp_rust::NewsletterRole;
    matches!(channel.role, Some(NewsletterRole::Owner | NewsletterRole::Admin))
}
