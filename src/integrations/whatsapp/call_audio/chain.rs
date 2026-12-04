use sonora::config::{AdaptiveDigital, GainController2, NoiseSuppression};
use sonora::{AudioProcessing, Config, StreamConfig};
use sonora_aec3::block::Block;
use sonora_aec3::block_framer::BlockFramer;
use sonora_aec3::block_processor::BlockProcessor;
use sonora_aec3::config::{EchoCanceller3Config, TransparentModeType};
use sonora_aec3::frame_blocker::FrameBlocker;

use super::RATE;

const CHUNK: usize = RATE as usize / 100;
const HALF: usize = CHUNK / 2;
const SCALE: f32 = 32_768.0;
const MAX_GAIN_DB: f32 = 20.0;

#[derive(Clone, Debug)]
pub struct ChainSettings {
    pub aec3: EchoCanceller3Config,
    pub noise_suppression: bool,
    pub gain_control: bool,
}

impl ChainSettings {
    pub fn call() -> Self {
        Self {
            aec3: tuned(),
            noise_suppression: true,
            gain_control: true,
        }
    }

    pub fn stock() -> Self {
        Self {
            aec3: EchoCanceller3Config::default(),
            noise_suppression: true,
            gain_control: true,
        }
    }
}

fn tuned() -> EchoCanceller3Config {
    let mut config = EchoCanceller3Config::default();
    config.ep_strength.default_len = -0.985;
    config.filter.refined.length_blocks = 60;
    config
}

