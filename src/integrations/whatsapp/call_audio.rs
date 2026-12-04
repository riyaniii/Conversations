use std::num::NonZero;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use rodio::buffer::SamplesBuffer;

pub mod chain;
pub mod dump;
pub mod echo;

pub use echo::FarEnd;

pub const RATE: u32 = 16_000;
pub const FRAME_SAMPLES: usize = 960;
const BLOCK_MS: usize = 20;
pub const SPEAKER_QUEUE: usize = 5;
const STALLED: Duration = Duration::from_millis(500);
const STARTUP: Duration = Duration::from_millis(2_000);
const RELINK_GRACE: Duration = Duration::from_millis(3_000);
const UNPLAYED_RESTARTS_BEFORE_DEFAULT: usize = 3;
const RETRY: Duration = Duration::from_millis(500);
const BACKOFF: Duration = Duration::from_millis(5);
const MIC_SILENT: Duration = Duration::from_secs(1);
const ECHO_REPORT: Duration = Duration::from_secs(10);

fn mono(interleaved: &[f32], channels: u16) -> Vec<f32> {
    let channels = usize::from(channels.max(1));
    if channels == 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect()
}

pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() || from == 0 || to == 0 {
        return input.to_vec();
    }
    let step = f64::from(from) / f64::from(to);
    let out_len = ((input.len() as f64) / step).floor() as usize;
    (0..out_len)
        .map(|index| {
            let at = index as f64 * step;
            let first = at as usize;
            let fraction = (at - first as f64) as f32;
            let a = input[first];
            let b = input.get(first + 1).copied().unwrap_or(a);
            a + (b - a) * fraction
        })
        .collect()
}

struct Converter {
    layout: Layout,
    pending: Vec<f32>,
    canceller: Option<echo::Canceller>,
    raw: Vec<f32>,
}

impl Converter {
    fn new(channels: u16, rate: u32) -> Self {
        Self {
            layout: Layout { rate, channels },
            pending: Vec::new(),
            canceller: None,
            raw: Vec::with_capacity(2 * echo::CHUNK),
        }
    }

    fn cancelling(mut self, canceller: echo::Canceller) -> Self {
        self.canceller = Some(canceller);
        self
    }

    fn block(&self) -> usize {
        let per_channel = (self.layout.rate as usize / (1000 / BLOCK_MS)).max(1);
        per_channel * usize::from(self.layout.channels.max(1))
    }

