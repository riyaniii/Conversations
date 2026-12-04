use super::*;
use crate::calls::{self, Call, CallUpdate, VideoTick};
use whatsapp_rust::types::call::IncomingCall;
use whatsapp_rust::voip::{CallEvent, KeyframeUrgency};

pub(super) struct CallRuntime {
    pub(super) call: Call,
    pub(super) events: async_channel::Receiver<CallRuntimeEvent>,
    pub(super) frames: Option<async_channel::Receiver<VideoTick>>,
    watching: bool,
    last: CallUpdate,
}

pub(super) enum CallRuntimeEvent {
    Media(CallEvent),
    Ended,
    LinkJoined(Result<whatsapp_rust::voip::CallHandle, String>),
    GroupStarted(Result<whatsapp_rust::voip::CallHandle, calls::GroupRefusal>),
}

impl CallRuntime {
    pub(super) fn new(call: Call, frames: Option<async_channel::Receiver<VideoTick>>) -> Self {
        let (_tx, events) = async_channel::bounded(64);
        let last = call.update();
        Self {
            call,
            events,
            frames,
            watching: false,
            last,
        }
    }

    fn joining(
        call: Call,
        frames: Option<async_channel::Receiver<VideoTick>>,
        events: async_channel::Receiver<CallRuntimeEvent>,
    ) -> Self {
        let last = call.update();
        Self {
            call,
            events,
            frames,
            watching: false,
            last,
        }
    }

    pub(super) fn watch(&mut self) {
        if self.watching {
            return;
        }
        let Some(handle) = self.call.handle() else {
            return;
        };
        self.watching = true;
        let (tx, events) = async_channel::bounded(64);
        self.events = events;
        let Some(mut media) = handle.take_events() else {
            log::warn!("[CALL] the call's events were already taken");
            return;
        };
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    event = media.recv() => match event {
                        Ok(event) => {
                            if tx.send(CallRuntimeEvent::Media(event)).await.is_err() {
                                return;
                            }
                        }
                        Err(_) => {
                            let _ = tx.send(CallRuntimeEvent::Ended).await;
                            return;
                        }
                    },
                    _ = handle.wait_ended() => {
                        let _ = tx.send(CallRuntimeEvent::Ended).await;
                        return;
                    }
                }
            }
        });
    }
}

impl Worker {
    pub(super) async fn emit_call_devices(&mut self) -> calls::DeviceList {
        let devices = discover_devices().await;
        self.publish_call_devices(devices.clone());
        devices
    }

    pub(super) fn publish_call_devices(&mut self, devices: calls::DeviceList) {
        self.call_devices = devices.clone();
        self.emit(Event::CallDevices(Box::new(devices)));
    }

    pub(super) fn replay_call(&mut self) {
        let Some(runtime) = self.call.as_ref() else {
            return;
        };
        let devices = self.call_devices.clone();
        let update = runtime.last.clone();
        self.publish_call_devices(devices);
        self.emit_call(update);
    }

    pub(super) fn emit_call(&mut self, update: CallUpdate) {
        let update = self.canonical_call(update);
        let finished = !update.phase.is_live();
        if let Some(runtime) = self.call.as_mut()
            && runtime.call.generation() == update.generation
        {
            runtime.last = update.clone();
        }
        self.emit(Event::Call(Box::new(update.clone())));
        if finished
            && self
                .call
                .as_ref()
                .is_some_and(|runtime| runtime.call.generation() == update.generation)
            && let Some(runtime) = self.call.take()
        {
            self.file_finished_call(&runtime.call, &update);
        }
    }

    fn canonical_call(&self, mut update: CallUpdate) -> CallUpdate {
        if let Some(group) = update.group.as_mut() {
            group.caller = group.caller.as_deref().map(|id| self.canonical_str(id));
            for person in &mut group.participants {
                person.id = self.canonical_str(&person.id);
            }
            let me = self.me();
            group.participants.retain(|person| person.id != me);
        }
        update
    }

    pub(super) fn let_lapsed_ring_go(&mut self) {
        let now = std::time::Instant::now();
        let update = self
            .call
            .as_mut()
            .filter(|runtime| runtime.call.ring_lapsed(now))
            .and_then(|runtime| runtime.call.lapse_ring());
        if let Some(update) = update {
            self.emit_call(update);
        }
    }

    pub(super) fn call_busy(&mut self) -> bool {
        self.let_lapsed_ring_go();
        if self.call.is_some() {
            log::warn!("[CALL] refusing a new call: one is already up");
            return true;
        }
        false
    }