pub fn apply_setting(
    config: &mut EchoCanceller3Config,
    key: &str,
    value: &str,
) -> Result<(), String> {
    fn number<T: std::str::FromStr>(value: &str) -> Result<T, String> {
        value.parse().map_err(|_| format!("not a number: {value}"))
    }
    fn flag(value: &str) -> Result<bool, String> {
        match value {
            "on" | "true" | "1" => Ok(true),
            "off" | "false" | "0" => Ok(false),
            other => Err(format!("expected on or off, got {other}")),
        }
    }
    let suppressor = &mut config.suppressor;
    match key {
        "filter.length_blocks" => {
            let blocks = number(value)?;
            config.filter.refined.length_blocks = blocks;
            config.filter.refined_initial.length_blocks = blocks;
            config.filter.coarse.length_blocks = blocks;
            config.filter.coarse_initial.length_blocks = blocks;
        }
        "filter.refined.length_blocks" => config.filter.refined.length_blocks = number(value)?,
        "filter.coarse.length_blocks" => config.filter.coarse.length_blocks = number(value)?,
        "filter.conservative_initial_phase" => {
            config.filter.conservative_initial_phase = flag(value)?;
        }
        "filter.initial_state_seconds" => config.filter.initial_state_seconds = number(value)?,
        "filter.high_pass_filter_echo_reference" => {
            config.filter.high_pass_filter_echo_reference = flag(value)?;
        }
        "delay.num_filters" => config.delay.num_filters = number(value)?,
        "delay.down_sampling_factor" => config.delay.down_sampling_factor = number(value)?,
        "delay.delay_headroom_samples" => config.delay.delay_headroom_samples = number(value)?,
        "delay.fixed_capture_delay_samples" => {
            config.delay.fixed_capture_delay_samples = number(value)?;
        }
        "erle.min" => config.erle.min = number(value)?,
        "erle.max_l" => config.erle.max_l = number(value)?,
        "erle.max_h" => config.erle.max_h = number(value)?,
        "erle.onset_detection" => config.erle.onset_detection = flag(value)?,
        "erle.num_sections" => config.erle.num_sections = number(value)?,
        "ep_strength.default_gain" => config.ep_strength.default_gain = number(value)?,
        "ep_strength.default_len" => config.ep_strength.default_len = number(value)?,
        "ep_strength.nearend_len" => config.ep_strength.nearend_len = number(value)?,
        "ep_strength.bounded_erl" => config.ep_strength.bounded_erl = flag(value)?,
        "ep_strength.echo_can_saturate" => config.ep_strength.echo_can_saturate = flag(value)?,
        "echo_removal_control.has_clock_drift" => {
            config.echo_removal_control.has_clock_drift = flag(value)?;
        }
        "echo_removal_control.linear_and_stable_echo_path" => {
            config.echo_removal_control.linear_and_stable_echo_path = flag(value)?;
        }
        "echo_removal_control.transparent_mode" => {
            config.echo_removal_control.transparent_mode = match value {
                "legacy" => TransparentModeType::Legacy,
                "hmm" => TransparentModeType::Hmm,
                other => return Err(format!("expected legacy or hmm, got {other}")),
            };
        }
        "echo_model.model_reverb_in_nonlinear_mode" => {
            config.echo_model.model_reverb_in_nonlinear_mode = flag(value)?;
        }
        "suppressor.scale" => {
            let scale: f32 = number(value)?;
            for tuning in [
                &mut suppressor.normal_tuning,
                &mut suppressor.nearend_tuning,
            ] {
                for mask in [&mut tuning.mask_lf, &mut tuning.mask_hf] {
                    mask.enr_transparent *= scale;
                    mask.enr_suppress *= scale;
                }
            }
        }
        "suppressor.normal.enr_transparent" => {
            let v = number(value)?;
            suppressor.normal_tuning.mask_lf.enr_transparent = v;
            suppressor.normal_tuning.mask_hf.enr_transparent = v;
        }
        "suppressor.normal.enr_suppress" => {
            let v = number(value)?;
            suppressor.normal_tuning.mask_lf.enr_suppress = v;
            suppressor.normal_tuning.mask_hf.enr_suppress = v;
        }
        "suppressor.normal.max_dec_factor_lf" => {
            suppressor.normal_tuning.max_dec_factor_lf = number(value)?;
        }
        "suppressor.normal.max_inc_factor" => {
            suppressor.normal_tuning.max_inc_factor = number(value)?;
        }
        "suppressor.nearend_average_blocks" => {
            suppressor.nearend_average_blocks = number(value)?;
        }
        "suppressor.dominant_nearend.enr_threshold" => {
            suppressor.dominant_nearend_detection.enr_threshold = number(value)?;
        }
        "suppressor.dominant_nearend.enr_exit_threshold" => {
            suppressor.dominant_nearend_detection.enr_exit_threshold = number(value)?;
        }
        "suppressor.dominant_nearend.snr_threshold" => {
            suppressor.dominant_nearend_detection.snr_threshold = number(value)?;
        }
        "suppressor.dominant_nearend.hold_duration" => {
            suppressor.dominant_nearend_detection.hold_duration = number(value)?;
        }
        "suppressor.dominant_nearend.trigger_threshold" => {
            suppressor.dominant_nearend_detection.trigger_threshold = number(value)?;
        }
        "suppressor.use_subband_nearend_detection" => {
            suppressor.use_subband_nearend_detection = flag(value)?;
        }
        "suppressor.conservative_hf_suppression" => {
            suppressor.conservative_hf_suppression = flag(value)?;
        }
        "suppressor.floor_first_increase" => suppressor.floor_first_increase = number(value)?,
        other => return Err(format!("unknown AEC3 setting {other}")),
    }
    Ok(())
}

pub struct Chain {
    high_pass: sonora::high_pass_filter::HighPassFilter,
    processor: BlockProcessor,
    render_blocker: FrameBlocker,
    capture_blocker: FrameBlocker,
    output_framer: BlockFramer,
    block: Block,
    capture: Vec<Vec<f32>>,
    half: Vec<Vec<Vec<f32>>>,
    post: Option<AudioProcessing>,
    scratch: Vec<f32>,
}

