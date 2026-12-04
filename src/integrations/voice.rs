use std::cell::RefCell;
use std::path::Path;
use std::time::Duration;

use gtk::glib;
use gtk::glib::subclass::Signal;
use gtk::glib::subclass::prelude::*;
use gtk::prelude::*;
use whatsapp::audio::{Player, Recorder, State, Status};
use whatsapp::backend::Waker;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Voice {
        pub player: RefCell<Option<Player>>,
        pub recorder: RefCell<Option<Recorder>>,
        pub ticking: std::cell::Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Voice {
        const NAME: &'static str = "ConversationsVoice";
        type Type = super::Voice;
    }

    impl ObjectImpl for Voice {
        fn signals() -> &'static [Signal] {
            static SIGNALS: std::sync::OnceLock<Vec<Signal>> = std::sync::OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("changed").build()])
        }
    }
}

glib::wrapper! {
    pub struct Voice(ObjectSubclass<imp::Voice>);
}

impl Default for Voice {
    fn default() -> Self {
        glib::Object::new()
    }
}

fn waker(voice: &Voice) -> Waker {
    let (wake, woken) = async_channel::bounded::<()>(1);
    glib::spawn_future_local(glib::clone!(
        #[weak]
        voice,
        async move {
            while woken.recv().await.is_ok() {
                voice.poll();
            }
        }
    ));
    Waker::new(move || {
        let _ = wake.try_send(());
    })
}

impl Voice {
    fn with_player<T>(&self, use_player: impl FnOnce(&mut Player) -> T) -> T {
        let mut player = self.imp().player.borrow_mut();
        let player = player.get_or_insert_with(|| Player::new(waker(self)));
        use_player(player)
    }

    pub fn toggle(&self, message: &str, path: &Path) {
        if let Err(error) = self.with_player(|player| player.toggle(message, path)) {
            log::warn!("could not play the voice message: {error}");
        }
        self.tick();
        self.emit_by_name::<()>("changed", &[]);
    }

    pub fn seek(&self, message: &str, path: &Path, fraction: f32) {
        if let Err(error) = self.with_player(|player| player.seek(message, path, fraction)) {
            log::warn!("could not seek the voice message: {error}");
        }
        self.emit_by_name::<()>("changed", &[]);
    }

    pub fn status(&self, message: &str) -> Status {
        self.with_player(|player| player.status(message))
    }

    pub fn speed(&self) -> f32 {
        self.with_player(|player| player.speed())
    }

    pub fn next_speed(&self, all: bool) -> f32 {
        let speed = self.with_player(|player| {
            let next = whatsapp::audio::next_speed(player.speed(), all);
            player.set_speed(next)
        });
        self.emit_by_name::<()>("changed", &[]);
        speed
    }

    pub fn set_speed(&self, speed: f32) {
        self.with_player(|player| player.set_speed(speed));
    }

    pub fn stop(&self) {
        self.with_player(Player::stop);
        self.emit_by_name::<()>("changed", &[]);
    }

    fn poll(&self) {
        if let Some(player) = self.imp().player.borrow_mut().as_mut() {
            if let Err(error) = player.poll() {
                log::warn!("voice playback: {error}");
            }
        }
        self.emit_by_name::<()>("changed", &[]);
    }

    fn tick(&self) {
        if self.imp().ticking.replace(true) {
            return;
        }
        glib::timeout_add_local(
            Duration::from_millis(100),
            glib::clone!(
                #[weak(rename_to = voice)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    voice.poll();
                    let busy = voice.with_player(|player| player.is_playing()) || voice.is_recording();
                    if !busy {
                        voice.imp().ticking.set(false);
                    }
                    if busy { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
                }
            ),
        );
    }

    pub fn start_recording(&self) {
        self.stop();
        self.imp().recorder.replace(Some(Recorder::start(waker(self))));
        self.tick();
    }

    pub fn is_recording(&self) -> bool {
        self.imp().recorder.borrow().is_some()
    }

    pub fn recording(&self) -> Option<(Vec<f32>, Duration, Option<String>)> {
        self.imp()
            .recorder
            .borrow()
            .as_ref()
            .map(|recorder| (recorder.levels(), recorder.elapsed(), recorder.failure()))
    }

    pub fn finish_recording(&self) -> Option<Result<Vec<f32>, String>> {
        let recorder = self.imp().recorder.take()?;
        self.emit_by_name::<()>("changed", &[]);
        Some(recorder.finish())
    }

    pub fn cancel_recording(&self) {
        if let Some(recorder) = self.imp().recorder.take() {
            let _ = recorder.finish();
        }
        self.emit_by_name::<()>("changed", &[]);
    }
}

pub fn started(status: &Status) -> bool {
    matches!(status.state, State::Playing | State::Paused | State::Loading)
}

pub fn playing(status: &Status) -> bool {
    matches!(status.state, State::Playing | State::Loading)
}
