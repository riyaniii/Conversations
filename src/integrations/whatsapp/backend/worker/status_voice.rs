use super::*;

impl Worker {
    pub(super) fn publish_status_voice(
        &self,
        samples: Vec<f32>,
        background_argb: u32,
        recipients_override: Option<Vec<ChatId>>,
    ) {
        if samples.is_empty() {
            self.emit(Event::StatusPublished(Err("The voice status is empty".to_owned())));
            return;
        }
        let Some(client) = self.connected_client() else {
            self.emit(Event::StatusPublished(Err("Not connected to WhatsApp".to_owned())));
            return;
        };
        let (recipients, privacy) = match self.resolve_status_recipients(&client, recipients_override) {
            Ok(resolved) => resolved,
            Err(error) => {
                self.emit(Event::StatusPublished(Err(error)));
                return;
            }
        };
        let events = self.events.clone();
        let waker = self.waker.clone();
        tokio::spawn(async move {
            let result = async {
                let (bytes, seconds, waveform) = tokio::task::spawn_blocking(move || {
                    let mut samples = samples;
                    crate::voice::normalize(&mut samples);
                    let seconds = (samples.len() as f64 / f64::from(crate::voice::RATE)).round().max(1.0) as u32;
                    let waveform = crate::voice::waveform(&samples);
                    crate::voice::encode(&samples).map(|bytes| (bytes, seconds, waveform))
                })
                .await
                .map_err(|error| error.to_string())??;
                let mut prepared = prepare_voice(&client, bytes, seconds, waveform, None).await?;
                if let Some(audio) = prepared.message.audio_message.as_option_mut() {
                    audio.background_argb = Some(background_argb);
                }
                let options = whatsapp_rust::StatusSendOptions::default().with_privacy(privacy);
                client
                    .status()
                    .send_raw(prepared.message, &recipients, options)
                    .await
                    .map(|_| 1usize)
                    .map_err(|error| error.to_string())
            }
            .await;
            let _ = events.send(Event::StatusPublished(result));
            waker.wake();
        });
    }
}