    pub(super) async fn start_call(
        &mut self,
        chat: ChatId,
        video: bool,
        generation: u64,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) {
        if crate::model::ChatKind::from_id(&chat) == crate::model::ChatKind::Group {
            if !calls::group_calls_enabled() {
                log::warn!("[CALL] refusing to start a group call: group calls are off");
                let mut placing = CallUpdate::placing(generation, chat.to_string(), video);
                placing.group = Some(calls::GroupCall::default());
                self.emit_call(placing.not_placed());
                return;
            }
            self.start_group_call(chat, video, generation, cancel, Vec::new()).await;
            return;
        }
        let placing = CallUpdate::placing(generation, chat.to_string(), video);
        if self.blocklist.contains(&self.canonical_str(&chat)) {
            self.emit(Event::Error("Unblock this contact to call them.".into()));
            self.emit_call(placing.not_placed());
            return;
        }
        if self.call_busy() {
            self.emit_call(placing.not_placed());
            return;
        }
        if !callable_chat(&chat) {
            log::warn!("[CALL] refusing a call to a chat that is neither a person nor a group");
            self.emit(Event::Error("Calls are one to one only".to_owned()));
            self.emit_call(placing.not_placed());
            return;
        }
        let Some(client) = self.client.clone() else {
            log::warn!("[CALL] cannot start a call: WhatsApp is not connected");
            self.emit(Event::Error(
                "Conversations is not connected to WhatsApp".to_owned(),
            ));
            self.emit_call(placing.not_placed());
            return;
        };
        let devices = self.emit_call_devices().await;
        let camera = video
            .then(|| calls::default_camera(&devices, None))
            .flatten();
        let placed = Call::place(
            &client,
            generation,
            chat.to_string(),
            video,
            None,
            None,
            camera,
            &cancel,
        )
        .await;
        match placed {
            Ok((call, frames)) => {
                let mut runtime = CallRuntime::new(call, frames);
                runtime.watch();
                let update = runtime.call.update();
                self.call = Some(runtime);
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    log::info!("[CALL] the call was hung up while it was being placed");
                    self.hangup_call().await;
                } else {
                    self.emit_call(update);
                }
            }
            Err(error) if error.is::<calls::Cancelled>() => {
                log::info!("[CALL] {error}");
                self.emit_call(placing.not_placed());
            }
            Err(error) => {
                log::error!("[CALL] could not start the call: {error}");
                self.emit(Event::Error(format!(
                    "The call could not be started: {error}"
                )));
                self.emit_call(placing.not_placed());
            }
        }
    }

    pub(super) fn invite_to_call(&mut self, people: Vec<ChatId>) {
        let Some(handle) = self.call.as_ref().and_then(|runtime| runtime.call.handle()) else {
            self.emit(Event::Error("There is no call to add people to".to_owned()));
            return;
        };
        let targets: Vec<Jid> = people.iter().filter_map(|person| Self::jid_of(person)).collect();
        let events = self.events.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            for target in targets {
                if let Err(error) = handle.invite_participant(&target).await {
                    let _ = events.send(Event::Error(format!("Could not add them to the call: {error}")));
                    waker.wake();
                }
            }
        });
    }

    pub(super) async fn start_people_call(
        &mut self,
        people: Vec<ChatId>,
        video: bool,
        generation: u64,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) {
        let targets: Vec<Jid> = people.iter().filter_map(|person| Self::jid_of(person)).collect();
        match targets.len() {
            0 => {}
            1 => self.start_call(people[0].clone(), video, generation, cancel).await,
            _ => self.start_group_call(people[0].clone(), video, generation, cancel, targets).await,
        }
    }

    async fn start_group_call(
        &mut self,
        chat: ChatId,
        video: bool,
        generation: u64,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
        people: Vec<Jid>,
    ) {
        let mut placing = CallUpdate::placing(generation, chat.to_string(), video);
        placing.group = Some(calls::GroupCall::default());
        if self.call_busy() {
            self.emit_call(placing.not_placed());
            return;
        }
        let Some(client) = self.client.clone() else {
            log::warn!("[CALL] cannot start a call: WhatsApp is not connected");
            self.emit(Event::Error(
                "Conversations is not connected to WhatsApp".to_owned(),
            ));
            self.emit_call(placing.not_placed());
            return;
        };
        let devices = self.emit_call_devices().await;
        let camera = video
            .then(|| calls::default_camera(&devices, None))
            .flatten();
        let (done, answers) = async_channel::bounded(1);
        let placed = Call::place_group(
            &client,
            generation,
            chat.to_string(),
            video,
            camera,
            &cancel,
            done,
            people,
        )
        .await;
        match placed {
            Ok((call, frames)) => {
                let (tx, events) = async_channel::bounded(1);
                tokio::spawn(async move {
                    if let Ok(answer) = answers.recv().await {
                        let _ = tx.send(CallRuntimeEvent::GroupStarted(answer)).await;
                    }
                });
                let runtime = CallRuntime::joining(call, frames, events);
                let update = runtime.call.update();
                self.call = Some(runtime);
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    log::info!("[CALL] the call was hung up while it was being placed");
                    self.hangup_call().await;
                } else {
                    self.emit_call(update);
                }
            }
            Err(error) if error.is::<calls::Cancelled>() => {
                log::info!("[CALL] {error}");
                self.emit_call(placing.not_placed());
            }
            Err(error) => {
                log::error!("[CALL] could not start the group call: {error}");
                self.emit(Event::Error(format!(
                    "The call could not be started: {error}"
                )));
                self.emit_call(placing.not_placed());
            }
        }
    }

    pub(super) async fn join_call_link(
        &mut self,
        token: String,
        video: bool,
        generation: u64,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) {
        let mut placing = CallUpdate::placing(generation, String::new(), video);
        placing.group = Some(calls::GroupCall {
            link: true,
            ..calls::GroupCall::default()
        });
        if !calls::group_calls_enabled() {
            log::warn!("[CALL] not joining a call link: group calls are off");
            self.emit(Event::Error(calls::CALL_LINKS_OFF.to_owned()));
            self.emit_call(placing.not_placed());
            return;
        }
        if self.call_busy() {
            self.emit_call(placing.not_placed());
            return;
        }
        let Some(client) = self.client.clone() else {
            log::warn!("[CALL] cannot join a call link: WhatsApp is not connected");
            self.emit(Event::Error(
                "Conversations is not connected to WhatsApp".to_owned(),
            ));
            self.emit_call(placing.not_placed());
            return;
        };
        let devices = self.emit_call_devices().await;
        let camera = video
            .then(|| calls::default_camera(&devices, None))
            .flatten();
        let (done, answers) = async_channel::bounded(1);
        let joined =
            Call::join_link(&client, generation, token, video, camera, &cancel, done).await;
        match joined {
            Ok((call, frames)) => {
                let (tx, events) = async_channel::bounded(1);
                tokio::spawn(async move {
                    if let Ok(answer) = answers.recv().await {
                        let _ = tx.send(CallRuntimeEvent::LinkJoined(answer)).await;
                    }
                });
                let runtime = CallRuntime::joining(call, frames, events);
                let update = runtime.call.update();
                self.call = Some(runtime);
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    self.hangup_call().await;
                } else {
                    self.emit_call(update);
                }
            }
            Err(error) if error.is::<calls::Cancelled>() => {
                self.emit_call(placing.not_placed());
            }
            Err(error) => {
                log::error!("[CALL] could not join the call link: {error}");
                self.emit(Event::Error(format!(
                    "The call link could not be joined: {error}"
                )));
                self.emit_call(placing.not_placed());
            }
        }
    }

    pub(super) async fn answer_call(&mut self) {
        if self
            .call
            .as_ref()
            .is_some_and(|runtime| !runtime.call.answerable())
        {
            log::info!("[CALL] ignoring an answer for a call that is no longer ringing");
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let update = match self.call.as_mut() {
            Some(runtime) => {
                let (microphone, speaker, camera) = runtime.call.selections();
                let resolved =
                    calls::resolve_devices(&discover_devices().await, microphone, speaker, camera);
                let answered = runtime
                    .call
                    .answer(
                        &client,
                        resolved.microphone,
                        resolved.speaker,
                        resolved.camera,
                    )
                    .await;
                match answered {
                    Ok(frames) => {
                        if frames.is_some() {
                            runtime.frames = frames;
                        }
                        runtime.call.set_lost_devices(resolved.lost_devices);
                        runtime.watch();
                        Some(runtime.call.update())
                    }
                    Err(error) => {
                        log::error!("[CALL] could not answer the call: {error}");
                        let update = runtime.call.abandon(&client).await;
                        self.emit(Event::Error(format!(
                            "The call could not be answered: {error}"
                        )));
                        Some(update)
                    }
                }
            }
            None => None,
        };
        if let Some(update) = update {
            self.emit_call(update);
        }
    }

    pub(super) async fn decline_call(&mut self) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let update = match self.call.as_mut() {
            Some(runtime) => match runtime.call.decline(&client).await {
                Ok(()) => Some(runtime.call.update()),
                Err(error) => {
                    log::error!("[CALL] could not decline the call: {error}");
                    return;
                }
            },
            None => None,
        };
        if let Some(update) = update {
            self.emit_call(update);
        }
    }

    pub(super) async fn hangup_call(&mut self) {
        let client = self.client.clone();
        let update = match self.call.as_mut() {
            Some(runtime) => Some(runtime.call.hangup(client.as_ref()).await),
            None => None,
        };
        if let Some(update) = update {
            self.emit_call(update);
        }
    }

    pub(super) async fn set_call_muted(&mut self, muted: bool) {
        let update = match self.call.as_mut() {
            Some(runtime) => runtime.call.set_muted(muted).await,
            None => None,
        };
        if let Some(update) = update {
            self.emit_call(update);
        }
    }

    pub(super) async fn set_call_camera(&mut self, on: bool) {
        let outcome = match self.call.as_mut() {
            Some(runtime) => {
                if on && !runtime.call.is_video() {
                    let camera = calls::default_camera(&self.call_devices, None);
                    match runtime.call.upgrade_to_video(camera).await {
                        Ok(frames) => {
                            if frames.is_some() {
                                runtime.frames = frames;
                            }
                            Ok(runtime.call.update())
                        }
                        Err(error) => Err(error),
                    }
                } else {
                    runtime.call.set_camera(on).await
                }
            }
            None => return,
        };
        match outcome {
            Ok(update) => self.emit_call(update),
            Err(error) => {
                log::error!("[CALL] the camera could not be toggled: {error}");
                self.emit(Event::Error(error.to_string()));
            }
        }
    }

    pub(super) fn set_call_microphone(&mut self, device: Option<String>) {
        let update = self
            .call
            .as_mut()
            .map(|runtime| runtime.call.set_microphone(device));
        if let Some(update) = update {
            self.emit_call(update);
        }
    }

    pub(super) fn set_call_speaker(&mut self, device: Option<String>) {
        let update = self
            .call
            .as_mut()
            .map(|runtime| runtime.call.set_speaker(device));
        if let Some(update) = update {
            self.emit_call(update);
        }
    }

    pub(super) async fn set_call_hand(&mut self, raised: bool) {
        let outcome = match self.call.as_mut() {
            Some(runtime) => runtime.call.set_hand_raised(raised).await,
            None => return,
        };
        match outcome {
            Ok(update) => self.emit_call(update),
            Err(error) => self.emit(Event::Error(format!("Could not raise your hand: {error}"))),
        }
    }

    pub(super) fn send_call_reaction(&mut self, emoji: &str) {
        let Some(runtime) = self.call.as_mut() else {
            return;
        };
        if let Err(error) = runtime.call.send_reaction(emoji) {
            self.emit(Event::Error(format!("Could not send the reaction: {error}")));
        }
    }

    pub(super) async fn set_call_camera_device(&mut self, device: Option<String>) {
        let device = calls::default_camera(&self.call_devices, device);
        let outcome = match self.call.as_mut() {
            Some(runtime) => Some(runtime.call.set_camera_device(device).await),
            None => None,
        };
        match outcome {
            Some(Ok(update)) => self.emit_call(update),
            Some(Err(error)) => {
                log::error!("[CALL] the camera could not be switched: {error}");
                self.emit(Event::Error(error.to_string()));
            }
            None => {}
        }
    }

    pub(super) fn call_runtime(&mut self, event: CallRuntimeEvent) {
        let mut refused = None;
        let mut group_refused = None;
        let update = match self.call.as_mut() {
            Some(runtime) => match event {
                CallRuntimeEvent::LinkJoined(joined) => {
                    refused = joined.as_ref().err().cloned();
                    let update = runtime.call.link_joined(joined);
                    runtime.watch();
                    update
                }
                CallRuntimeEvent::GroupStarted(started) => {
                    let live = runtime.call.phase().is_live();
                    group_refused = started.as_ref().err().filter(|_| live).cloned();
                    let update = runtime.call.group_started(started);
                    runtime.watch();
                    update
                }
                CallRuntimeEvent::Ended => runtime.call.media_ended(),
                CallRuntimeEvent::Media(media) => {
                    if matches!(media, CallEvent::RelayAllocated)
                        && runtime.call.is_video()
                        && let Some(handle) = runtime.call.handle()
                    {
                        handle.request_peer_keyframe(KeyframeUrgency::Immediate);
                    }
                    runtime.call.media(&media)
                }
            },
            None => None,
        };
        if let Some(error) = refused {
            self.emit(Event::Error(format!(
                "The call link could not be joined: {error}"
            )));
        }
        if let Some(refusal) = group_refused {
            self.emit(Event::Error(group_refusal_text(&refusal)));
        }
        if let Some(update) = update {
            self.emit_call(update);
        }
    }

    pub(super) fn call_frame(&mut self, tick: VideoTick) {
        match tick {
            VideoTick::Lost => {
                if let Some(handle) = self.call.as_ref().and_then(|runtime| runtime.call.handle()) {
                    handle.request_peer_keyframe(KeyframeUrgency::Coalesced);
                }
            }
            VideoTick::Local(image) => {
                self.emit(Event::CallVideo {
                    local: Some(image),
                    remote: None,
                    from: None,
                });
            }
            VideoTick::RemoteFrom { sender, image } => {
                let Some((id, first)) = self
                    .call
                    .as_mut()
                    .and_then(|runtime| runtime.call.group_picture(&sender))
                else {
                    return;
                };
                self.emit(Event::CallVideo {
                    local: None,
                    remote: Some(image),
                    from: Some(self.canonical_str(&id)),
                });
                if first && let Some(runtime) = self.call.as_ref() {
                    let update = self.canonical_call(runtime.call.update());
                    self.emit(Event::Call(Box::new(update)));
                }
            }
            VideoTick::Remote(image) => {
                let first = self
                    .call
                    .as_mut()
                    .is_some_and(|runtime| runtime.call.saw_remote_video());
                let still_sending = self
                    .call
                    .as_ref()
                    .is_none_or(|runtime| runtime.call.peer_video_visible());
                if still_sending {
                    self.emit(Event::CallVideo {
                        local: None,
                        remote: Some(image),
                        from: None,
                    });
                }
                if first && let Some(runtime) = self.call.as_ref() {
                    let update = self.canonical_call(runtime.call.update());
                    self.emit(Event::Call(Box::new(update)));
                }
            }
        }
    }

    pub(super) async fn call_signaling(&mut self, incoming: &IncomingCall) {
        let action = &incoming.action;
        let mine = self
            .call
            .as_ref()
            .is_some_and(|runtime| runtime.call.call_id() == action.call_id());
        if mine {
            let update = self
                .call
                .as_mut()
                .and_then(|runtime| runtime.call.signaling(action));
            if let Some(update) = update {
                self.emit_call(update);
            }
            return;
        }
        if let Some(index) = self.phone_only_call(action.call_id()) {
            if let Some(update) = self.phone_only_calls[index].signaling(action) {
                self.phone_only_changed(index, update);
            }
            return;
        }
        if !calls::is_offer(action) {
            return;
        }
        let group = calls::offer_is_group(incoming);
        let chat = self.offer_chat(incoming, group);
        let caller = self.canonical(&incoming.action.call_creator().to_non_ad());
        let is_known_contact = self.contacts.contains_key(&caller)
            || self.archive.contact(&caller).ok().flatten().is_some()
            || self.archive.chat(&caller).ok().flatten().is_some();
        let block_action = self
            .gb
            .call_block_for(&caller, is_known_contact)
            .or_else(|| {
                (!group && chat != caller)
                    .then(|| self.gb.call_block_for(&chat, is_known_contact))
                    .flatten()
            });
        match block_action {
            Some(crate::extras::CallBlockAction::Reject) => {
                if let Some(client) = self.client.as_ref() {
                    match client.voip().reject(incoming).await {
                        Ok(()) => log::info!(
                            "[CALL] rejected blocked incoming offer call_id={}",
                            action.call_id()
                        ),
                        Err(error) => {
                            log::warn!("[CALL] could not reject blocked incoming offer: {error}")
                        }
                    }
                }
                self.file_call_entry(CallEntry {
                    chat,
                    caller: group.then_some(caller),
                    call_id: action.call_id().to_owned(),
                    from_me: false,
                    timestamp: crate::util::now(),
                    video: calls::offer_is_video(action),
                    status: calls::CallOutcome::Declined,
                    duration: 0,
                    group,
                    participants: None,
                    joined: Vec::new(),
                });
                return;
            }
            Some(crate::extras::CallBlockAction::Silence) => {
                log::debug!(
                    "[CALL] silenced blocked incoming offer call_id={}",
                    action.call_id()
                );
                return;
            }
            None => {}
        }
        if group && !calls::group_calls_enabled() {
            self.ring_on_phone_only(incoming);
            return;
        }
        if self.call_busy() {
            if self.gb.ghost_mode || self.gb.hide_second_tick {
                log::debug!(
                    "[CALL] ghost/hide-second-tick active: suppressing auto-reject on busy offer call_id={}",
                    action.call_id()
                );
                return;
            }
            match self.client.as_ref() {
                Some(client) => match client.voip().reject(incoming).await {
                    Ok(()) => log::info!(
                        "[CALL] refused a second offer while one is up call_id={}",
                        action.call_id()
                    ),
                    Err(error) => {
                        log::warn!("[CALL] a second offer could not be refused: {error}")
                    }
                },
                None => log::warn!("[CALL] no client to refuse a second offer with"),
            }
            return;
        }
        if !rings_in(&chat, group) {
            if self.gb.ghost_mode || self.gb.hide_second_tick {
                log::debug!(
                    "[CALL] ghost/hide-second-tick active: suppressing auto-reject on non-direct offer group={group}"
                );
                return;
            }
            match self.client.as_ref() {
                Some(client) => match client.voip().reject(incoming).await {
                    Ok(()) => log::warn!(
                        "[CALL] refused an incoming offer from a chat that cannot be called group={group}"
                    ),
                    Err(error) => {
                        log::warn!("[CALL] a non-direct offer could not be refused: {error}")
                    }
                },
                None => log::warn!("[CALL] no client to refuse a non-direct offer with"),
            }
            return;
        }
        let video = calls::offer_is_video(action);
        let call = Call::ringing(chat, Box::new(incoming.clone()), video);
        let update = call.update();
        self.call = Some(CallRuntime::new(call, None));
        self.emit_call_devices().await;
        self.emit_call(update);
    }

    fn offer_chat(&self, incoming: &IncomingCall, group: bool) -> ChatId {
        match calls::offer_group(incoming) {
            Some(jid) => self.canonical(&jid),
            None if group => self.canonical(&incoming.action.call_creator().to_non_ad()),
            None => self.canonical(&incoming.from),
        }
    }

    fn ring_on_phone_only(&mut self, incoming: &IncomingCall) {
        let chat = self.offer_chat(incoming, true);
        if !rings_in(&chat, true) {
            log::warn!("[CALL] ignored a group offer from a chat that cannot be called");
            return;
        }
        let video = calls::offer_is_video(&incoming.action);
        let call = Call::ringing(chat, Box::new(incoming.clone()), video);
        log::info!(
            "[CALL] a group call rings on the phone only, group calls are off call_id={}",
            call.call_id()
        );
        let update = self.canonical_call(call.update());
        if self.phone_only_calls.len() >= MAX_PHONE_ONLY_CALLS {
            self.phone_only_calls.remove(0);
        }
        self.phone_only_calls.push(call);
        self.emit(Event::PhoneOnlyCall(Box::new(update)));
    }

    fn phone_only_call(&self, call_id: &str) -> Option<usize> {
        self.phone_only_calls
            .iter()
            .position(|call| call.call_id() == call_id)
    }

    fn phone_only_changed(&mut self, index: usize, update: CallUpdate) {
        if update.phase.is_live() {
            return;
        }
        let call = self.phone_only_calls.remove(index);
        let update = self.canonical_call(update);
        self.file_finished_call(&call, &update);
        self.emit(Event::PhoneOnlyCall(Box::new(update)));
    }

    pub(super) fn call_resolved(
        &mut self,
        call_id: &str,
        elsewhere: Option<calls::CallOutcome>,
    ) -> bool {
        let mut mine = false;
        let update = match self.call.as_mut() {
            Some(runtime) if runtime.call.call_id() == call_id => {
                mine = true;
                runtime.call.resolved_elsewhere(elsewhere)
            }
            _ => None,
        };
        if let Some(update) = update {
            self.emit_call(update);
        }
        if let Some(index) = self.phone_only_call(call_id) {
            mine = true;
            if let Some(update) = self.phone_only_calls[index].resolved_elsewhere(elsewhere) {
                self.phone_only_changed(index, update);
            }
        }
        mine
    }

    pub(super) async fn shutdown_call(&mut self) {
        if let Some(mut runtime) = self.call.take() {
            let update = runtime.call.hangup(self.client.as_ref()).await;
            let update = self.canonical_call(update);
            self.emit(Event::Call(Box::new(update.clone())));
            self.file_finished_call(&runtime.call, &update);
        }
    }

    pub(super) async fn reconcile_call(&mut self) {
        self.let_lapsed_ring_go();
        if self
            .call
            .as_ref()
            .is_none_or(|runtime| !runtime.call.phase().is_live())
        {
            return;
        }
        if let Some(runtime) = self.call.as_mut() {
            runtime.call.check_video_queue();
            runtime.call.budget_video_fec();
            runtime.call.log_media_stats();
        }
        let devices = discover_devices().await;
        let known = self.call_devices.clone();
        if devices != known {
            self.call_devices = devices.clone();
            self.emit(Event::CallDevices(Box::new(devices.clone())));
        }
        let mut lost = Vec::new();
        if let Some(runtime) = self.call.as_mut() {
            lost.extend(runtime.call.take_stream_fallbacks());
            lost.extend(runtime.call.verify_devices(&devices).await);
            if runtime.call.camera_stalled()
                && let Err(error) = runtime.call.set_camera(false).await
            {
                log::warn!("[CALL] the peer was not told the camera stopped: {error}");
            }
        }
        if !lost.is_empty() {
            let lost: Vec<calls::LostDevice> = lost
                .into_iter()
                .map(|(kind, id)| {
                    let name = calls::device_name(&known, kind, &id);
                    log::warn!("[CALL] {kind:?} \"{name}\" is not available any more");
                    calls::LostDevice { kind, name }
                })
                .collect();
            if let Some(runtime) = self.call.as_mut() {
                runtime.call.set_lost_devices(lost);
            }
        }
        let current = self
            .call
            .as_ref()
            .map(|runtime| self.canonical_call(runtime.call.update()));
        let changed = self
            .call
            .as_mut()
            .zip(current)
            .and_then(|(runtime, current)| {
                let changed = current != runtime.last;
                runtime.last = current.clone();
                changed.then_some(current)
            });
        if let Some(update) = changed {
            self.emit_call(update);
        }
    }
}

