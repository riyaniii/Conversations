use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use crate::pixels::ColorImage;

use crate::model::CallDirection;
use crate::video_rate::{Cadence, Change as RateChange, FrameClock, RateControl, RateShare};
use whatsapp_rust::prelude::{Client, Jid};
use whatsapp_rust::types::call::{CallAction, IncomingCall};
use whatsapp_rust::types::group_call::{GroupCallParticipant, GroupCallUpdate};
use whatsapp_rust::voip::{
    CallEvent, CallHandle, TimedVideoFrame, VideoFrame, VideoSink, VideoSource,
};

const CAPTURE_LONG_SIDE: usize = TOP_TIER.long_side;
const CAPTURE_SHORT_SIDE: usize = TOP_TIER.short_side;
const TOP_TIER: crate::video_rate::Tier =
    crate::video_rate::TIERS[crate::video_rate::TIERS.len() - 1];
const PREVIEW_LONG_SIDE: usize = 320;
const PREVIEW_SHORT_SIDE: usize = 180;
const VIDEO_FPS: u32 = TOP_TIER.fps;
const VIDEO_TS_STRIDE: u32 = 90_000 / VIDEO_FPS;
pub const RING_LIMIT: Duration = Duration::from_secs(120);
const FIRST_KEYFRAME_RETRY: std::time::Duration = std::time::Duration::from_secs(1);
const RESYNC_GAP: std::time::Duration = std::time::Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallPhase {
    Placing,
    Dialing,
    Ringing,
    Incoming,
    Connecting,
    Accepted,
    Active,
    Ended,
    Failed,
}

impl CallPhase {
    pub fn is_live(self) -> bool {
        matches!(
            self,
            Self::Placing
                | Self::Dialing
                | Self::Ringing
                | Self::Incoming
                | Self::Connecting
                | Self::Accepted
                | Self::Active
        )
    }

    pub fn is_connected(self) -> bool {
        matches!(self, Self::Connecting | Self::Accepted | Self::Active)
    }

    pub fn is_answered(self) -> bool {
        matches!(self, Self::Connecting | Self::Accepted | Self::Active)
    }
}

