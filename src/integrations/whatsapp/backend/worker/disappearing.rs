use super::*;

const TIMER_ACK_PATIENCE: Duration = Duration::from_secs(30);
const TIMER_LATE_ACK_PATIENCE: Duration = Duration::from_secs(5 * 60);
const EARLY_ACK_TTL: Duration = Duration::from_secs(60);
const EARLY_ACK_LIMIT: usize = 256;

#[derive(Clone)]
pub(super) struct TimerAck {
    chat: ChatId,
    seconds: u32,
    sent_at: i64,
    deadline: Instant,
    reported: bool,
}

pub(super) struct EarlyAck {
    pub(super) error: Option<String>,
    at: Instant,
}

impl Worker {
    pub(super) fn set_disappearing_timer(&mut self, chat: ChatId, seconds: u32) {
        let is_group = ChatKind::from_id(&chat) == ChatKind::Group;
        if is_group
            && !self
                .archive
                .chat(&chat)
                .ok()
                .flatten()
                .is_some_and(|row| row.can_edit_info())
        {
            self.emit(Event::Error(
                "Only admins can change disappearing messages.".to_owned(),
            ));
            return;
        }
        let (Some(client), Some(jid)) = (self.connected_client(), Self::jid_of(&chat)) else {
            self.emit(Event::Error(
                "Connect to WhatsApp to change disappearing messages.".to_owned(),
            ));
            return;
        };
        self.timer_saving(&chat, true);
        let session = self.account_session;
        let commands = self.commands.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            if is_group {
                let result = client
                    .groups()
                    .set_ephemeral(jid, seconds)
                    .await
                    .map_err(|error| error.to_string());
                let _ = commands.send(Command::GroupEdited {
                    chat,
                    edit: GroupEdit::Timer(seconds),
                    session,
                    result,
                });
            } else {
                let result = client
                    .set_chat_disappearing_timer(jid, seconds)
                    .await
                    .map(|sent| {
                        let setting = sent
                            .message
                            .get_base_message()
                            .protocol_message
                            .as_option()
                            .and_then(|protocol| protocol.ephemeral_setting_timestamp);
                        (
                            sent.message_id.to_string(),
                            setting.unwrap_or_else(crate::util::now),
                        )
                    })
                    .map_err(|error| error.to_string());
                let _ = commands.send(Command::TimerSet {
                    chat,
                    session,
                    seconds,
                    result,
                });
            }
            waker.wake();
        });
    }

    pub(super) fn timer_saving(&self, chat: &ChatId, saving: bool) {
        self.emit(Event::TimerSaving {
            chat: chat.clone(),
            saving,
        });
        let canonical = self.canonical_str(chat);
        if canonical != *chat {
            self.emit(Event::TimerSaving {
                chat: canonical,
                saving,
            });
        }
    }

    pub(super) fn timer_set(
        &mut self,
        chat: ChatId,
        session: u64,
        seconds: u32,
        result: Result<(String, i64), String>,
    ) {
        if session != self.account_session {
            return;
        }
        match result {
            Ok((id, sent_at)) => {
                self.awaiting_ack.insert(
                    id.clone(),
                    AwaitingAck::Timer(TimerAck {
                        chat,
                        seconds,
                        sent_at,
                        deadline: Instant::now() + TIMER_ACK_PATIENCE,
                        reported: false,
                    }),
                );
                if let Some(early) = self.take_early_ack(&id) {
                    self.resolve_timer_ack(&id, early.error.as_deref());
                }
            }
            Err(error) => {
                self.timer_saving(&chat, false);
                log::warn!("could not change disappearing messages ({error})");
                self.emit(Event::Error(
                    "Could not change disappearing messages.".to_owned(),
                ));
            }
        }
    }

    pub(super) fn settle_timer_ack(&mut self, ack: &wa_events::ServerAck) {
        self.resolve_timer_ack(&ack.id, ack.error.as_deref());
    }

    fn resolve_timer_ack(&mut self, id: &str, error: Option<&str>) {
        let Some(AwaitingAck::Timer(pending)) = self.awaiting_ack.remove(id) else {
            return;
        };
        let chat = self.canonical_str(&pending.chat);
        let newer_waiting = self.awaiting_ack.values().any(|awaiting| match awaiting {
            AwaitingAck::Timer(other) => !other.reported && self.canonical_str(&other.chat) == chat,
            AwaitingAck::Message(_) => false,
        });
        if !pending.reported && !newer_waiting {
            self.timer_saving(&pending.chat, false);
        }
        if let Some(error) = error {
            if !pending.reported {
                log::warn!("WhatsApp refused a disappearing-messages change ({error})");
                self.emit(Event::Error(
                    "Could not change disappearing messages.".to_owned(),
                ));
            }
            return;
        }
        if self
            .archive
            .set_ephemeral(&chat, pending.seconds, pending.sent_at)
            .unwrap_or(false)
        {
            self.file_timer_notice(
                &chat,
                &format!("{}{}", crate::model::TIMER_NOTICE_PREFIX, id),
                self.me(),
                true,
                pending.sent_at,
                pending.seconds,
                None,
            );
            self.emit_chat(&chat);
        }
    }

    pub(super) fn clear_timer_saving(&self) {
        for awaiting in self.awaiting_ack.values() {
            if let AwaitingAck::Timer(timer) = awaiting {
                self.timer_saving(&timer.chat, false);
            }
        }
    }

    pub(super) fn expire_timer_acks(&mut self) {
        let now = Instant::now();
        self.early_acks
            .retain(|_, held| now.duration_since(held.at) < EARLY_ACK_TTL);
        let due: Vec<(String, ChatId, bool)> = self
            .awaiting_ack
            .iter()
            .filter_map(|(id, awaiting)| match awaiting {
                AwaitingAck::Timer(pending) if pending.deadline <= now => {
                    Some((id.clone(), pending.chat.clone(), pending.reported))
                }
                _ => None,
            })
            .collect();
        for (id, chat, reported) in due {
            if reported {
                self.awaiting_ack.remove(&id);
                continue;
            }
            if let Some(AwaitingAck::Timer(pending)) = self.awaiting_ack.get_mut(&id) {
                pending.reported = true;
                pending.deadline = now + TIMER_LATE_ACK_PATIENCE;
            }
            self.timer_saving(&chat, false);
            self.emit(Event::Error(
                "Could not change disappearing messages.".to_owned(),
            ));
        }
    }

    pub(super) fn hold_early_ack(&mut self, ack: &wa_events::ServerAck) {
        let now = Instant::now();
        self.early_acks
            .retain(|_, held| now.duration_since(held.at) < EARLY_ACK_TTL);
        if self.early_acks.len() >= EARLY_ACK_LIMIT
            && let Some(oldest) = self
                .early_acks
                .iter()
                .min_by_key(|(_, held)| held.at)
                .map(|(id, _)| id.clone())
        {
            self.early_acks.remove(&oldest);
        }
        self.early_acks.insert(
            ack.id.clone(),
            EarlyAck {
                error: ack.error.clone(),
                at: now,
            },
        );
    }

    fn take_early_ack(&mut self, id: &str) -> Option<EarlyAck> {
        let held = self.early_acks.remove(id)?;
        (Instant::now().duration_since(held.at) < EARLY_ACK_TTL).then_some(held)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn file_timer_notice(
        &mut self,
        chat: &str,
        id: &str,
        sender: String,
        from_me: bool,
        timestamp: i64,
        seconds: u32,
        push_name: Option<&str>,
    ) {
        if self.predates_removal(chat, timestamp) {
            return;
        }
        let notice = Message {
            id: id.to_owned(),
            chat: chat.to_owned(),
            sender,
            sender_name: if from_me {
                None
            } else {
                push_name.map(str::to_owned)
            },
            from_me,
            timestamp,
            content: Content::DisappearingTimer { seconds },
            status: Delivery::None,
            delivered_at: None,
            read_at: None,
            quoted: None,
            reactions: Vec::new(),
            edited: false,
            mentions: Vec::new(),
            forwarded: false,
            forwarded_many: false,
            thumbnail: None,
            history_order: None,
        };
        if let Err(error) = self.archive.insert_message(&notice, None) {
            log::warn!("could not file a disappearing-messages notice: {error}");
            return;
        }
        self.emit(Event::Messages {
            chat: chat.to_owned(),
            messages: vec![notice],
            older: false,
            complete: false,
        });
    }

    pub(super) fn file_group_notice(
        &mut self,
        chat: &str,
        update: &whatsapp_rust::wacore::types::events::GroupUpdate,
    ) {
        use crate::model::GroupEvent;
        use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction as Action;
        let timestamp = update.timestamp.as_secs();
        if self.predates_removal(chat, timestamp) {
            return;
        }
        if let (Some(lid), Some(pn)) = (&update.participant, &update.participant_pn) {
            self.learn_pair(lid, pn);
        }
        let actor = update
            .participant_pn
            .as_ref()
            .or(update.participant.as_ref())
            .map(|jid| self.canonical(jid))
            .unwrap_or_default();
        let people = |worker: &mut Self, participants: &[whatsapp_rust::wacore::stanza::groups::GroupParticipantInfo]| {
            participants
                .iter()
                .map(|person| {
                    if let Some(pn) = &person.phone_number {
                        worker.learn_pair(&person.jid, pn);
                    }
                    worker.canonical(person.phone_number.as_ref().unwrap_or(&person.jid))
                })
                .collect::<Vec<_>>()
        };
        let (event, targets) = match &*update.action {
            Action::Create { .. } => {
                let subject = self.archive.chat(chat).ok().flatten().map(|chat| chat.name).unwrap_or_default();
                (GroupEvent::Created { subject }, Vec::new())
            }
            Action::Add { participants, reason, .. } => {
                let targets = people(self, participants);
                let joined = reason.as_deref() == Some("invite")
                    || (targets.len() == 1 && targets[0] == actor);
                (if joined { GroupEvent::Joined } else { GroupEvent::Added }, targets)
            }
            Action::Remove { participants, .. } => {
                let targets = people(self, participants);
                let left = actor.is_empty() || (targets.len() == 1 && targets[0] == actor);
                (if left { GroupEvent::Left } else { GroupEvent::Removed }, targets)
            }
            Action::Promote { participants, .. } => (GroupEvent::Promoted, people(self, participants)),
            Action::Demote { participants, .. } => (GroupEvent::Demoted, people(self, participants)),
            Action::Subject { subject, .. } => (GroupEvent::Renamed { subject: subject.clone() }, Vec::new()),
            Action::Description { .. } => (GroupEvent::DescriptionChanged, Vec::new()),
            Action::Locked { .. } => (GroupEvent::InfoLocked, Vec::new()),
            Action::Unlocked => (GroupEvent::InfoUnlocked, Vec::new()),
            Action::Announce => (GroupEvent::AdminsOnly, Vec::new()),
            Action::NotAnnounce => (GroupEvent::EveryoneSends, Vec::new()),
            Action::MembershipApprovalMode { enabled: true, .. } => (GroupEvent::ApprovalOn, Vec::new()),
            Action::MembershipApprovalMode { enabled: false, .. } => (GroupEvent::ApprovalOff, Vec::new()),
            Action::RevokeInvite => (GroupEvent::InviteLinkReset, Vec::new()),
            _ => return,
        };
        let from_me = !actor.is_empty() && actor == self.me();
        let id = match update.notification_id.as_deref() {
            Some(notification) => format!(
                "{}group-{notification}-{}",
                crate::model::TIMER_NOTICE_PREFIX,
                update.action_index
            ),
            None => format!(
                "{}group-{timestamp}-{}-{:?}",
                crate::model::TIMER_NOTICE_PREFIX,
                update.action_index,
                event
            ),
        };
        let name = if from_me { None } else { update.notify.clone() };
        self.file_notice(chat, id, actor, name, from_me, timestamp, event, targets);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn file_notice(
        &mut self,
        chat: &str,
        id: String,
        sender: String,
        sender_name: Option<String>,
        from_me: bool,
        timestamp: i64,
        event: crate::model::GroupEvent,
        targets: Vec<String>,
    ) {
        self.ensure_chat(chat, None);
        let notice = Message {
            id,
            chat: chat.to_owned(),
            sender,
            sender_name,
            from_me,
            timestamp,
            content: Content::GroupNotice { event, targets },
            status: Delivery::None,
            delivered_at: None,
            read_at: None,
            quoted: None,
            reactions: Vec::new(),
            edited: false,
            mentions: Vec::new(),
            forwarded: false,
            forwarded_many: false,
            thumbnail: None,
            history_order: None,
        };
        if let Err(error) = self.archive.insert_message(&notice, None) {
            log::warn!("could not file a group notice: {error}");
            return;
        }
        self.emit(Event::Messages {
            chat: chat.to_owned(),
            messages: vec![notice],
            older: false,
            complete: false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::receipt_tests::{PEER, worker};
    use super::*;

    const ME: &str = "15550001111@s.whatsapp.net";

    #[tokio::test]
    async fn a_direct_timer_change_lands_only_when_the_server_acks_it() {
        let (mut worker, events, _inbox, _wa) = worker();
        worker.ensure_chat(PEER, None);
        worker.archive.set_ephemeral(PEER, 86_400, 100).unwrap();
        let timer = |worker: &Worker| {
            worker
                .archive
                .chat(PEER)
                .unwrap()
                .unwrap()
                .disappearing_timer()
        };
        let ack = |id: &str, at: i64| {
            wa_events::ServerAck::builder()
                .id(id.to_owned())
                .class("message".to_owned())
                .timestamp(whatsapp_rust::wacore::time::from_secs(at).unwrap())
                .build()
        };

        let session = worker.account_session;
        worker
            .handle_command(Command::TimerSet {
                chat: PEER.into(),
                session,
                seconds: 604_800,
                result: Ok(("sent-1".into(), 100)),
            })
            .await;
        assert_eq!(
            timer(&worker),
            Some(86_400),
            "nothing is written before ack"
        );

        worker
            .handle_wa_event(Arc::new(wa_events::Event::ServerAck(ack("sent-1", 150))))
            .await;
        assert_eq!(timer(&worker), Some(604_800));

        worker.archive.set_ephemeral(PEER, 0, 200).unwrap();
        worker
            .handle_command(Command::TimerSet {
                chat: PEER.into(),
                session,
                seconds: 604_800,
                result: Ok(("sent-2".into(), 100)),
            })
            .await;
        worker
            .handle_wa_event(Arc::new(wa_events::Event::ServerAck(ack("sent-2", 250))))
            .await;
        assert_eq!(timer(&worker), None, "the phone's newer change wins");

        worker
            .handle_command(Command::TimerSet {
                chat: PEER.into(),
                session,
                seconds: 86_400,
                result: Ok(("sent-3".into(), 100)),
            })
            .await;
        let nack = wa_events::ServerAck::builder()
            .id("sent-3".to_owned())
            .class("message".to_owned())
            .error("479".to_owned())
            .build();
        worker
            .handle_wa_event(Arc::new(wa_events::Event::ServerAck(nack)))
            .await;
        assert_eq!(timer(&worker), None);
        worker
            .handle_command(Command::TimerSet {
                chat: PEER.into(),
                session,
                seconds: 86_400,
                result: Err("boom".into()),
            })
            .await;
        assert_eq!(timer(&worker), None);

        let errors: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::Error(message) => Some(message),
                _ => None,
            })
            .collect();
        assert!(
            errors.contains(&"Could not change disappearing messages.".to_owned()),
            "{errors:?}"
        );
    }

    #[tokio::test]
    async fn an_ack_that_outruns_the_send_completion_still_applies() {
        let (mut worker, _events, _inbox, _wa) = worker();
        worker.ensure_chat(PEER, None);
        worker.archive.set_ephemeral(PEER, 86_400, 100).unwrap();
        let session = worker.account_session;
        let early = wa_events::ServerAck::builder()
            .id("sent-early".to_owned())
            .class("message".to_owned())
            .timestamp(whatsapp_rust::wacore::time::from_secs(150).unwrap())
            .build();
        worker
            .handle_wa_event(Arc::new(wa_events::Event::ServerAck(early)))
            .await;
        assert_eq!(
            worker
                .archive
                .chat(PEER)
                .unwrap()
                .unwrap()
                .disappearing_timer(),
            Some(86_400),
            "an ack with no id matching yet is held, not applied"
        );
        worker
            .handle_command(Command::TimerSet {
                chat: PEER.into(),
                session,
                seconds: 604_800,
                result: Ok(("sent-early".into(), 100)),
            })
            .await;
        assert_eq!(
            worker
                .archive
                .chat(PEER)
                .unwrap()
                .unwrap()
                .disappearing_timer(),
            Some(604_800)
        );
        assert!(worker.awaiting_ack.is_empty());
    }

    #[tokio::test]
    async fn an_ordinary_message_ack_does_not_resolve_a_timer_change() {
        let (mut worker, _events, _inbox, _wa) = worker();
        worker.ensure_chat(PEER, None);
        worker.archive.set_ephemeral(PEER, 86_400, 100).unwrap();
        let session = worker.account_session;
        worker
            .handle_command(Command::TimerSet {
                chat: PEER.into(),
                session,
                seconds: 604_800,
                result: Ok(("timer-1".into(), 100)),
            })
            .await;
        let nack = wa_events::ServerAck::builder()
            .id("an-ordinary-message".to_owned())
            .class("message".to_owned())
            .from(PEER.parse().unwrap())
            .error("479".to_owned())
            .build();
        worker
            .handle_wa_event(Arc::new(wa_events::Event::ServerAck(nack)))
            .await;
        assert!(
            worker.awaiting_ack.values().any(
                |awaiting| matches!(awaiting, AwaitingAck::Timer(pending) if pending.chat == PEER)
            ),
            "the timer still waits for its own ack"
        );
        assert_eq!(
            worker
                .archive
                .chat(PEER)
                .unwrap()
                .unwrap()
                .disappearing_timer(),
            Some(86_400)
        );
        let ack = wa_events::ServerAck::builder()
            .id("timer-1".to_owned())
            .class("message".to_owned())
            .timestamp(whatsapp_rust::wacore::time::from_secs(150).unwrap())
            .build();
        worker
            .handle_wa_event(Arc::new(wa_events::Event::ServerAck(ack)))
            .await;
        assert_eq!(
            worker
                .archive
                .chat(PEER)
                .unwrap()
                .unwrap()
                .disappearing_timer(),
            Some(604_800)
        );
    }

    #[tokio::test]
    async fn a_retry_keeps_an_earlier_attempts_accepted_outcome() {
        let (mut worker, _events, _inbox, _wa) = worker();
        worker.ensure_chat(PEER, None);
        worker.archive.set_ephemeral(PEER, 86_400, 100).unwrap();
        let session = worker.account_session;
        worker
            .handle_command(Command::TimerSet {
                chat: PEER.into(),
                session,
                seconds: 604_800,
                result: Ok(("a-1".into(), 100)),
            })
            .await;
        worker
            .handle_command(Command::TimerSet {
                chat: PEER.into(),
                session,
                seconds: 0,
                result: Err("boom".into()),
            })
            .await;
        assert_eq!(
            worker
                .archive
                .chat(PEER)
                .unwrap()
                .unwrap()
                .disappearing_timer(),
            Some(86_400),
            "the failed retry changes nothing"
        );
        let ack = wa_events::ServerAck::builder()
            .id("a-1".to_owned())
            .class("message".to_owned())
            .timestamp(whatsapp_rust::wacore::time::from_secs(150).unwrap())
            .build();
        worker
            .handle_wa_event(Arc::new(wa_events::Event::ServerAck(ack)))
            .await;
        assert_eq!(
            worker
                .archive
                .chat(PEER)
                .unwrap()
                .unwrap()
                .disappearing_timer(),
            Some(604_800),
            "the accepted earlier change still lands"
        );
        assert!(worker.awaiting_ack.is_empty());
    }

    #[tokio::test]
    async fn a_late_ack_applies_after_the_wait_reported() {
        let (mut worker, events, _inbox, _wa) = worker();
        worker.ensure_chat(PEER, None);
        worker.archive.set_ephemeral(PEER, 86_400, 100).unwrap();
        let session = worker.account_session;
        worker
            .handle_command(Command::TimerSet {
                chat: PEER.into(),
                session,
                seconds: 604_800,
                result: Ok(("sent-late".into(), 100)),
            })
            .await;
        if let Some(AwaitingAck::Timer(pending)) = worker.awaiting_ack.get_mut("sent-late") {
            pending.deadline = Instant::now() - Duration::from_secs(1);
        }
        worker.expire_timer_acks();
        assert!(
            events
                .try_iter()
                .any(|event| matches!(event, Event::Error(_))),
            "the wait reports once"
        );
        assert!(
            worker.awaiting_ack.contains_key("sent-late"),
            "the entry is kept for a late ack"
        );
        let ack = wa_events::ServerAck::builder()
            .id("sent-late".to_owned())
            .class("message".to_owned())
            .timestamp(whatsapp_rust::wacore::time::from_secs(150).unwrap())
            .build();
        worker
            .handle_wa_event(Arc::new(wa_events::Event::ServerAck(ack)))
            .await;
        assert_eq!(
            worker
                .archive
                .chat(PEER)
                .unwrap()
                .unwrap()
                .disappearing_timer(),
            Some(604_800),
            "the accepted change lands even after the report"
        );
        assert!(worker.awaiting_ack.is_empty());
    }

    #[tokio::test]
    async fn a_timer_completion_from_an_old_session_is_ignored() {
        let (mut worker, _events, _inbox, _wa) = worker();
        worker.ensure_chat(PEER, None);
        worker.archive.set_ephemeral(PEER, 86_400, 100).unwrap();
        let old = worker.account_session;
        worker.account_session = old + 1;
        worker
            .handle_command(Command::TimerSet {
                chat: PEER.into(),
                session: old,
                seconds: 604_800,
                result: Ok(("sent-old".into(), 100)),
            })
            .await;
        assert!(
            worker.awaiting_ack.is_empty(),
            "a stale completion must not register with the new account"
        );
        assert_eq!(
            worker
                .archive
                .chat(PEER)
                .unwrap()
                .unwrap()
                .disappearing_timer(),
            Some(86_400)
        );
    }

    #[tokio::test]
    async fn a_failed_retry_is_not_held_saving_by_an_earlier_timeout() {
        let (mut worker, events, _inbox, _wa) = worker();
        worker.ensure_chat(PEER, None);
        worker.archive.set_ephemeral(PEER, 86_400, 100).unwrap();
        let session = worker.account_session;
        worker
            .handle_command(Command::TimerSet {
                chat: PEER.into(),
                session,
                seconds: 604_800,
                result: Ok(("a-1".into(), 100)),
            })
            .await;
        if let Some(AwaitingAck::Timer(pending)) = worker.awaiting_ack.get_mut("a-1") {
            pending.deadline = Instant::now() - Duration::from_secs(1);
        }
        worker.expire_timer_acks();
        worker
            .handle_command(Command::TimerSet {
                chat: PEER.into(),
                session,
                seconds: 0,
                result: Err("boom".into()),
            })
            .await;
        let last = events
            .try_iter()
            .filter_map(|event| match event {
                Event::TimerSaving { saving, .. } => Some(saving),
                _ => None,
            })
            .last();
        assert_eq!(
            last,
            Some(false),
            "the earlier, already-reported attempt must not hold the control disabled"
        );
    }

    #[tokio::test]
    async fn an_older_ack_does_not_re_enable_a_newer_change() {
        for error in [None, Some("500")] {
            for send_completed in [false, true] {
                let (mut worker, events, _inbox, _wa) = worker();
                worker.ensure_chat(PEER, None);
                worker.archive.set_ephemeral(PEER, 86_400, 100).unwrap();
                let session = worker.account_session;
                let ack = |id: &str, at: i64| {
                    wa_events::ServerAck::builder()
                        .id(id.to_owned())
                        .class("message".to_owned())
                        .timestamp(whatsapp_rust::wacore::time::from_secs(at).unwrap())
                        .build()
                };
                worker
                    .handle_command(Command::TimerSet {
                        chat: PEER.into(),
                        session,
                        seconds: 604_800,
                        result: Ok(("a-1".into(), 100)),
                    })
                    .await;
                if let Some(AwaitingAck::Timer(pending)) = worker.awaiting_ack.get_mut("a-1") {
                    pending.deadline = Instant::now() - Duration::from_secs(1);
                }
                worker.expire_timer_acks();
                events.try_iter().for_each(drop);

                worker.timer_saving(&PEER.to_owned(), true);
                let retry_sent = || Command::TimerSet {
                    chat: PEER.into(),
                    session,
                    seconds: 0,
                    result: Ok(("b-1".into(), 150)),
                };
                if send_completed {
                    worker.handle_command(retry_sent()).await;
                }
                let mut late = ack("a-1", 160);
                late.error = error.map(str::to_owned);
                worker
                    .handle_wa_event(Arc::new(wa_events::Event::ServerAck(late)))
                    .await;
                let saving: Vec<bool> = events
                    .try_iter()
                    .filter_map(|event| match event {
                        Event::TimerSaving { saving, .. } => Some(saving),
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    saving,
                    [true],
                    "the retry keeps the control disabled (send_completed={send_completed}, error={error:?})"
                );
                if !send_completed {
                    worker.handle_command(retry_sent()).await;
                }

                worker
                    .handle_wa_event(Arc::new(wa_events::Event::ServerAck(ack("b-1", 170))))
                    .await;
                let saving: Vec<bool> = events
                    .try_iter()
                    .filter_map(|event| match event {
                        Event::TimerSaving { saving, .. } => Some(saving),
                        _ => None,
                    })
                    .collect();
                assert_eq!(saving, [false], "{saving:?}");
            }
        }
    }

    #[tokio::test]
    async fn held_acks_age_out_without_a_waiting_change() {
        let (mut worker, _events, _inbox, _wa) = worker();
        let ack = wa_events::ServerAck::builder()
            .id("held".to_owned())
            .class("message".to_owned())
            .build();
        worker.hold_early_ack(&ack);
        assert_eq!(worker.early_acks.len(), 1);
        if let Some(held) = worker.early_acks.get_mut("held") {
            held.at = Instant::now() - Duration::from_secs(90);
        }
        worker.expire_timer_acks();
        assert!(worker.early_acks.is_empty());
    }

    #[tokio::test]
    async fn an_ack_after_a_lid_merge_lands_on_the_phone_chat() {
        let (mut worker, events, _inbox, _wa) = worker();
        let lid = "123456789012345@lid";
        let phone = "4915112345678@s.whatsapp.net";
        worker.ensure_chat(lid, None);
        worker.archive.set_ephemeral(lid, 86_400, 100).unwrap();
        let session = worker.account_session;
        worker
            .handle_command(Command::TimerSet {
                chat: lid.into(),
                session,
                seconds: 604_800,
                result: Ok(("merged-1".into(), 150)),
            })
            .await;
        worker.learn_pair(&lid.parse().unwrap(), &phone.parse().unwrap());
        let ack = wa_events::ServerAck::builder()
            .id("merged-1".to_owned())
            .class("message".to_owned())
            .build();
        worker
            .handle_wa_event(Arc::new(wa_events::Event::ServerAck(ack)))
            .await;
        assert_eq!(
            worker
                .archive
                .chat(phone)
                .unwrap()
                .map(|chat| chat.disappearing_timer()),
            Some(Some(604_800)),
            "the accepted change lands on the merged chat"
        );
        let cleared: Vec<String> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::TimerSaving {
                    chat,
                    saving: false,
                } => Some(chat),
                _ => None,
            })
            .collect();
        assert!(cleared.contains(&lid.to_owned()), "{cleared:?}");
        assert!(cleared.contains(&phone.to_owned()), "{cleared:?}");
    }

    #[tokio::test]
    async fn logout_forgets_a_waiting_timer_change() {
        let (mut worker, _events, _inbox, _wa) = worker();
        let lid = "123456789012345@lid";
        let phone = "4915112345678@s.whatsapp.net";
        worker.ensure_chat(lid, None);
        let session = worker.account_session;
        worker
            .handle_command(Command::TimerSet {
                chat: lid.into(),
                session,
                seconds: 604_800,
                result: Ok(("waiting-1".into(), 100)),
            })
            .await;
        assert_eq!(worker.awaiting_ack.len(), 1);
        worker.learn_pair(&lid.parse().unwrap(), &phone.parse().unwrap());
        worker.hold_early_ack(
            &wa_events::ServerAck::builder()
                .id("held".to_owned())
                .class("message".to_owned())
                .build(),
        );
        worker.on_logged_out().await;
        assert!(worker.awaiting_ack.is_empty());
        assert!(worker.early_acks.is_empty());
    }

    #[tokio::test]
    async fn a_timer_change_from_a_stopped_session_is_dropped() {
        use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction;
        let (mut worker, _events, _inbox, _wa) = worker();
        let group = "123-456@g.us";
        let admin = "111@s.whatsapp.net";
        let notice_id = format!("{}{}-{}", crate::model::TIMER_NOTICE_PREFIX, "notice-1", 0);
        let update = wa_events::GroupUpdate::builder()
            .group_jid(group.parse().unwrap())
            .notification_id("notice-1".to_owned())
            .participant(admin.parse().unwrap())
            .timestamp(whatsapp_rust::wacore::time::from_secs(200).unwrap())
            .is_lid_addressing_mode(false)
            .action(Box::new(
                GroupNotificationAction::ephemeral()
                    .expiration(86_400)
                    .build(),
            ))
            .build();
        let event = Arc::new(wa_events::Event::GroupUpdate(update));
        let stopped = worker.account_session;
        worker.account_session = stopped.wrapping_add(1);

        worker.whatsapp_event(stopped, event.clone()).await;

        assert!(
            worker.archive.chat(group).unwrap().is_none(),
            "a stopped connection's group must not be filed"
        );
        assert!(
            worker.archive.message(group, &notice_id).unwrap().is_none(),
            "a stopped connection's timer notice must not be filed"
        );
        worker.whatsapp_event(worker.account_session, event).await;
        assert!(
            worker.archive.message(group, &notice_id).unwrap().is_some(),
            "the current session's change still lands"
        );
    }

    #[tokio::test]
    async fn stopping_the_connection_clears_timer_saving() {
        let (mut worker, events, _inbox, _wa) = worker();
        let lid = "123456789012345@lid";
        worker.ensure_chat(lid, None);
        worker.timer_saving(&lid.to_owned(), true);
        worker.timer_set(
            lid.into(),
            worker.account_session,
            604_800,
            Ok(("waiting-1".into(), 100)),
        );
        worker.learn_pair(&lid.parse().unwrap(), &PEER.parse().unwrap());
        worker.awaiting_ack.insert(
            "ordinary-message".into(),
            AwaitingAck::Message("15550002222@s.whatsapp.net".into()),
        );
        events.try_iter().for_each(drop);

        worker.stop_bot().await;

        let saving: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::TimerSaving { chat, saving } => Some((chat, saving)),
                _ => None,
            })
            .collect();
        assert_eq!(saving, [(lid.to_owned(), false), (PEER.to_owned(), false)]);
        assert!(worker.awaiting_ack.is_empty());
        worker.stop_bot().await;
        assert!(
            events.try_iter().next().is_none(),
            "stopping twice is harmless"
        );
    }

    #[tokio::test]
    async fn a_locked_group_takes_no_timer_change_from_a_member() {
        let (mut worker, events, mut inbox, _wa) = worker();
        let locked = "120363000000000001@g.us";
        let open = "120363000000000002@g.us";
        for group in [locked, open] {
            worker.archive.ensure_chat(group, "Weekend plans").unwrap();
        }
        worker
            .archive
            .set_group_rights(locked, true, false)
            .unwrap();
        worker.archive.set_group_rights(open, false, false).unwrap();

        worker.set_disappearing_timer(locked.into(), 604_800);
        let reported: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::Error(message) => Some(message),
                Event::TimerSaving { saving, .. } => Some(format!("saving {saving}")),
                _ => None,
            })
            .collect();
        assert_eq!(
            reported,
            ["Only admins can change disappearing messages.".to_owned()],
            "a locked group takes nothing"
        );
        assert!(inbox.try_recv().is_err(), "nothing was sent");
        assert!(worker.awaiting_ack.is_empty());

        worker.set_disappearing_timer(open.into(), 604_800);
        let reported: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::Error(message) => Some(message),
                _ => None,
            })
            .collect();
        assert_eq!(
            reported,
            ["Connect to WhatsApp to change disappearing messages.".to_owned()],
            "an open group gets past the rights check"
        );
    }

    #[tokio::test]
    async fn a_group_timer_notice_uses_the_phone_identity_it_carries() {
        use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction;
        let (mut worker, _events, _inbox, _wa) = worker();
        let group = "123-456@g.us";
        let lid = "123456789012345@lid";
        let phone = "4915112345678@s.whatsapp.net";
        let update = wa_events::GroupUpdate::builder()
            .group_jid(group.parse().unwrap())
            .maybe_notification_id(Some("act-1".to_owned()))
            .participant(lid.parse().unwrap())
            .participant_pn(phone.parse().unwrap())
            .timestamp(whatsapp_rust::wacore::time::from_secs(200).unwrap())
            .is_lid_addressing_mode(false)
            .action(Box::new(
                GroupNotificationAction::ephemeral()
                    .expiration(86_400)
                    .build(),
            ))
            .build();
        worker
            .handle_wa_event(Arc::new(wa_events::Event::GroupUpdate(update)))
            .await;
        let filed = worker
            .archive
            .messages(group, None, 100)
            .unwrap()
            .into_iter()
            .find(|message| matches!(message.content, Content::DisappearingTimer { .. }))
            .expect("a notice");
        assert_eq!(filed.sender, phone);
    }

    #[test]
    fn a_protocol_timer_change_files_one_notice() {
        let (mut worker, _events, _inbox, _wa) = worker();
        worker.ensure_chat(PEER, None);
        worker.archive.set_ephemeral(PEER, 604_800, 100).unwrap();
        let setting = |expiration: u32, setting_time: Option<i64>, envelope: i64, id: &str| {
            let mut raw = wa::Message::default();
            raw.protocol_message = MessageField::some({
                let mut proto = wa::message::ProtocolMessage::default();
                proto.r#type = Some(wa::message::protocol_message::Type::EPHEMERAL_SETTING);
                proto.ephemeral_expiration = Some(expiration);
                proto.ephemeral_setting_timestamp = setting_time;
                proto
            });
            let info = MessageInfo {
                id: id.into(),
                source: MessageSource {
                    chat: PEER.parse().unwrap(),
                    sender: PEER.parse().unwrap(),
                    ..Default::default()
                },
                timestamp: whatsapp_rust::wacore::time::from_secs(envelope).unwrap(),
                ..Default::default()
            };
            (Arc::new(raw), info)
        };
        let notice = |id: &str| format!("{}{}", crate::model::TIMER_NOTICE_PREFIX, id);

        let (raw, info) = setting(86_400, Some(200), 200, "change-1");
        worker.ingest(&raw, &info);
        let filed = worker
            .archive
            .message(PEER, &notice("change-1"))
            .unwrap()
            .expect("an accepted change leaves a notice");
        assert_eq!(
            filed.content,
            Content::DisappearingTimer { seconds: 86_400 }
        );

        let (raw, info) = setting(7_776_000, Some(150), 150, "stale");
        worker.ingest(&raw, &info);
        assert!(
            worker
                .archive
                .message(PEER, &notice("stale"))
                .unwrap()
                .is_none(),
            "a stale change leaves no notice"
        );

        let (raw, info) = setting(86_400, Some(200), 200, "change-1");
        worker.ingest(&raw, &info);
        let notices = worker
            .archive
            .messages(PEER, None, 100)
            .unwrap()
            .iter()
            .filter(|message| matches!(message.content, Content::DisappearingTimer { .. }))
            .count();
        assert_eq!(notices, 1, "one change, one notice");

        worker
            .archive
            .remove_chat_through(PEER, 300, false)
            .unwrap();
        worker.ingest(&raw, &info);
        assert!(
            worker
                .archive
                .message(PEER, &notice("change-1"))
                .unwrap()
                .is_none(),
            "a cleared notice stays gone"
        );
    }

    #[tokio::test]
    async fn a_group_timer_change_lands_only_when_whatsapp_accepts_it() {
        use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction;
        let (mut worker, events, _inbox, _wa) = worker();
        let group = "123-456@g.us";
        worker.archive.ensure_chat(group, "Weekend plans").unwrap();
        worker.archive.set_ephemeral(group, 86_400, 100).unwrap();

        worker
            .handle_command(Command::GroupEdited {
                chat: group.into(),
                edit: GroupEdit::Timer(604_800),
                session: 0,
                result: Ok(()),
            })
            .await;
        assert_eq!(
            worker
                .archive
                .chat(group)
                .unwrap()
                .unwrap()
                .disappearing_timer(),
            Some(86_400),
            "the IQ alone does not change the timer"
        );

        let update = wa_events::GroupUpdate::builder()
            .group_jid(group.parse().unwrap())
            .timestamp(whatsapp_rust::wacore::time::from_secs(150).unwrap())
            .is_lid_addressing_mode(false)
            .action(Box::new(
                GroupNotificationAction::ephemeral()
                    .expiration(604_800)
                    .build(),
            ))
            .build();
        worker
            .handle_wa_event(Arc::new(wa_events::Event::GroupUpdate(update)))
            .await;
        assert_eq!(
            worker
                .archive
                .chat(group)
                .unwrap()
                .unwrap()
                .disappearing_timer(),
            Some(604_800),
            "the server's notification applies the change"
        );

        worker
            .handle_command(Command::GroupEdited {
                chat: group.into(),
                edit: GroupEdit::Timer(0),
                session: 0,
                result: Err("boom".into()),
            })
            .await;
        assert_eq!(
            worker
                .archive
                .chat(group)
                .unwrap()
                .unwrap()
                .disappearing_timer(),
            Some(604_800),
            "a failure changes nothing"
        );
        let errors: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::Error(message) => Some(message),
                _ => None,
            })
            .collect();
        assert!(
            errors.contains(&"Could not change disappearing messages.".to_owned()),
            "{errors:?}"
        );
    }

    #[tokio::test]
    async fn a_removed_chat_keeps_a_redelivered_timer_change_out() {
        use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction;
        let (mut worker, _events, _inbox, _wa) = worker();
        let chat = "123-456@g.us";
        worker.archive.ensure_chat(chat, "Weekend plans").unwrap();
        worker
            .archive
            .remove_chat_through(chat, 300, false)
            .unwrap();
        let update = wa_events::GroupUpdate::builder()
            .group_jid(chat.parse().unwrap())
            .notification_id("notice-1".to_owned())
            .timestamp(whatsapp_rust::wacore::time::from_secs(200).unwrap())
            .is_lid_addressing_mode(false)
            .action(Box::new(
                GroupNotificationAction::ephemeral()
                    .expiration(86_400)
                    .build(),
            ))
            .build();
        worker
            .handle_wa_event(Arc::new(wa_events::Event::GroupUpdate(update)))
            .await;
        let notices = worker
            .archive
            .messages(chat, None, 100)
            .unwrap()
            .iter()
            .filter(|message| matches!(message.content, Content::DisappearingTimer { .. }))
            .count();
        assert_eq!(notices, 0, "a removed change leaves no notice behind");
    }

    #[tokio::test]
    async fn a_newer_timer_survives_a_clear_that_postdates_it() {
        use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction;
        let (mut worker, _events, _inbox, _wa) = worker();
        let group = "123-456@g.us";
        worker.archive.ensure_chat(group, "Weekend plans").unwrap();
        worker.archive.set_ephemeral(group, 604_800, 100).unwrap();
        worker
            .archive
            .remove_chat_through(group, 200, false)
            .unwrap();
        let update = wa_events::GroupUpdate::builder()
            .group_jid(group.parse().unwrap())
            .timestamp(whatsapp_rust::wacore::time::from_secs(150).unwrap())
            .is_lid_addressing_mode(false)
            .action(Box::new(
                GroupNotificationAction::ephemeral().expiration(0).build(),
            ))
            .build();
        worker
            .handle_wa_event(Arc::new(wa_events::Event::GroupUpdate(update)))
            .await;
        assert_eq!(
            worker
                .archive
                .chat(group)
                .unwrap()
                .unwrap()
                .disappearing_timer(),
            None,
            "the newer setting is not discarded as a removed message"
        );
        let notices = worker
            .archive
            .messages(group, None, 100)
            .unwrap()
            .iter()
            .filter(|message| matches!(message.content, Content::DisappearingTimer { .. }))
            .count();
        assert_eq!(notices, 0, "its notice stays out of the cleared range");
    }

    #[tokio::test]
    async fn a_deleted_chat_is_not_brought_back_by_an_older_timer_change() {
        use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction;
        let (mut worker, _events, _inbox, _wa) = worker();
        let group = "123-456@g.us";
        worker.archive.ensure_chat(group, "Weekend plans").unwrap();
        worker
            .archive
            .remove_chat_through(group, 300, true)
            .unwrap();
        let update = wa_events::GroupUpdate::builder()
            .group_jid(group.parse().unwrap())
            .timestamp(whatsapp_rust::wacore::time::from_secs(200).unwrap())
            .is_lid_addressing_mode(false)
            .action(Box::new(
                GroupNotificationAction::ephemeral()
                    .expiration(86_400)
                    .build(),
            ))
            .build();
        worker
            .handle_wa_event(Arc::new(wa_events::Event::GroupUpdate(update)))
            .await;
        assert!(
            worker.archive.chat(group).unwrap().is_none(),
            "the deleted chat stays gone"
        );
    }

    #[tokio::test]
    async fn a_group_timer_change_files_one_notice() {
        use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction;
        let (mut worker, _events, _inbox, _wa) = worker();
        let group = "123-456@g.us";
        let admin = "111@s.whatsapp.net";
        let notice_id = format!("{}{}-{}", crate::model::TIMER_NOTICE_PREFIX, "notice-1", 0);
        let update = |expiration: u32| {
            wa_events::GroupUpdate::builder()
                .group_jid(group.parse().unwrap())
                .notification_id("notice-1".to_owned())
                .participant(admin.parse().unwrap())
                .timestamp(whatsapp_rust::wacore::time::from_secs(200).unwrap())
                .is_lid_addressing_mode(false)
                .action(Box::new(
                    GroupNotificationAction::ephemeral()
                        .expiration(expiration)
                        .build(),
                ))
                .build()
        };

        worker
            .handle_wa_event(Arc::new(wa_events::Event::GroupUpdate(update(86_400))))
            .await;
        let filed = worker
            .archive
            .message(group, &notice_id)
            .unwrap()
            .expect("an accepted change leaves a notice");
        assert_eq!(
            filed.content,
            Content::DisappearingTimer { seconds: 86_400 }
        );
        assert_eq!(filed.sender, admin);
        assert!(!filed.from_me);

        worker
            .handle_wa_event(Arc::new(wa_events::Event::GroupUpdate(update(86_400))))
            .await;
        let notices = worker
            .archive
            .messages(group, None, 100)
            .unwrap()
            .iter()
            .filter(|message| matches!(message.content, Content::DisappearingTimer { .. }))
            .count();
        assert_eq!(notices, 1, "one change, one notice");
    }

    #[tokio::test]
    async fn group_timer_notices_handle_a_missing_actor_and_missing_id() {
        use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction;
        let (mut worker, _events, _inbox, _wa) = worker();
        let group = "123-456@g.us";
        let update = |at: i64, expiration: u32, id: Option<&str>| {
            wa_events::GroupUpdate::builder()
                .group_jid(group.parse().unwrap())
                .maybe_notification_id(id.map(str::to_owned))
                .timestamp(whatsapp_rust::wacore::time::from_secs(at).unwrap())
                .is_lid_addressing_mode(false)
                .action(Box::new(
                    GroupNotificationAction::ephemeral()
                        .expiration(expiration)
                        .build(),
                ))
                .build()
        };

        worker
            .handle_wa_event(Arc::new(wa_events::Event::GroupUpdate(update(
                200, 86_400, None,
            ))))
            .await;
        let filed = worker
            .archive
            .messages(group, None, 100)
            .unwrap()
            .into_iter()
            .find(|message| matches!(message.content, Content::DisappearingTimer { .. }))
            .expect("an accepted change leaves a notice");
        assert!(!filed.from_me, "an absent actor is not us");
        assert_ne!(filed.sender, ME);

        worker
            .handle_wa_event(Arc::new(wa_events::Event::GroupUpdate(update(
                200, 0, None,
            ))))
            .await;
        let notices = worker
            .archive
            .messages(group, None, 100)
            .unwrap()
            .iter()
            .filter(|message| matches!(message.content, Content::DisappearingTimer { .. }))
            .count();
        assert_eq!(notices, 2, "id-less changes do not overwrite each other");
    }
}