const MAX_PHONE_ONLY_CALLS: usize = 4;

pub(super) struct CallEntry {
    pub chat: ChatId,
    pub caller: Option<String>,
    pub call_id: String,
    pub from_me: bool,
    pub timestamp: i64,
    pub video: bool,
    pub status: calls::CallOutcome,
    pub duration: u64,
    pub group: bool,
    pub participants: Option<u32>,
    pub joined: Vec<String>,
}

impl Worker {
    pub(super) fn file_call_entry(&mut self, entry: CallEntry) {
        if entry.chat.is_empty() || entry.call_id.is_empty() || entry.timestamp <= 0 {
            return;
        }
        let id = format!("{}{}", crate::model::CALL_ENTRY_PREFIX, entry.call_id);
        match self
            .archive
            .call_entry_near(&entry.chat, entry.timestamp, entry.from_me, &id)
        {
            Ok(true) => return,
            Ok(false) => {}
            Err(error) => {
                log::warn!("[CALL] the chat's call entries could not be read: {error}");
                return;
            }
        }
        let link = entry.chat == crate::model::CALL_LINK_CHAT;
        if !link {
            self.ensure_chat(&entry.chat, None);
        }
        let sender = if entry.from_me {
            self.me()
        } else {
            entry.caller.clone().unwrap_or_else(|| entry.chat.clone())
        };
        let message = Message {
            id,
            chat: entry.chat.clone(),
            sender,
            sender_name: None,
            from_me: entry.from_me,
            timestamp: entry.timestamp,
            history_order: None,
            content: Content::Call {
                video: entry.video,
                status: entry.status,
                duration: entry.duration,
                group: entry.group,
                participants: entry.participants,
                joined: entry.joined,
            },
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
        };
        if let Err(error) = self.archive.insert_message(&message, None) {
            log::warn!("[CALL] a call entry could not be filed: {error}");
            return;
        }
        if link {
            self.emit_call_log();
            return;
        }
        self.emit(Event::Messages {
            chat: entry.chat.clone(),
            messages: vec![message],
            older: false,
            complete: false,
        });
        self.emit_chat(&entry.chat);
    }