pub use crate::model::CallStatus as CallOutcome;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SilenceReason {
    NoDecoder,
    AuthenticationFailing,
    UnexpectedPayloadType,
    CodecRejectingFrames,
    CodecFlapping,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerAudio {
    Silent(SilenceReason),
    Stalled,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CallUpdate {
    pub generation: u64,
    pub chat: String,
    pub direction: CallDirection,
    pub video: bool,
    pub phase: CallPhase,
    pub started: Option<Instant>,
    pub muted: bool,
    pub camera_on: bool,
    pub remote_video: bool,
    pub video_requested: bool,
    pub outcome: Option<CallOutcome>,
    pub peer_audio: Option<PeerAudio>,
    pub lost_devices: Vec<LostDevice>,
    pub microphone: Option<String>,
    pub speaker: Option<String>,
    pub camera: Option<String>,
    pub group: Option<GroupCall>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupCall {
    pub caller: Option<String>,
    pub participants: Vec<Participant>,
    pub link: bool,
    pub hands: Vec<String>,
    pub reactions: Vec<(String, String)>,
    pub my_hand: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Participant {
    pub id: String,
    pub joined: bool,
    pub video: bool,
}

impl GroupCall {
    pub fn joined(&self) -> impl Iterator<Item = &Participant> {
        self.participants.iter().filter(|person| person.joined)
    }
}

impl CallUpdate {
    pub fn placing(generation: u64, chat: String, video: bool) -> Self {
        Self {
            generation,
            chat,
            direction: CallDirection::Outgoing,
            video,
            phase: CallPhase::Placing,
            started: None,
            muted: false,
            camera_on: false,
            remote_video: false,
            video_requested: false,
            outcome: None,
            peer_audio: None,
            lost_devices: Vec::new(),
            microphone: None,
            speaker: None,
            camera: None,
            group: None,
        }
    }

    pub fn not_placed(mut self) -> Self {
        self.phase = CallPhase::Failed;
        self.outcome = Some(CallOutcome::Failed);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraDevice {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceList {
    pub microphones: Vec<AudioDevice>,
    pub speakers: Vec<AudioDevice>,
    pub cameras: Vec<CameraDevice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Microphone,
    Speaker,
    Camera,
}

#[derive(Clone, Debug, Default)]
pub struct ResolvedDevices {
    pub microphone: Option<String>,
    pub speaker: Option<String>,
    pub camera: Option<String>,
    pub lost_devices: Vec<LostDevice>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostDevice {
    pub kind: DeviceKind,
    pub name: String,
}

pub fn device_name(list: &DeviceList, kind: DeviceKind, id: &str) -> String {
    let label = match kind {
        DeviceKind::Microphone => list
            .microphones
            .iter()
            .find(|device| device.id == id)
            .map(|device| device.label.clone()),
        DeviceKind::Speaker => list
            .speakers
            .iter()
            .find(|device| device.id == id)
            .map(|device| device.label.clone()),
        DeviceKind::Camera => list
            .cameras
            .iter()
            .find(|device| device.id == id)
            .map(|device| device.label.clone()),
    };
    label.unwrap_or_else(|| id.to_owned())
}

pub fn resolve_devices(
    list: &DeviceList,
    microphone: Option<String>,
    speaker: Option<String>,
    camera: Option<String>,
) -> ResolvedDevices {
    let microphones: Vec<&str> = list.microphones.iter().map(|d| d.id.as_str()).collect();
    let speakers: Vec<&str> = list.speakers.iter().map(|d| d.id.as_str()).collect();
    let cameras: Vec<&str> = list.cameras.iter().map(|d| d.id.as_str()).collect();
    let mut lost: Vec<LostDevice> = Vec::new();

    let checked =
        |kind: DeviceKind, wanted: Option<String>, known: &[&str], lost: &mut Vec<LostDevice>| {
            match wanted {
                Some(id) if known.is_empty() => Some(id),
                Some(id) if known.contains(&id.as_str()) => Some(id),
                Some(id) => {
                    lost.push(LostDevice {
                        kind,
                        name: device_name(list, kind, &id),
                    });
                    None
                }
                None => None,
            }
        };
    let microphone = checked(DeviceKind::Microphone, microphone, &microphones, &mut lost);
    let speaker = checked(DeviceKind::Speaker, speaker, &speakers, &mut lost);
    let camera = checked(DeviceKind::Camera, camera, &cameras, &mut lost)
        .or_else(|| default_camera(list, None));

    ResolvedDevices {
        microphone,
        speaker,
        camera,
        lost_devices: lost,
    }
}

pub fn default_camera(list: &DeviceList, camera: Option<String>) -> Option<String> {
    let named = camera.filter(|id| !id.is_empty());
    match named {
        Some(id) if list.cameras.is_empty() || list.cameras.iter().any(|c| c.id == id) => Some(id),
        _ => list.cameras.first().map(|camera| camera.id.clone()),
    }
}

fn preview_size(capture: (usize, usize)) -> (usize, usize) {
    let bounds = if capture.1 > capture.0 {
        (PREVIEW_SHORT_SIDE, PREVIEW_LONG_SIDE)
    } else {
        (PREVIEW_LONG_SIDE, PREVIEW_SHORT_SIDE)
    };
    crate::camera::fit_even(capture, bounds)
}

pub fn offer_is_video(action: &CallAction) -> bool {
    match action {
        CallAction::Offer { is_video, .. } => *is_video,
        _ => false,
    }
}

pub fn is_offer(action: &CallAction) -> bool {
    matches!(action, CallAction::Offer { .. })
}

pub fn devices() -> DeviceList {
    DeviceList {
        microphones: audio_devices(crate::call_audio::microphones()),
        speakers: audio_devices(crate::call_audio::speakers()),
        cameras: cameras(),
    }
}

fn audio_devices(found: Vec<(String, String)>) -> Vec<AudioDevice> {
    found
        .into_iter()
        .map(|(id, label)| AudioDevice { id, label })
        .collect()
}

fn cameras() -> Vec<CameraDevice> {
    crate::camera::cameras()
        .into_iter()
        .map(|(id, label)| CameraDevice { id, label })
        .collect()
}

pub use crate::call_audio::{AudioInput, AudioOutput, RATE};

fn missing_audio_device(microphone: Option<&str>, speaker: Option<&str>) -> Option<&'static str> {
    crate::call_audio::unavailable(microphone, speaker)
}

async fn missing_audio_device_off_thread(
    microphone: Option<String>,
    speaker: Option<String>,
) -> Option<&'static str> {
    tokio::task::spawn_blocking(move || {
        missing_audio_device(microphone.as_deref(), speaker.as_deref())
    })
    .await
    .unwrap_or(None)
}

fn require_video(requested: bool, pipeline: bool) -> Result<()> {
    if requested && !pipeline {
        return Err(anyhow!(
            "video could not be started; the camera or its encoder is not available"
        ));
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub enum VideoTick {
    Local(Arc<ColorImage>),
    Remote(Arc<ColorImage>),
    RemoteFrom { sender: Jid, image: Arc<ColorImage> },
    Lost,
}

const MAX_REMOTE_STREAMS: usize = 16;

const TILE_PICTURE: (usize, usize) = (640, 360);

fn tile_picture(size: (usize, usize)) -> (usize, usize) {
    let (long, short) = (size.0.max(size.1), size.0.min(size.1));
    if long <= TILE_PICTURE.0 && short <= TILE_PICTURE.1 {
        return size;
    }
    crate::camera::fit_even(size, TILE_PICTURE)
}

struct RemoteStream {
    decoder: openh264::decoder::Decoder,
    started: bool,
    waiting: FirstKeyframe,
    orientation: u8,
}

struct CameraCapture {
    timed: async_channel::Receiver<TimedVideoFrame>,
    running: Arc<AtomicBool>,
    keyframe: Arc<AtomicBool>,
    finished: std::sync::mpsc::Receiver<()>,
}

const CAMERA_STARTUP: std::time::Duration = std::time::Duration::from_secs(20);
const CAMERA_RELEASE: std::time::Duration = std::time::Duration::from_secs(2);

impl CameraCapture {
    fn start(
        device: Option<String>,
        ticks: async_channel::Sender<VideoTick>,
        rate: Arc<RateShare>,
        diag: Arc<crate::call_diag::CallVideo>,
    ) -> Result<Self> {
        let (frames, timed) = async_channel::bounded::<TimedVideoFrame>(4);
        let running = Arc::new(AtomicBool::new(true));
        let keyframe = Arc::new(AtomicBool::new(false));
        let (ready, came_up) = std::sync::mpsc::channel::<Result<(), String>>();
        let (done, finished) = std::sync::mpsc::channel::<()>();
        let device_is_screen = device.as_deref() == Some(crate::screen::DEVICE);
        let alive = CaptureAlive(Arc::clone(&running));
        let stopping = Arc::clone(&running);
        let forced = Arc::clone(&keyframe);
        std::thread::Builder::new()
            .name("conversations-camera".to_owned())
            .spawn(move || {
                let _alive = alive;
                let controls = CaptureControls {
                    stopping: &stopping,
                    keyframe: &forced,
                    rate: &rate,
                    diag: &diag,
                };
                capture(device, frames, ticks, controls, ready);
                let _ = done.send(());
            })
            .context("camera thread could not be started")?;
        let capture = Self {
            timed,
            running,
            keyframe,
            finished,
        };
        let startup = if device_is_screen {
            std::time::Duration::from_secs(120)
        } else {
            CAMERA_STARTUP
        };
        match came_up.recv_timeout(startup) {
            Ok(Ok(())) => Ok(capture),
            Ok(Err(error)) => Err(anyhow!(error)),
            Err(_) => Err(anyhow!("the camera did not start in time")),
        }
    }

    fn stop(&mut self) {
        if self.running.swap(false, Ordering::Relaxed) {
            let _ = self.finished.recv_timeout(CAMERA_RELEASE);
        }
    }

    fn running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }
}

impl Drop for CameraCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

struct CaptureAlive(Arc<AtomicBool>);

impl Drop for CaptureAlive {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

struct LocalVideoSource {
    timed: async_channel::Receiver<TimedVideoFrame>,
    empty: async_channel::Receiver<Vec<u8>>,
}

impl VideoSource for LocalVideoSource {
    fn frames(&self) -> async_channel::Receiver<Vec<u8>> {
        self.empty.clone()
    }

    fn timed_frames(&self) -> Option<async_channel::Receiver<TimedVideoFrame>> {
        Some(self.timed.clone())
    }

    fn rtp_timestamp_stride(&self) -> u32 {
        VIDEO_TS_STRIDE
    }
}

struct RemoteVideoSink {
    tx: async_channel::Sender<VideoFrame>,
}

impl VideoSink for RemoteVideoSink {
    fn playout(&self) -> async_channel::Sender<VideoFrame> {
        self.tx.clone()
    }
}

pub struct VideoPipeline {
    ticks: async_channel::Sender<VideoTick>,
    remote_tx: async_channel::Sender<VideoFrame>,
    camera: Option<CameraCapture>,
    device: Option<String>,
    rate: RateControl,
    rate_share: Arc<RateShare>,
    diag: Arc<crate::call_diag::CallVideo>,
    feedback: crate::video_rate::PeerFeedback,
    report_extension: Vec<u8>,
    peer_jitter: Option<u32>,
}

impl VideoPipeline {
    pub async fn start(
        device: Option<String>,
        call_id: &str,
    ) -> Result<(Self, async_channel::Receiver<VideoTick>)> {
        let diag = Arc::new(crate::call_diag::CallVideo::new(call_id));
        tokio::task::spawn_blocking(move || Self::start_blocking(device, diag))
            .await
            .map_err(|error| anyhow!("the camera thread failed: {error}"))?
    }

    fn start_blocking(
        device: Option<String>,
        diag: Arc<crate::call_diag::CallVideo>,
    ) -> Result<(Self, async_channel::Receiver<VideoTick>)> {
        let (ticks, tick_rx) = async_channel::bounded::<VideoTick>(8);
        let (remote_tx, remote_rx) = async_channel::bounded::<VideoFrame>(8);
        decode_remote(remote_rx, ticks.clone(), Arc::clone(&diag));
        let rate_share = Arc::new(RateShare::default());
        let rate = RateControl::new(Arc::clone(&rate_share));
        let camera = match CameraCapture::start(
            device.clone(),
            ticks.clone(),
            Arc::clone(&rate_share),
            Arc::clone(&diag),
        ) {
            Ok(camera) => Some(camera),
            Err(error) => {
                log::warn!("[CALL] the video call goes on without our camera: {error}");
                None
            }
        };
        Ok((
            Self {
                ticks,
                remote_tx,
                camera,
                device,
                rate,
                rate_share,
                feedback: Default::default(),
                report_extension: Vec::new(),
                peer_jitter: None,
                diag,
            },
            tick_rx,
        ))
    }

    pub fn rate(&self) -> crate::video_rate::Setting {
        self.rate.setting()
    }

    fn on_rtcp(
        &mut self,
        reports_audio: bool,
        reports_video: bool,
        blocks: &[(u32, u8)],
        estimates: &[u32],
    ) -> Option<RateChange> {
        self.rate.on_rtcp(
            reports_audio,
            reports_video,
            blocks,
            estimates,
            Instant::now(),
        )
    }

    fn on_peer_receiving(
        &mut self,
        receiving: crate::video_rate::PeerReceiving,
    ) -> Option<RateChange> {
        self.rate.on_peer_receiving(receiving, Instant::now())
    }

    fn on_send_drops(&mut self) -> Option<RateChange> {
        self.rate.on_send_drops(Instant::now())
    }

    fn on_capture_drops(&mut self) -> Option<RateChange> {
        self.rate.on_capture_drops(Instant::now())
    }

    fn on_fec_sent(&mut self, fec_bytes_total: u64) {
        self.rate.on_fec_sent(fec_bytes_total);
    }

    fn source(&self) -> LocalVideoSource {
        let (empty_tx, empty) = async_channel::bounded::<Vec<u8>>(1);
        drop(empty_tx);
        let timed = match &self.camera {
            Some(camera) => camera.timed.clone(),
            None => {
                let (unused, closed) = async_channel::bounded::<TimedVideoFrame>(1);
                drop(unused);
                closed
            }
        };
        LocalVideoSource { timed, empty }
    }

    fn sink(&self) -> RemoteVideoSink {
        RemoteVideoSink {
            tx: self.remote_tx.clone(),
        }
    }

    pub fn pause_camera(&mut self) {
        if let Some(mut camera) = self.camera.take() {
            camera.stop();
        }
    }

    pub async fn resume_camera(&mut self, device: Option<String>) -> Result<()> {
        let previous = self.camera.take();
        self.device = device.clone();
        let ticks = self.ticks.clone();
        let rate = Arc::clone(&self.rate_share);
        let diag = Arc::clone(&self.diag);
        let camera = tokio::task::spawn_blocking(move || {
            drop(previous);
            CameraCapture::start(device, ticks, rate, diag)
        })
        .await
        .map_err(|error| anyhow!("the camera thread failed: {error}"))??;
        self.camera = Some(camera);
        Ok(())
    }

    pub fn camera_running(&self) -> bool {
        self.camera.as_ref().is_some_and(CameraCapture::running)
    }

    pub fn force_keyframe(&self) {
        if let Some(camera) = &self.camera {
            camera.keyframe.store(true, Ordering::Relaxed);
        }
    }

    pub fn shutdown(&mut self) {
        if let Some(mut camera) = self.camera.take() {
            camera.stop();
        }
    }
}

fn capture(
    device: Option<String>,
    timed: async_channel::Sender<TimedVideoFrame>,
    ticks: async_channel::Sender<VideoTick>,
    controls: CaptureControls<'_>,
    ready: std::sync::mpsc::Sender<Result<(), String>>,
) {
    let budget = (CAPTURE_LONG_SIDE, CAPTURE_SHORT_SIDE);
    let mut source = match crate::camera::Source::open(device.as_deref(), budget, VIDEO_FPS) {
        Ok(source) => source,
        Err(error) => {
            log::error!("[CALL] camera capture could not start: {error}");
            let _ = ready.send(Err(error));
            return;
        }
    };
    let plan = SendPlan::new(source.size(), f64::from(source.fps()), controls.rate.load());
    let encoder = match CameraEncoder::new(&plan) {
        Ok(encoder) => encoder,
        Err(error) => {
            log::error!("[CALL] camera encoder could not start: {error}");
            source.stop();
            ticks.close();
            let _ = ready.send(Err(format!("the camera encoder could not start: {error}")));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    capture_frames(&mut source, controls, &timed, &ticks, plan, encoder);
    source.stop();
}

struct CaptureControls<'a> {
    stopping: &'a AtomicBool,
    keyframe: &'a AtomicBool,
    rate: &'a RateShare,
    diag: &'a crate::call_diag::CallVideo,
}

#[derive(Debug)]
struct SendPlan {
    full: (usize, usize),
    camera_fps: f64,
    setting: crate::video_rate::Setting,
    size: (usize, usize),
    every: u32,
}

impl SendPlan {
    fn new(full: (usize, usize), camera_fps: f64, setting: crate::video_rate::Setting) -> Self {
        let tier = setting.tier();
        let rounded = camera_fps.round().clamp(1.0, f64::from(u32::MAX)) as u32;
        Self {
            full,
            camera_fps,
            setting,
            size: crate::camera::fit_even(full, (tier.long_side, tier.short_side)),
            every: crate::video_rate::decimation(rounded, tier.fps),
        }
    }

    fn sent_fps(&self) -> f64 {
        self.camera_fps / f64::from(self.every)
    }

    fn frame_len(&self) -> usize {
        let (width, height) = self.size;
        width * height + 2 * (width / 2) * (height / 2)
    }

    fn describe(&self) -> String {
        format!(
            "{}x{} at {:.1} fps (one in {} camera frames), {} kbps",
            self.size.0,
            self.size.1,
            self.sent_fps(),
            self.every,
            self.setting.bitrate / 1000
        )
    }
}

struct CameraEncoder {
    encoder: openh264::encoder::Encoder,
    applied: Option<u32>,
    wanted: u32,
    refused: bool,
}

impl CameraEncoder {
    fn new(plan: &SendPlan) -> std::result::Result<Self, openh264::Error> {
        Ok(Self {
            encoder: video_encoder(plan.sent_fps(), plan.setting.tier().max_bitrate)?,
            applied: None,
            wanted: plan.setting.bitrate,
            refused: false,
        })
    }

    fn set_bitrate(&mut self, bitrate: u32) {
        self.wanted = bitrate;
    }

    fn encode(
        &mut self,
        planes: &Yuv420<'_>,
        keyframe: bool,
    ) -> std::result::Result<Vec<u8>, openh264::Error> {
        if keyframe {
            self.encoder.force_intra_frame();
        }
        let mut unit = vec![0x00, 0x00, 0x00, 0x01, 0x09, 0xF0];
        self.encoder.encode(planes)?.write_vec(&mut unit);
        if self.applied != Some(self.wanted) {
            if set_encoder_bitrate(&mut self.encoder, self.wanted) {
                self.applied = Some(self.wanted);
            } else if !self.refused {
                self.refused = true;
                log::warn!("[CALL] the camera encoder would not change its bitrate");
            }
        }
        Ok(unit)
    }
}

const KEYFRAME_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

fn video_encoder(
    fps: f64,
    bitrate: u32,
) -> std::result::Result<openh264::encoder::Encoder, openh264::Error> {
    use openh264::encoder::{
        BitRate, Encoder, EncoderConfig, FrameRate, IntraFramePeriod, Profile, RateControlMode,
    };
    let fps = fps.clamp(1.0, f64::from(VIDEO_FPS));
    let config = EncoderConfig::new()
        .profile(Profile::Baseline)
        .bitrate(BitRate::from_bps(bitrate))
        .rate_control_mode(RateControlMode::Bitrate)
        .max_frame_rate(FrameRate::from_hz(fps as f32))
        .intra_frame_period(IntraFramePeriod::from_num_frames(
            (fps * KEYFRAME_EVERY.as_secs_f64()).round() as u32,
        ))
        .skip_frames(false);
    Encoder::with_api_config(openh264::OpenH264API::from_source(), config)
}

fn set_encoder_bitrate(encoder: &mut openh264::encoder::Encoder, bitrate: u32) -> bool {
    let mut info = openh264_sys2::SBitrateInfo {
        iLayer: openh264_sys2::SPATIAL_LAYER_ALL,
        iBitrate: std::os::raw::c_int::try_from(bitrate).unwrap_or(std::os::raw::c_int::MAX),
    };
    let status = unsafe {
        encoder.raw_api().set_option(
            openh264_sys2::ENCODER_OPTION_BITRATE,
            (&raw mut info).cast::<std::os::raw::c_void>(),
        )
    };
    status == 0
}

fn capture_frames(
    source: &mut crate::camera::Source,
    controls: CaptureControls<'_>,
    timed: &async_channel::Sender<TimedVideoFrame>,
    ticks: &async_channel::Sender<VideoTick>,
    mut plan: SendPlan,
    mut encoder: CameraEncoder,
) {
    let mut bytes = vec![0u8; plan.frame_len()];
    let mut clock = FrameClock::new(Instant::now(), plan.sent_fps());
    let mut cadence = Cadence::new(plan.camera_fps);
    let mut countdown = 0u32;
    let mut resync = false;
    let mut resynced_at: Option<Instant> = None;
    log::info!(
        "[CALL] camera enabled size={}x{} sending {}",
        plan.full.0,
        plan.full.1,
        plan.describe()
    );
    loop {
        if !controls.stopping.load(Ordering::Relaxed) {
            log::info!("[CALL] camera disabled");
            return;
        }
        let wanted = controls.rate.load();
        if wanted.tier != plan.setting.tier {
            let next = SendPlan::new(plan.full, plan.camera_fps, wanted);
            match CameraEncoder::new(&next) {
                Ok(fresh) => {
                    encoder = fresh;
                    clock.respace(next.sent_fps());
                    plan = next;
                    bytes.resize(plan.frame_len(), 0);
                    countdown = 0;
                    log::info!("[CALL] camera now sends {}", plan.describe());
                }
                Err(error) => log::warn!("[CALL] the camera encoder could not restart: {error}"),
            }
        }
        plan.setting.bitrate = wanted.bitrate;
        encoder.set_bitrate(controls.rate.encoder_bitrate(wanted));

        let send = countdown == 0;
        let read = if send {
            source.read(&mut bytes, plan.size)
        } else {
            source.skip()
        };
        let captured = match read {
            crate::camera::Read::Frame(captured) => captured,
            crate::camera::Read::Idle => continue,
            crate::camera::Read::Ended => {
                log::warn!("[CALL] the camera stopped delivering frames");
                return;
            }
        };
        countdown = if send { plan.every - 1 } else { countdown - 1 };
        if let Some(measured) = cadence.observe(captured) {
            let next = SendPlan::new(plan.full, measured, plan.setting);
            if next.every != plan.every {
                match CameraEncoder::new(&next) {
                    Ok(fresh) => {
                        encoder = fresh;
                        clock.respace(next.sent_fps());
                        plan = next;
                        countdown = 0;
                        log::info!(
                            "[CALL] camera runs at {measured:.1} fps, sending {}",
                            plan.describe()
                        );
                    }
                    Err(error) => {
                        log::warn!("[CALL] the camera encoder could not restart: {error}")
                    }
                }
            } else {
                plan.camera_fps = measured;
                clock.respace(plan.sent_fps());
            }
        }
        if !send {
            continue;
        }

        let (width, height) = plan.size;
        let (luma_len, chroma_len) = (width * height, (width / 2) * (height / 2));
        let luma = &bytes[..luma_len];
        let chroma_u = &bytes[luma_len..luma_len + chroma_len];
        let chroma_v = &bytes[luma_len + chroma_len..luma_len + 2 * chroma_len];
        let planes = Yuv420 {
            y: luma,
            u: chroma_u,
            v: chroma_v,
            size: plan.size,
        };
        let resync_due = resync && resynced_at.is_none_or(|at| at.elapsed() >= RESYNC_GAP);
        let encode = !resync || resync_due;
        let keyframe = encode && (controls.keyframe.swap(false, Ordering::Relaxed) || resync_due);
        if resync_due {
            resynced_at = Some(Instant::now());
        }
        if encode {
            match encoder.encode(&planes, keyframe) {
                Ok(unit) => {
                    controls.diag.counters.sent(&unit);
                    controls.diag.sent.write(&unit);
                    let len = unit.len();
                    let captured_at =
                        whatsapp_rust::wacore::time::Instant::now() - captured.elapsed();
                    let frame = TimedVideoFrame::builder()
                        .data(unit)
                        .timestamp(clock.stamp(captured))
                        .captured_at(captured_at)
                        .build();
                    if timed.try_send(frame).is_err() {
                        resync = true;
                        controls.rate.note_queue_drop();
                    } else {
                        controls.rate.note_sent(len);
                        if keyframe {
                            resync = false;
                        }
                    }
                }
                Err(error) => log::warn!("[CALL] camera frame could not be encoded: {error}"),
            }
        }

        let image = crate::video::rgb_image(
            luma,
            chroma_u,
            chroma_v,
            (width, width / 2, width / 2),
            (width, height),
            preview_size(plan.size),
            0,
        );
        let _ = ticks.try_send(VideoTick::Local(Arc::new(image)));
    }
}

struct Yuv420<'a> {
    y: &'a [u8],
    u: &'a [u8],
    v: &'a [u8],
    size: (usize, usize),
}

impl openh264::formats::YUVSource for Yuv420<'_> {
    fn dimensions(&self) -> (usize, usize) {
        self.size
    }

    fn strides(&self) -> (usize, usize, usize) {
        (self.size.0, self.size.0 / 2, self.size.0 / 2)
    }

    fn y(&self) -> &[u8] {
        self.y
    }

    fn u(&self) -> &[u8] {
        self.u
    }

    fn v(&self) -> &[u8] {
        self.v
    }
}

fn decode_remote(
    frames: async_channel::Receiver<VideoFrame>,
    ticks: async_channel::Sender<VideoTick>,
    diag: Arc<crate::call_diag::CallVideo>,
) {
    let spawned = std::thread::Builder::new()
        .name("conversations-remote-video".to_owned())
        .spawn(move || {
            use openh264::formats::YUVSource as _;

            let mut streams: std::collections::HashMap<Option<Jid>, RemoteStream> =
                std::collections::HashMap::new();
            let mut order: std::collections::VecDeque<Option<Jid>> =
                std::collections::VecDeque::new();
            let mut profile = None;
            let mut size = (0, 0);
            while let Ok(frame) = frames.recv_blocking() {
                diag.received.write(&frame.data);
                if let Some(seen) = crate::call_diag::stream_profile(&frame.data)
                    && profile != Some(seen)
                {
                    profile = Some(seen);
                    log::info!(
                        "[CALL] the peer's video is H.264 {} (profile_idc={} constraints=0x{:02x} level_idc={})",
                        seen.name(),
                        seen.profile,
                        seen.constraints,
                        seen.level
                    );
                }
                let key = frame.sender.as_ref().map(Jid::to_non_ad);
                if !streams.contains_key(&key) {
                    let Ok(decoder) = openh264::decoder::Decoder::new() else {
                        log::error!("[CALL] remote video decoder could not start");
                        return;
                    };
                    if order.len() >= MAX_REMOTE_STREAMS
                        && let Some(oldest) = order.pop_front()
                    {
                        streams.remove(&oldest);
                    }
                    order.push_back(key.clone());
                    streams.insert(
                        key.clone(),
                        RemoteStream {
                            decoder,
                            started: false,
                            waiting: FirstKeyframe::default(),
                            orientation: 0,
                        },
                    );
                }
                let Some(stream) = streams.get_mut(&key) else {
                    continue;
                };
                if !stream.started {
                    if !frame.keyframe {
                        if stream.waiting.ask(Instant::now()) {
                            let _ = ticks.try_send(VideoTick::Lost);
                        }
                        continue;
                    }
                    stream.started = true;
                }
                let orientation = frame.orientation & 0x03;
                if orientation != stream.orientation {
                    stream.orientation = orientation;
                    log::info!(
                        "[CALL] remote camera orientation is {} degrees",
                        orientation as u32 * 90
                    );
                }
                let turns = crate::video::orientation_turns(orientation);
                match stream.decoder.decode(&frame.data) {
                    Ok(Some(decoded)) => {
                        let (width, height) = decoded.dimensions();
                        if width == 0 || height == 0 {
                            continue;
                        }
                        diag.counters.decoded();
                        if (width, height) != size {
                            size = (width, height);
                            log::info!("[CALL] the peer's video decodes at {width}x{height}");
                        }
                        let out = if key.is_some() {
                            tile_picture((width, height))
                        } else {
                            (width, height)
                        };
                        let image = Arc::new(crate::video::rgb_image(
                            decoded.y(),
                            decoded.u(),
                            decoded.v(),
                            decoded.strides(),
                            (width, height),
                            out,
                            turns,
                        ));
                        let tick = match key {
                            Some(sender) => VideoTick::RemoteFrom { sender, image },
                            None => VideoTick::Remote(image),
                        };
                        let _ = ticks.try_send(tick);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        diag.counters.undecodable();
                        log::debug!("[CALL] remote video frame was not decodable: {error}");
                        let _ = ticks.try_send(VideoTick::Lost);
                    }
                }
            }
        });
    if let Err(error) = spawned {
        log::error!("[CALL] remote video decoder could not start: {error}");
    }
}

const RTCP_PAYLOAD_SPECIFIC: u8 = 206;

fn log_rate_change(call_id: &str, change: RateChange) {
    use crate::video_rate::Reason;
    let reason = match change.reason {
        Reason::Loss(loss) => format!("the peer lost {:.0}% of it", loss * 100.0),
        Reason::Clean => "the peer reports a clean path".to_owned(),
        Reason::SendDrops => "video was dropped before it was sent".to_owned(),
        Reason::CaptureDrops => "camera frames backed up before the engine".to_owned(),
        Reason::Estimate(bitrate) => format!("the peer can take {} kbps", bitrate / 1000),
        Reason::Receiving(bitrate) => {
            format!("the peer receives only {} kbps", bitrate / 1000)
        }
        Reason::Delay(queued) => format!(
            "the round trip stood {} ms above its shortest",
            queued.as_millis()
        ),
    };
    let level = if change.from.tier != change.to.tier || change.reason != Reason::Clean {
        log::Level::Info
    } else {
        log::Level::Debug
    };
    log::log!(
        level,
        "[CALL] video rate call_id={call_id} {} kbps {} -> {} kbps {} ({reason})",
        change.from.bitrate / 1000,
        change.from.tier().name,
        change.to.bitrate / 1000,
        change.to.tier().name
    );
}

#[derive(Debug, Default)]
struct FirstKeyframe {
    asked: Option<Instant>,
}

impl FirstKeyframe {
    fn ask(&mut self, now: Instant) -> bool {
        if self
            .asked
            .is_some_and(|at| now.duration_since(at) < FIRST_KEYFRAME_RETRY)
        {
            return false;
        }
        if self.asked.is_none() {
            log::info!("[CALL] the peer's video began without a keyframe; asking for one");
        }
        self.asked = Some(now);
        true
    }
}

#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the call was cancelled before it was placed")
    }
}

impl std::error::Error for Cancelled {}

pub const GROUP_CALLS_ENABLED: bool = true;

#[cfg(test)]
thread_local! {
    static GROUP_CALLS_OVERRIDE: std::cell::Cell<Option<bool>> =
        const { std::cell::Cell::new(None) };
}

pub fn group_calls_enabled() -> bool {
    #[cfg(test)]
    if let Some(enabled) = GROUP_CALLS_OVERRIDE.with(std::cell::Cell::get) {
        return enabled;
    }
    GROUP_CALLS_ENABLED
}

#[cfg(test)]
#[must_use]
pub fn override_group_calls(enabled: bool) -> GroupCallsOverride {
    GroupCallsOverride(GROUP_CALLS_OVERRIDE.with(|cell| cell.replace(Some(enabled))))
}

#[cfg(test)]
pub struct GroupCallsOverride(Option<bool>);

#[cfg(test)]
impl Drop for GroupCallsOverride {
    fn drop(&mut self) {
        GROUP_CALLS_OVERRIDE.with(|cell| cell.set(self.0));
    }
}

pub const CALL_LINKS_OFF: &str = "Conversations can't join group calls yet: open the link on your phone.";

pub const GROUP_CALLS_NOT_ENABLED: &str = "WhatsApp hasn't turned on group calls from a computer for your account yet. Ask someone in the group to call it, and answer here.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupRefusal {
    pub not_enabled: bool,
    pub detail: String,
}

impl GroupRefusal {
    pub fn of(error: &whatsapp_rust::CallError, gate: Option<bool>) -> Self {
        let detail = error.to_string();
        let not_enabled = match error {
            whatsapp_rust::CallError::Response(message) => {
                message.contains("error 427") || gate == Some(false)
            }
            _ => false,
        };
        Self {
            not_enabled,
            detail,
        }
    }
}

static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn next_generation() -> u64 {
    GENERATION.fetch_add(1, Ordering::Relaxed) + 1
}

pub struct Call {
    generation: u64,
    call_id: String,
    chat: String,
    direction: CallDirection,
    video: bool,
    phase: CallPhase,
    started: Option<Instant>,
    outcome: Option<CallOutcome>,
    peer_audio: Option<PeerAudio>,
    incoming: Option<Box<IncomingCall>>,
    handle: Option<Arc<CallHandle>>,
    media_ready: bool,
    mic: Option<AudioInput>,
    speaker: Option<AudioOutput>,
    video_pipe: Option<VideoPipeline>,
    remote_video: bool,
    microphone: Option<String>,
    speaker_device: Option<String>,
    camera: Option<String>,
    lost_devices: Vec<LostDevice>,
    camera_wanted: bool,
    peer_video_request: Option<whatsapp_rust::voip::VideoUpgradeToken>,
    began: i64,
    rang: std::time::Instant,
    group: Option<GroupRoster>,
    join_task: Option<tokio::task::AbortHandle>,
}

#[derive(Clone, Debug, Default)]
struct GroupRoster {
    caller: Option<Jid>,
    transaction: Option<u32>,
    participants: Vec<GroupCallParticipant>,
    video: Vec<Jid>,
    link: bool,
    own: Vec<Jid>,
    seen: Vec<GroupCallParticipant>,
    hands: Vec<Jid>,
    reactions: Vec<(Jid, String)>,
    my_hand: bool,
}

fn same_person(first: &GroupCallParticipant, second: &GroupCallParticipant) -> bool {
    let ids = |person: &GroupCallParticipant| {
        std::iter::once(person.jid.to_non_ad()).chain(person.pn.as_ref().map(Jid::to_non_ad))
    };
    let theirs: Vec<Jid> = ids(second).collect();
    ids(first).any(|id| theirs.contains(&id))
}

impl GroupRoster {
    fn others_joined(&self) -> bool {
        self.participants.iter().any(|person| {
            let ours = |own: &Jid| {
                person.jid.user == own.user
                    || person.pn.as_ref().is_some_and(|pn| pn.user == own.user)
            };
            person.is_connected() && !self.own.iter().any(ours)
        })
    }

    fn note_joined(&mut self, update: &GroupCallUpdate) {
        for person in &update.participants {
            if !person.is_connected() {
                continue;
            }
            if self.seen.iter().any(|known| same_person(known, person)) {
                continue;
            }
            self.seen.push(person.clone());
        }
    }

    fn of_offer(incoming: &IncomingCall) -> Option<Self> {
        let named = matches!(
            &incoming.action,
            CallAction::Offer {
                group_jid: Some(_),
                ..
            }
        );
        if incoming.group.is_none() && !named {
            return None;
        }
        let mut roster = Self {
            caller: Some(offer_caller(incoming)),
            ..Self::default()
        };
        if let Some(update) = incoming.group.as_deref() {
            roster.apply(update);
        }
        Some(roster)
    }

    fn apply(&mut self, update: &GroupCallUpdate) -> bool {
        if self
            .transaction
            .is_some_and(|applied| update.transaction_id < applied)
        {
            return false;
        }
        self.transaction = Some(update.transaction_id);
        self.note_joined(update);
        if self.participants == update.participants {
            return false;
        }
        self.participants = update.participants.clone();
        let participants = &self.participants;
        self.video.retain(|jid| {
            participants
                .iter()
                .any(|person| &person.jid.to_non_ad() == jid && person.is_connected())
        });
        true
    }

    fn member(&self, sender: &Jid) -> Option<&GroupCallParticipant> {
        let same = |jid: &Jid| jid.user == sender.user && jid.server == sender.server;
        self.participants
            .iter()
            .find(|person| same(&person.jid) || person.pn.as_ref().is_some_and(same))
    }

    fn picture_from(&mut self, sender: &Jid) -> Option<(String, bool)> {
        let person = self.member(sender)?;
        let (jid, id) = (person.jid.to_non_ad(), participant_id(person));
        let first = !self.video.contains(&jid);
        if first {
            self.video.push(jid);
        }
        Some((id, first))
    }

    fn video_stopped(&mut self, source: &Jid) -> bool {
        let Some(jid) = self.member(source).map(|person| person.jid.to_non_ad()) else {
            return false;
        };
        let before = self.video.len();
        self.video.retain(|known| known != &jid);
        self.video.len() != before
    }

    fn person_id(&self, who: &Jid) -> String {
        self.member(who)
            .map(participant_id)
            .unwrap_or_else(|| who.to_non_ad_string())
    }

    fn set_hand(&mut self, who: &Jid, raised: bool) -> bool {
        let who = who.to_non_ad();
        let known = self.hands.contains(&who);
        match (raised, known) {
            (true, false) => self.hands.push(who),
            (false, true) => self.hands.retain(|hand| hand != &who),
            _ => return false,
        }
        true
    }

    fn set_reaction(&mut self, who: &Jid, emoji: Option<String>) -> bool {
        let who = who.to_non_ad();
        self.reactions.retain(|(person, _)| person != &who);
        if let Some(emoji) = emoji.filter(|emoji| !emoji.is_empty()) {
            self.reactions.push((who, emoji));
        }
        true
    }

    fn view(&self) -> GroupCall {
        GroupCall {
            hands: self.hands.iter().map(|who| self.person_id(who)).collect(),
            reactions: self
                .reactions
                .iter()
                .map(|(who, emoji)| (self.person_id(who), emoji.clone()))
                .collect(),
            my_hand: self.my_hand,
            link: self.link,
            caller: self.caller.as_ref().map(Jid::to_non_ad_string),
            participants: self
                .participants
                .iter()
                .map(|person| Participant {
                    id: participant_id(person),
                    joined: person.is_connected(),
                    video: self.video.contains(&person.jid.to_non_ad()),
                })
                .collect(),
        }
    }
}

fn participant_id(person: &GroupCallParticipant) -> String {
    person.pn.as_ref().unwrap_or(&person.jid).to_non_ad_string()
}

fn offer_caller(incoming: &IncomingCall) -> Jid {
    let from_service = matches!(incoming.from.server, whatsapp_rust::prelude::Server::Call);
    let caller = if from_service {
        incoming.participant.as_ref()
    } else {
        Some(&incoming.from)
    };
    caller
        .unwrap_or_else(|| incoming.action.call_creator())
        .to_non_ad()
}

pub fn offer_group(incoming: &IncomingCall) -> Option<Jid> {
    match &incoming.action {
        CallAction::Offer {
            group_jid: Some(group),
            ..
        } => Some(group.clone()),
        _ => incoming
            .group
            .as_deref()
            .and_then(|update| update.group_jid.clone()),
    }
}

pub fn offer_is_group(incoming: &IncomingCall) -> bool {
    GroupRoster::of_offer(incoming).is_some()
}

impl Call {
    #[allow(clippy::too_many_arguments)]
    pub async fn place(
        client: &Arc<Client>,
        generation: u64,
        chat: String,
        video: bool,
        microphone: Option<String>,
        speaker: Option<String>,
        camera: Option<String>,
        cancel: &AtomicBool,
    ) -> Result<(Self, Option<async_channel::Receiver<VideoTick>>)> {
        let peer: Jid = chat
            .parse()
            .map_err(|error| anyhow!("not a WhatsApp JID: {error}"))?;
        if let Some(missing) =
            missing_audio_device_off_thread(microphone.clone(), speaker.clone()).await
        {
            return Err(anyhow!("no {missing} is available; a call needs one"));
        }
        let mut pipe = None;
        if video {
            match VideoPipeline::start(camera.clone(), "").await {
                Ok((pipeline, frames)) => pipe = Some((pipeline, frames)),
                Err(error) => log::warn!("[CALL] video pipeline could not start: {error}"),
            }
        }
        require_video(video, pipe.is_some())?;
        if cancel.load(Ordering::Relaxed) {
            return Err(Cancelled.into());
        }
        let far_end = crate::call_audio::FarEnd::new();
        let (mic, mic_rx) = AudioInput::spawn(microphone.clone(), &far_end);
        let (output, output_tx) = AudioOutput::spawn(speaker.clone(), &far_end);

        let voip = client.voip();
        let builder = voip.call(&peer).audio(mic_rx, output_tx);
        let placed = match &pipe {
            Some((pipeline, _)) => {
                builder
                    .video(pipeline.source(), pipeline.sink())
                    .start()
                    .await
            }
            None => builder.start().await,
        };
        let handle = match placed {
            Ok(handle) => Arc::new(handle),
            Err(error) => return Err(anyhow!("WhatsApp refused the call: {error}")),
        };
        log::info!(
            "[CALL] outgoing created call_id={} video={}",
            handle.call_id(),
            pipe.is_some()
        );

        let (video_pipe, frames) = match pipe {
            Some((pipeline, frames)) => (Some(pipeline), Some(frames)),
            None => (None, None),
        };
        Ok((
            Self {
                generation,
                call_id: handle.call_id().to_owned(),
                chat,
                direction: CallDirection::Outgoing,
                video: video_pipe.is_some(),
                phase: CallPhase::Dialing,
                started: None,
                outcome: None,
                peer_audio: None,
                incoming: None,
                handle: Some(handle),
                media_ready: false,
                mic: Some(mic),
                speaker: Some(output),
                camera_wanted: video_pipe
                    .as_ref()
                    .is_some_and(VideoPipeline::camera_running),
                peer_video_request: None,
                began: crate::util::now(),
                rang: std::time::Instant::now(),
                video_pipe,
                remote_video: false,
                microphone,
                speaker_device: speaker,
                camera,
                lost_devices: Vec::new(),
                group: None,
                join_task: None,
            },
            frames,
        ))
    }

    pub fn ringing(chat: String, incoming: Box<IncomingCall>, video: bool) -> Self {
        let call_id = incoming.action.call_id().to_owned();
        let group = GroupRoster::of_offer(&incoming);
        log::info!(
            "[CALL] incoming offer call_id={call_id} video={video} group={} participants={}",
            group.is_some(),
            group.as_ref().map_or(0, |roster| roster.participants.len())
        );
        Self {
            generation: next_generation(),
            call_id,
            chat,
            direction: CallDirection::Incoming,
            video,
            phase: CallPhase::Incoming,
            started: None,
            outcome: None,
            peer_audio: None,
            incoming: Some(incoming),
            handle: None,
            media_ready: false,
            mic: None,
            speaker: None,
            video_pipe: None,
            remote_video: false,
            microphone: None,
            speaker_device: None,
            camera: None,
            lost_devices: Vec::new(),
            camera_wanted: false,
            peer_video_request: None,
            began: crate::util::now(),
            rang: std::time::Instant::now(),
            group,
            join_task: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn join_link(
        client: &Arc<Client>,
        generation: u64,
        token: String,
        video: bool,
        camera: Option<String>,
        cancel: &AtomicBool,
        done: async_channel::Sender<std::result::Result<CallHandle, String>>,
    ) -> Result<(Self, Option<async_channel::Receiver<VideoTick>>)> {
        if let Some(missing) = missing_audio_device_off_thread(None, None).await {
            return Err(anyhow!("no {missing} is available; a call needs one"));
        }
        let mut pipe = None;
        if video {
            match VideoPipeline::start(camera.clone(), "").await {
                Ok((pipeline, frames)) => pipe = Some((pipeline, frames)),
                Err(error) => log::warn!("[CALL] video pipeline could not start: {error}"),
            }
        }
        require_video(video, pipe.is_some())?;
        if cancel.load(Ordering::Relaxed) {
            return Err(Cancelled.into());
        }
        let far_end = crate::call_audio::FarEnd::new();
        let (mic, mic_rx) = AudioInput::spawn(None, &far_end);
        let (output, output_tx) = AudioOutput::spawn(None, &far_end);
        let endpoints = pipe
            .as_ref()
            .map(|(pipeline, _)| (pipeline.source(), pipeline.sink()));
        let client = Arc::clone(client);
        let task = tokio::spawn(async move {
            let media = if video {
                whatsapp_rust::types::group_call::CallLinkMedia::Video
            } else {
                whatsapp_rust::types::group_call::CallLinkMedia::Audio
            };
            let voip = client.voip();
            let builder = voip.call_link(&token, media).audio(mic_rx, output_tx);
            let joined = match endpoints {
                Some((source, sink)) => builder.video(source, sink).start().await,
                None => builder.start().await,
            };
            let _ = done.send(joined.map_err(|error| error.to_string())).await;
        });
        log::info!("[CALL] joining a call link video={video}");
        let (video_pipe, frames) = match pipe {
            Some((pipeline, frames)) => (Some(pipeline), Some(frames)),
            None => (None, None),
        };
        Ok((
            Self {
                generation,
                call_id: String::new(),
                chat: String::new(),
                direction: CallDirection::Outgoing,
                video: video_pipe.is_some(),
                phase: CallPhase::Connecting,
                started: None,
                outcome: None,
                peer_audio: None,
                incoming: None,
                handle: None,
                media_ready: false,
                mic: Some(mic),
                speaker: Some(output),
                camera_wanted: video_pipe
                    .as_ref()
                    .is_some_and(VideoPipeline::camera_running),
                peer_video_request: None,
                began: crate::util::now(),
                rang: std::time::Instant::now(),
                video_pipe,
                remote_video: false,
                microphone: None,
                speaker_device: None,
                camera,
                lost_devices: Vec::new(),
                group: Some(GroupRoster {
                    link: true,
                    ..GroupRoster::default()
                }),
                join_task: Some(task.abort_handle()),
            },
            frames,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn place_group(
        client: &Arc<Client>,
        generation: u64,
        chat: String,
        video: bool,
        camera: Option<String>,
        cancel: &AtomicBool,
        done: async_channel::Sender<std::result::Result<CallHandle, GroupRefusal>>,
        people: Vec<Jid>,
    ) -> Result<(Self, Option<async_channel::Receiver<VideoTick>>)> {
        let group: Jid = if people.is_empty() {
            chat.parse().map_err(|error| anyhow!("not a WhatsApp JID: {error}"))?
        } else {
            people[0].clone()
        };
        if let Some(missing) = missing_audio_device_off_thread(None, None).await {
            return Err(anyhow!("no {missing} is available; a call needs one"));
        }
        let mut pipe = None;
        if video {
            match VideoPipeline::start(camera.clone(), "").await {
                Ok((pipeline, frames)) => pipe = Some((pipeline, frames)),
                Err(error) => log::warn!("[CALL] video pipeline could not start: {error}"),
            }
        }
        require_video(video, pipe.is_some())?;
        if cancel.load(Ordering::Relaxed) {
            return Err(Cancelled.into());
        }
        let far_end = crate::call_audio::FarEnd::new();
        let (mic, mic_rx) = AudioInput::spawn(None, &far_end);
        let (output, output_tx) = AudioOutput::spawn(None, &far_end);
        let endpoints = pipe
            .as_ref()
            .map(|(pipeline, _)| (pipeline.source(), pipeline.sink()));
        let own = [client.lid(), client.pn()]
            .into_iter()
            .flatten()
            .map(|jid| jid.to_non_ad())
            .collect();
        let client = Arc::clone(client);
        let task = tokio::spawn(async move {
            let gate = client
                .ab_prop_enabled(whatsapp_rust::wacore::iq::abprops::web::ENABLE_WEB_GROUP_CALLING)
                .await;
            log::info!(
                "[CALL] starting a group call video={video} group calling enabled={}",
                gate.map_or("unknown".to_owned(), |gate| gate.to_string())
            );
            let voip = client.voip();
            let started = if people.is_empty() {
                let builder = voip.group_call_by_id(&group).audio(mic_rx, output_tx);
                match endpoints {
                    Some((source, sink)) => builder.video(source, sink).start().await,
                    None => builder.start().await,
                }
            } else {
                let builder = voip.group_call(&people).audio(mic_rx, output_tx);
                match endpoints {
                    Some((source, sink)) => builder.video(source, sink).start().await,
                    None => builder.start().await,
                }
            };
            let started = started.map_err(|error| {
                let refusal = GroupRefusal::of(&error, gate);
                log::warn!(
                    "[CALL] WhatsApp refused the group call: {} not_enabled={} (whatsapp-rust does not report the call service's error code)",
                    refusal.detail,
                    refusal.not_enabled
                );
                refusal
            });
            let _ = done.send(started).await;
        });
        let (video_pipe, frames) = match pipe {
            Some((pipeline, frames)) => (Some(pipeline), Some(frames)),
            None => (None, None),
        };
        Ok((
            Self {
                generation,
                call_id: String::new(),
                chat,
                direction: CallDirection::Outgoing,
                video: video_pipe.is_some(),
                phase: CallPhase::Dialing,
                started: None,
                outcome: None,
                peer_audio: None,
                incoming: None,
                handle: None,
                media_ready: false,
                mic: Some(mic),
                speaker: Some(output),
                camera_wanted: video_pipe
                    .as_ref()
                    .is_some_and(VideoPipeline::camera_running),
                peer_video_request: None,
                began: crate::util::now(),
                rang: std::time::Instant::now(),
                video_pipe,
                remote_video: false,
                microphone: None,
                speaker_device: None,
                camera,
                lost_devices: Vec::new(),
                group: Some(GroupRoster {
                    own,
                    ..GroupRoster::default()
                }),
                join_task: Some(task.abort_handle()),
            },
            frames,
        ))
    }

    pub fn group_started(
        &mut self,
        started: std::result::Result<CallHandle, GroupRefusal>,
    ) -> Option<CallUpdate> {
        self.join_task = None;
        if !self.phase.is_live() {
            return None;
        }
        match started {
            Ok(handle) => {
                self.call_id = handle.call_id().to_owned();
                if let Some(state) = handle.group_state()
                    && let Some(update) = state.snapshot()
                    && let Some(roster) = self.group.as_mut()
                {
                    roster.apply(update);
                }
                self.handle = Some(Arc::new(handle));
                log::info!(
                    "[CALL] group call started call_id={} listed={}",
                    self.call_id,
                    self.group
                        .as_ref()
                        .map_or(0, |roster| roster.participants.len())
                );
                self.someone_answered().or_else(|| Some(self.update()))
            }
            Err(refusal) => self.fail(format!("the group call was refused: {}", refusal.detail)),
        }
    }

    fn someone_answered(&mut self) -> Option<CallUpdate> {
        let roster = self.group.as_ref()?;
        if self.direction != CallDirection::Outgoing
            || roster.link
            || !matches!(self.phase, CallPhase::Dialing | CallPhase::Ringing)
            || !roster.others_joined()
        {
            return None;
        }
        log::info!(
            "[CALL] someone joined the group call call_id={}",
            self.call_id
        );
        self.phase = CallPhase::Connecting;
        self.became_active().or_else(|| Some(self.update()))
    }

    pub fn link_joined(
        &mut self,
        joined: std::result::Result<CallHandle, String>,
    ) -> Option<CallUpdate> {
        self.join_task = None;
        if !self.phase.is_live() {
            return None;
        }
        match joined {
            Ok(handle) => {
                self.call_id = handle.call_id().to_owned();
                if let Some(state) = handle.group_state()
                    && let Some(update) = state.snapshot()
                    && let Some(roster) = self.group.as_mut()
                {
                    roster.apply(update);
                }
                self.handle = Some(Arc::new(handle));
                log::info!("[CALL] joined a call link call_id={}", self.call_id);
                self.phase = CallPhase::Accepted;
                self.became_active().or_else(|| Some(self.update()))
            }
            Err(error) => self.fail(format!("the call link could not be joined: {error}")),
        }
    }

    #[cfg(test)]
    pub(crate) fn test_snapshot(chat: &str) -> Self {
        Self {
            generation: next_generation(),
            call_id: "test-call".to_owned(),
            chat: chat.to_owned(),
            direction: CallDirection::Incoming,
            video: false,
            phase: CallPhase::Incoming,
            started: None,
            outcome: None,
            peer_audio: None,
            incoming: None,
            handle: None,
            media_ready: false,
            mic: None,
            speaker: None,
            video_pipe: None,
            remote_video: false,
            microphone: None,
            speaker_device: None,
            camera: None,
            lost_devices: Vec::new(),
            camera_wanted: false,
            peer_video_request: None,
            began: crate::util::now(),
            rang: std::time::Instant::now(),
            group: None,
            join_task: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn test_answered(chat: &str) -> Self {
        Self {
            phase: CallPhase::Accepted,
            ..Self::test_snapshot(chat)
        }
    }

    pub fn answerable(&self) -> bool {
        self.incoming.is_some()
    }

    pub fn call_id(&self) -> &str {
        &self.call_id
    }

    pub fn chat(&self) -> &str {
        &self.chat
    }

    pub fn phase(&self) -> CallPhase {
        self.phase
    }

    pub fn is_video(&self) -> bool {
        self.video
    }

    pub fn handle(&self) -> Option<Arc<CallHandle>> {
        self.handle.clone()
    }

    pub fn update(&self) -> CallUpdate {
        CallUpdate {
            generation: self.generation,
            chat: self.chat.clone(),
            direction: self.direction,
            video: self.video,
            phase: self.phase,
            started: self.started,
            muted: self.handle.as_ref().is_some_and(|handle| handle.is_muted()),
            camera_on: self
                .video_pipe
                .as_ref()
                .is_some_and(VideoPipeline::camera_running),
            remote_video: self.remote_video,
            video_requested: self.peer_video_request.is_some(),
            outcome: self.outcome,
            peer_audio: self.peer_audio,
            lost_devices: self.lost_devices.clone(),
            microphone: self.microphone.clone(),
            speaker: self.speaker_device.clone(),
            camera: self.camera.clone(),
            group: self.group.as_ref().map(GroupRoster::view),
        }
    }

    pub fn is_group(&self) -> bool {
        self.group.is_some()
    }

    pub fn began(&self) -> i64 {
        self.began
    }

    pub fn carried_video(&self) -> bool {
        self.video
    }

    pub fn group_people(&self) -> Option<Vec<String>> {
        self.group.as_ref().map(|roster| {
            roster
                .seen
                .iter()
                .map(participant_id)
                .collect::<Vec<String>>()
        })
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn set_lost_devices(&mut self, lost: Vec<LostDevice>) {
        self.lost_devices = lost;
    }

    pub fn take_stream_fallbacks(&mut self) -> Vec<(DeviceKind, String)> {
        let mut lost = Vec::new();
        if self
            .mic
            .as_ref()
            .is_some_and(|mic| mic.fell_back.try_recv().is_ok())
            && let Some(device) = self.microphone.take()
        {
            lost.push((DeviceKind::Microphone, device));
        }
        if self
            .speaker
            .as_ref()
            .is_some_and(|speaker| speaker.fell_back.try_recv().is_ok())
            && let Some(device) = self.speaker_device.take()
        {
            lost.push((DeviceKind::Speaker, device));
        }
        lost
    }

    pub async fn verify_devices(&mut self, list: &DeviceList) -> Vec<(DeviceKind, String)> {
        let mut lost = Vec::new();
        if !self.phase.is_live() {
            return lost;
        }
        if let Some(device) = self.microphone.clone()
            && !list.microphones.is_empty()
            && !list.microphones.iter().any(|known| known.id == device)
        {
            self.set_microphone(None);
            lost.push((DeviceKind::Microphone, device));
        }
        if let Some(device) = self.speaker_device.clone()
            && !list.speakers.is_empty()
            && !list.speakers.iter().any(|known| known.id == device)
        {
            self.set_speaker(None);
            lost.push((DeviceKind::Speaker, device));
        }
        if let Some(device) = self.camera.clone()
            && !list.cameras.is_empty()
            && !list.cameras.iter().any(|known| known.id == device)
        {
            self.camera = None;
            lost.push((DeviceKind::Camera, device));
            if self
                .video_pipe
                .as_ref()
                .is_some_and(VideoPipeline::camera_running)
            {
                if let Err(error) = self.set_camera(false).await {
                    log::warn!("[CALL] the peer was not told the camera is gone: {error}");
                }
            } else {
                self.camera_wanted = false;
            }
        }
        lost
    }

    pub fn camera_stalled(&self) -> bool {
        self.camera_wanted
            && self.handle.is_some()
            && self
                .video_pipe
                .as_ref()
                .is_some_and(|pipe| !pipe.camera_running())
    }

    pub fn selections(&self) -> (Option<String>, Option<String>, Option<String>) {
        (
            self.microphone.clone(),
            self.speaker_device.clone(),
            self.camera.clone(),
        )
    }

    pub async fn answer(
        &mut self,
        client: &Arc<Client>,
        microphone: Option<String>,
        speaker: Option<String>,
        camera: Option<String>,
    ) -> Result<Option<async_channel::Receiver<VideoTick>>> {
        let Some(incoming) = self.incoming.clone() else {
            return Err(anyhow!("nothing is ringing"));
        };
        if let Some(missing) =
            missing_audio_device_off_thread(microphone.clone(), speaker.clone()).await
        {
            return Err(anyhow!("no {missing} is available; a call needs one"));
        }
        let mut pipe = None;
        if self.video {
            match VideoPipeline::start(camera.clone(), &self.call_id).await {
                Ok((pipeline, frames)) => pipe = Some((pipeline, frames)),
                Err(error) => log::warn!("[CALL] video pipeline could not start: {error}"),
            }
        }
        require_video(self.video, pipe.is_some())?;
        let far_end = crate::call_audio::FarEnd::new();
        let (mic, mic_rx) = AudioInput::spawn(microphone.clone(), &far_end);
        let (output, output_tx) = AudioOutput::spawn(speaker.clone(), &far_end);

        let voip = client.voip();
        self.incoming = None;
        let builder = voip.accept(&incoming).audio(mic_rx, output_tx);
        let accepted = match &pipe {
            Some((pipeline, _)) => {
                builder
                    .video(pipeline.source(), pipeline.sink())
                    .start()
                    .await
            }
            None => builder.start().await,
        };
        let handle = match accepted {
            Ok(handle) => Arc::new(handle),
            Err(error) => return Err(anyhow!("WhatsApp refused the answer: {error}")),
        };
        log::info!("[CALL] accepted call_id={}", handle.call_id());
        self.call_id = handle.call_id().to_owned();
        self.handle = Some(handle);
        self.mic = Some(mic);
        self.speaker = Some(output);
        self.microphone = microphone;
        self.speaker_device = speaker;
        self.camera = camera;
        self.video &= pipe.is_some();
        self.camera_wanted = pipe
            .as_ref()
            .is_some_and(|(pipeline, _)| pipeline.camera_running());
        self.phase = CallPhase::Accepted;
        log::info!("[CALL] accepted locally call_id={}", self.call_id);
        self.became_active();
        let frames = match pipe {
            Some((pipeline, frames)) => {
                self.video_pipe = Some(pipeline);
                Some(frames)
            }
            None => None,
        };
        Ok(frames)
    }

    pub async fn abandon(&mut self, client: &Arc<Client>) -> CallUpdate {
        if let Some(incoming) = self.incoming.take()
            && let Err(error) = client.voip().reject(&incoming).await
        {
            log::warn!("[CALL] the offer could not be refused: {error}");
        }
        self.cleanup();
        self.phase = CallPhase::Failed;
        self.outcome = Some(CallOutcome::Failed);
        self.update()
    }

    pub async fn decline(&mut self, client: &Arc<Client>) -> Result<()> {
        let Some(incoming) = self.incoming.clone() else {
            return Err(anyhow!("nothing is ringing"));
        };
        log::info!("[CALL] rejecting call_id={}", self.call_id);
        client
            .voip()
            .reject(&incoming)
            .await
            .map_err(|error| anyhow!("WhatsApp refused the rejection: {error}"))?;
        self.incoming = None;
        self.phase = CallPhase::Ended;
        self.outcome = Some(CallOutcome::Declined);
        Ok(())
    }

    pub async fn hangup(&mut self, client: Option<&Arc<Client>>) -> CallUpdate {
        if let Some(handle) = self.handle.clone() {
            log::info!("[CALL] ending call_id={}", handle.call_id());
            let outcome = handle.terminate().await;
            log::info!(
                "[CALL] terminate outcome {outcome:?} peer_notified={}",
                outcome.peer_notified()
            );
        } else if let Some((client, incoming)) = client.zip(self.incoming.clone()) {
            log::info!("[CALL] declining ringing call_id={}", self.call_id);
            let _ = client.voip().reject(&incoming).await;
        }
        let connected = self.started.is_some();
        let was_live = self.phase.is_live();
        self.cleanup();
        if was_live {
            self.phase = CallPhase::Ended;
            self.outcome = Some(if connected {
                CallOutcome::Answered
            } else if self.direction == CallDirection::Incoming {
                CallOutcome::Missed
            } else {
                CallOutcome::NoAnswer
            });
        }
        self.update()
    }

    pub fn cleanup(&mut self) {
        if let Some(task) = self.join_task.take() {
            task.abort();
        }
        if let Some(mut pipe) = self.video_pipe.take() {
            pipe.shutdown();
        }
        if let Some(mut mic) = self.mic.take() {
            mic.stop();
        }
        if let Some(mut speaker) = self.speaker.take() {
            speaker.stop();
        }
        self.handle = None;
        self.incoming = None;
        log::info!("[CALL] cleanup complete call_id={}", self.call_id);
    }

    pub fn signaling(&mut self, action: &CallAction) -> Option<CallUpdate> {
        if action.call_id() != self.call_id {
            return None;
        }
        if matches!(self.phase, CallPhase::Ended | CallPhase::Failed) {
            log::debug!(
                "[CALL] a stanza arrived for a call that is already over call_id={} phase={:?}",
                self.call_id,
                self.phase
            );
            return None;
        }
        if let Some(roster) = self.group.as_mut() {
            match action {
                CallAction::GroupUpdate { update } => {
                    if !roster.apply(update) {
                        return None;
                    }
                    return self.someone_answered().or_else(|| Some(self.update()));
                }
                CallAction::Reject { .. }
                | CallAction::PreAccept { .. }
                | CallAction::Accept { .. } => {
                    return None;
                }
                _ => {}
            }
        }
        match action {
            CallAction::PreAccept { .. } => {
                if self.phase == CallPhase::Dialing {
                    log::info!("[CALL] remote ringing call_id={}", self.call_id);
                    self.phase = CallPhase::Ringing;
                    return Some(self.update());
                }
                None
            }
            CallAction::Accept { .. } => {
                if matches!(self.phase, CallPhase::Dialing | CallPhase::Ringing) {
                    log::info!("[CALL] remote accepted call_id={}", self.call_id);
                    self.phase = CallPhase::Connecting;
                    return self.became_active().or_else(|| Some(self.update()));
                }
                None
            }
            CallAction::Reject { reason, .. } => {
                log::info!(
                    "[CALL] remote rejected call_id={} reason={reason:?}",
                    self.call_id
                );
                self.phase = CallPhase::Failed;
                self.outcome = Some(rejection_outcome(reason.as_deref()));
                self.cleanup();
                Some(self.update())
            }
            CallAction::Terminate { reason, .. } => {
                log::info!(
                    "[CALL] peer terminated call_id={} reason={reason:?}",
                    self.call_id
                );
                let connected = self.started.is_some();
                self.phase = if connected {
                    CallPhase::Ended
                } else {
                    CallPhase::Failed
                };
                self.outcome = Some(termination_outcome(reason.as_deref(), connected));
                self.cleanup();
                Some(self.update())
            }
            _ => None,
        }
    }

    pub fn media(&mut self, event: &CallEvent) -> Option<CallUpdate> {
        match event {
            CallEvent::GroupUpdated(update) => {
                let changed = self.group.as_mut()?.apply(update);
                if changed {
                    log::info!(
                        "[CALL] group roster call_id={} transaction={} joined={} listed={}",
                        self.call_id,
                        update.transaction_id,
                        update
                            .participants
                            .iter()
                            .filter(|person| person.is_connected())
                            .count(),
                        update.participants.len()
                    );
                }
                if !changed {
                    return None;
                }
                self.someone_answered().or_else(|| Some(self.update()))
            }
            CallEvent::HandRaised { participant, raised } => {
                let changed = self.group.as_mut()?.set_hand(participant, *raised);
                changed.then(|| self.update())
            }
            CallEvent::Reaction {
                participant, emoji, removed, ..
            } => {
                let emoji = if *removed { None } else { emoji.clone() };
                self.group.as_mut()?.set_reaction(participant, emoji);
                Some(self.update())
            }
            CallEvent::RelayAllocated => {
                self.media_ready = true;
                self.became_active()
            }
            CallEvent::RelayAllocateFailed(code) => {
                self.fail(format!("The relay refused the call ({code})"))
            }
            CallEvent::RelayAllocateTimedOut => self.fail("The relay did not answer".to_owned()),
            CallEvent::RelayReconnectTimedOut => {
                self.fail("The relay connection dropped".to_owned())
            }
            CallEvent::MediaSetupFailed(reason) => self.fail(reason.clone()),
            CallEvent::Closed(reason) => {
                log::info!(
                    "[CALL] media closed call_id={} reason={reason:?}",
                    self.call_id
                );
                self.ended_by(CallOutcome::ConnectionLost)
            }
            CallEvent::AudioSilent {
                dominant_reason,
                rtp_received,
                frames_produced,
                silent_for_ms,
            } => {
                log::warn!(
                    "[CALL] the peer's audio is not becoming sound: reason={dominant_reason:?} silent_ms={silent_for_ms} rtp_received={rtp_received} frames_produced={frames_produced}"
                );
                let reason = silence_reason(*dominant_reason);
                if self.peer_audio == Some(PeerAudio::Silent(reason)) {
                    return None;
                }
                self.peer_audio = Some(PeerAudio::Silent(reason));
                Some(self.update())
            }
            CallEvent::AudioReceptionStalled { silent_for_ms } => {
                log::warn!("[CALL] no audio is arriving from the peer: silent_ms={silent_for_ms}");
                if self.peer_audio == Some(PeerAudio::Stalled) {
                    return None;
                }
                self.peer_audio = Some(PeerAudio::Stalled);
                Some(self.update())
            }
            CallEvent::AudioCodecSwitched {
                from,
                to,
                source,
                packets_observed,
            } => {
                log::info!(
                    "[CALL] audio codec switched {from:?} -> {to:?} source={source:?} packets={packets_observed}"
                );
                if self.peer_audio.take().is_some() {
                    return Some(self.update());
                }
                None
            }
            CallEvent::AudioFormatMismatch {
                expected_rate,
                received_rates,
            } => {
                log::warn!(
                    "[CALL] the peer offered audio rates {received_rates:?} against ours of {expected_rate}"
                );
                None
            }
            CallEvent::AudioCodecSourceIsFixed {
                sending,
                peer_expects,
                source,
            } => {
                log::warn!(
                    "[CALL] this call sends {sending:?} while the peer expects {peer_expects:?} source={source:?}"
                );
                None
            }
            CallEvent::VideoKeyframeNeeded => {
                if let Some(pipe) = &self.video_pipe {
                    pipe.force_keyframe();
                }
                None
            }
            CallEvent::PeerVideoStateChanged {
                source,
                state,
                upgrade_token,
                ..
            } => {
                if let Some(roster) = self.group.as_mut() {
                    if state.is_inactive_for_call_mode() && roster.video_stopped(source) {
                        return Some(self.update());
                    }
                    return None;
                }
                if state.is_upgrade_request() && !self.video {
                    let Some(token) = upgrade_token else {
                        return None;
                    };
                    log::info!("[CALL] the peer asked for video call_id={}", self.call_id);
                    self.peer_video_request = Some(*token);
                    return Some(self.update());
                }
                if state.is_inactive_for_call_mode() {
                    let withdrawn = self.peer_video_request.take().is_some();
                    if self.remote_video_stopped() || withdrawn {
                        return Some(self.update());
                    }
                }
                None
            }
            CallEvent::RtcpReceived {
                reports_audio,
                reports_video,
                report_blocks,
                feedback,
                ..
            } => {
                let pipe = self.video_pipe.as_mut()?;
                for item in feedback {
                    pipe.feedback.note(item.packet_type, item.fmt, &item.fci);
                    if item.packet_type == 206 && matches!(item.fmt, 1 | 4) {
                        pipe.rate.on_picture_lost(Instant::now());
                    }
                }
                if *reports_video
                    && !*reports_audio
                    && let Some(block) = report_blocks.first()
                    && !block.profile_extension.is_empty()
                {
                    pipe.report_extension.clone_from(&block.profile_extension);
                }
                if *reports_video
                    && !*reports_audio
                    && let Some(block) = report_blocks.first()
                {
                    pipe.peer_jitter = Some(block.jitter);
                }
                let now = crate::video_rate::ntp_middle(std::time::SystemTime::now());
                let round_trip = report_blocks
                    .iter()
                    .filter_map(|block| {
                        crate::video_rate::round_trip(
                            block.last_sender_report,
                            block.delay_since_last_sender_report,
                            now,
                        )
                    })
                    .min();
                if let Some(round_trip) = round_trip
                    && let Some(change) = pipe.rate.on_round_trip(round_trip, Instant::now())
                {
                    log_rate_change(&self.call_id, change);
                }
                let blocks: Vec<(u32, u8)> = report_blocks
                    .iter()
                    .map(|block| (block.ssrc, block.fraction_lost))
                    .collect();
                let estimates: Vec<u32> = feedback
                    .iter()
                    .filter(|item| item.packet_type == RTCP_PAYLOAD_SPECIFIC && item.fmt == 15)
                    .filter_map(|item| crate::video_rate::remb_bitrate(&item.fci))
                    .collect();
                if let Some(change) =
                    pipe.on_rtcp(*reports_audio, *reports_video, &blocks, &estimates)
                {
                    log_rate_change(&self.call_id, change);
                }
                if *reports_video
                    && !*reports_audio
                    && let Some(block) = report_blocks.first()
                    && let Some(receiving) =
                        crate::video_rate::peer_receiving(&block.profile_extension)
                    && let Some(change) = pipe.on_peer_receiving(receiving)
                {
                    log_rate_change(&self.call_id, change);
                }
                None
            }
            CallEvent::OutboundMediaDropped {
                video_access_units, ..
            } if *video_access_units > 0 => {
                if let Some(change) = self.video_pipe.as_mut()?.on_send_drops() {
                    log_rate_change(&self.call_id, change);
                }
                None
            }
            _ => None,
        }
    }

    pub fn check_video_queue(&mut self) {
        let active = self.phase == CallPhase::Active;
        let Some(pipe) = self.video_pipe.as_mut() else {
            return;
        };
        if pipe.rate_share.take_queue_drops() > 0
            && active
            && let Some(change) = pipe.on_capture_drops()
        {
            log_rate_change(&self.call_id, change);
        }
    }

    pub fn budget_video_fec(&mut self) {
        let Some(handle) = self.handle.as_ref() else {
            return;
        };
        let fec_bytes = handle.media_stats().video_fec_bytes_sent;
        if let Some(pipe) = self.video_pipe.as_mut() {
            pipe.on_fec_sent(fec_bytes);
        }
    }

    pub fn log_media_stats(&self) {
        self.log_media_stats_at("heartbeat");
    }

    pub fn log_media_stats_at(&self, marker: &str) {
        let Some(handle) = self.handle.as_ref() else {
            self.log_audio_path(marker);
            return;
        };
        let stats = handle.media_stats();
        log::info!(
            "[CALL] media stats call_id={} at={} {stats:?}",
            self.call_id,
            marker,
        );
        if let Some(pipe) = &self.video_pipe {
            let rate = pipe.rate();
            let feedback = pipe.feedback;
            let (round_trip, floor) = pipe.rate.round_trips();
            let counts = pipe.diag.counters.take();
            let millis = |time: Option<std::time::Duration>| {
                time.map_or_else(|| "none".to_owned(), |time| time.as_millis().to_string())
            };
            log::info!(
                "[CALL] video send call_id={} at={} bitrate_kbps={} picture={} max_fps={} \
                 peer_nacked_packets={} peer_plis={} peer_firs={} peer_estimates={} \
                 peer_estimate_kbps={} rtt_ms={} rtt_floor_ms={} peer_jitter_ms={} \
                 peer_report_extension={} encoded_frames={} keyframes={} largest_keyframe_kb={} \
                 peer_frames_decoded={} peer_frames_undecodable={} encoder_kbps={} \
                 fec_packets_total={} fec_kb_total={}",
                self.call_id,
                marker,
                rate.bitrate / 1000,
                rate.tier().name,
                rate.tier().fps,
                feedback.nacked_packets,
                feedback.picture_loss,
                feedback.full_intra,
                feedback.estimates,
                feedback
                    .last_estimate
                    .map_or_else(|| "none".to_owned(), |bps| (bps / 1000).to_string()),
                millis(round_trip),
                millis(floor),
                pipe.peer_jitter
                    .map_or_else(|| "none".to_owned(), |ticks| (ticks / 90).to_string()),
                crate::settings::hex(&pipe.report_extension),
                counts.sent_frames,
                counts.sent_keyframes,
                counts.largest_keyframe / 1024,
                counts.decoded,
                counts.undecodable,
                pipe.rate_share.encoder_bitrate(rate) / 1000,
                stats.video_fec_sent,
                stats.video_fec_bytes_sent / 1024,
            );
        }
        self.log_audio_path(marker);
    }

    pub fn log_audio_path(&self, marker: &str) {
        log::info!(
            "[CALL] audio path call_id={} at={} mic_opens={} speaker_opens={} speaker_stalls={} speaker_restarts={} live={}",
            self.call_id,
            marker,
            self.mic
                .as_ref()
                .map_or(0, |mic| mic.opens.load(Ordering::Relaxed)),
            self.speaker
                .as_ref()
                .map_or(0, |speaker| speaker.opens.load(Ordering::Relaxed)),
            self.speaker
                .as_ref()
                .map_or(0, |speaker| speaker.stalls.load(Ordering::Relaxed)),
            self.speaker
                .as_ref()
                .map_or(0, |speaker| speaker.restarts.load(Ordering::Relaxed)),
            self.phase.is_live(),
        );
    }

    pub fn media_ended(&mut self) -> Option<CallUpdate> {
        if matches!(self.phase, CallPhase::Ended | CallPhase::Failed) {
            return None;
        }
        log::info!("[CALL] ended call_id={}", self.call_id);
        let outcome = if self.started.is_some() {
            CallOutcome::Answered
        } else {
            CallOutcome::NoAnswer
        };
        self.ended_by(outcome)
    }

    pub fn ring_lapsed(&self, now: std::time::Instant) -> bool {
        self.phase == CallPhase::Incoming && now.saturating_duration_since(self.rang) > RING_LIMIT
    }

    #[cfg(test)]
    pub fn rang_ago(&mut self, ago: Duration) {
        self.rang = Instant::now() - ago;
    }

    pub fn lapse_ring(&mut self) -> Option<CallUpdate> {
        if self.phase != CallPhase::Incoming {
            return None;
        }
        log::warn!(
            "[CALL] the ring lapsed with no word of its end call_id={}",
            self.call_id
        );
        self.phase = CallPhase::Failed;
        self.outcome = Some(CallOutcome::Missed);
        self.cleanup();
        Some(self.update())
    }

    pub fn resolved_elsewhere(&mut self, elsewhere: Option<CallOutcome>) -> Option<CallUpdate> {
        if !self.phase.is_live() {
            return None;
        }
        let ringing = self.phase == CallPhase::Incoming;
        let live = self.started.is_some();
        log::info!(
            "[CALL] resolved elsewhere call_id={} phase={:?}",
            self.call_id,
            self.phase
        );
        self.phase = if live {
            CallPhase::Ended
        } else {
            CallPhase::Failed
        };
        self.outcome = Some(if live {
            CallOutcome::AnsweredElsewhere
        } else if let Some(outcome) = elsewhere {
            outcome
        } else if ringing {
            CallOutcome::Missed
        } else {
            CallOutcome::NoAnswer
        });
        self.cleanup();
        Some(self.update())
    }

    fn became_active(&mut self) -> Option<CallUpdate> {
        if !matches!(self.phase, CallPhase::Connecting | CallPhase::Accepted) || !self.media_ready {
            return None;
        }
        self.phase = CallPhase::Active;
        if let Some(pipe) = &self.video_pipe {
            pipe.rate_share.take_queue_drops();
        }
        self.started = Some(Instant::now());
        log::info!(
            "[CALL] active call_id={} video={}",
            self.call_id,
            self.video
        );
        Some(self.update())
    }

    fn ended_by(&mut self, outcome: CallOutcome) -> Option<CallUpdate> {
        if matches!(self.phase, CallPhase::Ended | CallPhase::Failed) {
            return None;
        }
        self.phase = if self.started.is_some() {
            CallPhase::Ended
        } else {
            CallPhase::Failed
        };
        self.outcome = Some(outcome);
        self.cleanup();
        Some(self.update())
    }

    fn fail(&mut self, reason: String) -> Option<CallUpdate> {
        if matches!(self.phase, CallPhase::Ended | CallPhase::Failed) {
            return None;
        }
        log::warn!("[CALL] failed call_id={} reason={reason}", self.call_id);
        self.phase = CallPhase::Failed;
        self.outcome = Some(CallOutcome::Failed);
        self.cleanup();
        Some(self.update())
    }

    pub async fn set_muted(&mut self, muted: bool) -> Option<CallUpdate> {
        let handle = self.handle.clone()?;
        match handle.set_muted(muted).await {
            Ok(()) => {}
            Err(error) if muted => log::warn!(
                "[CALL] the peer was not told about the mute; the microphone is muted locally: {error}"
            ),
            Err(error) => log::warn!("[CALL] unmute failed, the microphone stays muted: {error}"),
        }
        let now = handle.is_muted();
        if now != muted {
            log::warn!("[CALL] mute state is {now} after asking for {muted}");
        }
        if now {
            log::info!("[CALL] microphone muted");
        } else {
            log::info!("[CALL] microphone unmuted");
        }
        Some(self.update())
    }

    fn media_stream_changed(&self) {
        if let Some(speaker) = &self.speaker {
            speaker.relink();
        }
    }

    pub fn note_transition(&self, marker: &str) {
        self.log_media_stats_at(marker);
    }

    pub async fn set_camera(&mut self, on: bool) -> Result<CallUpdate> {
        let Some(handle) = self.handle.clone() else {
            return Err(anyhow!("the call is not up"));
        };
        self.note_transition(if on {
            "camera on requested"
        } else {
            "camera off requested"
        });
        if on {
            let Some(pipe) = self.video_pipe.as_mut() else {
                return Err(anyhow!("this call has no video"));
            };
            pipe.resume_camera(self.camera.clone()).await?;
            let (source, sink) = (pipe.source(), pipe.sink());
            if let Some(speaker) = &self.speaker {
                speaker.relink();
            }
            if let Err(error) = handle.resume_video(source, sink).await {
                if let Some(pipe) = self.video_pipe.as_mut() {
                    pipe.pause_camera();
                }
                self.camera_wanted = false;
                self.media_stream_changed();
                self.note_transition("camera on rolled back");
                return Err(anyhow!("the camera could not be enabled: {error}"));
            }
            self.camera_wanted = true;
        } else {
            let notified = handle.stop_video().await;
            if let Some(pipe) = self.video_pipe.as_mut() {
                pipe.pause_camera();
            }
            self.camera_wanted = false;
            self.media_stream_changed();
            if let Err(error) = notified {
                self.note_transition("camera off, peer not told");
                return Err(anyhow!(
                    "the camera was stopped, but the peer was not told: {error}"
                ));
            }
        }
        log::info!("[CALL] camera enabled={on}");
        self.note_transition(if on {
            "camera on settled"
        } else {
            "camera off settled"
        });
        Ok(self.update())
    }

    pub async fn upgrade_to_video(
        &mut self,
        camera: Option<String>,
    ) -> Result<Option<async_channel::Receiver<VideoTick>>> {
        let Some(handle) = self.handle.clone() else {
            return Err(anyhow!("the call is not up"));
        };
        self.note_transition("video requested");
        if self.video_pipe.is_none() {
            let request = self.peer_video_request.take();
            let (pipe, frames) = VideoPipeline::start(camera.clone(), &self.call_id).await?;
            self.media_stream_changed();
            self.camera_wanted = pipe.camera_running();
            self.video_pipe = Some(pipe);
            self.camera = camera.clone();
            self.video = true;
            let (source, sink) = {
                let pipe = self.video_pipe.as_ref().expect("just installed");
                (pipe.source(), pipe.sink())
            };
            let started = match request {
                Some(token) => handle.accept_video(token, source, sink).await,
                None => handle.start_video(source, sink).await,
            };
            if let Err(error) = started {
                self.abandon_video();
                return Err(anyhow!("the peer could not be asked for video: {error}"));
            }
            log::info!("[CALL] video upgrade requested call_id={}", self.call_id);
            self.note_transition("video requested ok");
            return Ok(Some(frames));
        }
        self.set_camera(true).await?;
        Ok(None)
    }

    fn abandon_video(&mut self) {
        if let Some(mut pipe) = self.video_pipe.take() {
            pipe.shutdown();
        }
        self.video = false;
        self.camera = None;
        self.camera_wanted = false;
        self.media_stream_changed();
        log::warn!("[CALL] video upgrade refused call_id={}", self.call_id);
    }

    pub fn set_microphone(&mut self, device: Option<String>) -> CallUpdate {
        self.microphone = device.clone();
        self.lost_devices.clear();
        if let Some(mic) = &self.mic {
            mic.bind(device);
        }
        log::info!("[CALL] microphone device {:?}", self.microphone);
        self.update()
    }

    pub fn set_speaker(&mut self, device: Option<String>) -> CallUpdate {
        self.speaker_device = device.clone();
        self.lost_devices.clear();
        if let Some(speaker) = &self.speaker {
            speaker.bind(device);
        }
        log::info!("[CALL] speaker device {:?}", self.speaker_device);
        self.update()
    }

    pub async fn set_hand_raised(&mut self, raised: bool) -> Result<CallUpdate> {
        let handle = self.handle.clone().context("the call is not connected")?;
        handle
            .set_hand_raised(raised)
            .await
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        if let Some(group) = self.group.as_mut() {
            group.my_hand = raised;
        }
        Ok(self.update())
    }

    pub fn send_reaction(&mut self, emoji: &str) -> Result<()> {
        let handle = self.handle.clone().context("the call is not connected")?;
        handle
            .send_reaction(emoji)
            .map_err(|error| anyhow::anyhow!("{error}"))
    }

    pub async fn set_camera_device(&mut self, device: Option<String>) -> Result<CallUpdate> {
        let was_screen = self.camera.as_deref() == Some(crate::screen::DEVICE);
        let is_screen = device.as_deref() == Some(crate::screen::DEVICE);
        self.camera = device.clone();
        self.lost_devices.clear();
        if self
            .video_pipe
            .as_ref()
            .is_some_and(VideoPipeline::camera_running)
        {
            self.media_stream_changed();
        }
        if let Some(pipe) = self.video_pipe.as_mut()
            && pipe.camera_running()
        {
            pipe.resume_camera(device).await?;
        }
        if was_screen != is_screen
            && let Some(handle) = self.handle.clone()
        {
            let signalled = if is_screen {
                handle.start_screen_share(None).await
            } else {
                handle.stop_screen_share().await
            };
            if let Err(error) = signalled {
                log::warn!("[CALL] screen sharing was not announced: {error}");
            }
        }
        log::info!("[CALL] camera device {:?}", self.camera);
        Ok(self.update())
    }

    pub fn group_picture(&mut self, sender: &Jid) -> Option<(String, bool)> {
        let (id, first) = self.group.as_mut()?.picture_from(sender)?;
        if first {
            log::info!(
                "[CALL] a group member's video began call_id={}",
                self.call_id
            );
        }
        Some((id, first))
    }

    pub fn peer_video_visible(&self) -> bool {
        self.remote_video
    }

    pub fn saw_remote_video(&mut self) -> bool {
        if self.remote_video {
            return false;
        }
        self.remote_video = true;
        log::info!("[CALL] remote video received call_id={}", self.call_id);
        true
    }

    pub fn remote_video_stopped(&mut self) -> bool {
        if !self.remote_video {
            return false;
        }
        self.remote_video = false;
        log::info!("[CALL] remote video stopped call_id={}", self.call_id);
        true
    }
}

fn rejection_outcome(reason: Option<&str>) -> CallOutcome {
    match reason {
        Some("busy") => CallOutcome::Busy,
        Some("enc") => CallOutcome::Failed,
        _ => CallOutcome::Declined,
    }
}

fn termination_outcome(reason: Option<&str>, connected: bool) -> CallOutcome {
    match reason {
        Some("accepted_elsewhere") => CallOutcome::AnsweredElsewhere,
        Some("rejected_elsewhere") => CallOutcome::DeclinedElsewhere,
        Some("timeout") => {
            if connected {
                CallOutcome::ConnectionLost
            } else {
                CallOutcome::NoAnswer
            }
        }
        Some("group_call_ended") => {
            if connected {
                CallOutcome::Answered
            } else {
                CallOutcome::NoAnswer
            }
        }
        _ if connected => CallOutcome::Answered,
        _ => CallOutcome::NoAnswer,
    }
}

fn silence_reason(reason: whatsapp_rust::voip_control::MediaSilenceReason) -> SilenceReason {
    use whatsapp_rust::voip_control::MediaSilenceReason as Engine;
    match reason {
        Engine::NoDecoderForNegotiatedCodec => SilenceReason::NoDecoder,
        Engine::AuthenticationFailing => SilenceReason::AuthenticationFailing,
        Engine::UnexpectedPayloadType => SilenceReason::UnexpectedPayloadType,
        Engine::CodecRejectingFrames => SilenceReason::CodecRejectingFrames,
        Engine::CodecFlapping => SilenceReason::CodecFlapping,
        _ => SilenceReason::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> DeviceList {
        DeviceList {
            microphones: vec![AudioDevice {
                id: "alsa_input.usb-Generic_USB_Headset-00.analog-mono".to_owned(),
                label: "USB Headset Microphone".to_owned(),
            }],
            speakers: vec![AudioDevice {
                id: "alsa_output.usb-Generic_USB_Headset-00.analog-stereo".to_owned(),
                label: "USB Headset Stereo".to_owned(),
            }],
            cameras: vec![CameraDevice {
                id: "0".to_owned(),
                label: "Laptop Camera".to_owned(),
            }],
        }
    }

    #[test]
    fn the_audio_pickers_name_every_device() {
        let listed = super::devices();
        for device in listed.microphones.iter().chain(&listed.speakers) {
            assert!(
                !device.id.is_empty(),
                "a device is named by what rodio reports"
            );
            assert!(
                !device.label.is_empty(),
                "a device is labelled for the picker"
            );
        }
        for device in &listed.cameras {
            assert!(!device.id.is_empty(), "a camera is named by its node");
            assert!(
                !device.label.is_empty(),
                "a camera is labelled for the picker"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn changing_media_devices_leaves_the_calls_audio_running() {
        let samples: Vec<f32> = (0..960).map(|sample| sample as f32 / 1_920.0).collect();
        let (_devices, speaker) = crate::call_audio::fake::install(samples, 2, 48_000, (48_000, 2));
        let mut call = dialing();
        let (input, frames) = AudioInput::spawn(None, &crate::call_audio::FarEnd::new());
        let (output, _tx) = AudioOutput::spawn(None, &crate::call_audio::FarEnd::new());
        call.mic = Some(input);
        call.speaker = Some(output);

        assert!(
            frames.recv().await.is_ok(),
            "the microphone is delivering before the camera is touched"
        );

        call.set_camera_device(Some("9".to_owned()))
            .await
            .expect("a camera can be selected");
        call.set_camera_device(None)
            .await
            .expect("a camera can be cleared");
        call.set_speaker(Some("Second speaker".to_owned()));
        call.set_microphone(Some("Second microphone".to_owned()));

        tokio::time::timeout(std::time::Duration::from_secs(5), frames.recv())
            .await
            .expect("the microphone channel survived the changes")
            .expect("the frames are still coming");
        let started = std::time::Instant::now();
        while speaker.opened_count() < 2 && started.elapsed() < std::time::Duration::from_secs(5) {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(
            speaker.opened(),
            vec![None, Some("Second speaker".to_owned())],
            "the camera changes opened no audio device"
        );
        call.cleanup();
    }

    fn pipeline_with_a_running_camera() -> VideoPipeline {
        let (ticks, _ticks_rx) = async_channel::bounded::<VideoTick>(2);
        let (remote_tx, _remote_rx) = async_channel::bounded::<VideoFrame>(8);
        let (_frames, timed) = async_channel::bounded::<TimedVideoFrame>(4);
        let (_done, finished) = std::sync::mpsc::channel();
        let rate_share = Arc::new(RateShare::default());
        VideoPipeline {
            ticks,
            remote_tx,
            camera: Some(CameraCapture {
                timed,
                running: Arc::new(AtomicBool::new(true)),
                keyframe: Arc::new(AtomicBool::new(false)),
                finished,
            }),
            device: None,
            rate: RateControl::new(Arc::clone(&rate_share)),
            rate_share,
            feedback: Default::default(),
            report_extension: Vec::new(),
            peer_jitter: None,
            diag: Arc::new(crate::call_diag::CallVideo::new("test")),
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_camera_change_tells_the_speaker_the_graph_is_relinking() {
        let samples: Vec<f32> = (0..960).map(|sample| sample as f32 / 1_920.0).collect();
        let (_devices, _speaker) =
            crate::call_audio::fake::install(samples, 2, 48_000, (48_000, 2));
        let mut call = dialing();
        let (output, _frames) = AudioOutput::spawn(None, &crate::call_audio::FarEnd::new());
        call.speaker = Some(output);
        call.video = true;
        call.video_pipe = Some(pipeline_with_a_running_camera());
        assert!(
            !call.speaker.as_ref().is_some_and(AudioOutput::relink_told),
            "nothing has relinked yet"
        );
        let _ = call.set_camera_device(Some("9".to_owned())).await;
        assert!(
            call.speaker.as_ref().is_some_and(AudioOutput::relink_told),
            "switching the camera tells the sink the graph is relinking"
        );
        call.cleanup();
    }

    #[test]
    fn a_refused_upgrade_gives_back_everything_it_built() {
        let mut call = dialing();
        call.video = true;
        call.camera = Some("0".to_owned());
        call.camera_wanted = true;
        call.abandon_video();
        assert!(!call.is_video(), "the call is a voice call again");
        assert!(call.camera.is_none(), "and it holds no camera");
        assert!(!call.camera_wanted, "so none is wanted");
        assert!(call.video_pipe.is_none(), "and the pipeline is gone");
    }

    fn engine_mute_gate(frame: &mut [i16], muted: bool) {
        if muted && frame.len() == crate::call_audio::FRAME_SAMPLES {
            frame.fill(0);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_mute_silences_the_engine_feed_and_an_unmute_brings_it_back() {
        let samples: Vec<f32> = (0..960).map(|sample| sample as f32 / 1_920.0).collect();
        let (_devices, _speaker) =
            crate::call_audio::fake::install(samples, 2, 48_000, (48_000, 2));
        let (input, frames) = AudioInput::spawn(None, &crate::call_audio::FarEnd::new());
        let mut heard: Vec<Vec<i16>> = Vec::new();
        let mut quiet: Vec<Vec<i16>> = Vec::new();
        let mut microphone_while_muted: Vec<i16> = Vec::new();
        for step in 0..3 {
            let muted = step == 1;
            for _ in 0..4 {
                let mut frame =
                    tokio::time::timeout(std::time::Duration::from_secs(5), frames.recv())
                        .await
                        .expect("the engine's channel stays open")
                        .expect("the microphone keeps delivering");
                assert_eq!(
                    frame.len(),
                    crate::call_audio::FRAME_SAMPLES,
                    "a frame the engine cannot size is one its mute gate would pass through"
                );
                if muted {
                    microphone_while_muted.extend_from_slice(&frame);
                }
                engine_mute_gate(&mut frame, muted);
                if muted {
                    quiet.push(frame);
                } else {
                    heard.push(frame);
                }
            }
        }
        let opens = input.opens.load(Ordering::Relaxed);
        drop(input);

        assert!(
            heard.iter().flatten().any(|sample| *sample != 0),
            "the engine hears the microphone while the call is not muted"
        );
        assert_eq!(quiet.len(), 4, "frames kept arriving while muted");
        assert!(
            quiet.iter().flatten().all(|sample| *sample == 0),
            "every frame the engine is fed while muted is silent"
        );
        assert!(
            microphone_while_muted.iter().any(|sample| *sample != 0),
            "the microphone is still delivering while muted"
        );
        assert_eq!(opens, 1, "the mute and the unmute restarted no reader");
        assert!(
            heard.len() == 8,
            "the microphone came back on the same channel after the unmute"
        );
    }

    async fn until(mut ready: impl FnMut() -> bool) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if ready() {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        ready()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_muted_call_keeps_its_audio_and_its_phase() {
        let samples: Vec<f32> = (0..960).map(|sample| sample as f32 / 1_920.0).collect();
        let (_devices, speaker) = crate::call_audio::fake::install(samples, 2, 48_000, (48_000, 2));
        let mut call = dialing();
        let (input, frames) = AudioInput::spawn(None, &crate::call_audio::FarEnd::new());
        let (output, _tx) = AudioOutput::spawn(None, &crate::call_audio::FarEnd::new());
        call.mic = Some(input);
        call.speaker = Some(output);
        call.signaling(&accept()).expect("the peer answered");
        call.media(&CallEvent::RelayAllocated);
        assert_eq!(call.phase(), CallPhase::Active, "the call is up");

        call.set_microphone(Some("Second microphone".to_owned()));
        call.set_speaker(Some("Second speaker".to_owned()));
        call.set_camera_device(Some("9".to_owned()))
            .await
            .expect("a camera can be selected");
        assert!(
            call.set_camera(true).await.is_err(),
            "a call with no video refuses the camera rather than ending the call"
        );

        let mut quiet: Vec<Vec<i16>> = Vec::new();
        let mut heard: Vec<Vec<i16>> = Vec::new();
        for step in 0..2 {
            let muted = step == 0;
            for _ in 0..3 {
                let mut frame =
                    tokio::time::timeout(std::time::Duration::from_secs(5), frames.recv())
                        .await
                        .expect("the engine's channel stays open through the mute")
                        .expect("the microphone keeps delivering");
                assert_eq!(frame.len(), crate::call_audio::FRAME_SAMPLES);
                engine_mute_gate(&mut frame, muted);
                if muted {
                    quiet.push(frame);
                } else {
                    heard.push(frame);
                }
            }
        }
        assert_eq!(quiet.len(), 3);
        assert!(
            quiet.iter().flatten().all(|sample| *sample == 0),
            "every frame the engine is fed while muted is silent"
        );
        assert!(
            heard.iter().flatten().any(|sample| *sample != 0),
            "unmuting brings the microphone back"
        );
        assert_eq!(call.phase(), CallPhase::Active, "the call is still up");
        assert!(
            until(|| speaker
                .opened()
                .iter()
                .any(|device| device.as_deref() == Some("Second speaker")))
            .await,
            "the speaker device change was a rebind"
        );
        assert!(
            until(|| call
                .mic
                .as_ref()
                .expect("the call still has its microphone")
                .opens
                .load(Ordering::Relaxed)
                == 2)
            .await,
            "one open for the call and one for the device change"
        );
        call.cleanup();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "opens this machine's real camera"]
    async fn hardware_pipeline_starts_pauses_and_stops_the_camera() {
        let Some((device, label)) = crate::camera::cameras().into_iter().next() else {
            eprintln!("no camera on this machine: nothing to drive");
            return;
        };
        eprintln!("driving {device} ({label})");
        let (mut pipe, ticks) = VideoPipeline::start(Some(device.clone()), "test")
            .await
            .expect("the camera opens");
        assert!(pipe.camera_running(), "a started camera reads as on");
        let frame = tokio::time::timeout(std::time::Duration::from_secs(5), ticks.recv())
            .await
            .expect("the camera delivers within five seconds")
            .expect("the preview channel is open");
        assert!(matches!(frame, VideoTick::Local(_)), "our own preview");
        pipe.pause_camera();
        assert!(!pipe.camera_running(), "a pause reads as off at once");
        pipe.resume_camera(Some(device))
            .await
            .expect("the camera starts again");
        assert!(pipe.camera_running(), "a resumed camera reads as on again");
        pipe.shutdown();
        assert!(
            !pipe.camera_running(),
            "a call that has ended leaves no camera running"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_video_call_goes_on_without_a_camera_it_cannot_open() {
        let (pipe, _ticks) = VideoPipeline::start(Some("no such camera".to_owned()), "test")
            .await
            .expect("the decoder side starts");
        assert!(!pipe.camera_running(), "the camera reads as off");
    }

    fn snapshot(phase: CallPhase, camera_on: bool) -> CallUpdate {
        CallUpdate {
            generation: 7,
            chat: "15551234567@s.whatsapp.net".to_owned(),
            direction: CallDirection::Outgoing,
            video: true,
            phase,
            started: None,
            muted: false,
            camera_on,
            remote_video: false,
            video_requested: false,
            outcome: None,
            peer_audio: None,
            lost_devices: Vec::new(),
            microphone: None,
            speaker: None,
            camera: None,
            group: None,
        }
    }

    #[test]
    fn a_call_with_no_camera_named_opens_with_the_machines_own() {
        let resolved = resolve_devices(&machine(), None, None, None);
        assert_eq!(resolved.camera.as_deref(), Some("0"));
        assert!(
            resolved.lost_devices.is_empty(),
            "nothing moved, so the screen has nothing to say"
        );
        let none = resolve_devices(&DeviceList::default(), None, None, None);
        assert_eq!(none.camera, None);
    }

    #[test]
    fn a_camera_turned_on_mid_call_opens_the_machines_own() {
        let machine = machine();
        assert_eq!(
            default_camera(&machine, None).as_deref(),
            Some("0"),
            "the picker's default means the first camera the machine reports"
        );
        assert_eq!(
            default_camera(&machine, Some("0".to_owned())).as_deref(),
            Some("0")
        );
        assert_eq!(
            default_camera(&machine, Some("7".to_owned())).as_deref(),
            Some("0")
        );
        assert_eq!(default_camera(&DeviceList::default(), None), None);
        assert_eq!(
            default_camera(&DeviceList::default(), Some("3".to_owned())).as_deref(),
            Some("3")
        );
    }

    #[test]
    fn a_peer_that_stops_its_camera_stops_being_reported_as_sending_video() {
        use whatsapp_rust::voip::VideoState;
        let peer = |state| CallEvent::PeerVideoStateChanged {
            source: creator(),
            call_creator: creator(),
            state,
            orientation: None,
            upgrade_token: None,
        };
        let mut call = dialing();
        call.video = true;
        assert!(!call.remote_video);
        assert!(!call.remote_video_stopped(), "nothing to stop");
        assert!(call.saw_remote_video());
        assert!(call.remote_video);
        let update = call.media(&peer(VideoState::Stopped));
        assert!(update.is_some(), "the screen is told the picture stopped");
        assert!(
            !call.remote_video,
            "a stopped peer camera is not a live picture"
        );
        assert!(
            call.media(&peer(VideoState::Disabled)).is_none(),
            "only a change is published"
        );
        call.saw_remote_video();
        assert!(
            call.media(&peer(VideoState::Enabled)).is_none(),
            "an active state is not a stop"
        );
        assert!(call.remote_video, "the picture is still there");
    }

    #[test]
    fn a_peer_asking_for_video_is_shown_until_it_withdraws() {
        use whatsapp_rust::voip::{VideoState, VideoUpgradeToken};
        let token = VideoUpgradeToken::builder().generation(1).epoch(1).build();
        let mut call = dialing();
        let asked = call
            .media(&CallEvent::PeerVideoStateChanged {
                source: creator(),
                call_creator: creator(),
                state: VideoState::UpgradeRequestV2,
                orientation: None,
                upgrade_token: Some(token),
            })
            .expect("the request reaches the screen");
        assert!(asked.video_requested);
        assert!(!asked.video, "asking is not yet a video call");
        let withdrawn = call
            .media(&CallEvent::PeerVideoStateChanged {
                source: creator(),
                call_creator: creator(),
                state: VideoState::UpgradeCancel,
                orientation: None,
                upgrade_token: None,
            })
            .expect("the withdrawal reaches the screen");
        assert!(!withdrawn.video_requested);
    }

    #[test]
    fn the_devices_a_person_picked_are_the_ones_a_call_opens_with() {
        let machine = machine();
        let resolved = resolve_devices(
            &machine,
            Some(machine.microphones[0].id.clone()),
            Some(machine.speakers[0].id.clone()),
            Some("0".to_owned()),
        );
        assert_eq!(resolved.microphone, Some(machine.microphones[0].id.clone()));
        assert_eq!(resolved.speaker, Some(machine.speakers[0].id.clone()));
        assert_eq!(resolved.camera.as_deref(), Some("0"));
        assert!(
            resolved.lost_devices.is_empty(),
            "nothing moved, so the screen has nothing to say"
        );
    }

    #[test]
    fn a_headset_that_is_gone_falls_back_to_the_default_and_is_reported() {
        let resolved = resolve_devices(
            &machine(),
            Some("bluez_input.AC_12_34_56".to_owned()),
            Some("bluez_output.AC_12_34_56".to_owned()),
            Some("7".to_owned()),
        );
        assert_eq!(
            resolved.microphone, None,
            "the microphone moves to the default"
        );
        assert_eq!(resolved.speaker, None, "and so does the speaker");
        assert_eq!(
            resolved.camera.as_deref(),
            Some("0"),
            "a camera the machine does not have falls back to the one it does"
        );
        assert_eq!(
            resolved.lost_devices,
            vec![
                LostDevice {
                    kind: DeviceKind::Microphone,
                    name: "bluez_input.AC_12_34_56".to_owned(),
                },
                LostDevice {
                    kind: DeviceKind::Speaker,
                    name: "bluez_output.AC_12_34_56".to_owned(),
                },
                LostDevice {
                    kind: DeviceKind::Camera,
                    name: "7".to_owned(),
                },
            ]
        );
    }

    #[test]
    fn an_empty_list_is_a_broken_tool_rather_than_an_empty_machine() {
        let resolved = resolve_devices(
            &DeviceList::default(),
            Some("bluez_input.AC".to_owned()),
            Some("bluez_output.AC".to_owned()),
            Some("0".to_owned()),
        );
        assert_eq!(resolved.microphone.as_deref(), Some("bluez_input.AC"));
        assert_eq!(resolved.speaker.as_deref(), Some("bluez_output.AC"));
        assert_eq!(resolved.camera.as_deref(), Some("0"));
        assert!(
            resolved.lost_devices.is_empty(),
            "a device list that could not be read says nothing about the devices"
        );
    }

    #[test]
    fn a_device_is_named_the_way_the_picker_named_it() {
        let machine = machine();
        assert_eq!(
            device_name(&machine, DeviceKind::Camera, "0"),
            "Laptop Camera"
        );
        assert_eq!(
            device_name(
                &machine,
                DeviceKind::Microphone,
                "alsa_input.usb-Generic_USB_Headset-00.analog-mono"
            ),
            "USB Headset Microphone"
        );
        assert_eq!(
            device_name(&machine, DeviceKind::Microphone, "mic-gone"),
            "mic-gone"
        );
    }

    #[test]
    fn answering_is_not_the_same_as_dialing() {
        for phase in [
            CallPhase::Connecting,
            CallPhase::Accepted,
            CallPhase::Active,
        ] {
            assert!(phase.is_live(), "{phase:?}");
            assert!(phase.is_connected(), "{phase:?}");
            assert!(phase.is_answered(), "{phase:?}");
        }
        for phase in [
            CallPhase::Placing,
            CallPhase::Dialing,
            CallPhase::Ringing,
            CallPhase::Incoming,
        ] {
            assert!(phase.is_live(), "{phase:?}");
            assert!(!phase.is_connected(), "{phase:?}");
            assert!(!phase.is_answered(), "{phase:?}");
        }
        for phase in [CallPhase::Ended, CallPhase::Failed] {
            assert!(!phase.is_live(), "{phase:?}");
            assert!(!phase.is_connected(), "{phase:?}");
        }
    }

    #[test]
    fn a_rejection_is_read_for_what_the_peer_meant() {
        assert_eq!(rejection_outcome(Some("busy")), CallOutcome::Busy);
        assert_eq!(rejection_outcome(Some("enc")), CallOutcome::Failed);
        assert_eq!(rejection_outcome(None), CallOutcome::Declined);
        assert_eq!(rejection_outcome(Some("unknown")), CallOutcome::Declined);
    }

    #[test]
    fn a_termination_is_read_against_whether_the_call_was_up() {
        assert_eq!(
            termination_outcome(Some("accepted_elsewhere"), false),
            CallOutcome::AnsweredElsewhere
        );
        assert_eq!(
            termination_outcome(Some("rejected_elsewhere"), true),
            CallOutcome::DeclinedElsewhere
        );
        assert_eq!(
            termination_outcome(Some("timeout"), false),
            CallOutcome::NoAnswer
        );
        assert_eq!(
            termination_outcome(Some("timeout"), true),
            CallOutcome::ConnectionLost
        );
        assert_eq!(termination_outcome(None, true), CallOutcome::Answered);
        assert_eq!(termination_outcome(None, false), CallOutcome::NoAnswer);
    }

    fn nal_types(unit: &[u8]) -> Vec<u8> {
        unit.windows(4)
            .enumerate()
            .filter(|(_, window)| window[..3] == [0, 0, 1])
            .filter_map(|(at, _)| unit.get(at + 3).map(|header| header & 0x1F))
            .collect()
    }

    #[test]
    fn the_camera_encoder_makes_access_units_a_decoder_reads() {
        use openh264::formats::YUVSource as _;
        let (width, height) = (320, 240);
        let luma: Vec<u8> = (0..width * height).map(|at| (at % width) as u8).collect();
        let chroma = vec![128u8; width * height / 4];
        let picture = Yuv420 {
            y: &luma,
            u: &chroma,
            v: &chroma,
            size: (width, height),
        };
        let mut encoder = video_encoder(20.0, 700_000).expect("the encoder starts");
        let mut decoder = openh264::decoder::Decoder::new().expect("the decoder starts");
        let mut units = Vec::new();
        for frame in 0..4 {
            if frame == 3 {
                encoder.force_intra_frame();
            }
            units.push(encoder.encode(&picture).expect("a frame encodes").to_vec());
        }
        let first = nal_types(&units[0]);
        assert!(
            first.contains(&7) && first.contains(&8) && first.contains(&5),
            "the first unit is a keyframe with its parameter sets: {first:?}"
        );
        let sps = units[0]
            .windows(4)
            .position(|window| window[..3] == [0, 0, 1] && window[3] & 0x1F == 7)
            .expect("a sequence parameter set");
        assert_eq!(units[0][sps + 4], 66, "Baseline profile");
        assert!(!nal_types(&units[1]).contains(&5), "then delta frames");
        assert!(
            nal_types(&units[3]).contains(&5),
            "and a keyframe when asked"
        );
        let decoded = decoder
            .decode(&units[0])
            .expect("the decoder reads it")
            .expect("a picture");
        assert_eq!(decoded.dimensions(), (width, height));
    }

    fn noise_frame(seed: &mut u32, len: usize) -> Vec<u8> {
        (0..len)
            .map(|at| {
                *seed ^= *seed << 13;
                *seed ^= *seed >> 17;
                *seed ^= *seed << 5;
                ((at % 160) as u8).wrapping_add((*seed % 48) as u8)
            })
            .collect()
    }

    #[test]
    fn the_camera_encoder_changes_its_rate_without_a_keyframe() {
        let (width, height) = (320, 240);
        let plan = SendPlan::new(
            (width, height),
            20.0,
            crate::video_rate::Setting {
                bitrate: 1_000_000,
                tier: 1,
            },
        );
        let mut encoder = CameraEncoder::new(&plan).expect("the encoder starts");
        let mut seed = 0x2545_f491;
        let mut encode = |encoder: &mut CameraEncoder| {
            let luma = noise_frame(&mut seed, width * height);
            let chroma = noise_frame(&mut seed, width * height / 4);
            let planes = Yuv420 {
                y: &luma,
                u: &chroma,
                v: &chroma,
                size: (width, height),
            };
            encoder.encode(&planes, false).expect("a frame encodes")
        };
        let fast: Vec<Vec<u8>> = (0..20).map(|_| encode(&mut encoder)).collect();
        assert_eq!(encoder.applied, Some(1_000_000));
        encoder.set_bitrate(250_000);
        let slow: Vec<Vec<u8>> = (0..20).map(|_| encode(&mut encoder)).collect();
        assert_eq!(encoder.applied, Some(250_000), "openh264 took the new rate");
        assert!(
            slow[..3].iter().all(|unit| !nal_types(unit).contains(&5)),
            "no keyframe for a rate change"
        );
        let average = |units: &[Vec<u8>]| {
            let deltas: Vec<usize> = units
                .iter()
                .filter(|unit| !nal_types(unit).contains(&5))
                .map(Vec::len)
                .collect();
            deltas.iter().sum::<usize>() / deltas.len().max(1)
        };
        let (fast, slow) = (average(&fast[5..]), average(&slow[5..]));
        assert!(
            slow * 2 < fast,
            "a quarter of the rate makes frames well under half the size: {slow} vs {fast}"
        );
    }

    #[test]
    fn a_1080p50_capture_card_is_sent_in_even_steps_of_its_own_cadence() {
        use crate::video_rate::{Setting, TIERS};
        let full = crate::camera::fit_even((1920, 1080), (CAPTURE_LONG_SIDE, CAPTURE_SHORT_SIDE));
        assert_eq!(full, (1280, 720));
        let plans: Vec<SendPlan> = (0..TIERS.len())
            .map(|tier| {
                SendPlan::new(
                    full,
                    50.0,
                    Setting {
                        bitrate: 700_000,
                        tier,
                    },
                )
            })
            .collect();
        assert_eq!(
            plans.iter().map(|plan| plan.size).collect::<Vec<_>>(),
            [(852, 480), (960, 540), (1280, 720)]
        );
        assert!(plans.iter().all(|plan| plan.every == 2), "{plans:?}");
        assert!((plans[2].sent_fps() - 25.0).abs() < 1e-9);
        assert_eq!(plans[2].frame_len(), 1280 * 720 * 3 / 2);
        let upright = SendPlan::new(
            (720, 1280),
            30.0,
            Setting {
                bitrate: 300_000,
                tier: 0,
            },
        );
        assert_eq!(upright.size, (480, 852));
        assert_eq!(
            upright.every, 1,
            "every frame of a 30 fps camera, the nearest to 25"
        );
    }

    #[test]
    fn a_peer_whose_first_keyframe_went_missing_is_asked_again_each_second() {
        let start = Instant::now();
        let mut waiting = FirstKeyframe::default();
        assert!(waiting.ask(start), "at once");
        assert!(!waiting.ask(start + std::time::Duration::from_millis(400)));
        assert!(waiting.ask(start + std::time::Duration::from_millis(1000)));
        assert!(!waiting.ask(start + std::time::Duration::from_millis(1500)));
    }

    #[test]
    fn the_peers_reports_move_the_cameras_rate() {
        use whatsapp_rust::voip_control::MediaRtcpReportBlock;
        let block = |ssrc: u32, fraction_lost: u8| {
            MediaRtcpReportBlock::builder()
                .ssrc(ssrc)
                .fraction_lost(fraction_lost)
                .cumulative_lost(0)
                .extended_highest_sequence(0)
                .jitter(0)
                .last_sender_report(0)
                .delay_since_last_sender_report(0)
                .profile_extension(Vec::new())
                .build()
        };
        let report = |lost: u8| CallEvent::RtcpReceived {
            packet_types: vec![201],
            sender_ssrc: 1,
            referenced_ssrcs: vec![9],
            reports_audio: false,
            reports_video: true,
            report_blocks: vec![block(9, lost)],
            feedback: Vec::new(),
        };
        let mut call = dialing();
        call.video = true;
        call.video_pipe = Some(pipeline_with_a_running_camera());
        let rate = |call: &Call| call.video_pipe.as_ref().expect("video").rate().bitrate;
        let start = rate(&call);
        assert_eq!(start, crate::video_rate::START_BITRATE);
        assert_eq!(call.media(&report(128)), None, "nothing for the screen");
        let after_loss = rate(&call);
        assert!(after_loss < start, "half the video lost lowers the rate");
        assert_eq!(
            call.media(&CallEvent::OutboundMediaDropped {
                video_access_units: 2,
                packets: 40,
            }),
            None
        );
        let after_drops = rate(&call);
        assert!(after_drops < after_loss, "the send queue's drops lower it");
        let note_drop = |call: &Call| {
            call.video_pipe
                .as_ref()
                .expect("video")
                .rate_share
                .note_queue_drop();
        };
        note_drop(&call);
        call.check_video_queue();
        assert_eq!(rate(&call), after_drops, "ringing: not a sign of the path");
        call.phase = CallPhase::Active;
        note_drop(&call);
        call.check_video_queue();
        assert!(
            rate(&call) < after_drops,
            "up: the path carries less than is sent"
        );

        let mut voice = dialing();
        assert_eq!(voice.media(&report(128)), None);
        voice.check_video_queue();
    }

    #[test]
    fn drops_from_before_the_call_was_up_do_not_cut_the_rate() {
        let mut call = dialing();
        call.video = true;
        call.phase = CallPhase::Accepted;
        call.media_ready = true;
        call.video_pipe = Some(pipeline_with_a_running_camera());
        fn pipe(call: &Call) -> &VideoPipeline {
            call.video_pipe.as_ref().expect("video")
        }
        pipe(&call).rate_share.note_queue_drop();
        assert!(call.became_active().is_some());
        call.check_video_queue();
        assert_eq!(pipe(&call).rate().bitrate, crate::video_rate::START_BITRATE);
    }

    #[test]
    fn the_peers_feedback_on_our_video_is_tallied() {
        use whatsapp_rust::voip_control::{MediaRtcpFeedback, MediaRtcpReportBlock};
        let feedback = |packet_type: u8, fmt: u8, fci: &[u8]| {
            MediaRtcpFeedback::builder()
                .packet_type(packet_type)
                .fmt(fmt)
                .sender_ssrc(1)
                .media_ssrc(9)
                .fci(fci.to_vec())
                .build()
        };
        let block = MediaRtcpReportBlock::builder()
            .ssrc(9)
            .fraction_lost(0)
            .cumulative_lost(0)
            .extended_highest_sequence(0)
            .jitter(0)
            .last_sender_report(0)
            .delay_since_last_sender_report(0)
            .profile_extension(vec![0xab; 24])
            .build();
        let mut call = dialing();
        call.video = true;
        call.video_pipe = Some(pipeline_with_a_running_camera());
        call.media(&CallEvent::RtcpReceived {
            packet_types: vec![201, 205, 206, 206],
            sender_ssrc: 1,
            referenced_ssrcs: vec![9],
            reports_audio: false,
            reports_video: true,
            report_blocks: vec![block],
            feedback: vec![
                feedback(205, 1, &[0, 10, 0b101, 0]),
                feedback(206, 1, &[]),
                feedback(
                    206,
                    15,
                    &[b'R', b'E', b'M', b'B', 1, 4 << 2, 0x30, 0xD4, 0, 0, 0, 9],
                ),
            ],
        });
        let pipe = call.video_pipe.as_ref().expect("video");
        assert_eq!(
            pipe.feedback,
            crate::video_rate::PeerFeedback {
                nacked_packets: 3,
                picture_loss: 1,
                full_intra: 0,
                estimates: 1,
                last_estimate: Some(200_000),
            }
        );
        assert_eq!(pipe.report_extension, vec![0xab; 24]);
    }

    #[test]
    fn what_the_peer_receives_of_our_video_caps_the_rate() {
        use whatsapp_rust::voip_control::MediaRtcpReportBlock;
        let mut extension = vec![0; 24];
        extension[..4].copy_from_slice(&2_000_000u32.to_be_bytes());
        extension[20..].copy_from_slice(&400_000u32.to_be_bytes());
        let report = |reports_audio: bool| CallEvent::RtcpReceived {
            packet_types: vec![201],
            sender_ssrc: 1,
            referenced_ssrcs: vec![9],
            reports_audio,
            reports_video: true,
            report_blocks: vec![
                MediaRtcpReportBlock::builder()
                    .ssrc(9)
                    .fraction_lost(0)
                    .cumulative_lost(0)
                    .extended_highest_sequence(0)
                    .jitter(0)
                    .last_sender_report(0)
                    .delay_since_last_sender_report(0)
                    .profile_extension(extension.clone())
                    .build(),
            ],
            feedback: Vec::new(),
        };
        let mut call = dialing();
        call.video = true;
        let mut pipe = pipeline_with_a_running_camera();
        let earlier = Instant::now() - std::time::Duration::from_secs(2);
        let nothing_yet = crate::video_rate::PeerReceiving {
            bytes: 0,
            bitrate: 0,
        };
        assert_eq!(pipe.rate.on_peer_receiving(nothing_yet, earlier), None);
        pipe.rate_share.note_sent(175_000);
        call.video_pipe = Some(pipe);
        let rate = |call: &Call| call.video_pipe.as_ref().expect("video").rate().bitrate;
        assert_eq!(call.media(&report(true)), None);
        assert!(
            rate(&call) >= crate::video_rate::START_BITRATE,
            "not about our video alone: read only for its clean loss"
        );
        assert_eq!(call.media(&report(false)), None, "nothing for the screen");
        assert_eq!(rate(&call), 360_000);
    }

    #[test]
    fn the_corner_preview_keeps_the_capture_shape() {
        assert_eq!(preview_size((1280, 720)), (320, 180));
        assert_eq!(preview_size((640, 480)), (240, 180));
        assert_eq!(preview_size((720, 1280)), (180, 320));
    }

    #[test]
    fn the_periodic_check_only_republishes_a_real_change() {
        assert_eq!(
            snapshot(CallPhase::Active, false),
            snapshot(CallPhase::Active, false)
        );
        assert_ne!(
            snapshot(CallPhase::Active, true),
            snapshot(CallPhase::Active, false)
        );
        assert_ne!(
            snapshot(CallPhase::Accepted, false),
            snapshot(CallPhase::Active, false)
        );
    }

    const CALL_ID: &str = "3EB0CALLID";
    const PEER: &str = "15551234567@s.whatsapp.net";

    fn dialing() -> Call {
        Call {
            generation: 1,
            call_id: CALL_ID.to_owned(),
            chat: PEER.to_owned(),
            direction: CallDirection::Outgoing,
            video: false,
            phase: CallPhase::Dialing,
            started: None,
            outcome: None,
            peer_audio: None,
            incoming: None,
            handle: None,
            media_ready: false,
            mic: None,
            speaker: None,
            video_pipe: None,
            remote_video: false,
            microphone: None,
            speaker_device: None,
            camera: None,
            lost_devices: Vec::new(),
            camera_wanted: false,
            peer_video_request: None,
            began: crate::util::now(),
            rang: std::time::Instant::now(),
            group: None,
            join_task: None,
        }
    }

    fn creator() -> Jid {
        PEER.parse().expect("peer jid")
    }

    fn preaccept() -> CallAction {
        CallAction::PreAccept {
            call_id: CALL_ID.to_owned(),
            call_creator: creator(),
            audio: Vec::new(),
        }
    }

    fn accept() -> CallAction {
        CallAction::Accept {
            call_id: CALL_ID.to_owned(),
            call_creator: creator(),
            audio: Vec::new(),
        }
    }

    fn terminate(reason: Option<&str>) -> CallAction {
        CallAction::Terminate {
            call_id: CALL_ID.to_owned(),
            call_creator: creator(),
            reason: reason.map(str::to_owned),
            duration: None,
            audio_duration: None,
        }
    }

    use test_offers::{GROUP, group_offer, member, roster};

    #[test]
    fn a_group_offer_rings_with_its_caller_and_roster() {
        let incoming = group_offer(vec![
            member("200000000000001", true),
            member("200000000000002", false),
        ]);
        assert!(offer_is_group(&incoming));
        assert_eq!(
            offer_group(&incoming).map(|jid| jid.to_string()),
            Some(GROUP.to_owned())
        );
        let call = Call::ringing(GROUP.to_owned(), Box::new(incoming), false);
        assert!(call.is_group());
        let group = call.update().group.expect("a group call");
        assert_eq!(
            group.caller.as_deref(),
            Some("200000000000001@lid"),
            "the device that rang, without its device number"
        );
        assert_eq!(
            group.participants,
            vec![
                Participant {
                    id: "200000000000001@lid".to_owned(),
                    joined: true,
                    video: false,
                },
                Participant {
                    id: "200000000000002@lid".to_owned(),
                    joined: false,
                    video: false,
                },
            ]
        );
    }

    #[test]
    fn a_members_picture_comes_and_goes_with_their_camera() {
        use whatsapp_rust::voip::VideoState;
        let incoming = group_offer(vec![
            member("200000000000001", true),
            member("200000000000002", true),
        ]);
        let mut call = Call::ringing(GROUP.to_owned(), Box::new(incoming), true);
        call.phase = CallPhase::Active;
        let sender: Jid = "200000000000002:4@lid".parse().unwrap();
        let sending = |call: &Call| -> Vec<bool> {
            call.update()
                .group
                .unwrap()
                .participants
                .iter()
                .map(|person| person.video)
                .collect()
        };

        assert_eq!(
            call.group_picture(&sender),
            Some(("200000000000002@lid".to_owned(), true)),
            "the first picture, from any of the member's devices"
        );
        assert_eq!(
            call.group_picture(&sender),
            Some(("200000000000002@lid".to_owned(), false))
        );
        assert_eq!(sending(&call), [false, true]);
        assert_eq!(
            call.group_picture(&"200000000000077@lid".parse().unwrap()),
            None,
            "a stranger has no tile"
        );

        let stopped = CallEvent::PeerVideoStateChanged {
            source: sender.clone(),
            call_creator: test_offers::CREATOR.parse().unwrap(),
            state: VideoState::Stopped,
            orientation: None,
            upgrade_token: None,
        };
        assert!(call.media(&stopped).is_some(), "their tile goes back");
        assert_eq!(sending(&call), [false, false]);
        assert!(call.media(&stopped).is_none(), "only once");

        call.group_picture(&sender);
        let left = roster(2, vec![member("200000000000001", true)]);
        call.media(&CallEvent::GroupUpdated(Box::new(left)));
        let back = roster(
            3,
            vec![
                member("200000000000001", true),
                member("200000000000002", true),
            ],
        );
        call.media(&CallEvent::GroupUpdated(Box::new(back)));
        assert_eq!(
            sending(&call),
            [false, false],
            "someone who left and came back has not sent a picture yet"
        );
    }

    #[test]
    fn a_call_link_that_cannot_be_joined_says_so() {
        let mut call = dialing();
        call.call_id = String::new();
        call.chat = String::new();
        call.phase = CallPhase::Connecting;
        call.group = Some(GroupRoster {
            link: true,
            ..GroupRoster::default()
        });
        assert!(call.update().group.is_some_and(|group| group.link));
        let update = call
            .link_joined(Err("call-link ended before admission".to_owned()))
            .expect("the screen is told");
        assert_eq!(update.phase, CallPhase::Failed);
        assert_eq!(update.outcome, Some(CallOutcome::Failed));
        assert!(call.link_joined(Err("again".to_owned())).is_none());
    }

    #[tokio::test]
    async fn a_group_call_we_started_is_answered_by_a_member_joining() {
        let mut call = dialing();
        call.chat = GROUP.to_owned();
        call.group = Some(GroupRoster {
            own: vec!["200000000000099@lid".parse().unwrap()],
            ..GroupRoster::default()
        });
        let ringing = roster(
            1,
            vec![
                member("200000000000099", true),
                member("200000000000001", false),
                member("200000000000002", false),
            ],
        );
        let update = call
            .media(&CallEvent::GroupUpdated(Box::new(ringing)))
            .expect("the roster is drawn");
        assert_eq!(update.phase, CallPhase::Dialing, "only we are on it");
        assert!(call.media(&CallEvent::RelayAllocated).is_none());
        assert_eq!(
            call.phase(),
            CallPhase::Dialing,
            "a relay alone is no answer"
        );

        let joined = roster(
            2,
            vec![
                member("200000000000099", true),
                member("200000000000001", true),
                member("200000000000002", false),
            ],
        );
        let update = call
            .signaling(&CallAction::GroupUpdate {
                update: Box::new(joined),
            })
            .expect("a member joined");
        assert_eq!(update.phase, CallPhase::Active);
        assert!(update.started.is_some());

        let ended = call.hangup(None).await;
        assert_eq!(ended.outcome, Some(CallOutcome::Answered));
    }

    #[tokio::test]
    async fn a_group_call_we_started_that_nobody_joined_was_not_answered() {
        let mut call = dialing();
        call.chat = GROUP.to_owned();
        call.group = Some(GroupRoster {
            own: vec!["200000000000099@lid".parse().unwrap()],
            ..GroupRoster::default()
        });
        call.media(&CallEvent::GroupUpdated(Box::new(roster(
            1,
            vec![
                member("200000000000099", true),
                member("200000000000001", false),
            ],
        ))));
        let ended = call.hangup(None).await;
        assert_eq!(ended.phase, CallPhase::Ended);
        assert_eq!(ended.outcome, Some(CallOutcome::NoAnswer));
    }

    #[tokio::test]
    async fn a_group_calls_people_are_everyone_who_was_on_it() {
        let mut call = dialing();
        assert_eq!(call.group_people(), None, "a one-to-one call has no roster");
        call.chat = GROUP.to_owned();
        call.group = Some(GroupRoster {
            own: vec!["200000000000099@lid".parse().unwrap()],
            ..GroupRoster::default()
        });
        assert_eq!(call.group_people(), Some(Vec::new()), "nobody is on it yet");

        call.media(&CallEvent::GroupUpdated(Box::new(roster(
            1,
            vec![
                member("200000000000099", true),
                member("200000000000001", true),
                member("200000000000002", false),
            ],
        ))));
        assert_eq!(
            call.group_people().unwrap(),
            ["200000000000099@lid", "200000000000001@lid"],
            "the member on the call and our own entry, not the one only asked"
        );

        call.media(&CallEvent::GroupUpdated(Box::new(roster(
            2,
            vec![
                member("200000000000099", true),
                member("200000000000001", true),
                member("200000000000002", true),
            ],
        ))));
        assert_eq!(
            call.group_people().unwrap().len(),
            3,
            "the second member joined too"
        );

        let mut with_number = member("200000000000001", true);
        with_number.pn = Some("15550001111@s.whatsapp.net".parse().unwrap());
        call.media(&CallEvent::GroupUpdated(Box::new(roster(
            3,
            vec![
                member("200000000000099", true),
                with_number,
                member("200000000000002", true),
            ],
        ))));
        assert_eq!(
            call.group_people().unwrap().len(),
            3,
            "a second id for one person is one person"
        );

        call.media(&CallEvent::GroupUpdated(Box::new(roster(
            4,
            vec![
                member("200000000000099", true),
                member("200000000000001", true),
            ],
        ))));
        assert_eq!(
            call.group_people().unwrap().len(),
            3,
            "a member who left was still on the call"
        );
    }

    #[test]
    fn a_refused_group_call_fails() {
        let mut call = dialing();
        call.call_id = String::new();
        call.chat = GROUP.to_owned();
        call.group = Some(GroupRoster::default());
        let refusal = GroupRefusal {
            not_enabled: true,
            detail: "call service response failed: missing group-call integer attribute".to_owned(),
        };
        let update = call
            .group_started(Err(refusal.clone()))
            .expect("the screen is told");
        assert_eq!(update.phase, CallPhase::Failed);
        assert_eq!(update.outcome, Some(CallOutcome::Failed));
        assert!(
            update.group.is_some(),
            "drawn as the group's call to the end"
        );
        assert!(call.group_started(Err(refusal)).is_none());
    }

    #[test]
    fn a_427_refusal_reads_as_group_calls_not_enabled() {
        use whatsapp_rust::CallError;
        let unreadable = || CallError::Response("missing group-call integer attribute".to_owned());
        assert!(GroupRefusal::of(&unreadable(), Some(false)).not_enabled);
        assert!(!GroupRefusal::of(&unreadable(), Some(true)).not_enabled);
        assert!(!GroupRefusal::of(&unreadable(), None).not_enabled);
        let named = CallError::Response("offer rejected with error 427".to_owned());
        assert!(GroupRefusal::of(&named, Some(true)).not_enabled);
        assert!(GroupRefusal::of(&named, None).not_enabled);
        let other = CallError::Setup("group call requires 2..=31 remote users".to_owned());
        assert!(!GroupRefusal::of(&other, Some(false)).not_enabled);
        assert!(!GroupRefusal::of(&CallError::ResponseTimeout, Some(false)).not_enabled);
        assert_eq!(
            GroupRefusal::of(&unreadable(), Some(false)).detail,
            "call service response failed: missing group-call integer attribute"
        );
    }

    #[test]
    fn only_a_call_still_ringing_can_be_answered() {
        let call = Call::ringing(GROUP.to_owned(), Box::new(group_offer(Vec::new())), false);
        assert!(call.answerable(), "an offer nobody picked up yet");
        assert!(!Call::test_answered(PEER).answerable());
    }

    #[test]
    fn a_one_to_one_offer_is_no_group_call() {
        let incoming = IncomingCall::builder()
            .from(creator())
            .stanza_id("STANZA".to_owned())
            .offline(false)
            .action(CallAction::Offer {
                call_id: CALL_ID.to_owned(),
                call_creator: creator(),
                caller_pn: None,
                caller_country_code: None,
                device_class: None,
                joinable: false,
                is_video: false,
                audio: Vec::new(),
                group_jid: None,
            })
            .build();
        assert!(!offer_is_group(&incoming));
        let call = Call::ringing(PEER.to_owned(), Box::new(incoming), false);
        assert!(call.update().group.is_none());
    }

    #[test]
    fn an_invitation_from_the_call_service_names_the_member_who_added_us() {
        let mut incoming = group_offer(vec![member("200000000000003", true)]);
        incoming.from = format!("{CALL_ID}@call").parse().unwrap();
        incoming.participant = Some("200000000000003:7@lid".parse().unwrap());
        let call = Call::ringing(GROUP.to_owned(), Box::new(incoming), false);
        assert_eq!(
            call.update()
                .group
                .and_then(|group| group.caller)
                .as_deref(),
            Some("200000000000003@lid")
        );
    }

    #[test]
    fn a_group_calls_roster_follows_the_newest_snapshot() {
        let incoming = group_offer(vec![member("200000000000001", true)]);
        let mut call = Call::ringing(GROUP.to_owned(), Box::new(incoming), false);
        call.phase = CallPhase::Active;
        call.started = Some(Instant::now());

        let joined = roster(
            3,
            vec![
                member("200000000000001", true),
                member("200000000000002", true),
            ],
        );
        let update = call
            .media(&CallEvent::GroupUpdated(Box::new(joined.clone())))
            .expect("someone joined");
        assert_eq!(update.group.unwrap().joined().count(), 2);
        assert!(
            call.media(&CallEvent::GroupUpdated(Box::new(joined)))
                .is_none(),
            "the same roster again changes nothing"
        );

        let stale = roster(2, vec![member("200000000000001", true)]);
        assert!(
            call.signaling(&CallAction::GroupUpdate {
                update: Box::new(stale)
            })
            .is_none(),
            "an older snapshot is not applied"
        );
        assert_eq!(call.update().group.unwrap().participants.len(), 2);

        let left = roster(4, vec![member("200000000000002", true)]);
        let update = call
            .signaling(&CallAction::GroupUpdate {
                update: Box::new(left),
            })
            .expect("someone left");
        assert_eq!(update.group.unwrap().participants.len(), 1);

        assert!(
            call.signaling(&CallAction::Reject {
                call_id: CALL_ID.to_owned(),
                call_creator: creator(),
                reason: None,
            })
            .is_none(),
            "one member's refusal is not the end of the call"
        );
        assert_eq!(call.phase(), CallPhase::Active);

        let ended = call
            .signaling(&terminate(Some("group_call_ended")))
            .expect("the call service ends it");
        assert_eq!(ended.phase, CallPhase::Ended);
        assert_eq!(ended.outcome, Some(CallOutcome::Answered));
    }

    #[test]
    fn ringing_is_told_from_dialing_and_dialing_shows_no_duration() {
        let mut call = dialing();
        assert!(call.phase().is_live());
        assert!(!call.phase().is_connected(), "nobody has answered yet");
        let update = call.signaling(&preaccept()).expect("the peer is ringing");
        assert_eq!(update.phase, CallPhase::Ringing);
        assert_eq!(update.started, None, "the timer has not begun");
        assert!(call.signaling(&preaccept()).is_none());
    }

    #[test]
    fn a_relay_alone_never_makes_a_call_active() {
        let mut call = dialing();
        call.signaling(&preaccept()).expect("ringing");
        assert!(
            call.media(&CallEvent::RelayAllocated).is_none(),
            "nothing is published for a call that has not been answered"
        );
        assert_eq!(call.phase(), CallPhase::Ringing);
        assert!(call.started.is_none(), "the timer still has not begun");
    }

    #[test]
    fn the_answer_and_the_media_plane_together_make_a_call_active() {
        let mut call = dialing();
        let connecting = call.signaling(&accept()).expect("the peer answered");
        assert_eq!(connecting.phase, CallPhase::Connecting);
        assert_eq!(
            connecting.started, None,
            "there is no media path yet, so there is no call to time"
        );
        let active = call
            .media(&CallEvent::RelayAllocated)
            .expect("the media plane is live");
        assert_eq!(active.phase, CallPhase::Active);
        assert!(active.started.is_some(), "the duration starts now");
        assert!(call.phase().is_connected());
    }

    #[test]
    fn the_answer_arriving_second_still_makes_a_call_active() {
        let mut call = dialing();
        call.media(&CallEvent::RelayAllocated);
        let update = call.signaling(&accept()).expect("the peer answered");
        assert_eq!(update.phase, CallPhase::Active);
        assert!(update.started.is_some());
    }

    #[test]
    fn a_stanza_for_another_call_is_left_alone() {
        let mut call = dialing();
        let other = CallAction::Accept {
            call_id: "someone-elses-call".to_owned(),
            call_creator: creator(),
            audio: Vec::new(),
        };
        assert!(call.signaling(&other).is_none());
        assert_eq!(call.phase(), CallPhase::Dialing);
    }

    #[test]
    fn a_rejection_says_which_kind_it_was_and_releases_the_call() {
        for (reason, expected) in [
            (Some("busy"), CallOutcome::Busy),
            (Some("enc"), CallOutcome::Failed),
            (None, CallOutcome::Declined),
        ] {
            let mut call = dialing();
            call.media(&CallEvent::RelayAllocated);
            let update = call
                .signaling(&CallAction::Reject {
                    call_id: CALL_ID.to_owned(),
                    call_creator: creator(),
                    reason: reason.map(str::to_owned),
                })
                .expect("the peer rejected the call");
            assert_eq!(update.phase, CallPhase::Failed);
            assert_eq!(update.outcome, Some(expected));
            assert!(call.handle.is_none(), "the media is released");
            assert!(
                call.started.is_none(),
                "a call that was never answered has no length"
            );
        }
    }

    #[test]
    fn a_peer_who_never_answered_reads_as_no_answer_and_a_lost_line_as_connection_lost() {
        let mut call = dialing();
        call.signaling(&preaccept()).expect("ringing");
        let update = call
            .signaling(&terminate(Some("timeout")))
            .expect("the peer gave up");
        assert_eq!(update.phase, CallPhase::Failed);
        assert_eq!(update.outcome, Some(CallOutcome::NoAnswer));

        let mut call = dialing();
        call.media(&CallEvent::RelayAllocated);
        call.signaling(&accept()).expect("the peer answered");
        let update = call
            .media(&CallEvent::Closed(
                whatsapp_rust::voip_control::MediaCloseReason::RelayDisconnected,
            ))
            .expect("the media is gone");
        assert_eq!(update.phase, CallPhase::Ended);
        assert_eq!(update.outcome, Some(CallOutcome::ConnectionLost));
    }

    #[test]
    fn a_call_that_had_been_up_ends_as_answered_with_its_timer_running() {
        let mut call = dialing();
        call.media(&CallEvent::RelayAllocated);
        call.signaling(&accept()).expect("the peer answered");
        let started = call.started.expect("an active call has started");
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        let update = call.signaling(&terminate(None)).expect("the peer hung up");
        assert_eq!(update.phase, CallPhase::Ended);
        assert_eq!(update.outcome, Some(CallOutcome::Answered));
        assert_eq!(
            update.started,
            Some(started),
            "an answered call keeps its start"
        );
    }

    #[test]
    fn a_ring_that_outlives_any_offer_ends_as_a_missed_call() {
        let mut call = dialing();
        call.direction = CallDirection::Incoming;
        call.phase = CallPhase::Incoming;
        let rang = call.rang;
        assert!(
            !call.ring_lapsed(rang + RING_LIMIT),
            "still within the ring"
        );
        assert!(
            call.ring_lapsed(rang + RING_LIMIT + Duration::from_secs(1)),
            "rang past any offer"
        );

        let update = call.lapse_ring().expect("the lapsed ring ends");
        assert_eq!(update.phase, CallPhase::Failed);
        assert_eq!(update.outcome, Some(CallOutcome::Missed));
        assert!(
            call.lapse_ring().is_none(),
            "an ended call does not end twice"
        );

        let placed = dialing();
        assert!(!placed.ring_lapsed(placed.rang + RING_LIMIT * 10));
    }

    #[test]
    fn the_call_this_one_resolved_elsewhere_reads_as_the_right_kind_of_ending() {
        let mut call = dialing();
        let update = call
            .resolved_elsewhere(None)
            .expect("the other device took the call");
        assert_eq!(update.phase, CallPhase::Failed);
        assert_eq!(update.outcome, Some(CallOutcome::NoAnswer));

        let ringing = || {
            let mut incoming = dialing();
            incoming.direction = CallDirection::Incoming;
            incoming.phase = CallPhase::Incoming;
            incoming
        };
        let update = ringing()
            .resolved_elsewhere(None)
            .expect("resolved elsewhere");
        assert_eq!(update.phase, CallPhase::Failed);
        assert_eq!(update.outcome, Some(CallOutcome::Missed));

        let update = ringing()
            .resolved_elsewhere(Some(CallOutcome::AnsweredElsewhere))
            .expect("answered on the phone");
        assert_eq!(update.outcome, Some(CallOutcome::AnsweredElsewhere));
        let update = ringing()
            .resolved_elsewhere(Some(CallOutcome::DeclinedElsewhere))
            .expect("declined on the phone");
        assert_eq!(update.outcome, Some(CallOutcome::DeclinedElsewhere));

        let mut live = dialing();
        live.media(&CallEvent::RelayAllocated);
        live.signaling(&accept()).expect("the peer answered");
        let update = live.resolved_elsewhere(None).expect("resolved elsewhere");
        assert_eq!(update.phase, CallPhase::Ended);
        assert_eq!(update.outcome, Some(CallOutcome::AnsweredElsewhere));
        assert!(
            live.started.is_some(),
            "the call had been live here as well"
        );
    }

    #[test]
    fn a_call_resolved_elsewhere_before_it_is_active_is_not_answered_elsewhere() {
        let mut call = dialing();
        call.signaling(&accept()).expect("the peer answered");
        assert_eq!(call.phase(), CallPhase::Connecting);
        let update = call.resolved_elsewhere(None).expect("resolved elsewhere");
        assert_eq!(update.phase, CallPhase::Failed);
        assert_eq!(update.outcome, Some(CallOutcome::NoAnswer));
        assert!(call.started.is_none(), "never answered here");
    }

    #[tokio::test]
    async fn a_call_that_is_over_keeps_the_ending_it_recorded() {
        let mut call = dialing();
        call.media(&CallEvent::RelayAllocated);
        let rejected = call
            .signaling(&CallAction::Reject {
                call_id: CALL_ID.to_owned(),
                call_creator: creator(),
                reason: None,
            })
            .expect("the peer rejected the call");
        assert_eq!(rejected.outcome, Some(CallOutcome::Declined));

        assert!(call.signaling(&terminate(Some("timeout"))).is_none());
        assert_eq!(call.outcome, Some(CallOutcome::Declined));
        let update = call.hangup(None).await;
        assert_eq!(update.phase, CallPhase::Failed);
        assert_eq!(update.outcome, Some(CallOutcome::Declined));

        assert!(call.media(&CallEvent::RelayAllocateFailed(1)).is_none());
        assert!(call.media_ended().is_none());
    }

    #[test]
    fn a_video_call_is_refused_rather_than_quietly_downgraded() {
        assert!(require_video(false, false).is_ok());
        assert!(require_video(false, true).is_ok());
        assert!(require_video(true, true).is_ok());
        assert!(require_video(true, false).is_err());
    }

    #[test]
    fn a_peer_terminate_before_the_call_is_active_is_not_an_answered_call() {
        let mut call = dialing();
        call.signaling(&accept()).expect("the peer answered");
        assert_eq!(call.phase(), CallPhase::Connecting);
        assert!(call.started.is_none(), "no media path, so no duration");
        let update = call.signaling(&terminate(None)).expect("the peer hung up");
        assert_eq!(update.phase, CallPhase::Failed);
        assert_eq!(update.outcome, Some(CallOutcome::NoAnswer));
    }

    #[test]
    fn media_that_disappears_before_the_call_is_active_is_not_an_answered_call() {
        let mut call = dialing();
        call.signaling(&accept()).expect("the peer answered");
        assert_eq!(call.phase(), CallPhase::Connecting);
        let update = call
            .media(&CallEvent::Closed(
                whatsapp_rust::voip_control::MediaCloseReason::RelayDisconnected,
            ))
            .expect("the media is gone");
        assert_eq!(update.phase, CallPhase::Failed);
        assert_eq!(update.outcome, Some(CallOutcome::ConnectionLost));
        assert!(call.started.is_none(), "the call never came up");
    }
}

#[cfg(test)]
mod hardware_tests {
    #[test]
    #[ignore = "reads this machine's real devices"]
    fn the_machine_this_runs_on_lists_its_devices() {
        let list = super::devices();
        eprintln!("microphones: {:#?}", list.microphones);
        eprintln!("speakers: {:#?}", list.speakers);
        eprintln!("cameras: {:#?}", list.cameras);
        for device in list.microphones.iter().chain(&list.speakers) {
            assert!(
                !device.id.is_empty(),
                "a device is named by what the platform reports"
            );
            assert!(
                !device.id.ends_with(".monitor"),
                "a monitor of a sink is not an input anybody can speak into"
            );
        }
        for camera in &list.cameras {
            assert!(
                !camera.id.is_empty(),
                "a camera has an id: {}",
                camera.label
            );
        }
    }
}

#[cfg(test)]
pub(crate) mod test_offers {
    use super::*;

    pub const CALL_ID: &str = "3EB0CALLID";
    pub const CREATOR: &str = "200000000000001@lid";

    pub const GROUP: &str = "120363000000000001@g.us";

    pub fn member(lid: &str, joined: bool) -> GroupCallParticipant {
        let mut person =
            GroupCallParticipant::new(format!("{lid}@lid").parse().unwrap(), Vec::new());
        person.state = joined.then(|| "connected".to_owned());
        person
    }

    pub fn roster(transaction: u32, participants: Vec<GroupCallParticipant>) -> GroupCallUpdate {
        GroupCallUpdate::builder()
            .call_id(CALL_ID.to_owned())
            .call_creator(CREATOR.parse::<Jid>().unwrap())
            .group_jid(GROUP.parse().unwrap())
            .transaction_id(transaction)
            .media("audio".to_owned())
            .connected_limit(32)
            .joinable(true)
            .av_upgradable(false)
            .rekey_requested(false)
            .participants(participants)
            .build()
    }

    pub fn group_offer(participants: Vec<GroupCallParticipant>) -> IncomingCall {
        IncomingCall::builder()
            .from("200000000000001:3@lid".parse().unwrap())
            .stanza_id("STANZA".to_owned())
            .offline(false)
            .action(CallAction::Offer {
                call_id: CALL_ID.to_owned(),
                call_creator: CREATOR.parse::<Jid>().unwrap(),
                caller_pn: None,
                caller_country_code: None,
                device_class: None,
                joinable: true,
                is_video: false,
                audio: Vec::new(),
                group_jid: Some(GROUP.parse().unwrap()),
            })
            .group(Box::new(roster(1, participants)))
            .build()
    }
}