    fn push(&mut self, interleaved: &[f32], out: &mut Vec<Vec<i16>>) {
        let mono = mono(interleaved, self.layout.channels);
        let at_rate = resample(&mono, self.layout.rate, RATE);
        match &mut self.canceller {
            Some(canceller) => {
                self.raw.extend_from_slice(&at_rate);
                let (whole, left) = self.raw.as_chunks_mut::<{ echo::CHUNK }>();
                let left = left.len();
                for chunk in whole {
                    canceller.process(chunk);
                    self.pending.extend_from_slice(chunk);
                }
                let done = self.raw.len() - left;
                self.raw.drain(..done);
            }
            None => self.pending.extend_from_slice(&at_rate),
        }
        while self.pending.len() >= FRAME_SAMPLES {
            out.push(
                self.pending
                    .drain(..FRAME_SAMPLES)
                    .map(|sample| (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)
                    .collect(),
            );
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    rate: u32,
    channels: u16,
}

impl Layout {
    fn convert(&self, frame: &[i16]) -> Vec<f32> {
        let mono: Vec<f32> = frame
            .iter()
            .map(|sample| f32::from(*sample) / f32::from(i16::MAX))
            .collect();
        let at_rate = resample(&mono, RATE, self.rate);
        if self.channels <= 1 {
            return at_rate;
        }
        let channels = usize::from(self.channels);
        let mut out = Vec::with_capacity(at_rate.len() * channels);
        for sample in at_rate {
            out.extend(std::iter::repeat_n(sample, channels));
        }
        out
    }
}

pub fn microphones() -> Vec<(String, String)> {
    match crate::audio::microphones() {
        Ok(inputs) => dedupe(
            inputs
                .into_iter()
                .map(|(id, name)| {
                    let label = if name.is_empty() {
                        "Microphone".to_owned()
                    } else {
                        name
                    };
                    (id, label)
                })
                .collect(),
        ),
        Err(error) => {
            log::warn!("[CALL] the input device list could not be read: {error}");
            Vec::new()
        }
    }
}

pub fn speakers() -> Vec<(String, String)> {
    match fastframe_audio::output_devices() {
        Ok(devices) => dedupe(
            devices
                .into_iter()
                .map(|device| {
                    let label = if device.name.is_empty() {
                        "Speaker".to_owned()
                    } else {
                        device.name
                    };
                    (device.id.as_str().to_owned(), label)
                })
                .collect(),
        ),
        Err(error) => {
            log::warn!("[CALL] the output device list could not be read: {error}");
            Vec::new()
        }
    }
}

fn dedupe(mut found: Vec<(String, String)>) -> Vec<(String, String)> {
    found.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    found.dedup_by(|a, b| a.0 == b.0);
    found
}

pub fn unavailable(microphone: Option<&str>, speaker: Option<&str>) -> Option<&'static str> {
    if !input_available(microphone) {
        return Some("microphone");
    }
    if !output_available(speaker) {
        return Some("speaker");
    }
    None
}

fn input_available(selected: Option<&str>) -> bool {
    let listed: Option<Vec<String>> = crate::audio::microphones()
        .ok()
        .map(|inputs| inputs.into_iter().map(|(id, _)| id).collect());
    let any = listed.as_ref().is_some_and(|ids| !ids.is_empty());
    chosen_available(selected, listed.as_deref(), || any)
}

fn output_available(selected: Option<&str>) -> bool {
    let listed: Option<Vec<String>> = fastframe_audio::output_devices().ok().map(|devices| {
        devices
            .into_iter()
            .map(|device| device.id.as_str().to_owned())
            .collect()
    });
    let any = listed.as_ref().is_some_and(|ids| !ids.is_empty());
    chosen_available(selected, listed.as_deref(), || any)
}

fn chosen_available(
    selected: Option<&str>,
    listed: Option<&[String]>,
    default_ok: impl FnOnce() -> bool,
) -> bool {
    match selected {
        Some(name) => match listed {
            Some(names) => names.iter().any(|known| known == name),
            None => true,
        },
        None => default_ok(),
    }
}

enum Mic {
    Real(Box<crate::audio::Microphone>),
    #[cfg(test)]
    Fake(fake::Microphone),
}

impl Mic {
    fn channels(&self) -> u16 {
        match self {
            Mic::Real(microphone) => microphone.channels(),
            #[cfg(test)]
            Mic::Fake(microphone) => microphone.channels,
        }
    }

    fn rate(&self) -> u32 {
        match self {
            Mic::Real(microphone) => microphone.rate(),
            #[cfg(test)]
            Mic::Fake(microphone) => microphone.rate,
        }
    }

    fn clock(&self) -> Option<fastframe_audio::Clock> {
        match self {
            Mic::Real(microphone) => Some(microphone.clock()),
            #[cfg(test)]
            Mic::Fake(_) => None,
        }
    }

    fn failed(&mut self) -> bool {
        match self {
            Mic::Real(microphone) => microphone.failed(),
            #[cfg(test)]
            Mic::Fake(_) => false,
        }
    }

    fn next(&mut self) -> Option<f32> {
        match self {
            Mic::Real(microphone) => {
                let started = Instant::now();
                loop {
                    if let Some(sample) = microphone.next() {
                        return Some(sample);
                    }
                    if microphone.failed() || started.elapsed() >= MIC_SILENT {
                        return None;
                    }
                    std::thread::sleep(BACKOFF);
                }
            }
            #[cfg(test)]
            Mic::Fake(microphone) => microphone.next(),
        }
    }
}

fn open_microphone(device: Option<&str>) -> Result<Mic, String> {
    #[cfg(test)]
    if let Some(microphone) = fake::open_microphone(device) {
        return Ok(Mic::Fake(microphone));
    }
    let target = match device {
        Some(id) => {
            let listed = crate::audio::microphones()
                .map_err(|error| format!("the input devices could not be listed: {error}"))?;
            if !listed.iter().any(|(listed, _)| listed == id) {
                return Err(format!("the microphone {id} is not available"));
            }
            fastframe_audio::Device::Id(fastframe_audio::DeviceId::new(id))
        }
        None => fastframe_audio::Device::Default,
    };
    crate::audio::Microphone::open(target, "call microphone", true)
        .map(|microphone| Mic::Real(Box::new(microphone)))
}

enum Sink {
    Real {
        output: Box<crate::audio::MixOutput>,
        player: rodio::Player,
        layout: Layout,
        lost: bool,
    },
    #[cfg(test)]
    Fake(fake::Speaker),
}

fn open_sink(device: Option<&str>, far_end: &FarEnd) -> Result<Sink, String> {
    #[cfg(test)]
    if let Some(speaker) = fake::open_speaker(device) {
        return Ok(Sink::Fake(speaker));
    }
    let target = match device {
        Some(id) => {
            let listed = fastframe_audio::output_devices()
                .map_err(|error| format!("the output devices could not be listed: {error}"))?;
            if !listed.iter().any(|device| device.id.as_str() == id) {
                return Err(format!("the speaker {id} is not available"));
            }
            fastframe_audio::Device::Id(fastframe_audio::DeviceId::new(id))
        }
        None => fastframe_audio::Device::Default,
    };
    let tap: Box<dyn crate::audio::Monitor> = Box::new(far_end.tap());
    let output = crate::audio::MixOutput::open(target, None, true, Some(tap))
        .map_err(|error| format!("the speaker could not be opened: {error}"))?;
    far_end.played_through(output.clock());
    Ok(Sink::real(output))
}

impl Sink {
    fn real(output: crate::audio::MixOutput) -> Self {
        let (rate, channels) = output.format();
        let player = rodio::Player::connect_new(output.mixer());
        Sink::Real {
            output: Box::new(output),
            player,
            layout: Layout { rate, channels },
            lost: false,
        }
    }

    fn layout(&self) -> Layout {
        match self {
            Sink::Real { layout, .. } => *layout,
            #[cfg(test)]
            Sink::Fake(speaker) => speaker.layout(),
        }
    }

    fn append(&self, samples: Vec<f32>) {
        match self {
            Sink::Real { player, layout, .. } => {
                player.append(SamplesBuffer::new(
                    NonZero::new(layout.channels).unwrap_or(NonZero::<u16>::MIN),
                    NonZero::new(layout.rate)
                        .unwrap_or(NonZero::new(48_000).expect("48 kHz is not zero")),
                    samples,
                ));
                player.play();
            }
            #[cfg(test)]
            Sink::Fake(speaker) => speaker.append(samples),
        }
    }

    fn position(&self) -> Duration {
        match self {
            Sink::Real { player, .. } => player.get_pos(),
            #[cfg(test)]
            Sink::Fake(speaker) => speaker.position(),
        }
    }

    fn failed(&mut self) -> bool {
        match self {
            Sink::Real { output, lost, .. } => {
                *lost |= output.maintain("call speaker").lost;
                *lost
            }
            #[cfg(test)]
            Sink::Fake(speaker) => speaker.failed(),
        }
    }

    fn empty(&self) -> bool {
        match self {
            Sink::Real { player, .. } => player.empty(),
            #[cfg(test)]
            Sink::Fake(speaker) => speaker.empty(),
        }
    }
}

pub struct AudioInput {
    swap: Option<async_channel::Sender<Option<String>>>,
    pub fell_back: async_channel::Receiver<()>,
    pub opens: Arc<AtomicUsize>,
}

impl AudioInput {
    pub fn spawn(
        target: Option<String>,
        far_end: &FarEnd,
    ) -> (Self, async_channel::Receiver<Vec<i16>>) {
        let (out, rx) = async_channel::bounded::<Vec<i16>>(4);
        let (swap, swaps) = async_channel::unbounded::<Option<String>>();
        let (fell, fell_back) = async_channel::bounded::<()>(1);
        let opens = Arc::new(AtomicUsize::new(0));
        tokio::spawn(mic_pump(
            out,
            swaps,
            fell,
            target.clone(),
            Arc::clone(&opens),
            far_end.clone(),
        ));
        (
            Self {
                swap: Some(swap),
                fell_back,
                opens,
            },
            rx,
        )
    }

    pub fn bind(&self, target: Option<String>) {
        if let Some(swap) = &self.swap {
            let _ = swap.try_send(target);
        }
    }

    pub fn stop(&mut self) {
        self.swap = None;
    }
}

async fn mic_pump(
    out: async_channel::Sender<Vec<i16>>,
    swaps: async_channel::Receiver<Option<String>>,
    fell: async_channel::Sender<()>,
    initial: Option<String>,
    opens: Arc<AtomicUsize>,
    far_end: FarEnd,
) {
    let mut target = initial;
    loop {
        let reader = match MicReader::start(target.as_deref(), &far_end) {
            Ok(reader) => {
                opens.fetch_add(1, Ordering::Relaxed);
                reader
            }
            Err(error) => {
                log::error!("[CALL] microphone stream failed: {error}");
                if target.is_some() {
                    log::warn!(
                        "[CALL] microphone {target:?} could not be opened; using the default input"
                    );
                    target = None;
                    let _ = fell.try_send(());
                }
                if out.is_closed() {
                    return;
                }
                tokio::time::sleep(RETRY).await;
                continue;
            }
        };
        let mut swapped = false;
        loop {
            tokio::select! {
                frame = reader.frames.recv() => {
                    match frame {
                        Ok(frame) => {
                            if out.send(frame).await.is_err() {
                                return;
                            }
                        }
                        Err(_) => break,
                    }
                }
                requested = swaps.recv() => {
                    match requested {
                        Ok(next) => {
                            log::info!("[CALL] microphone device changed to {next:?}");
                            target = next;
                        }
                        Err(_) => return,
                    }
                    swapped = true;
                    break;
                }
            }
        }
        let delivered = reader.delivered.load(Ordering::Relaxed);
        drop(reader);
        if !delivered && !swapped && target.is_some() {
            log::warn!("[CALL] microphone {target:?} delivered nothing; using the default input");
            target = None;
            let _ = fell.try_send(());
        }
    }
}

struct MicReader {
    stop: Arc<AtomicBool>,
    frames: async_channel::Receiver<Vec<i16>>,
    delivered: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MicReader {
    fn start(device: Option<&str>, far_end: &FarEnd) -> Result<Self, String> {
        let (tx, rx) = async_channel::bounded::<Vec<i16>>(4);
        let stop = Arc::new(AtomicBool::new(false));
        let delivered = Arc::new(AtomicBool::new(false));
        let (ready, opened) = std::sync::mpsc::channel::<Result<(), String>>();
        let name = device.map(str::to_owned);
        let far_end = far_end.clone();
        let drain = rx.clone();
        let thread = {
            let stop = Arc::clone(&stop);
            let delivered = Arc::clone(&delivered);
            std::thread::Builder::new()
                .name("call-microphone".to_owned())
                .spawn(move || {
                    read_microphone(
                        name.as_deref(),
                        &tx,
                        &drain,
                        &stop,
                        &delivered,
                        &ready,
                        far_end,
                    )
                })
                .map_err(|error| format!("the microphone thread could not start: {error}"))?
        };
        match opened.recv() {
            Ok(Ok(())) => Ok(Self {
                stop,
                frames: rx,
                delivered,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(_) => Err("the microphone thread ended before it opened a stream".to_owned()),
        }
    }
}

impl Drop for MicReader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn read_microphone(
    device: Option<&str>,
    tx: &async_channel::Sender<Vec<i16>>,
    drain: &async_channel::Receiver<Vec<i16>>,
    stop: &AtomicBool,
    delivered: &AtomicBool,
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
    far_end: FarEnd,
) {
    let mut microphone = match open_microphone(device) {
        Ok(microphone) => {
            let _ = ready.send(Ok(()));
            microphone
        }
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let canceller = echo::Canceller::new(far_end, microphone.clock(), echo::Stages::All);
    let mut converter =
        Converter::new(microphone.channels(), microphone.rate()).cancelling(canceller);
    let mut block = vec![0.0_f32; converter.block()];
    let mut frames = Vec::new();
    let mut reported = Instant::now();
    let mut replaced = 0_usize;
    let mut replaced_logged = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        if reported.elapsed() >= ECHO_REPORT {
            reported = Instant::now();
            if let Some(canceller) = &mut converter.canceller {
                log::info!("[CALL] echo canceller: {}", canceller.report());
            }
        }
        if microphone.failed() {
            log::warn!("[CALL] the microphone stream keeps failing; reopening it");
            drop(microphone);
            std::thread::sleep(RETRY);
            return;
        }
        for slot in &mut block {
            match microphone.next() {
                Some(sample) => *slot = sample,
                None => return,
            }
        }
        frames.clear();
        converter.push(&block, &mut frames);
        for frame in frames.drain(..) {
            match offer(tx, drain, frame) {
                Offered::Sent => delivered.store(true, Ordering::Relaxed),
                Offered::Replaced => {
                    delivered.store(true, Ordering::Relaxed);
                    replaced += 1;
                }
                Offered::Closed => return,
            }
        }
        if replaced > 0 && replaced_logged.elapsed() >= ECHO_REPORT {
            replaced_logged = Instant::now();
            log::debug!("[CALL] the engine was not reading: {replaced} microphone frames let go");
            replaced = 0;
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Offered {
    Sent,
    Replaced,
    Closed,
}

fn offer(
    tx: &async_channel::Sender<Vec<i16>>,
    drain: &async_channel::Receiver<Vec<i16>>,
    frame: Vec<i16>,
) -> Offered {
    match tx.try_send(frame) {
        Ok(()) => Offered::Sent,
        Err(async_channel::TrySendError::Closed(_)) => Offered::Closed,
        Err(async_channel::TrySendError::Full(frame)) => {
            let _ = drain.try_recv();
            match tx.try_send(frame) {
                Err(async_channel::TrySendError::Closed(_)) => Offered::Closed,
                Ok(()) | Err(async_channel::TrySendError::Full(_)) => Offered::Replaced,
            }
        }
    }
}

pub struct AudioOutput {
    swap: Option<async_channel::Sender<Option<String>>>,
    pub fell_back: async_channel::Receiver<()>,
    pub opens: Arc<AtomicUsize>,
    pub stalls: Arc<AtomicUsize>,
    pub restarts: Arc<AtomicUsize>,
    relink: Arc<Mutex<Option<Instant>>>,
}

impl AudioOutput {
    pub fn spawn(
        target: Option<String>,
        far_end: &FarEnd,
    ) -> (Self, async_channel::Sender<Vec<i16>>) {
        let (tx, rx) = async_channel::bounded::<Vec<i16>>(SPEAKER_QUEUE);
        let (swap, swaps) = async_channel::unbounded::<Option<String>>();
        let (fell, fell_back) = async_channel::bounded::<()>(1);
        let opens = Arc::new(AtomicUsize::new(0));
        let stalls = Arc::new(AtomicUsize::new(0));
        let restarts = Arc::new(AtomicUsize::new(0));
        let relink = Arc::new(Mutex::new(None));
        tokio::spawn(play_pump(
            rx,
            swaps,
            fell,
            target.clone(),
            SpeakerHealth {
                opens: Arc::clone(&opens),
                stalls: Arc::clone(&stalls),
                restarts: Arc::clone(&restarts),
                relink: Arc::clone(&relink),
            },
            far_end.clone(),
        ));
        (
            Self {
                swap: Some(swap),
                fell_back,
                opens,
                stalls,
                restarts,
                relink,
            },
            tx,
        )
    }

    #[cfg(test)]
    pub(crate) fn relink_told(&self) -> bool {
        self.relink
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_some()
    }

    pub fn relink(&self) {
        let mut until = self
            .relink
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *until = Some(Instant::now() + RELINK_GRACE);
    }

    pub fn bind(&self, target: Option<String>) {
        if let Some(swap) = &self.swap {
            let _ = swap.try_send(target);
        }
    }

    pub fn stop(&mut self) {
        self.swap = None;
    }
}

#[derive(Clone)]
struct SpeakerHealth {
    opens: Arc<AtomicUsize>,
    stalls: Arc<AtomicUsize>,
    restarts: Arc<AtomicUsize>,
    relink: Arc<Mutex<Option<Instant>>>,
}

async fn play_pump(
    rx: async_channel::Receiver<Vec<i16>>,
    swaps: async_channel::Receiver<Option<String>>,
    fell: async_channel::Sender<()>,
    initial: Option<String>,
    health: SpeakerHealth,
    far_end: FarEnd,
) {
    let SpeakerHealth {
        opens,
        stalls,
        restarts,
        relink,
    } = health;
    let mut target = initial;
    let mut unplayed = 0_usize;
    loop {
        let writer = match SpkWriter::start(target.as_deref(), Arc::clone(&relink), &far_end) {
            Ok(writer) => {
                opens.fetch_add(1, Ordering::Relaxed);
                writer
            }
            Err(error) => {
                log::error!("[CALL] speaker stream failed: {error}");
                if target.is_some() {
                    log::warn!(
                        "[CALL] speaker {target:?} could not be opened; using the default output"
                    );
                    target = None;
                    let _ = fell.try_send(());
                }
                if rx.is_closed() {
                    return;
                }
                tokio::time::sleep(RETRY).await;
                continue;
            }
        };
        let mut finished = false;
        let mut swapped = false;
        loop {
            tokio::select! {
                frame = rx.recv() => {
                    match frame {
                        Ok(frame) => {
                            if writer.send(frame).await.is_err() {
                                break;
                            }
                        }
                        Err(_) => {
                            finished = true;
                            break;
                        }
                    }
                }
                requested = swaps.recv() => {
                    match requested {
                        Ok(next) => {
                            log::info!("[CALL] speaker device changed to {next:?}");
                            target = next;
                        }
                        Err(_) => finished = true,
                    }
                    swapped = true;
                    break;
                }
            }
        }
        let accepted = writer.accepted.load(Ordering::Relaxed);
        let stalled = writer.stalled.load(Ordering::Relaxed);
        let played = writer.played.load(Ordering::Relaxed);
        drop(writer);
        if finished {
            return;
        }
        if stalled && accepted {
            restarts.fetch_add(1, Ordering::Relaxed);
            if played {
                unplayed = 0;
                stalls.fetch_add(1, Ordering::Relaxed);
            } else {
                unplayed += 1;
                log::warn!(
                    "[CALL] speaker stream was reopened without playing anything ({unplayed} in a row)"
                );
            }
            if unplayed >= UNPLAYED_RESTARTS_BEFORE_DEFAULT && target.is_some() {
                log::warn!(
                    "[CALL] speaker {target:?} has played nothing across {unplayed} streams; using the default output"
                );
                target = None;
                unplayed = 0;
                let _ = fell.try_send(());
            }
            while rx.try_recv().is_ok() {}
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        }
        if played {
            unplayed = 0;
        }
        if !accepted && !swapped && target.is_some() {
            log::warn!("[CALL] speaker {target:?} accepted nothing; using the default output");
            target = None;
            let _ = fell.try_send(());
        }
    }
}

struct SpkWriter {
    stop: Arc<AtomicBool>,
    frames: async_channel::Sender<Vec<i16>>,
    accepted: Arc<AtomicBool>,
    stalled: Arc<AtomicBool>,
    played: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl SpkWriter {
    fn start(
        device: Option<&str>,
        relink: Arc<Mutex<Option<Instant>>>,
        far_end: &FarEnd,
    ) -> Result<Self, String> {
        let (tx, rx) = async_channel::bounded::<Vec<i16>>(SPEAKER_QUEUE);
        let stop = Arc::new(AtomicBool::new(false));
        let accepted = Arc::new(AtomicBool::new(false));
        let stalled = Arc::new(AtomicBool::new(false));
        let played = Arc::new(AtomicBool::new(false));
        let (ready, opened) = std::sync::mpsc::channel::<Result<(), String>>();
        let name = device.map(str::to_owned);
        let far_end = far_end.clone();
        let thread = {
            let stop = Arc::clone(&stop);
            let accepted = Arc::clone(&accepted);
            let played = Arc::clone(&played);
            let stalled = Arc::clone(&stalled);
            std::thread::Builder::new()
                .name("call-speaker".to_owned())
                .spawn(move || {
                    write_speaker(
                        name.as_deref(),
                        &rx,
                        &stop,
                        SpeakerFlags {
                            accepted: &accepted,
                            stalled: &stalled,
                            played: &played,
                        },
                        &relink,
                        &ready,
                        &far_end,
                    )
                })
                .map_err(|error| format!("the speaker thread could not start: {error}"))?
        };
        match opened.recv() {
            Ok(Ok(())) => Ok(Self {
                stop,
                frames: tx,
                accepted,
                stalled,
                played,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(_) => Err("the speaker thread ended before it opened a stream".to_owned()),
        }
    }

    async fn send(&self, frame: Vec<i16>) -> Result<(), ()> {
        self.frames.send(frame).await.map_err(|_| ())
    }
}

impl Drop for SpkWriter {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.frames.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct SpeakerFlags<'a> {
    accepted: &'a AtomicBool,
    stalled: &'a AtomicBool,
    played: &'a AtomicBool,
}

fn write_speaker(
    device: Option<&str>,
    frames: &async_channel::Receiver<Vec<i16>>,
    stop: &AtomicBool,
    flags: SpeakerFlags<'_>,
    relink: &Mutex<Option<Instant>>,
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
    far_end: &FarEnd,
) {
    let SpeakerFlags {
        accepted,
        stalled,
        played,
    } = flags;
    let mut sink = match open_sink(device, far_end) {
        Ok(sink) => {
            let _ = ready.send(Ok(()));
            sink
        }
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let mut last_position = Duration::ZERO;
    let mut quiet_since: Option<Instant> = None;
    while !stop.load(Ordering::Relaxed) {
        let frame = match frames.recv_blocking() {
            Ok(frame) => frame,
            Err(_) => return,
        };
        if stop.load(Ordering::Relaxed) {
            return;
        }
        sink.append(sink.layout().convert(&frame));
        accepted.store(true, Ordering::Relaxed);
        if sink.failed() {
            log::warn!("[CALL] the speaker stream keeps failing; reopening it");
            stalled.store(true, Ordering::Relaxed);
            return;
        }
        let position = sink.position();
        if position > last_position {
            played.store(true, Ordering::Relaxed);
            quiet_since = None;
        } else if !sink.empty() {
            let base = if played.load(Ordering::Relaxed) {
                STALLED
            } else {
                STARTUP
            };
            let limit = match relink_left(relink) {
                Some(left) => base.max(left),
                None => base,
            };
            let since = *quiet_since.get_or_insert_with(Instant::now);
            if since.elapsed() > limit {
                log::warn!(
                    "[CALL] the speaker has not played for {:?}; reopening the stream",
                    since.elapsed()
                );
                stalled.store(true, Ordering::Relaxed);
                return;
            }
        } else {
            quiet_since = None;
        }
        last_position = position;
    }
}

fn relink_left(relink: &Mutex<Option<Instant>>) -> Option<Duration> {
    let guard = relink.lock().unwrap_or_else(|error| error.into_inner());
    (*guard)?.checked_duration_since(Instant::now())
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::sync::Mutex;
    use std::sync::MutexGuard;
    use std::sync::atomic::AtomicUsize;

    pub(crate) struct Microphone {
        samples: Vec<f32>,
        pub(super) channels: u16,
        pub(super) rate: u32,
        at: usize,
        gone: bool,
        opened: Instant,
    }

    impl Microphone {
        pub(super) fn next(&mut self) -> Option<f32> {
            if self.gone || self.samples.is_empty() {
                return None;
            }
            let per_second = f64::from(self.rate) * f64::from(self.channels.max(1));
            while self.at as f64 >= (self.opened.elapsed().as_secs_f64() + 0.1) * per_second {
                std::thread::sleep(Duration::from_millis(1));
            }
            let sample = self.samples[self.at % self.samples.len()];
            self.at = self.at.wrapping_add(1);
            Some(sample)
        }
    }

    struct Spec {
        samples: Vec<f32>,
        channels: u16,
        rate: u32,
        gone: bool,
    }

    #[derive(Clone)]
    pub(crate) struct Speaker {
        rate: u32,
        channels: u16,
        pub(crate) written: Arc<Mutex<Vec<Vec<f32>>>>,
        pub(crate) opened: Arc<Mutex<Vec<Option<String>>>>,
        pub(crate) drains: Arc<AtomicBool>,
        played_count: Arc<AtomicUsize>,
        played: Arc<Mutex<Duration>>,
        pub(crate) open_pause: Arc<AtomicUsize>,
        pub(crate) failing: Arc<AtomicBool>,
    }

    impl Speaker {
        pub(super) fn failed(&self) -> bool {
            self.failing.load(Ordering::Relaxed)
        }

        pub(crate) fn written(&self) -> Vec<Vec<f32>> {
            self.written
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone()
        }

        pub(crate) fn written_count(&self) -> usize {
            self.written
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .len()
        }

        pub(crate) fn opened_count(&self) -> usize {
            self.opened
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .len()
        }

        pub(crate) fn opened(&self) -> Vec<Option<String>> {
            self.opened
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone()
        }

        pub(crate) fn played_count(&self) -> usize {
            self.played_count.load(Ordering::Relaxed)
        }

        pub(super) fn layout(&self) -> Layout {
            Layout {
                rate: self.rate,
                channels: self.channels,
            }
        }

        pub(super) fn append(&self, samples: Vec<f32>) {
            if self.drains.load(Ordering::Relaxed) {
                let seconds =
                    samples.len() as f64 / (f64::from(self.rate) * f64::from(self.channels.max(1)));
                let mut played = self
                    .played
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                *played += Duration::from_secs_f64(seconds);
                self.played_count.fetch_add(1, Ordering::Relaxed);
            }
            self.written
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(samples);
        }

        pub(super) fn position(&self) -> Duration {
            *self
                .played
                .lock()
                .unwrap_or_else(|error| error.into_inner())
        }

        pub(super) fn empty(&self) -> bool {
            self.drains.load(Ordering::Relaxed)
        }
    }

    struct Installed {
        microphone: Option<Spec>,
        speaker: Option<Speaker>,
    }

    static INSTALLED: Mutex<Option<Installed>> = Mutex::new(None);
    static ALONE: Mutex<()> = Mutex::new(());

    pub(crate) struct Fixture {
        _alone: MutexGuard<'static, ()>,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            *INSTALLED.lock().unwrap_or_else(|error| error.into_inner()) = None;
        }
    }

    pub(crate) fn install(
        samples: Vec<f32>,
        channels: u16,
        rate: u32,
        speaker: (u32, u16),
    ) -> (Fixture, Speaker) {
        let alone = ALONE.lock().unwrap_or_else(|error| error.into_inner());
        let speaker = Speaker {
            rate: speaker.0,
            channels: speaker.1,
            written: Arc::new(Mutex::new(Vec::new())),
            opened: Arc::new(Mutex::new(Vec::new())),
            drains: Arc::new(AtomicBool::new(true)),
            played_count: Arc::new(AtomicUsize::new(0)),
            played: Arc::new(Mutex::new(Duration::ZERO)),
            open_pause: Arc::new(AtomicUsize::new(0)),
            failing: Arc::new(AtomicBool::new(false)),
        };
        *INSTALLED.lock().unwrap_or_else(|error| error.into_inner()) = Some(Installed {
            microphone: Some(Spec {
                samples,
                channels,
                rate,
                gone: false,
            }),
            speaker: Some(speaker.clone()),
        });
        (Fixture { _alone: alone }, speaker)
    }

    pub(super) fn open_microphone(_device: Option<&str>) -> Option<Microphone> {
        let installed = INSTALLED.lock().unwrap_or_else(|error| error.into_inner());
        let spec = installed.as_ref()?.microphone.as_ref()?;
        Some(Microphone {
            samples: spec.samples.clone(),
            channels: spec.channels,
            rate: spec.rate,
            at: 0,
            gone: spec.gone,
            opened: Instant::now(),
        })
    }

    pub(super) fn open_speaker(device: Option<&str>) -> Option<Speaker> {
        let speaker = {
            let installed = INSTALLED.lock().unwrap_or_else(|error| error.into_inner());
            installed.as_ref()?.speaker.clone()?
        };
        let pause = speaker.open_pause.load(Ordering::Relaxed);
        if pause > 0 {
            std::thread::sleep(Duration::from_millis(pause as u64));
        }
        speaker
            .opened
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(device.map(str::to_owned));
        speaker.failing.store(false, Ordering::Relaxed);
        Some(speaker)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_mixes_every_channel_in() {
        assert_eq!(mono(&[1.0, 0.0, 0.0, 1.0], 2), vec![0.5, 0.5]);
        assert_eq!(mono(&[0.25, 0.5, 0.75], 1), vec![0.25, 0.5, 0.75]);
        assert_eq!(mono(&[1.0, 0.0, 1.0], 2), vec![0.5, 1.0]);
        assert_eq!(mono(&[0.5, 0.25], 0), vec![0.5, 0.25]);
    }

    #[test]
    fn resampling_moves_between_the_call_and_device_rates() {
        let up = resample(&vec![0.5_f32; RATE as usize], RATE, 48_000);
        assert_eq!(up.len(), 48_000);
        assert!(up.iter().all(|sample| (*sample - 0.5).abs() < 1e-6));

        let down = resample(&vec![0.5_f32; 48_000], 48_000, RATE);
        assert_eq!(down.len(), RATE as usize);
        assert!(down.iter().all(|sample| (*sample - 0.5).abs() < 1e-6));

        assert_eq!(
            resample(&vec![0.0; 44_100], 44_100, RATE).len(),
            RATE as usize
        );
        assert!(resample(&[], 48_000, RATE).is_empty());
        assert_eq!(resample(&[0.5, 0.25], 48_000, 48_000), vec![0.5, 0.25]);
    }

    #[test]
    fn resampling_keeps_the_pitch_and_the_level() {
        let rate = 48_000;
        let tone: Vec<f32> = (0..rate)
            .map(|index| (index as f32 * 1_000.0 * std::f32::consts::TAU / rate as f32).sin())
            .collect();
        let at_call_rate = resample(&tone, rate, RATE);
        assert_eq!(at_call_rate.len(), RATE as usize);
        let rising = at_call_rate
            .windows(2)
            .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0)
            .count();
        assert!((995..=1_005).contains(&rising), "{rising} rising crossings");
        let peak = at_call_rate
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        assert!(peak > 0.99, "peak {peak}");
    }

    #[test]
    fn device_audio_becomes_whole_engine_frames() {
        let mut converter = Converter::new(1, 48_000);
        assert_eq!(converter.block(), 960, "20 ms at 48 kHz");
        let mut frames = Vec::new();
        for _ in 0..3 {
            converter.push(&vec![0.5; 960], &mut frames);
        }
        assert_eq!(frames.len(), 1, "three blocks are one 60 ms frame");
        assert_eq!(frames[0].len(), FRAME_SAMPLES);
        let expected = (0.5 * f32::from(i16::MAX)) as i16;
        assert!(frames[0].iter().all(|sample| *sample == expected));
        assert!(converter.pending.is_empty(), "no sample is lost or doubled");
        for _ in 0..3 {
            converter.push(&vec![0.5; 960], &mut frames);
        }
        assert_eq!(frames.len(), 2);
        assert!(converter.pending.is_empty());
    }

    #[test]
    fn a_leftover_read_is_carried_into_the_next_frame() {
        let mut converter = Converter::new(1, 48_000);
        let mut frames = Vec::new();
        converter.push(&vec![0.0; 480], &mut frames);
        assert!(frames.is_empty());
        assert_eq!(
            converter.pending.len(),
            160,
            "half a block at the call rate"
        );
        converter.push(&vec![0.0; 480], &mut frames);
        assert!(frames.is_empty());
        assert_eq!(converter.pending.len(), 320);
        for _ in 0..4 {
            converter.push(&vec![0.0; 480], &mut frames);
        }
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].len(), FRAME_SAMPLES);
        assert!(converter.pending.is_empty());
    }

    #[test]
    fn the_echo_canceller_keeps_whole_engine_frames_at_any_device_rate() {
        for (rate, channels) in [(48_000_u32, 2_u16), (44_100, 1), (16_000, 1)] {
            let canceller = echo::Canceller::new(FarEnd::new(), None, echo::Stages::All);
            let mut converter = Converter::new(channels, rate).cancelling(canceller);
            let mut frames = Vec::new();
            let total = rate as usize * 3 * usize::from(channels);
            let mut sent = 0;
            let mut sizes = [7_usize, 333, 1_024, 4_801].iter().cycle();
            while sent < total {
                let size =
                    (sizes.next().expect("cycles") * usize::from(channels)).min(total - sent);
                let block: Vec<f32> = (sent..sent + size)
                    .map(|index| ((index / usize::from(channels)) as f32 * 0.05).sin() * 0.3)
                    .collect();
                converter.push(&block, &mut frames);
                sent += size;
            }
            assert!(frames.iter().all(|frame| frame.len() == FRAME_SAMPLES));
            let produced =
                frames.len() * FRAME_SAMPLES + converter.pending.len() + converter.raw.len();
            assert!(
                produced.abs_diff(RATE as usize * 3) <= 200,
                "{rate} Hz: {produced} samples at the call rate for three seconds"
            );
            assert!(
                converter.raw.len() < echo::CHUNK,
                "less than a chunk is held back"
            );
            assert!(
                frames.iter().flatten().any(|sample| *sample != 0),
                "{rate} Hz: our voice still reaches the engine"
            );
        }
    }

    #[test]
    fn stereo_device_audio_is_mixed_before_it_is_resampled() {
        let mut converter = Converter::new(2, 48_000);
        assert_eq!(converter.block(), 1_920, "20 ms of two channels");
        let mut frames = Vec::new();
        for _ in 0..3 {
            converter.push(&vec![1.0; 1_920], &mut frames);
        }
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0][0], i16::MAX);
    }

    #[test]
    fn the_speaker_gets_the_layout_its_device_wants() {
        let frame: Vec<i16> = (0..FRAME_SAMPLES)
            .map(|index| if index % 2 == 0 { 16_384 } else { -16_384 })
            .collect();
        let same = Layout {
            rate: RATE,
            channels: 1,
        }
        .convert(&frame);
        assert_eq!(same.len(), FRAME_SAMPLES);
        assert!((same[0] - 0.5).abs() < 1e-3 && (same[1] + 0.5).abs() < 1e-3);

        let wide = Layout {
            rate: 48_000,
            channels: 2,
        }
        .convert(&frame);
        assert_eq!(wide.len(), FRAME_SAMPLES * 6);
        for pair in wide.chunks(2) {
            assert_eq!(pair[0], pair[1], "both channels carry the same mono sample");
        }

        let odd = Layout {
            rate: 44_100,
            channels: 1,
        }
        .convert(&frame);
        assert_eq!(
            odd.len(),
            (FRAME_SAMPLES as f64 * 44_100.0 / RATE as f64).floor() as usize
        );
    }

    #[test]
    fn a_device_list_keeps_one_entry_per_name() {
        let listed = dedupe(vec![
            ("same".to_owned(), "The same device twice".to_owned()),
            ("same".to_owned(), "The same device twice".to_owned()),
            ("other".to_owned(), "Another device".to_owned()),
        ]);
        assert_eq!(listed.len(), 2, "a name a stream accepts back appears once");
        assert_eq!(listed[0].0, "other", "sorted by the label a person reads");
        assert_eq!(listed[1].0, "same");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_test_microphone_reaches_the_engine_as_whole_frames() {
        let samples: Vec<f32> = (0..960).map(|sample| sample as f32 / 1_920.0).collect();
        let (_devices, _speaker) = fake::install(samples, 2, 48_000, (48_000, 2));
        let (input, frames) = AudioInput::spawn(None, &FarEnd::new());
        let mut got: Vec<Vec<i16>> = Vec::new();
        let started = Instant::now();
        while got.len() < 5 && started.elapsed() < Duration::from_secs(5) {
            match tokio::time::timeout(Duration::from_millis(250), frames.recv()).await {
                Ok(Ok(frame)) => got.push(frame),
                Ok(Err(_)) => break,
                Err(_) => {}
            }
        }
        drop(input);
        assert!(got.len() >= 5, "the engine got {} frames", got.len());
        for frame in &got {
            assert_eq!(
                frame.len(),
                FRAME_SAMPLES,
                "every frame is 60 ms at the engine's rate"
            );
        }
        assert!(
            got.iter().flatten().any(|sample| *sample != 0),
            "the frames carry what the microphone delivered"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_late_engine_does_not_leave_the_microphone_behind() {
        let samples: Vec<f32> = (0..960).map(|sample| sample as f32 / 1_920.0).collect();
        let (_devices, _speaker) = fake::install(samples, 1, 48_000, (48_000, 2));
        let (input, frames) = AudioInput::spawn(None, &FarEnd::new());
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        let mut got = 0_usize;
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(300) {
            if let Ok(Ok(_)) = tokio::time::timeout(Duration::from_millis(20), frames.recv()).await
            {
                got += 1;
            }
        }
        drop(input);
        assert!(got >= 5, "the engine got {got} frames");
        assert!(
            got <= 4 + 4 + 5 + 2,
            "the engine got {got} frames in 300 ms: the microphone fell behind while it waited"
        );
    }

    #[test]
    fn a_full_queue_lets_its_oldest_frame_go_rather_than_wait() {
        let (tx, rx) = async_channel::bounded::<Vec<i16>>(2);
        let drain = rx.clone();
        assert_eq!(offer(&tx, &drain, vec![1]), Offered::Sent);
        assert_eq!(offer(&tx, &drain, vec![2]), Offered::Sent);
        assert_eq!(offer(&tx, &drain, vec![3]), Offered::Replaced);
        assert_eq!(rx.try_recv(), Ok(vec![2]), "the newest frames are kept");
        assert_eq!(rx.try_recv(), Ok(vec![3]));
        drop((rx, drain));
        assert_eq!(
            offer(&tx, &async_channel::bounded(1).1, vec![4]),
            Offered::Closed
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn engine_frames_reach_a_test_speaker_at_its_own_shape() {
        let (_devices, speaker) = fake::install(vec![0.0; 8], 1, RATE, (48_000, 2));
        let (output, tx) = AudioOutput::spawn(None, &FarEnd::new());
        let frame: Vec<i16> = (0..FRAME_SAMPLES)
            .map(|at| (at % 101) as i16 * 30)
            .collect();
        let started = Instant::now();
        while speaker.written_count() < 4 && started.elapsed() < Duration::from_secs(5) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(output);
        let written = speaker.written();
        assert!(
            written.len() >= 4,
            "the speaker got {} blocks",
            written.len()
        );
        for block in written.iter().take(4) {
            assert_eq!(
                block.len(),
                FRAME_SAMPLES * 3 * 2,
                "the device's own layout"
            );
            assert!(
                block.iter().any(|sample| *sample != 0.0),
                "what the engine sent arrives, not silence"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_device_change_rebinds_the_speaker_and_keeps_the_engine_channel() {
        let (_devices, speaker) = fake::install(vec![0.0; 8], 1, RATE, (48_000, 2));
        let (output, tx) = AudioOutput::spawn(None, &FarEnd::new());
        let frame = vec![100_i16; FRAME_SAMPLES];
        let started = Instant::now();
        while speaker.opened_count() < 1 && started.elapsed() < Duration::from_secs(5) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(speaker.opened_count(), 1);
        output.bind(Some("Second speaker".to_owned()));
        let started = Instant::now();
        while speaker.opened_count() < 2 && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            speaker.opened()[1].as_deref(),
            Some("Second speaker"),
            "the device the call asked for is the one opened"
        );
        let before = speaker.written_count();
        let started = Instant::now();
        while speaker.written_count() <= before && started.elapsed() < Duration::from_secs(5) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(output);
        assert!(
            speaker.written_count() > before,
            "the engine's channel survived the device change"
        );
    }

    #[test]
    fn a_named_device_is_checked_against_what_exists_not_the_default() {
        let listed = vec!["mic-a".to_owned(), "mic-b".to_owned()];
        assert!(chosen_available(Some("mic-b"), Some(&listed), || false));
        assert!(!chosen_available(Some("mic-z"), Some(&listed), || true));
        assert!(chosen_available(None, Some(&listed), || true));
        assert!(!chosen_available(None, Some(&listed), || false));
        assert!(chosen_available(Some("mic-z"), None, || false));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_second_device_selection_is_not_lost_before_the_first_is_read() {
        let (_devices, speaker) = fake::install(vec![0.0; 8], 1, RATE, (RATE, 1));
        speaker.open_pause.store(400, Ordering::Relaxed);
        let (output, _tx) = AudioOutput::spawn(None, &FarEnd::new());
        tokio::time::sleep(Duration::from_millis(80)).await;
        output.bind(Some("First".to_owned()));
        output.bind(Some("Second".to_owned()));
        let started = Instant::now();
        while speaker.opened_count() < 3 && started.elapsed() < Duration::from_secs(5) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let opened = speaker.opened();
        drop(output);
        assert_eq!(
            opened.last().and_then(|device| device.as_deref()),
            Some("Second"),
            "the last device the user picked is the one in use: {opened:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_speaker_that_is_slow_to_start_is_not_restarted() {
        let (_devices, speaker) = fake::install(vec![0.0; 8], 1, RATE, (RATE, 1));
        speaker.drains.store(false, Ordering::Relaxed);
        let (output, tx) = AudioOutput::spawn(None, &FarEnd::new());
        let frame = vec![100_i16; FRAME_SAMPLES];
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(900) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        let opens = output.opens.load(Ordering::Relaxed);
        assert_eq!(
            opens, 1,
            "a stream that has not played yet must not be torn down"
        );
        speaker.drains.store(true, Ordering::Relaxed);
        let before = speaker.played_count();
        let started = Instant::now();
        while speaker.played_count() <= before && started.elapsed() < Duration::from_secs(5) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        let (opens, stalls) = (
            output.opens.load(Ordering::Relaxed),
            output.stalls.load(Ordering::Relaxed),
        );
        drop(output);
        assert!(speaker.played_count() > before, "the slow device played");
        assert_eq!(opens, 1, "and it played on the stream it started with");
        assert_eq!(stalls, 0, "a slow start is not a stall");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_relink_does_not_let_the_call_tear_down_its_own_audio() {
        let (_devices, speaker) = fake::install(vec![0.0; 8], 1, RATE, (RATE, 1));
        let (output, tx) = AudioOutput::spawn(None, &FarEnd::new());
        let frame = vec![100_i16; FRAME_SAMPLES];
        let started = Instant::now();
        while speaker.played_count() < 2 && started.elapsed() < Duration::from_secs(5) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(speaker.played_count() >= 2, "the call was playing");
        output.relink();
        speaker.drains.store(false, Ordering::Relaxed);
        let quiet = Instant::now();
        while quiet.elapsed() < Duration::from_millis(900) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        let (opens, stalls) = (
            output.opens.load(Ordering::Relaxed),
            output.stalls.load(Ordering::Relaxed),
        );
        assert_eq!(opens, 1, "a relink must not reopen the sink");
        assert_eq!(stalls, 0, "and it is not a stall");
        speaker.drains.store(true, Ordering::Relaxed);
        let before = speaker.played_count();
        let started = Instant::now();
        while speaker.played_count() <= before && started.elapsed() < Duration::from_secs(5) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(output);
        assert!(speaker.played_count() > before, "the call kept its sound");
        assert_eq!(speaker.opened_count(), 1, "on the stream it already had");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_device_that_never_plays_is_given_up_for_the_default() {
        let (_devices, speaker) = fake::install(vec![0.0; 8], 1, RATE, (RATE, 1));
        speaker.drains.store(false, Ordering::Relaxed);
        let (output, tx) =
            AudioOutput::spawn(Some("A speaker that is gone".to_owned()), &FarEnd::new());
        let frame = vec![100_i16; FRAME_SAMPLES];
        let started = Instant::now();
        while !speaker.opened().iter().any(Option::is_none)
            && started.elapsed() < Duration::from_secs(20)
        {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        let opened = speaker.opened();
        let restarts = output.restarts.load(Ordering::Relaxed);
        drop(output);
        assert_eq!(
            opened.first().cloned(),
            Some(Some("A speaker that is gone".to_owned())),
            "the selected device was tried first"
        );
        assert_eq!(
            opened.last().cloned(),
            Some(None),
            "and it was given up for the default output: {opened:?}"
        );
        assert!(
            restarts >= UNPLAYED_RESTARTS_BEFORE_DEFAULT,
            "the run of dead streams is counted: {restarts}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_speaker_that_played_and_then_stopped_is_restarted_quickly() {
        let (_devices, speaker) = fake::install(vec![0.0; 8], 1, RATE, (RATE, 1));
        let (output, tx) = AudioOutput::spawn(None, &FarEnd::new());
        let frame = vec![100_i16; FRAME_SAMPLES];
        let started = Instant::now();
        while speaker.played_count() < 2 && started.elapsed() < Duration::from_secs(5) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(speaker.played_count() >= 2, "the device was playing");
        speaker.drains.store(false, Ordering::Relaxed);
        let stopped = Instant::now();
        while output.opens.load(Ordering::Relaxed) < 2
            && stopped.elapsed() < Duration::from_millis(1_500)
        {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        let reopened = stopped.elapsed();
        let (opens, stalls) = (
            output.opens.load(Ordering::Relaxed),
            output.stalls.load(Ordering::Relaxed),
        );
        drop(output);
        assert!(
            opens >= 2,
            "a stream that stopped playing is reopened (after {reopened:?})"
        );
        assert_eq!(stalls, 1, "and it is counted as a stall, not a start-up");
        assert!(
            reopened < Duration::from_millis(1_500),
            "on the stall clock, not the start-up one"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stuck_speaker_is_restarted_and_the_call_survives() {
        let (_devices, speaker) = fake::install(vec![0.0; 8], 1, RATE, (48_000, 2));
        speaker.drains.store(false, Ordering::Relaxed);
        let (output, tx) = AudioOutput::spawn(None, &FarEnd::new());
        let frame = vec![100_i16; FRAME_SAMPLES];
        let started = Instant::now();
        while speaker.opened_count() < 2 && started.elapsed() < Duration::from_secs(10) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            speaker.opened_count() >= 2,
            "the stuck stream was reopened, not left holding the call"
        );
        speaker.drains.store(true, Ordering::Relaxed);
        let before = speaker.played_count();
        let started = Instant::now();
        while speaker.played_count() <= before && started.elapsed() < Duration::from_secs(5) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(output);
        assert!(speaker.played_count() > before, "the call kept playing");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failing_speaker_stream_is_reopened() {
        let (_devices, speaker) = fake::install(vec![0.0; 8], 1, RATE, (48_000, 2));
        let (output, tx) = AudioOutput::spawn(None, &FarEnd::new());
        let frame = vec![100_i16; FRAME_SAMPLES];
        let started = Instant::now();
        while speaker.played_count() == 0 && started.elapsed() < Duration::from_secs(5) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(speaker.opened_count(), 1);
        speaker.failing.store(true, Ordering::Relaxed);
        let started = Instant::now();
        while speaker.opened_count() < 2 && started.elapsed() < Duration::from_secs(5) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(speaker.opened_count(), 2, "the failing stream was reopened");
        let before = speaker.played_count();
        let started = Instant::now();
        while speaker.played_count() <= before && started.elapsed() < Duration::from_secs(5) {
            let _ = tx.try_send(frame.clone());
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(output);
        assert!(speaker.played_count() > before, "the call kept playing");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "opens this machine's real devices"]
    async fn hardware_opens_the_microphone_and_the_speaker() {
        let microphones = microphones();
        let speakers = speakers();
        eprintln!("microphones: {microphones:#?}");
        eprintln!("speakers: {speakers:#?}");
        eprintln!("unavailable: {:?}", unavailable(None, None));

        let choices =
            std::iter::once(None).chain(microphones.iter().map(|(id, _)| Some(id.clone())));
        let mut tried: Vec<(Option<String>, usize)> = Vec::new();
        for target in choices {
            let (input, frames) = AudioInput::spawn(target.clone(), &FarEnd::new());
            let started = Instant::now();
            let mut heard = 0;
            while started.elapsed() < Duration::from_millis(600) {
                match frames.try_recv() {
                    Ok(frame) => {
                        assert_eq!(frame.len(), FRAME_SAMPLES, "the engine's frame size");
                        heard += 1;
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
            drop(input);
            eprintln!("{target:?}: {heard} frames in 600 ms");
            tried.push((target, heard));
        }
        assert!(
            tried.iter().any(|(_, heard)| *heard > 0),
            "no microphone delivered a frame: {tried:?}"
        );

        let (output, frames) = AudioOutput::spawn(None, &FarEnd::new());
        for _ in 0..16 {
            frames
                .send(vec![0_i16; FRAME_SAMPLES])
                .await
                .expect("the speaker pump is alive");
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(
            output.fell_back.try_recv().is_err(),
            "the default output accepted the frames"
        );
        drop(output);
        eprintln!("the speaker took 16 frames without falling back");
    }
}