    pub(super) fn retire_local_call_twins(&mut self, message: &Message) {
        if !matches!(message.content, Content::Call { .. })
            || message.id.starts_with(crate::model::CALL_ENTRY_PREFIX)
        {
            return;
        }
        let twins =
            match self
                .archive
                .local_call_twins(&message.chat, message.timestamp, message.from_me)
            {
                Ok(twins) => twins,
                Err(error) => {
                    log::warn!("[CALL] the chat's call entries could not be read: {error}");
                    return;
                }
            };
        for id in twins {
            match self.archive.delete_message(&message.chat, &id) {
                Ok(_) => self.emit(Event::MessageDeleted {
                    chat: message.chat.clone(),
                    id,
                }),
                Err(error) => log::warn!("[CALL] a duplicate call entry stays: {error}"),
            }
        }
    }

    fn file_finished_call(&mut self, call: &Call, update: &CallUpdate) {
        let Some(status) = update.outcome else {
            return;
        };
        let link = update.group.as_ref().is_some_and(|group| group.link);
        let joined: Vec<String> = call
            .group_people()
            .map(|people| {
                let me = self.me();
                let mut others: Vec<String> = people
                    .iter()
                    .map(|id| self.canonical_str(id.as_str()))
                    .filter(|id| *id != me)
                    .collect();
                others.sort_unstable();
                others.dedup();
                others
            })
            .unwrap_or_default();
        let participants = call.group_people().and_then(|people| {
            let me = self.me();
            let mut others: Vec<String> = people
                .iter()
                .map(|id| self.canonical_str(id.as_str()))
                .filter(|id| *id != me)
                .collect();
            others.sort_unstable();
            others.dedup();
            let was_up = update.started.is_some();
            let on_call = account_was_on_call(status)
                && (status != calls::CallOutcome::ConnectionLost || was_up);
            let count = others.len() as u32 + u32::from(on_call);
            (count > 0).then_some(count)
        });
        self.file_call_entry(CallEntry {
            chat: if link {
                crate::model::CALL_LINK_CHAT.to_owned()
            } else {
                update.chat.clone()
            },
            caller: update.group.as_ref().and_then(|group| group.caller.clone()),
            call_id: call.call_id().to_owned(),
            from_me: update.direction == crate::model::CallDirection::Outgoing,
            timestamp: call.began(),
            video: call.carried_video(),
            status,
            duration: update
                .started
                .map_or(0, |started| started.elapsed().as_secs()),
            group: call.is_group(),
            participants,
            joined,
        });
    }