impl Chain {
    pub fn new(settings: &ChainSettings) -> Self {
        let mut aec3 = settings.aec3.clone();
        if !aec3.validate() {
            log::debug!("[CALL] AEC3 clamped some of its settings to their limits");
        }
        let post = (settings.noise_suppression || settings.gain_control).then(|| {
            let stream = StreamConfig::new(RATE, 1);
            AudioProcessing::builder()
                .config(Config {
                    noise_suppression: settings.noise_suppression.then(NoiseSuppression::default),
                    gain_controller2: settings.gain_control.then(|| GainController2 {
                        input_volume_controller: false,
                        adaptive_digital: Some(AdaptiveDigital {
                            max_gain_db: MAX_GAIN_DB,
                            initial_gain_db: 0.0,
                            ..AdaptiveDigital::default()
                        }),
                        ..GainController2::default()
                    }),
                    ..Config::default()
                })
                .capture_config(stream)
                .render_config(stream)
                .build()
        });
        Self {
            high_pass: sonora::high_pass_filter::HighPassFilter::new(RATE as i32, 1),
            processor: BlockProcessor::new(&aec3, RATE as usize, 1, 1),
            render_blocker: FrameBlocker::new(1, 1),
            capture_blocker: FrameBlocker::new(1, 1),
            output_framer: BlockFramer::new(1, 1),
            block: Block::new(1, 1),
            capture: vec![vec![0.0; CHUNK]],
            half: vec![vec![vec![0.0; HALF]]],
            post,
            scratch: vec![0.0; CHUNK],
        }
    }

    pub fn render(&mut self, chunk: &[f32]) {
        let mut scaled = [0.0_f32; CHUNK];
        for (to, from) in scaled.iter_mut().zip(chunk) {
            *to = from * SCALE;
        }
        for half in scaled.as_chunks::<HALF>().0 {
            self.render_blocker
                .insert_sub_frame_and_extract_block(&[vec![&half[..]]], &mut self.block);
            self.processor.buffer_render(&self.block);
        }
        if self.render_blocker.is_block_available() {
            self.render_blocker.extract_block(&mut self.block);
            self.processor.buffer_render(&self.block);
        }
    }

    pub fn capture(&mut self, chunk: &mut [f32], hint_ms: Option<i32>) {
        if let Some(hint) = hint_ms {
            self.processor.set_audio_buffer_delay(hint.clamp(0, 500));
        }
        let saturated = chunk.iter().any(|s| s.abs() * SCALE >= 32_700.0);
        for (to, from) in self.capture[0].iter_mut().zip(chunk.iter()) {
            *to = from * SCALE;
        }
        self.high_pass.process_channels(&mut self.capture);
        for index in 0..2 {
            let half = &self.capture[0][index * HALF..(index + 1) * HALF];
            self.capture_blocker
                .insert_sub_frame_and_extract_block(&[vec![half]], &mut self.block);
            self.processor
                .process_capture(false, saturated, None, &mut self.block);
            self.output_framer
                .insert_block_and_extract_sub_frame(&self.block, &mut self.half);
            for (to, from) in chunk[index * HALF..(index + 1) * HALF]
                .iter_mut()
                .zip(&self.half[0][0])
            {
                *to = from / SCALE;
            }
        }
        if self.capture_blocker.is_block_available() {
            self.capture_blocker.extract_block(&mut self.block);
            self.processor
                .process_capture(false, saturated, None, &mut self.block);
            self.output_framer.insert_block(&self.block);
        }
        if let Some(post) = &mut self.post
            && post
                .process_capture_f32(&[&chunk[..]], &mut [&mut self.scratch[..]])
                .is_ok()
        {
            chunk.copy_from_slice(&self.scratch);
        }
    }

    pub fn metrics(&self) -> (f64, f64, i32) {
        let metrics = self.processor.get_metrics();
        (
            metrics.echo_return_loss_enhancement,
            metrics.echo_return_loss,
            metrics.delay_ms,
        )
    }
}
