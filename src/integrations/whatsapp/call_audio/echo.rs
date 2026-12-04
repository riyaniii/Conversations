use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use sonora::Config;
use sonora::config::{
    AdaptiveDigital, EchoCanceller, GainController2, HighPassFilter, NoiseSuppression,
};

use super::chain::{Chain, ChainSettings};

use super::RATE;

pub const CHUNK: usize = RATE as usize / 100;
const RING_SAMPLES: usize = 48_000;
const BACKLOG_MS: u32 = 250;

#[derive(Clone, Default)]
pub struct FarEnd(Arc<Mutex<Option<Played>>>);

struct Played {
    ring: rtrb::Consumer<f32>,
    rate: Arc<AtomicU32>,
    clock: Option<fastframe_audio::Clock>,
    generation: u64,
}

impl FarEnd {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn tap(&self) -> Tap {
        static GENERATION: AtomicU64 = AtomicU64::new(1);
        let (producer, ring) = rtrb::RingBuffer::new(RING_SAMPLES);
        let rate = Arc::new(AtomicU32::new(0));
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Played {
            ring,
            rate: Arc::clone(&rate),
            clock: None,
            generation: GENERATION.fetch_add(1, Ordering::Relaxed),
        });
        Tap {
            ring: producer,
            rate,
            channels: 1,
        }
    }

    pub(crate) fn played_through(&self, clock: fastframe_audio::Clock) {
        if let Some(played) = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            played.clock = Some(clock);
        }
    }
}

pub(crate) struct Tap {
    ring: rtrb::Producer<f32>,
    rate: Arc<AtomicU32>,
    channels: u16,
}

impl crate::audio::Monitor for Tap {
    fn configure(&mut self, sample_rate: u32, channels: u16) {
        self.channels = channels.max(1);
        self.rate.store(sample_rate, Ordering::Release);
    }

    fn rendered(&mut self, out: &[f32]) {
        let channels = usize::from(self.channels);
        let frames = out.len() / channels;
        let room = self.ring.slots().min(frames);
        if let Ok(chunk) = self.ring.write_chunk_uninit(room) {
            chunk.fill_from_iter(
                out.chunks_exact(channels)
                    .map(|frame| frame.iter().sum::<f32>() / channels as f32),
            );
        }
    }
}

#[derive(Debug)]
struct Downsampler {
    step: f64,
    at: f64,
    last: f32,
}

impl Downsampler {
    fn new(from: u32) -> Self {
        Self {
            step: f64::from(from.max(1)) / f64::from(RATE),
            at: 1.0,
            last: 0.0,
        }
    }