    pub(super) fn missed_call_entry(&mut self, call: &whatsapp_rust::types::call::MissedCall) {
        if matches!(call.from.server, whatsapp_rust::prelude::Server::Call) {
            return;
        }
        let chat = self.canonical(&call.from);
        self.file_call_entry(CallEntry {
            chat,
            caller: None,
            call_id: call.call_id.clone(),
            from_me: false,
            timestamp: call.timestamp.as_secs(),
            video: false,
            status: calls::CallOutcome::Missed,
            duration: 0,
            group: false,
            participants: None,
            joined: Vec::new(),
        });
    }

    pub(super) fn call_log_entry(
        &mut self,
        call_id: &str,
        creator: Option<&Jid>,
        from_me: Option<bool>,
        record: &wa::CallLogRecord,
    ) {
        use wa::call_log_record::CallResult;
        let Some(from_me) = from_me else {
            return;
        };
        let Some(status) = record_status(record, from_me) else {
            return;
        };
        let group = record
            .group_jid
            .as_deref()
            .and_then(|jid| jid.parse::<Jid>().ok());
        let chat = match (&group, from_me) {
            (Some(group), _) => self.canonical(group),
            (None, false) => match creator {
                Some(creator) => self.canonical(&creator.to_non_ad()),
                None => return,
            },
            (None, true) => match record
                .participants
                .iter()
                .filter_map(|participant| participant.user_jid.as_deref())
                .filter_map(|jid| jid.parse::<Jid>().ok())
                .next()
            {
                Some(peer) => self.canonical(&peer.to_non_ad()),
                None => return,
            },
        };
        let caller = (group.is_some() && !from_me)
            .then(|| creator.map(|creator| self.canonical(&creator.to_non_ad())))
            .flatten();
        let participants = group.is_some().then(|| {
            counted_people(
                record
                    .participants
                    .iter()
                    .filter(|participant| participant.call_result == Some(CallResult::CONNECTED))
                    .filter_map(|participant| participant.user_jid.as_deref()),
                account_was_on_call(status),
            )
        });
        let joined: Vec<String> = if group.is_some() {
            people(
                record
                    .participants
                    .iter()
                    .filter(|participant| participant.call_result == Some(CallResult::CONNECTED))
                    .filter_map(|participant| participant.user_jid.as_deref()),
            )
            .iter()
            .filter_map(|id| id.parse::<Jid>().ok())
            .map(|jid| self.canonical(&jid))
            .collect()
        } else {
            Vec::new()
        };
        self.file_call_entry(CallEntry {
            chat,
            caller,
            call_id: call_id.to_owned(),
            from_me,
            timestamp: record.start_time.unwrap_or(0),
            video: record.is_video.unwrap_or(false),
            status,
            duration: record.duration.unwrap_or(0).max(0) as u64,
            group: group.is_some(),
            participants: participants.flatten(),
            joined,
        });
    }

    pub(super) fn emit_call_log(&mut self) {
        match self.archive.call_log(crate::archive::CALL_LOG_LIMIT) {
            Ok(entries) => self.emit(Event::CallLog(entries)),
            Err(error) => log::warn!("[CALL] the call log could not be read: {error}"),
        }
    }
}

fn record_status(record: &wa::CallLogRecord, from_me: bool) -> Option<calls::CallOutcome> {
    use calls::CallOutcome as Status;
    use wa::call_log_record::CallResult;
    Some(match record.call_result? {
        CallResult::CONNECTED => Status::Answered,
        CallResult::REJECTED => Status::Declined,
        CallResult::ACCEPTEDELSEWHERE => Status::AnsweredElsewhere,
        CallResult::MISSED => Status::Missed,
        CallResult::CANCELLED | CallResult::ABANDONED | CallResult::UNAVAILABLE => {
            if from_me {
                Status::NoAnswer
            } else {
                Status::Missed
            }
        }
        CallResult::INVALID | CallResult::FAILED => Status::Failed,
        CallResult::UPCOMING | CallResult::ONGOING => return None,
        _ => return None,
    })
}

pub(super) fn call_log_content(log: &wa::message::CallLogMessage) -> Content {
    use calls::CallOutcome as Status;
    use wa::message::call_log_message::CallOutcome;
    let status = match log.call_outcome {
        Some(CallOutcome::CONNECTED) | None => Status::Answered,
        Some(CallOutcome::REJECTED) => Status::Declined,
        Some(CallOutcome::ACCEPTED_ELSEWHERE) => Status::AnsweredElsewhere,
        Some(CallOutcome::FAILED) => Status::Failed,
        Some(CallOutcome::ONGOING) => Status::Answered,
        _ => Status::Missed,
    };
    let group = log.participants.len() > 1;
    let participants = if group {
        counted_people(
            log.participants
                .iter()
                .filter(|participant| participant.call_outcome == Some(CallOutcome::CONNECTED))
                .filter_map(|participant| participant.jid.as_deref()),
            account_was_on_call(status),
        )
    } else {
        None
    };
    let joined = if group {
        people(
            log.participants
                .iter()
                .filter(|participant| participant.call_outcome == Some(CallOutcome::CONNECTED))
                .filter_map(|participant| participant.jid.as_deref()),
        )
    } else {
        Vec::new()
    };
    Content::Call {
        video: log.is_video.unwrap_or(false),
        status,
        duration: log.duration_secs.unwrap_or(0).max(0) as u64,
        group,
        participants,
        joined,
    }
}

fn account_was_on_call(status: calls::CallOutcome) -> bool {
    use calls::CallOutcome as Status;
    matches!(
        status,
        Status::Answered | Status::AnsweredElsewhere | Status::ConnectionLost
    )
}

fn people<'a>(ids: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut people: Vec<String> = Vec::new();
    for id in ids {
        let Ok(jid) = id.parse::<Jid>() else {
            continue;
        };
        let person = jid.to_non_ad_string();
        if !people.contains(&person) {
            people.push(person);
        }
    }
    people
}

fn counted_people<'a>(ids: impl Iterator<Item = &'a str>, ours: bool) -> Option<u32> {
    let mut people: Vec<String> = Vec::new();
    for id in ids {
        let Ok(jid) = id.parse::<Jid>() else {
            continue;
        };
        let person = jid.to_non_ad_string();
        if !people.contains(&person) {
            people.push(person);
        }
    }
    let count = people.len() as u32 + u32::from(ours);
    (count > 0).then_some(count)
}

pub(super) fn missed_call_stub(stub: wa::web_message_info::StubType) -> Option<Content> {
    use wa::web_message_info::StubType;
    let (video, group) = match stub {
        StubType::CALL_MISSED_VOICE => (false, false),
        StubType::CALL_MISSED_VIDEO => (true, false),
        StubType::CALL_MISSED_GROUP_VOICE => (false, true),
        StubType::CALL_MISSED_GROUP_VIDEO => (true, true),
        _ => return None,
    };
    Some(Content::Call {
        video,
        status: calls::CallOutcome::Missed,
        duration: 0,
        group,
        participants: None,
        joined: Vec::new(),
    })
}

