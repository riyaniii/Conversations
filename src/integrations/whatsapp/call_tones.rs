use std::f32::consts::TAU;
use std::num::NonZero;
use std::time::Duration;

use rodio::Source as _;
use rodio::buffer::SamplesBuffer;

const RATE: u32 = 48_000;
const RINGBACK_HZ: f32 = 425.0;
const RINGBACK_ON: f32 = 1.0;
const RINGBACK_OFF: f32 = 4.0;
const RINGBACK_LEVEL: f32 = 0.18;
pub const RINGTONE_CYCLE: Duration = Duration::from_secs(3);
const RINGTONE_NOTES: [(f32, f32); 4] =
    [(0.0, 659.25), (0.4, 493.88), (0.9, 659.25), (1.3, 493.88)];
const NOTE_LENGTH: f32 = 0.6;
const RINGTONE_LEVEL: f32 = 0.28;
const EDGE: f32 = 0.02;
const FADE_OUT: Duration = Duration::from_millis(60);
const WATCH: Duration = Duration::from_millis(100);
const RETRY: Duration = Duration::from_secs(1);
const RETRY_LONGEST: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Ringback,
    Ringtone,
}

pub struct Tones {
    audible: bool,
    current: Option<Tone>,
    playing: Option<Playing>,
}

impl Default for Tones {
    fn default() -> Self {
        Self::new(false)
    }
}

impl Tones {
    pub fn new(audible: bool) -> Self {
        Self {
            audible: audible && !cfg!(test),
            current: None,
            playing: None,
        }
    }

    pub fn current(&self) -> Option<Tone> {
        self.current
    }

    pub fn set(&mut self, tone: Option<Tone>) {
        if self.current == tone {
            return;
        }
        self.playing = None;
        self.current = tone;
        if let Some(tone) = tone
            && self.audible
        {
            self.playing = Playing::start(tone);
        }
    }
}

struct Playing {
    _stop: std::sync::mpsc::Sender<()>,
}

impl Playing {
    fn start(tone: Tone) -> Option<Self> {
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let spawned = std::thread::Builder::new()
            .name("call-tone".into())
            .spawn(move || {
                let mut retry = RETRY;
                loop {
                    let device = match crate::audio::open_output(None) {
                        Ok(device) => device,
                        Err(error) => {
                            log::debug!("call tone not played: {error}");
                            return;
                        }
                    };
                    let player = rodio::Player::connect_new(device.mixer());
                    player.append(
                        SamplesBuffer::new(
                            NonZero::<u16>::MIN,
                            NonZero::new(RATE).expect("48 kHz is not zero"),
                            cycle(tone),
                        )
                        .repeat_infinite(),
                    );
                    if !wait_for_stop(&stopped, || device.failed(), WATCH) {
                        drop(player);
                        drop(device);
                        if !matches!(
                            stopped.recv_timeout(retry),
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                        ) {
                            return;
                        }
                        retry = (retry * 2).min(RETRY_LONGEST);
                        continue;
                    }
                    const STEPS: u32 = 6;
                    for step in (0..STEPS).rev() {
                        player.set_volume(step as f32 / STEPS as f32);
                        std::thread::sleep(FADE_OUT / STEPS);
                    }
                    player.stop();
                    return;
                }
            });
        match spawned {
            Ok(_) => Some(Self { _stop: stop }),
            Err(error) => {
                log::debug!("no thread for a call tone: {error}");
                None
            }
        }
    }
}

fn wait_for_stop(
    stopped: &std::sync::mpsc::Receiver<()>,
    failed: impl Fn() -> bool,
    every: Duration,
) -> bool {
    use std::sync::mpsc::RecvTimeoutError;
    loop {
        match stopped.recv_timeout(every) {
            Err(RecvTimeoutError::Timeout) if failed() => return false,
            Err(RecvTimeoutError::Timeout) => {}
            Ok(()) | Err(RecvTimeoutError::Disconnected) => return true,
        }
    }
}

pub fn cycle(tone: Tone) -> Vec<f32> {
    match tone {
        Tone::Ringback => ringback(),
        Tone::Ringtone => ringtone(),
    }
}

fn ringback() -> Vec<f32> {
    let rate = RATE as f32;
    let on = (RINGBACK_ON * rate) as usize;
    let total = ((RINGBACK_ON + RINGBACK_OFF) * rate) as usize;
    (0..total)
        .map(|index| {
            if index >= on {
                return 0.0;
            }
            let t = index as f32 / rate;
            let envelope = edge(t, RINGBACK_ON);
            RINGBACK_LEVEL * envelope * (TAU * RINGBACK_HZ * t).sin()
        })
        .collect()
}

fn ringtone() -> Vec<f32> {
    let rate = RATE as f32;
    let total = (RINGTONE_CYCLE.as_secs_f32() * rate) as usize;
    let mut samples = vec![0.0f32; total];
    for (start, frequency) in RINGTONE_NOTES {
        let first = (start * rate) as usize;
        let length = (NOTE_LENGTH * rate) as usize;
        for (offset, sample) in samples[first..(first + length).min(total)]
            .iter_mut()
            .enumerate()
        {
            let t = offset as f32 / rate;
            let attack = (t / 0.008).min(1.0);
            let decay = (-t / 0.18).exp();
            let envelope = attack * decay * edge(t, NOTE_LENGTH);
            let phase = TAU * frequency * t;
            let bell = phase.sin() + 0.25 * (2.0 * phase).sin() + 0.08 * (3.0 * phase).sin();
            *sample += RINGTONE_LEVEL * envelope * bell / 1.33;
        }
    }
    samples
}

fn edge(t: f32, length: f32) -> f32 {
    let ramp = |x: f32| 0.5 - 0.5 * (std::f32::consts::PI * (x / EDGE).clamp(0.0, 1.0)).cos();
    ramp(t) * ramp(length - t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ringback_is_one_second_of_425_hz_in_five() {
        let samples = cycle(Tone::Ringback);
        assert_eq!(samples.len(), 5 * RATE as usize);
        let sounding = samples.iter().rposition(|s| s.abs() > 1e-4).unwrap();
        assert!(sounding < RATE as usize, "silent after the first second");
        let middle = &samples[RATE as usize / 4..RATE as usize * 3 / 4];
        let crossings = middle
            .windows(2)
            .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0)
            .count();
        assert!(
            (211..=214).contains(&crossings),
            "{crossings} in half a second"
        );
    }

    #[test]
    fn the_tones_start_and_end_in_silence_and_never_clip() {
        for tone in [Tone::Ringback, Tone::Ringtone] {
            let samples = cycle(tone);
            assert!(samples[0].abs() < 1e-3, "{tone:?} starts silent");
            assert!(
                samples[samples.len() - 1].abs() < 1e-3,
                "{tone:?} ends silent"
            );
            assert!(samples.iter().all(|s| s.abs() < 0.5), "{tone:?} stays soft");
            let jump = samples
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .fold(0.0f32, f32::max);
            assert!(jump < 0.05, "{tone:?} jumps by {jump}");
        }
        assert_eq!(
            cycle(Tone::Ringtone).len() as f32,
            RINGTONE_CYCLE.as_secs_f32() * RATE as f32
        );
    }

    #[test]
    fn a_silent_run_tracks_the_tone_without_playing_it() {
        let mut tones = Tones::new(true);
        assert!(!tones.audible, "tests never open a device");
        tones.set(Some(Tone::Ringback));
        assert_eq!(tones.current(), Some(Tone::Ringback));
        assert!(tones.playing.is_none());
        tones.set(None);
        assert_eq!(tones.current(), None);
    }
}