    fn push(&mut self, sample: f32, mut out: impl FnMut(f32)) {
        while self.at < 1.0 {
            out(self.last + (sample - self.last) * self.at as f32);
            self.at += self.step;
        }
        self.at -= 1.0;
        self.last = sample;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stages {
    All,
    #[cfg(test)]
    EchoOnly,
}

pub fn stock_pipeline_config() -> Config {
    Config {
        high_pass_filter: Some(HighPassFilter::default()),
        echo_canceller: Some(EchoCanceller::default()),
        noise_suppression: Some(NoiseSuppression::default()),
        gain_controller2: Some(GainController2 {
            input_volume_controller: false,
            adaptive_digital: Some(AdaptiveDigital {
                max_gain_db: 20.0,
                initial_gain_db: 0.0,
                ..AdaptiveDigital::default()
            }),
            ..GainController2::default()
        }),
        ..Config::default()
    }
}

fn settings(stages: Stages) -> ChainSettings {
    let mut settings = ChainSettings::call();
    if stages != Stages::All {
        settings.noise_suppression = false;
        settings.gain_control = false;
    }
    settings
}

pub(crate) struct Canceller {
    chain: Chain,
    far_end: FarEnd,
    generation: u64,
    down: Downsampler,
    render: [f32; CHUNK],
    filled: usize,
    input: Option<fastframe_audio::Clock>,
    reference: Level,
    capture: Level,
    dump: Option<super::dump::AudioDump>,
    fed: u32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Level {
    energy: f64,
    samples: u64,
}

impl Level {
    fn add(&mut self, samples: &[f32]) {
        self.energy += samples
            .iter()
            .map(|sample| f64::from(*sample) * f64::from(*sample))
            .sum::<f64>();
        self.samples += samples.len() as u64;
    }

    fn take(&mut self) -> String {
        let level = std::mem::take(self);
        if level.samples == 0 {
            return "none".to_owned();
        }
        let mean = level.energy / level.samples as f64;
        if mean <= 0.0 {
            return "silent".to_owned();
        }
        format!("{:.1} dBFS", 10.0 * mean.log10())
    }
}

impl Canceller {
    pub(crate) fn new(
        far_end: FarEnd,
        input: Option<fastframe_audio::Clock>,
        stages: Stages,
    ) -> Self {
        Self {
            chain: Chain::new(&settings(stages)),
            far_end,
            generation: 0,
            down: Downsampler::new(RATE),
            render: [0.0; CHUNK],
            filled: 0,
            input,
            reference: Level::default(),
            capture: Level::default(),
            dump: match stages {
                Stages::All => super::dump::AudioDump::from_environment(),
                #[cfg(test)]
                Stages::EchoOnly => None,
            },
            fed: 0,
        }
    }

    pub(crate) fn process(&mut self, chunk: &mut [f32; CHUNK]) {
        let delay_ms = self.listen();
        self.capture.add(chunk);
        if let Some(dump) = &mut self.dump {
            dump.microphone(chunk, self.fed, delay_ms);
        }
        self.fed = 0;
        self.chain.capture(chunk, Some(delay_ms));
        if let Some(dump) = &mut self.dump {
            dump.output(chunk);
        }
    }

    fn listen(&mut self) -> i32 {
        let input_ms = self
            .input
            .as_ref()
            .map_or(0, |clock| clock.latency().as_millis());
        let far_end = self.far_end.clone();
        let mut current = far_end.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(played) = current.as_mut() else {
            return i32::try_from(input_ms).unwrap_or(i32::MAX);
        };
        let output_ms = played
            .clock
            .as_ref()
            .map_or(0, |clock| clock.latency().as_millis());
        let delay = i32::try_from(input_ms + output_ms).unwrap_or(i32::MAX);
        let rate = played.rate.load(Ordering::Acquire);
        let waiting = played.ring.slots();
        let stale = waiting > (rate * BACKLOG_MS / 1000) as usize;
        if played.generation != self.generation || rate == 0 || stale {
            if played.generation != self.generation || stale {
                log::debug!("[CALL] echo canceller follows the speaker afresh");
            }
            self.generation = played.generation;
            self.down = Downsampler::new(rate);
            self.filled = 0;
            if let Ok(skipped) = played.ring.read_chunk(waiting) {
                skipped.commit_all();
            }
            return delay;
        }
        let Ok(read) = played.ring.read_chunk(waiting) else {
            return delay;
        };
        let (first, second) = read.as_slices();
        let Self {
            chain,
            down,
            render,
            filled,
            reference,
            dump,
            fed,
            ..
        } = self;
        for &sample in first.iter().chain(second) {
            down.push(sample, |at_rate| {
                render[*filled] = at_rate;
                *filled += 1;
                if *filled == CHUNK {
                    *filled = 0;
                    reference.add(&render[..]);
                    *fed += 1;
                    if let Some(dump) = dump.as_mut() {
                        dump.reference(&render[..]);
                    }
                    chain.render(&render[..]);
                }
            });
        }
        read.commit_all();
        delay
    }

    pub(crate) fn report(&mut self) -> String {
        let (erle, erl, delay) = self.chain.metrics();
        format!(
            "echo reduced {erle:.1} dB, echo return loss {erl:.1} dB, delay {delay} ms, speaker stream {}, reference {}, microphone {}",
            if self.generation == 0 {
                "none yet".to_owned()
            } else {
                self.generation.to_string()
            },
            self.reference.take(),
            self.capture.take(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Monitor;

    struct Noise(u64);

    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
        }
    }

    fn speech(seconds: f32, seed: u64, pitch: f32) -> Vec<f32> {
        let count = (seconds * RATE as f32) as usize;
        let mut noise = Noise(seed);
        let (mut y1, mut y2) = (0.0_f32, 0.0_f32);
        let mut phase = 0.0_f32;
        (0..count)
            .map(|index| {
                let t = index as f32 / RATE as f32;
                let formant = 1_000.0 + 500.0 * (2.0 * std::f32::consts::PI * 0.7 * t).sin();
                let r = 0.97_f32;
                let theta = 2.0 * std::f32::consts::PI * formant / RATE as f32;
                let y = noise.next() * 0.3 + 2.0 * r * theta.cos() * y1 - r * r * y2;
                y2 = y1;
                y1 = y;
                let f0 = pitch * (1.0 + 0.08 * (2.0 * std::f32::consts::PI * 1.3 * t).sin());
                phase = (phase + f0 / RATE as f32).fract();
                let buzz: f32 = (1..=12)
                    .map(|h| (2.0 * std::f32::consts::PI * h as f32 * phase).sin() / h as f32)
                    .sum();
                let syllable = (std::f32::consts::PI * 4.5 * t).sin().abs();
                let word = if (t * 0.8).fract() < 0.75 { 1.0 } else { 0.0 };
                (y * 0.02 + buzz * 0.08) * syllable * word
            })
            .collect()
    }

    fn room(far: &[f32], delay: usize) -> Vec<f32> {
        let taps = [(0, 0.5_f32), (48, 0.2), (112, -0.12), (300, 0.05)];
        (0..far.len())
            .map(|index| {
                taps.iter()
                    .filter_map(|(at, gain)| {
                        index.checked_sub(delay + at).map(|from| far[from] * gain)
                    })
                    .sum()
            })
            .collect()
    }

    fn energy(samples: &[f32]) -> f64 {
        samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum()
    }

    fn db(ratio: f64) -> f64 {
        10.0 * ratio.log10()
    }

    fn run(far: &[f32], mic: &[f32], stages: Stages) -> Vec<f32> {
        run_at(48_000, far, mic, stages)
    }

    fn run_at(rate: u32, far: &[f32], mic: &[f32], stages: Stages) -> Vec<f32> {
        let far_end = FarEnd::new();
        let mut tap = far_end.tap();
        tap.configure(rate, 2);
        let speaker = super::super::Layout { rate, channels: 2 };
        let mut canceller = Canceller::new(far_end.clone(), None, stages);
        let mut out = Vec::with_capacity(mic.len());
        for (far, mic) in far
            .as_chunks::<CHUNK>()
            .0
            .iter()
            .zip(mic.as_chunks::<CHUNK>().0)
        {
            let frame: Vec<i16> = far
                .iter()
                .map(|s| (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)
                .collect();
            tap.rendered(&speaker.convert(&frame));
            let mut chunk = *mic;
            canceller.process(&mut chunk);
            out.extend_from_slice(&chunk);
        }
        out
    }

    fn erle(stages: Stages, delay_ms: usize) -> f64 {
        erle_at(48_000, stages, delay_ms)
    }

    fn erle_at(rate: u32, stages: Stages, delay_ms: usize) -> f64 {
        let seconds = 12.0;
        let far = speech(seconds, 7, 120.0);
        let mut noise = Noise(99);
        let mic: Vec<f32> = room(&far, delay_ms * RATE as usize / 1000)
            .into_iter()
            .map(|s| s + noise.next() * 0.000_3)
            .collect();
        let out = run_at(rate, &far, &mic, stages);
        let tail = out.len() - 4 * RATE as usize;
        db(energy(&mic[tail..]) / energy(&out[tail..]))
    }

    #[test]
    fn the_far_end_heard_through_the_speaker_is_taken_out() {
        let erle = erle(Stages::EchoOnly, 60);
        println!("echo only, 60 ms: ERLE {erle:.1} dB");
        assert!(erle > 20.0, "the echo is reduced by {erle:.1} dB");
    }

    #[test]
    fn the_whole_pipeline_takes_the_echo_out_too() {
        let erle = erle(Stages::All, 60);
        println!("all stages, 60 ms: ERLE {erle:.1} dB");
        assert!(erle > 20.0, "the echo is reduced by {erle:.1} dB");
    }

    #[test]
    fn a_longer_device_path_is_found_by_the_canceller() {
        let erle = erle(Stages::EchoOnly, 180);
        println!("echo only, 180 ms: ERLE {erle:.1} dB");
        assert!(erle > 20.0, "the echo is reduced by {erle:.1} dB");
    }

    #[test]
    fn a_speaker_at_another_rate_is_followed_too() {
        let erle = erle_at(44_100, Stages::EchoOnly, 60);
        println!("echo only, 44.1 kHz speaker: ERLE {erle:.1} dB");
        assert!(erle > 20.0, "the echo is reduced by {erle:.1} dB");
    }

    #[test]
    fn a_microphone_heard_a_second_late_cannot_be_cancelled() {
        let far = speech(12.0, 7, 120.0);
        let mic = room(&far, RATE as usize + 960);
        let out = run(&far, &mic, Stages::EchoOnly);
        let tail = out.len() - 4 * RATE as usize;
        let erle = db(energy(&mic[tail..]) / energy(&out[tail..]));
        println!("microphone a second late: ERLE {erle:.1} dB");
        assert!(
            erle < 6.0,
            "a second late, the echo still came down {erle:.1} dB"
        );
    }

    #[test]
    fn two_speaker_streams_at_the_start_of_a_call_are_followed() {
        let far_end = FarEnd::new();
        let mut first = far_end.tap();
        first.configure(48_000, 2);
        let mut canceller = Canceller::new(far_end.clone(), None, Stages::EchoOnly);
        let mut chunk = [0.0_f32; CHUNK];
        for _ in 0..10 {
            first.rendered(&[0.0; 960]);
            canceller.process(&mut chunk);
        }
        let mut second = far_end.tap();
        second.configure(48_000, 2);
        drop(first);
        let far = speech(12.0, 7, 120.0);
        let mic = room(&far, 960);
        let speaker = super::super::Layout {
            rate: 48_000,
            channels: 2,
        };
        let mut out = Vec::with_capacity(mic.len());
        for (far, mic) in far
            .as_chunks::<CHUNK>()
            .0
            .iter()
            .zip(mic.as_chunks::<CHUNK>().0)
        {
            let frame: Vec<i16> = far
                .iter()
                .map(|s| (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)
                .collect();
            second.rendered(&speaker.convert(&frame));
            chunk = *mic;
            canceller.process(&mut chunk);
            out.extend_from_slice(&chunk);
        }
        let report = canceller.report();
        println!("{report}");
        assert!(
            report.contains("reference -"),
            "the reference has a level: {report}"
        );
        let tail = out.len() - 4 * RATE as usize;
        let erle = db(energy(&mic[tail..]) / energy(&out[tail..]));
        println!("second speaker stream: ERLE {erle:.1} dB");
        assert!(erle > 20.0, "the echo is reduced by {erle:.1} dB");
    }

    #[test]
    fn a_dump_replays_to_exactly_what_the_call_sent() {
        let folder = tempfile::tempdir().expect("a folder");
        let far = speech(6.0, 7, 120.0);
        let mic = room(&far, 960);
        let far_end = FarEnd::new();
        let mut tap = far_end.tap();
        tap.configure(44_100, 2);
        let speaker = super::super::Layout {
            rate: 44_100,
            channels: 2,
        };
        let mut canceller = Canceller::new(far_end.clone(), None, Stages::All);
        canceller.dump =
            Some(super::super::dump::AudioDump::create(folder.path()).expect("a dump"));
        for (index, (far, mic)) in far
            .as_chunks::<CHUNK>()
            .0
            .iter()
            .zip(mic.as_chunks::<CHUNK>().0)
            .enumerate()
        {
            if index % 3 != 1 {
                let frame: Vec<i16> = far
                    .iter()
                    .map(|s| (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)
                    .collect();
                tap.rendered(&speaker.convert(&frame));
            }
            let mut chunk = *mic;
            canceller.process(&mut chunk);
        }
        drop(canceller);
        let reference = std::fs::read_dir(folder.path())
            .expect("listed")
            .map(|entry| entry.expect("an entry").path())
            .find(|path| path.to_string_lossy().ends_with("reference.wav"))
            .expect("a reference file");
        let [reference, microphone, output, order] =
            super::super::dump::siblings(&reference).expect("its files");
        let read = |path| super::super::dump::read_wav(path).expect("a WAV file").1;
        let (reference, microphone, output) = (read(&reference), read(&microphone), read(&output));
        assert_eq!(microphone.len(), output.len());
        assert_eq!(
            microphone[..CHUNK],
            mic[..CHUNK],
            "the microphone as it came in"
        );
        let order = std::fs::read_to_string(order).expect("the order");
        let mut replay = Chain::new(&ChainSettings::call());
        let mut fed = 0;
        let mut replayed = Vec::new();
        for (index, line) in order.lines().skip(1).enumerate() {
            let (count, hint) = line.split_once(',').expect("two fields");
            for _ in 0..count.parse::<usize>().expect("a count") {
                let chunk = &reference[fed * CHUNK..(fed + 1) * CHUNK];
                replay.render(chunk);
                fed += 1;
            }
            let mut chunk = microphone[index * CHUNK..(index + 1) * CHUNK].to_vec();
            replay.capture(&mut chunk, Some(hint.parse().expect("a hint")));
            replayed.extend_from_slice(&chunk);
        }
        assert_eq!(
            fed * CHUNK,
            reference.len(),
            "every reference chunk is replayed"
        );
        assert!(fed > 0);
        assert_eq!(
            replayed, output,
            "the replay is the call's output, sample for sample"
        );
    }

    #[test]
    fn a_recorded_room_echo_is_taken_out() {
        let Some(path) = std::env::var_os("CONVERSATIONS_ECHO_RECORDING") else {
            println!("CONVERSATIONS_ECHO_RECORDING is not set; nothing to replay");
            return;
        };
        let seconds =
            std::env::var("CONVERSATIONS_ECHO_RECORDING_SECONDS").unwrap_or_else(|_| "0-25".to_owned());
        let (from, to) = seconds
            .split_once('-')
            .map(|(a, b)| {
                (
                    a.parse::<usize>().expect("a second"),
                    b.parse::<usize>().expect("a second"),
                )
            })
            .expect("<from>-<to>");
        let [reference, microphone, _, order] =
            super::super::dump::siblings(std::path::Path::new(&path)).expect("a dump's files");
        let read = |path| super::super::dump::read_wav(path).expect("a WAV file").1;
        let (reference, microphone) = (read(&reference), read(&microphone));
        let order: Vec<(usize, i32)> = std::fs::read_to_string(order)
            .expect("the order")
            .lines()
            .skip(1)
            .map(|line| {
                let (count, hint) = line.split_once(',').expect("two fields");
                (
                    count.parse().expect("a count"),
                    hint.parse().expect("a hint"),
                )
            })
            .collect();
        let second = RATE as usize;
        let chunks = order
            .len()
            .min(microphone.len() / CHUNK)
            .min(to * second / CHUNK);
        let near = speech((chunks * CHUNK) as f32 / RATE as f32, 31, 210.0);
        let near_level = (energy(&near) / near.len() as f64).sqrt();
        let near: Vec<f32> = near
            .iter()
            .enumerate()
            .map(|(index, s)| {
                let at = index / second;
                if at >= from && (at - from) % 4 < 2 {
                    s * (10f64.powf(-45.0 / 20.0) / near_level) as f32
                } else {
                    0.0
                }
            })
            .collect();
        let replay = |with_near: bool| {
            let mut settings = ChainSettings::call();
            settings.gain_control = false;
            let mut chain = Chain::new(&settings);
            let mut fed = 0;
            let mut out = Vec::with_capacity(chunks * CHUNK);
            for (index, (count, hint)) in order.iter().take(chunks).enumerate() {
                for _ in 0..*count {
                    if let Some(chunk) = reference.get(fed * CHUNK..(fed + 1) * CHUNK) {
                        chain.render(chunk);
                    }
                    fed += 1;
                }
                let span = index * CHUNK..(index + 1) * CHUNK;
                let mut chunk: Vec<f32> = microphone[span.clone()].to_vec();
                if with_near {
                    for (sample, n) in chunk.iter_mut().zip(&near[span]) {
                        *sample += n;
                    }
                }
                chain.capture(&mut chunk, Some(*hint));
                out.extend_from_slice(&chunk);
            }
            out
        };
        let out = replay(false);
        let with = replay(true);
        let mut fed_before = vec![0_usize; chunks + 1];
        for (index, (count, _)) in order.iter().take(chunks).enumerate() {
            fed_before[index + 1] = fed_before[index] + count;
        }
        let mut reductions = Vec::new();
        for at in from..chunks * CHUNK / second {
            let (first, last) = (fed_before[at * 100], fed_before[(at + 1) * 100]);
            let heard = &reference[first * CHUNK..(last * CHUNK).min(reference.len())];
            if heard.is_empty() || db(energy(heard) / heard.len() as f64) <= -32.0 {
                continue;
            }
            let span = at * second..(at + 1) * second;
            reductions.push(db(energy(&microphone[span.clone()]) / energy(&out[span])));
        }
        assert!(
            !reductions.is_empty(),
            "the recording has far-end speech to score"
        );
        let mut sorted = reductions.clone();
        sorted.sort_by(f64::total_cmp);
        let mean = reductions.iter().sum::<f64>() / reductions.len() as f64;
        let median = sorted[sorted.len() / 2];
        let passed: Vec<f32> = with.iter().zip(&out).map(|(w, o)| w - o).collect();
        let kept = db(energy(&passed) / energy(&near[..passed.len()]));
        println!(
            "recorded room: {} far-end seconds, output below the microphone by {mean:.1} dB on average, {median:.1} dB at the median; a voice mixed in kept at {kept:+.1} dB",
            reductions.len()
        );
        assert!(
            mean >= 22.0,
            "the echo came down only {mean:.1} dB on average"
        );
        assert!(
            median >= 25.0,
            "the echo came down only {median:.1} dB at the median"
        );
        assert!(kept > -6.0, "our voice came out {kept:.1} dB quieter");
    }

    #[test]
    fn the_report_gives_levels_and_starts_afresh() {
        let mut canceller = Canceller::new(FarEnd::new(), None, Stages::EchoOnly);
        let mut chunk = [0.5_f32; CHUNK];
        canceller.process(&mut chunk);
        let report = canceller.report();
        assert!(report.contains("speaker stream none yet"), "{report}");
        assert!(report.contains("reference none"), "{report}");
        assert!(report.contains("microphone -6.0 dBFS"), "{report}");
        assert!(canceller.report().contains("microphone none"));
    }

    #[test]
    fn our_own_voice_is_left_alone() {
        let seconds = 14.0;
        let split = 8 * RATE as usize;
        let mut far = speech(seconds, 7, 120.0);
        far[split..].fill(0.0);
        let near: Vec<f32> = speech(seconds, 31, 210.0)
            .into_iter()
            .enumerate()
            .map(|(index, s)| if index < split { 0.0 } else { s })
            .collect();
        let echo = room(&far, 960);
        let mic: Vec<f32> = echo.iter().zip(&near).map(|(e, n)| e + n).collect();
        for stages in [Stages::EchoOnly, Stages::All] {
            let out = run(&far, &mic, stages);
            let from = split + RATE as usize / 2;
            let kept = db(energy(&out[from..]) / energy(&near[from..]));
            println!("{stages:?}: near end kept at {kept:+.1} dB");
            assert!(
                kept > -3.0,
                "{stages:?}: our voice came out {kept:.1} dB quieter"
            );
        }
    }

    fn low_pass(signal: &[f32], cutoff: f32) -> Vec<f32> {
        let w = 2.0 * std::f32::consts::PI * cutoff / RATE as f32;
        let alpha = w.sin() / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let b0 = (1.0 - w.cos()) / 2.0 / a0;
        let b1 = (1.0 - w.cos()) / a0;
        let a1 = -2.0 * w.cos() / a0;
        let a2 = (1.0 - alpha) / a0;
        let mut out = signal.to_vec();
        for _ in 0..2 {
            let (mut x1, mut x2, mut y1, mut y2) = (0.0_f32, 0.0, 0.0, 0.0);
            for sample in &mut out {
                let x = *sample;
                let y = b0 * x + b1 * x1 + b0 * x2 - a1 * y1 - a2 * y2;
                (x2, x1, y2, y1) = (x1, x, y1, y);
                *sample = y;
            }
        }
        out
    }

    fn strength(signal: &[f32], frequency: f32) -> f64 {
        let (i, q) =
            signal
                .iter()
                .enumerate()
                .fold((0.0_f64, 0.0_f64), |(i, q), (index, sample)| {
                    let phase = 2.0 * std::f64::consts::PI * f64::from(frequency) * index as f64
                        / f64::from(RATE);
                    let sample = f64::from(*sample);
                    (i + sample * phase.cos(), q + sample * phase.sin())
                });
        (i * i + q * q).sqrt()
    }

    #[test]
    fn our_voice_survives_while_the_peer_talks_too() {
        let seconds = 16.0;
        let split = 8 * RATE as usize;
        let far = low_pass(&speech(seconds, 7, 120.0), 1_200.0);
        let tones = [2_500.0_f32, 3_100.0, 3_700.0];
        let near: Vec<f32> = (0..far.len())
            .map(|index| {
                if index < split {
                    return 0.0;
                }
                let t = index as f32 / RATE as f32;
                let syllable = (std::f32::consts::PI * 3.0 * t).sin().abs();
                tones
                    .iter()
                    .map(|f| 0.03 * (2.0 * std::f32::consts::PI * f * t).sin())
                    .sum::<f32>()
                    * syllable
            })
            .collect();
        let echo = room(&far, 960);
        let mic: Vec<f32> = echo.iter().zip(&near).map(|(e, n)| e + n).collect();
        let out = run(&far, &mic, Stages::EchoOnly);
        let from = split + RATE as usize;
        let kept = tones
            .iter()
            .map(|f| db((strength(&out[from..], *f) / strength(&near[from..], *f)).powi(2)))
            .fold(f64::INFINITY, f64::min);
        let peer = 1_200.0;
        let echo_left =
            db(energy(&low_pass(&out[from..], peer)) / energy(&low_pass(&echo[from..], peer)));
        println!(
            "double talk: our voice kept at {kept:+.1} dB at worst, the echo under it {echo_left:+.1} dB"
        );
        assert!(kept > -6.0, "our voice came out {kept:.1} dB quieter");
        assert!(
            echo_left < -20.0,
            "the echo under our voice was only {echo_left:.1} dB lower"
        );
    }

    #[test]
    fn with_headphones_there_is_no_echo_and_nothing_is_taken() {
        let seconds = 10.0;
        let far = speech(seconds, 7, 120.0);
        let near = speech(seconds, 31, 210.0);
        let out = run(&far, &near, Stages::EchoOnly);
        let from = 4 * RATE as usize;
        let kept = db(energy(&out[from..]) / energy(&near[from..]));
        println!("headphones: near end kept at {kept:+.1} dB");
        assert!(kept > -3.0, "our voice came out {kept:.1} dB quieter");
    }

    #[test]
    fn the_speaker_reference_comes_back_at_the_engine_rate_exactly() {
        let mut down = Downsampler::new(48_000);
        let frame: Vec<i16> = (0..960).map(|i| ((i * 37) % 2000) as i16 - 1000).collect();
        let speaker = super::super::Layout {
            rate: 48_000,
            channels: 1,
        };
        let played = speaker.convert(&frame);
        let mut back = Vec::new();
        for sample in played {
            down.push(sample, |s| back.push(s));
        }
        assert_eq!(back.len(), 960);
        for (got, want) in back.iter().zip(&frame) {
            assert!((got - f32::from(*want) / f32::from(i16::MAX)).abs() < 1e-6);
        }
    }

    #[test]
    fn any_device_rate_comes_back_at_the_engine_rate() {
        for rate in [44_100_u32, 48_000, 96_000, 22_050, 16_000] {
            let mut down = Downsampler::new(rate);
            let mut count = 0_usize;
            for _ in 0..rate * 10 {
                down.push(0.25, |_| count += 1);
            }
            let want = RATE as usize * 10;
            assert!(
                count.abs_diff(want) <= 1,
                "{rate} Hz gave {count} samples for {want}"
            );
        }
    }

    #[test]
    fn the_tap_mixes_the_speaker_to_one_channel_and_never_blocks() {
        let far_end = FarEnd::new();
        let mut tap = far_end.tap();
        tap.configure(48_000, 2);
        tap.rendered(&[0.5, 0.1, -0.2, -0.4]);
        {
            let mut current = far_end.0.lock().expect("unpoisoned");
            let played = current.as_mut().expect("a stream");
            assert_eq!(played.rate.load(Ordering::Acquire), 48_000);
            assert_eq!(played.ring.pop(), Ok(0.3));
            assert!((played.ring.pop().expect("a second frame") + 0.3).abs() < 1e-6);
        }
        let block = vec![0.1_f32; 2 * 4_800];
        for _ in 0..20 {
            tap.rendered(&block);
        }
        let current = far_end.0.lock().expect("unpoisoned");
        assert_eq!(
            current.as_ref().expect("a stream").ring.slots(),
            RING_SAMPLES
        );
    }

    #[test]
    fn a_new_speaker_stream_replaces_the_old_one_and_its_backlog_is_dropped() {
        let far_end = FarEnd::new();
        let mut old = far_end.tap();
        old.configure(48_000, 2);
        let mut canceller = Canceller::new(far_end.clone(), None, Stages::EchoOnly);
        let mut chunk = [0.0_f32; CHUNK];
        canceller.process(&mut chunk);
        let first = canceller.generation;
        assert_ne!(first, 0, "the canceller follows the open stream");
        let mut new = far_end.tap();
        new.configure(44_100, 1);
        new.rendered(&vec![0.2_f32; 44_100]);
        canceller.process(&mut chunk);
        assert_ne!(canceller.generation, first, "it follows the new stream");
        let current = far_end.0.lock().expect("unpoisoned");
        assert_eq!(
            current.as_ref().expect("a stream").ring.slots(),
            0,
            "the second of sound from before it looked was dropped"
        );
        drop(old);
    }

    #[test]
    fn chunks_stay_the_engine_rate_and_size() {
        assert_eq!(CHUNK, 160);
        assert_eq!(super::super::FRAME_SAMPLES % CHUNK, 0);
    }
}