async fn discover_devices() -> calls::DeviceList {
    tokio::task::spawn_blocking(calls::devices)
        .await
        .unwrap_or_default()
}

fn group_refusal_text(refusal: &calls::GroupRefusal) -> String {
    if refusal.not_enabled {
        calls::GROUP_CALLS_NOT_ENABLED.to_owned()
    } else {
        format!("The call could not be started: {}", refusal.detail)
    }
}

fn callable_chat(chat: &str) -> bool {
    matches!(
        crate::model::ChatKind::from_id(chat),
        crate::model::ChatKind::Direct
    )
}

fn rings_in(chat: &str, group: bool) -> bool {
    match crate::model::ChatKind::from_id(chat) {
        crate::model::ChatKind::Direct => true,
        crate::model::ChatKind::Group => group,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_whose_end_never_came_does_not_refuse_the_next_call() {
        use crate::calls::test_offers::{GROUP, group_offer};
        let (mut worker, events, _, _) = super::super::receipt_tests::worker();
        let mut call = Call::ringing(GROUP.to_owned(), Box::new(group_offer(Vec::new())), false);
        call.rang_ago(calls::RING_LIMIT - std::time::Duration::from_secs(5));
        worker.call = Some(CallRuntime::new(call, None));

        assert!(
            worker.call_busy(),
            "a call that is still ringing holds the slot"
        );

        if let Some(runtime) = worker.call.as_mut() {
            runtime
                .call
                .rang_ago(calls::RING_LIMIT + std::time::Duration::from_secs(1));
        }
        assert!(!worker.call_busy(), "a lapsed ring frees the slot");
        assert!(worker.call.is_none());
        let ended = events
            .try_iter()
            .find_map(|event| match event {
                Event::Call(update) => Some(update),
                _ => None,
            })
            .expect("the window hears the ring ended");
        assert_eq!(ended.phase, calls::CallPhase::Failed);
        assert_eq!(ended.outcome, Some(calls::CallOutcome::Missed));
    }

    #[tokio::test]
    async fn a_second_answer_leaves_the_answered_call_up() {
        let (mut worker, events, _, _) = super::super::receipt_tests::worker();
        let call = Call::test_answered(crate::calls::test_offers::GROUP);
        worker.call = Some(CallRuntime::new(call, None));
        worker.answer_call().await;
        let call = &worker.call.as_ref().expect("the call is still here").call;
        assert_eq!(call.phase(), calls::CallPhase::Accepted);
        let events: Vec<Event> = events.try_iter().collect();
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::Error(_) | Event::Call(_))),
            "nothing is reported for an answer that came twice"
        );
    }

    #[test]
    fn a_group_call_is_drawn_and_filed_under_its_group() {
        use crate::calls::test_offers::{GROUP, group_offer, member};
        let (mut worker, events, _, _) = super::super::receipt_tests::worker();
        worker.archive.ensure_chat(GROUP, "Book club").unwrap();
        worker
            .lid_to_pn
            .insert("200000000000001".to_owned(), "15550002222".to_owned());
        worker.me_lid = Some("200000000000009@lid".to_owned());
        let incoming = group_offer(vec![
            member("200000000000001", true),
            member("200000000000002", true),
            member("200000000000009", true),
        ]);
        let call = Call::ringing(GROUP.to_owned(), Box::new(incoming), false);
        let update = call.update();
        worker.call = Some(CallRuntime::new(call, None));
        worker.emit_call(update);
        let drawn = events
            .try_iter()
            .find_map(|event| match event {
                Event::Call(update) => Some(update),
                _ => None,
            })
            .expect("the call rings");
        assert_eq!(drawn.chat, GROUP);
        let group = drawn.group.expect("a group call");
        assert_eq!(group.caller.as_deref(), Some("15550002222@s.whatsapp.net"));
        let ids: Vec<&str> = group.participants.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            ["15550002222@s.whatsapp.net", "200000000000002@lid"],
            "named by phone number where known, and without us"
        );

        let image = std::sync::Arc::new(crate::pixels::ColorImage::filled([2, 2], crate::pixels::Color32::BLACK));
        worker.call_frame(VideoTick::RemoteFrom {
            sender: "200000000000001:5@lid".parse().unwrap(),
            image,
        });
        let events: Vec<Event> = events.try_iter().collect();
        assert!(events.iter().any(|event| matches!(
            event,
            Event::CallVideo { from: Some(id), remote: Some(_), .. }
                if id == "15550002222@s.whatsapp.net"
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            Event::Call(update) if update.group.as_ref().is_some_and(|group| group.participants[0].video)
        )));

        assert!(worker.call_resolved(crate::calls::test_offers::CALL_ID, None));
        let filed = worker.archive.call_log(10).unwrap();
        assert_eq!(filed.len(), 1);
        let entry = &filed[0];
        assert_eq!(entry.chat, GROUP);
        assert_eq!(entry.sender, "15550002222@s.whatsapp.net");
        assert!(!entry.from_me);
        assert!(matches!(
            entry.content,
            Content::Call {
                group: true,
                status: calls::CallOutcome::Missed,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn with_group_calls_off_a_group_call_rings_on_the_phone_only() {
        use crate::calls::test_offers::{CALL_ID, GROUP, group_offer, member};
        let _off = calls::override_group_calls(false);
        let (mut worker, events, _, _) = super::super::receipt_tests::worker();
        worker.archive.ensure_chat(GROUP, "Book club").unwrap();
        worker
            .lid_to_pn
            .insert("200000000000001".to_owned(), "15550002222".to_owned());
        let incoming = group_offer(vec![
            member("200000000000001", true),
            member("200000000000002", false),
        ]);
        worker.call_signaling(&incoming).await;
        assert!(worker.call.is_none(), "the worker stays free");
        let first: Vec<Event> = events.try_iter().collect();
        assert!(
            !first.iter().any(|event| matches!(event, Event::Call(_))),
            "no call screen"
        );
        let told = first
            .iter()
            .find_map(|event| match event {
                Event::PhoneOnlyCall(update) => Some(update),
                _ => None,
            })
            .expect("the window is told");
        assert_eq!(told.chat, GROUP);
        assert_eq!(told.phase, calls::CallPhase::Incoming);
        assert_eq!(
            told.group
                .as_ref()
                .and_then(|group| group.caller.as_deref()),
            Some("15550002222@s.whatsapp.net")
        );
        worker.call_signaling(&incoming).await;
        assert_eq!(worker.phone_only_calls.len(), 1);

        assert!(worker.call_resolved(CALL_ID, Some(calls::CallOutcome::AnsweredElsewhere)));
        assert!(worker.phone_only_calls.is_empty());
        let filed = worker.archive.call_log(10).unwrap();
        assert_eq!(filed.len(), 1);
        assert_eq!(filed[0].chat, GROUP);
        assert_eq!(filed[0].sender, "15550002222@s.whatsapp.net");
        assert!(matches!(
            filed[0].content,
            Content::Call {
                group: true,
                status: calls::CallOutcome::AnsweredElsewhere,
                ..
            }
        ));
        assert!(events.try_iter().any(|event| matches!(
            event,
            Event::PhoneOnlyCall(update) if !update.phase.is_live()
        )));
    }

    #[tokio::test]
    async fn with_group_calls_off_nothing_starts_a_group_call() {
        let _off = calls::override_group_calls(false);
        let (mut worker, events, _, _) = super::super::receipt_tests::worker();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        worker
            .start_call(
                "120363000000000009@g.us".to_owned(),
                false,
                7,
                cancel.clone(),
            )
            .await;
        worker
            .join_call_link("AbCdEf1234567890".to_owned(), true, 8, cancel)
            .await;
        assert!(worker.call.is_none());
        let events: Vec<Event> = events.try_iter().collect();
        for generation in [7, 8] {
            assert!(
                events.iter().any(|event| matches!(
                    event,
                    Event::Call(update) if update.generation == generation && !update.phase.is_live()
                )),
                "{generation} was not placed"
            );
        }
        assert!(events.iter().any(
            |event| matches!(event, Event::Error(message) if message == calls::CALL_LINKS_OFF)
        ));
    }

    #[test]
    fn a_call_link_call_is_filed_for_the_calls_page_only() {
        let (mut worker, events, _, _) = super::super::receipt_tests::worker();
        worker.file_call_entry(CallEntry {
            chat: crate::model::CALL_LINK_CHAT.to_owned(),
            caller: None,
            call_id: "LINKCALL".to_owned(),
            from_me: true,
            timestamp: 1_000,
            video: true,
            status: calls::CallOutcome::Answered,
            duration: 75,
            group: true,
            participants: None,
            joined: Vec::new(),
        });
        let filed = worker.archive.call_log(10).unwrap();
        assert_eq!(filed.len(), 1);
        assert_eq!(filed[0].chat, crate::model::CALL_LINK_CHAT);
        assert!(
            worker
                .archive
                .chat(crate::model::CALL_LINK_CHAT)
                .unwrap()
                .is_none(),
            "no chat is made for it"
        );
        let events: Vec<Event> = events.try_iter().collect();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::CallLog(_)))
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::Messages { .. } | Event::ChatUpdated(_)))
        );
    }

    #[test]
    fn a_group_call_rings_in_its_group_and_nowhere_else() {
        assert!(rings_in("15551234567@s.whatsapp.net", false));
        assert!(
            rings_in("15551234567@s.whatsapp.net", true),
            "a call with no group"
        );
        assert!(rings_in("12345-67890@g.us", true));
        assert!(
            !rings_in("12345-67890@g.us", false),
            "a one-to-one offer never rings as a group's"
        );
        assert!(!rings_in("1234567890@broadcast", true));
        assert!(!rings_in("1234567890@newsletter", true));
    }

    #[test]
    fn only_a_one_to_one_chat_can_be_called() {
        assert!(callable_chat("15551234567@s.whatsapp.net"));
        assert!(callable_chat("123456789012345@lid"));
        assert!(!callable_chat("12345-67890@g.us"));
        assert!(!callable_chat("1234567890@broadcast"));
        assert!(!callable_chat("1234567890@newsletter"));
    }

    #[test]
    fn the_phones_call_log_says_how_each_call_ended() {
        use calls::CallOutcome as Status;
        use wa::call_log_record::CallResult;
        let record = |result| {
            let mut record = wa::CallLogRecord::default();
            record.call_result = result;
            record
        };
        assert_eq!(
            record_status(&record(Some(CallResult::CONNECTED)), true),
            Some(Status::Answered)
        );
        assert_eq!(
            record_status(&record(Some(CallResult::REJECTED)), false),
            Some(Status::Declined)
        );
        assert_eq!(
            record_status(&record(Some(CallResult::ACCEPTEDELSEWHERE)), false),
            Some(Status::AnsweredElsewhere)
        );
        assert_eq!(
            record_status(&record(Some(CallResult::CANCELLED)), true),
            Some(Status::NoAnswer)
        );
        assert_eq!(
            record_status(&record(Some(CallResult::CANCELLED)), false),
            Some(Status::Missed)
        );
        assert_eq!(
            record_status(&record(Some(CallResult::FAILED)), true),
            Some(Status::Failed)
        );
        assert_eq!(
            record_status(&record(Some(CallResult::ONGOING)), true),
            None
        );
        assert_eq!(record_status(&record(None), true), None);
    }

    #[test]
    fn a_call_log_message_reads_as_a_call() {
        use wa::message::call_log_message::CallOutcome;
        let mut log = wa::message::CallLogMessage::default();
        log.is_video = Some(true);
        log.call_outcome = Some(CallOutcome::CONNECTED);
        log.duration_secs = Some(754);
        assert!(matches!(
            call_log_content(&log),
            Content::Call {
                video: true,
                status: calls::CallOutcome::Answered,
                duration: 754,
                group: false,
                participants: None,
                ..
            }
        ));
        let mut missed = wa::message::CallLogMessage::default();
        missed.call_outcome = Some(CallOutcome::MISSED);
        assert!(matches!(
            call_log_content(&missed),
            Content::Call {
                video: false,
                status: calls::CallOutcome::Missed,
                duration: 0,
                ..
            }
        ));
    }

    #[test]
    fn a_records_people_are_counted_once_each() {
        let ids = [
            "4917000000001@lid",
            "4917000000001:4@lid",
            "not a jid",
            "4917000000002@s.whatsapp.net",
        ];
        assert_eq!(
            counted_people(ids.into_iter(), false),
            Some(2),
            "the same person under two device ids is one person, and a malformed id is nobody"
        );
        assert_eq!(
            counted_people(ids.into_iter(), true),
            Some(3),
            "the account is one of the people on the call"
        );
        assert_eq!(counted_people(["not a jid"].into_iter(), false), None);
        assert_eq!(counted_people(std::iter::empty(), false), None);
        assert_eq!(counted_people(std::iter::empty(), true), Some(1));
    }

    #[test]
    fn only_an_answered_call_puts_this_account_on_it() {
        use calls::CallOutcome as Status;
        for status in [
            Status::Answered,
            Status::AnsweredElsewhere,
            Status::ConnectionLost,
        ] {
            assert!(account_was_on_call(status), "{status:?}");
        }
        for status in [
            Status::Missed,
            Status::NoAnswer,
            Status::Declined,
            Status::DeclinedElsewhere,
            Status::Busy,
            Status::Failed,
        ] {
            assert!(!account_was_on_call(status), "{status:?}");
        }
    }

    #[test]
    fn a_group_call_log_message_counts_who_connected() {
        use wa::message::call_log_message::{CallOutcome, CallParticipant};
        let participant = |jid: &str, outcome: CallOutcome| {
            let mut person = CallParticipant::default();
            person.jid = Some(jid.to_owned());
            person.call_outcome = Some(outcome);
            person
        };
        let mut log = wa::message::CallLogMessage::default();
        log.is_video = Some(true);
        log.call_outcome = Some(CallOutcome::CONNECTED);
        log.duration_secs = Some(754);
        log.participants = vec![
            participant("4917000000001@s.whatsapp.net", CallOutcome::CONNECTED),
            participant("4917000000001:4@s.whatsapp.net", CallOutcome::CONNECTED),
            participant("4917000000002@s.whatsapp.net", CallOutcome::REJECTED),
        ];
        assert!(
            matches!(
                call_log_content(&log),
                Content::Call {
                    group: true,
                    status: calls::CallOutcome::Answered,
                    participants: Some(2),
                    ..
                }
            ),
            "we were on it and so was one other person: {:?}",
            call_log_content(&log)
        );

        let mut missed = wa::message::CallLogMessage::default();
        missed.call_outcome = Some(CallOutcome::MISSED);
        missed.participants = vec![
            participant("4917000000001@s.whatsapp.net", CallOutcome::REJECTED),
            participant("4917000000002@s.whatsapp.net", CallOutcome::REJECTED),
        ];
        assert!(matches!(
            call_log_content(&missed),
            Content::Call {
                group: true,
                status: calls::CallOutcome::Missed,
                participants: None,
                ..
            }
        ));

        let mut alone = wa::message::CallLogMessage::default();
        alone.call_outcome = Some(CallOutcome::CONNECTED);
        alone.participants = vec![participant(
            "4917000000001@s.whatsapp.net",
            CallOutcome::CONNECTED,
        )];
        assert!(matches!(
            call_log_content(&alone),
            Content::Call {
                group: false,
                participants: None,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn the_phones_group_record_files_how_many_were_on_the_call() {
        use wa::call_log_record::{CallResult, ParticipantInfo};
        let (mut worker, _events, _inbox, _wa) = super::super::receipt_tests::worker();
        let group = "120363000000000009@g.us";
        let person = |jid: &str, result: CallResult| {
            let mut info = ParticipantInfo::default();
            info.user_jid = Some(jid.to_owned());
            info.call_result = Some(result);
            info
        };
        let mut record = wa::CallLogRecord::default();
        record.call_result = Some(CallResult::CONNECTED);
        record.group_jid = Some(group.to_owned());
        record.duration = Some(754);
        record.start_time = Some(1_700_000_000);
        record.participants = vec![
            person("4917000000001@s.whatsapp.net", CallResult::CONNECTED),
            person("4917000000001:9@s.whatsapp.net", CallResult::CONNECTED),
            person("4917000000002@s.whatsapp.net", CallResult::REJECTED),
        ];
        worker.call_log_entry("CALLGROUP1", None, Some(true), &record);
        let filed = worker.archive.call_log(10).unwrap();
        assert_eq!(filed.len(), 1);
        assert_eq!(filed[0].chat, group);
        assert!(
            matches!(
                filed[0].content,
                Content::Call {
                    group: true,
                    status: calls::CallOutcome::Answered,
                    participants: Some(2),
                    ..
                }
            ),
            "this account and one other person: {:?}",
            filed[0].content
        );
        let stored = serde_json::to_string(&filed[0].content).unwrap();
        assert!(stored.contains("\"participants\":2"), "{stored}");
        assert!(stored.contains("4917000000001@s.whatsapp.net"), "who joined is kept: {stored}");
        assert!(!stored.contains("4917000000002"), "who declined is not: {stored}");
    }

    #[tokio::test]
    async fn a_group_call_entry_says_how_many_people_were_on_it() {
        use crate::calls::test_offers::{CALL_ID, GROUP, group_offer, member};
        use calls::CallOutcome as Status;
        let _on = calls::override_group_calls(true);
        for (outcome, expected) in [
            (Some(Status::Answered), 2),
            (None, 1),
            (Some(Status::ConnectionLost), 1),
        ] {
            let (mut worker, _events, _, _) = super::super::receipt_tests::worker();
            worker.archive.ensure_chat(GROUP, "Book club").unwrap();
            worker.me_lid = Some("200000000000009@lid".to_owned());
            let incoming = group_offer(vec![
                member("200000000000001", true),
                member("200000000000002", false),
                member("200000000000009", true),
            ]);
            worker.call_signaling(&incoming).await;
            assert!(worker.call.is_some(), "the group's call rings here");
            assert!(worker.call_resolved(CALL_ID, outcome));
            let filed = worker.archive.call_log(10).unwrap();
            assert_eq!(filed.len(), 1);
            assert!(
                matches!(
                    filed[0].content,
                    Content::Call {
                        group: true,
                        participants: Some(count),
                        ..
                    } if count == expected
                ),
                "{outcome:?}: the member on the roster, our own entry left out, and this account only when it answered: {:?}",
                filed[0].content
            );
        }
    }

    #[test]
    fn only_missed_call_notices_become_calls() {
        use wa::web_message_info::StubType;
        assert!(matches!(
            missed_call_stub(StubType::CALL_MISSED_GROUP_VIDEO),
            Some(Content::Call {
                video: true,
                group: true,
                status: calls::CallOutcome::Missed,
                ..
            })
        ));
        assert!(matches!(
            missed_call_stub(StubType::CALL_MISSED_VOICE),
            Some(Content::Call {
                video: false,
                group: false,
                ..
            })
        ));
        assert!(missed_call_stub(StubType::GROUP_CREATE).is_none());
    }

    #[tokio::test]
    async fn blocked_and_unknown_callers_are_rejected_or_silenced_before_ringing() {
        use whatsapp_rust::wacore::types::call::{CallAction, IncomingCall};
        const BLOCKED_REJECT: &str = "5511999991001@s.whatsapp.net";
        const BLOCKED_SILENCE: &str = "5511999991002@s.whatsapp.net";
        const UNKNOWN_CALLER: &str = "5511999991003@s.whatsapp.net";

        let make_offer = |caller: &str, call_id: &str| {
            IncomingCall::builder()
                .from(caller.parse().unwrap())
                .stanza_id(format!("stanza-{call_id}"))
                .offline(false)
                .action(CallAction::Offer {
                    call_id: call_id.to_owned(),
                    call_creator: caller.parse().unwrap(),
                    caller_pn: None,
                    caller_country_code: None,
                    device_class: None,
                    joinable: false,
                    is_video: false,
                    audio: Vec::new(),
                    group_jid: None,
                })
                .build()
        };

        let (mut worker, _events, _inbox, _wa) = super::super::receipt_tests::worker();
        worker
            .gb
            .blocked_callers
            .insert(BLOCKED_REJECT.into(), crate::extras::CallBlockAction::Reject);
        worker
            .gb
            .blocked_callers
            .insert(BLOCKED_SILENCE.into(), crate::extras::CallBlockAction::Silence);
        worker.gb.block_unknown_callers = true;

        worker
            .call_signaling(&make_offer(BLOCKED_REJECT, "call-rej"))
            .await;
        assert!(worker.call.is_none());
        let log = worker.archive.call_log(10).unwrap();
        assert_eq!(log.len(), 1);
        assert!(matches!(
            log[0].content,
            Content::Call {
                status: calls::CallOutcome::Declined,
                ..
            }
        ));

        worker
            .call_signaling(&make_offer(BLOCKED_SILENCE, "call-sil"))
            .await;
        assert!(worker.call.is_none());
        assert_eq!(worker.archive.call_log(10).unwrap().len(), 1);

        worker
            .call_signaling(&make_offer(UNKNOWN_CALLER, "call-unk"))
            .await;
        assert!(worker.call.is_none());
        assert_eq!(worker.archive.call_log(10).unwrap().len(), 2);
    }
}

pub(super) fn group_stub(stub: wa::web_message_info::StubType, parameters: &[String]) -> Option<Content> {
    use crate::model::GroupEvent;
    use wa::web_message_info::StubType;
    let first = || parameters.first().cloned().unwrap_or_default();
    let on = || parameters.first().is_some_and(|value| value == "on");
    let (event, people) = match stub {
        StubType::GROUP_CREATE => (GroupEvent::Created { subject: first() }, false),
        StubType::GROUP_CHANGE_SUBJECT => (GroupEvent::Renamed { subject: first() }, false),
        StubType::GROUP_CHANGE_ICON => (GroupEvent::PictureChanged, false),
        StubType::GROUP_CHANGE_DESCRIPTION => (GroupEvent::DescriptionChanged, false),
        StubType::GROUP_CHANGE_INVITE_LINK => (GroupEvent::InviteLinkReset, false),
        StubType::GROUP_CHANGE_RESTRICT if on() => (GroupEvent::InfoLocked, false),
        StubType::GROUP_CHANGE_RESTRICT => (GroupEvent::InfoUnlocked, false),
        StubType::GROUP_CHANGE_ANNOUNCE if on() => (GroupEvent::AdminsOnly, false),
        StubType::GROUP_CHANGE_ANNOUNCE => (GroupEvent::EveryoneSends, false),
        StubType::GROUP_MEMBERSHIP_JOIN_APPROVAL_MODE if on() => (GroupEvent::ApprovalOn, false),
        StubType::GROUP_MEMBERSHIP_JOIN_APPROVAL_MODE => (GroupEvent::ApprovalOff, false),
        StubType::GROUP_PARTICIPANT_ADD | StubType::GROUP_PARTICIPANT_ACCEPT => (GroupEvent::Added, true),
        StubType::GROUP_PARTICIPANT_REMOVE => (GroupEvent::Removed, true),
        StubType::GROUP_PARTICIPANT_LEAVE => (GroupEvent::Left, true),
        StubType::GROUP_PARTICIPANT_INVITE | StubType::GROUP_PARTICIPANT_LINKED_GROUP_JOIN => (GroupEvent::Joined, true),
        StubType::GROUP_PARTICIPANT_PROMOTE => (GroupEvent::Promoted, true),
        StubType::GROUP_PARTICIPANT_DEMOTE => (GroupEvent::Demoted, true),
        StubType::GROUP_PARTICIPANT_CHANGE_NUMBER => (GroupEvent::NumberChanged, true),
        StubType::E2E_IDENTITY_CHANGED => (GroupEvent::SecurityCodeChanged, true),
        _ => return None,
    };
    let targets = if people {
        parameters.iter().filter(|value| value.contains('@')).cloned().collect()
    } else {
        Vec::new()
    };
    Some(Content::GroupNotice { event, targets })
}
