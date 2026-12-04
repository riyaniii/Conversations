use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::pixels::ColorImage;

const MAX_WIDTH: u32 = 320;
const MAX_FRAMES: usize = 200;
const IDLE: Duration = Duration::from_secs(20);
const VISIBLE: Duration = Duration::from_millis(500);
const MAX_DECODERS: usize = 2;
const MAX_IMAGE_SIDE: u32 = 4096;
const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

const MAX_RESIDENT_FRAMES: usize = 600;

static DECODING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

struct DecodeSlot;

impl Drop for DecodeSlot {
    fn drop(&mut self) {
        DECODING.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

struct Decoded {
    frames: Vec<(ColorImage, Duration)>,
}

pub fn webp_moves(head: &[u8]) -> bool {
    if head.len() < 12 || &head[0..4] != b"RIFF" || &head[8..12] != b"WEBP" {
        return false;
    }
    let flagged = head.len() >= 21 && &head[12..16] == b"VP8X" && head[20] & 0x02 != 0;
    flagged
        || head[..head.len().min(64)]
            .windows(4)
            .any(|window| window == b"ANIM")
}

pub fn can_play_video() -> bool {
    true
}

fn ffmpeg_present() -> bool {
    crate::ffmpeg::available()
}

fn decode(path: &Path, limit: usize) -> Option<Decoded> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "jpg" | "jpeg" | "png" => decode_still(path),
        "webp" if limit == 1 => {
            decode_image(path, &extension, limit).or_else(|| decode_still(path))
        }
        "webp" | "gif" => decode_image(path, &extension, limit),
        "was" => crate::lottie::decode(path, limit).map(|frames| Decoded { frames }),
        _ => decode_video(path, limit),
    }
}

fn image_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(MAX_IMAGE_BYTES);
    limits
}

fn image_source(path: &Path) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_IMAGE_BYTES).then_some(bytes)
}

fn image_reader(bytes: &[u8]) -> Option<image::ImageReader<std::io::Cursor<&[u8]>>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    reader.limits(image_limits());
    Some(reader)
}

fn decode_still(path: &Path) -> Option<Decoded> {
    use image::ImageDecoder;
    let bytes = image_source(path)?;
    let mut decoder = image_reader(&bytes)?.into_decoder().ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut limits = image_limits();
    limits.reserve(decoder.total_bytes()).ok()?;
    decoder.set_limits(limits).ok()?;
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    if image.width() > MAX_WIDTH || image.height() > MAX_WIDTH {
        image = image.thumbnail(MAX_WIDTH, MAX_WIDTH);
    }
    image.apply_orientation(orientation);
    let image = image.to_rgba8();
    Some(Decoded {
        frames: vec![(to_color_image(&image), Duration::ZERO)],
    })
}

fn decode_image(path: &Path, extension: &str, limit: usize) -> Option<Decoded> {
    use image::AnimationDecoder;
    if extension != "gif" {
        return decode_webp(path, limit);
    }
    let file = std::fs::File::open(path).ok()?;
    let reader = std::io::BufReader::new(file);
    let frames = image::codecs::gif::GifDecoder::new(reader)
        .ok()?
        .into_frames();
    let mut decoded = Vec::new();
    for frame in frames.take(limit) {
        let frame = frame.ok()?;
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        let delay = Duration::from_millis(u64::from(numerator / denominator.max(1)).max(20));
        let image = frame.into_buffer();
        decoded.push((to_color_image(&image), delay));
    }
    Some(Decoded { frames: decoded })
}

fn decode_webp(path: &Path, limit: usize) -> Option<Decoded> {
    let bytes = image_source(path)?;
    let announced = webp_moves(&bytes);
    image_reader(&bytes)?.into_dimensions().ok()?;
    let decoder = webp_animation::Decoder::new(&bytes).ok()?;
    let (width, height) = decoder.dimensions();
    let mut decoded = Vec::new();
    let mut previous = 0i64;
    for frame in decoder.into_iter().take(limit.max(2)) {
        let image = image::RgbaImage::from_raw(width, height, frame.data().to_vec())?;
        let delay = (i64::from(frame.timestamp()) - previous).max(20) as u64;
        previous = i64::from(frame.timestamp());
        let image = if limit == 1 && (width > MAX_WIDTH || height > MAX_WIDTH) {
            image::DynamicImage::ImageRgba8(image)
                .thumbnail(MAX_WIDTH, MAX_WIDTH)
                .to_rgba8()
        } else {
            image
        };
        decoded.push((to_color_image(&image), Duration::from_millis(delay)));
    }
    if decoded.is_empty() || (decoded.len() < 2 && !announced) {
        return None;
    }
    decoded.truncate(limit);
    Some(Decoded { frames: decoded })
}

fn to_color_image(image: &image::RgbaImage) -> ColorImage {
    let image = if image.width() > MAX_WIDTH {
        let height = (image.height() * MAX_WIDTH / image.width()).max(1);
        image::imageops::resize(
            image,
            MAX_WIDTH,
            height,
            image::imageops::FilterType::Triangle,
        )
    } else {
        image.clone()
    };
    ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    )
}

fn decode_video(path: &Path, limit: usize) -> Option<Decoded> {
    decode_mp4(path, limit).or_else(|| decode_with_ffmpeg(path, limit))
}

fn decode_mp4(path: &Path, limit: usize) -> Option<Decoded> {
    let file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    decode_mp4_from(std::io::BufReader::new(file), size, limit)
}

fn decode_mp4_from<R: std::io::Read + std::io::Seek>(
    reader: R,
    size: u64,
    limit: usize,
) -> Option<Decoded> {
    let mut mp4 = mp4::Mp4Reader::read_header(reader, size).ok()?;
    let (track_id, timescale, shift, end, sps, pps, count) = {
        let track = mp4
            .tracks()
            .values()
            .find(|track| track.track_type().ok() == Some(mp4::TrackType::Video))?;
        (
            track.track_id(),
            u64::from(track.timescale().max(1)),
            edit_shift(track) as i64,
            track.duration(),
            track.sequence_parameter_set().ok()?.to_vec(),
            track.picture_parameter_set().ok()?.to_vec(),
            track.sample_count(),
        )
    };
    let end = (end.as_nanos() * u128::from(timescale) / 1_000_000_000) as i64;
    let mut decoder = openh264::decoder::Decoder::with_api_config(
        openh264::OpenH264API::from_source(),
        openh264::decoder::DecoderConfig::new()
            .flush_after_decode(openh264::decoder::Flush::NoFlush),
    )
    .ok()?;
    let mut images = Vec::new();
    let mut times: Vec<i64> = Vec::new();
    let mut parameters = Vec::new();
    push_annex_b(&mut parameters, &sps);
    push_annex_b(&mut parameters, &pps);
    let _ = decoder.decode(&parameters);
    let mut truncated = false;
    for sample_id in 1..=count {
        if images.len() >= limit {
            truncated = true;
            break;
        }
        let Ok(Some(sample)) = mp4.read_sample(track_id, sample_id) else {
            break;
        };
        times.push(sample.start_time as i64 + i64::from(sample.rendering_offset));
        let mut annex_b = Vec::with_capacity(sample.bytes.len() + 16);
        avcc_to_annex_b(&mut annex_b, &sample.bytes);
        if let Ok(Some(yuv)) = decoder.decode(&annex_b)
            && let Some(image) = frame_of(&yuv)
        {
            images.push(image);
        }
    }
    if let Ok(rest) = decoder.flush_remaining() {
        for yuv in &rest {
            if images.len() >= limit {
                truncated = true;
                break;
            }
            if let Some(image) = frame_of(yuv) {
                images.push(image);
            }
        }
    }
    if images.is_empty() {
        return None;
    }
    times.sort_unstable();
    let delay = |ticks: i64| {
        Duration::from_millis(
            (u64::try_from(ticks.max(0)).unwrap_or(0) * 1000 / timescale).clamp(20, 1000),
        )
    };
    let mut frames = Vec::with_capacity(images.len());
    for (index, image) in images.into_iter().enumerate() {
        let delay = if let Some(next) = times.get(index + 1) {
            delay(next - times[index])
        } else if truncated {
            frames
                .last()
                .map_or(Duration::from_millis(20), |(_, delay)| *delay)
        } else {
            delay(end - (times[index] - shift))
        };
        frames.push((image, delay));
    }
    Some(Decoded { frames })
}

pub(crate) fn decode_mp4_rgba(
    bytes: &[u8],
    max_frames: usize,
) -> Option<(u32, u32, f32, Vec<(image::RgbaImage, u32)>)> {
    let size = bytes.len() as u64;
    let mp4 = mp4::Mp4Reader::read_header(std::io::Cursor::new(bytes), size).ok()?;
    let track = mp4
        .tracks()
        .values()
        .find(|track| track.track_type().ok() == Some(mp4::TrackType::Video))?;
    let (width, height) = (u32::from(track.width()), u32::from(track.height()));
    let duration_secs = mp4.duration().as_secs_f32();
    let decoded = decode_mp4_from(std::io::Cursor::new(bytes), size, max_frames)?;
    let mut frames = Vec::with_capacity(decoded.frames.len());
    for (img, delay) in decoded.frames {
        let [w, h] = img.size;
        let raw: Vec<u8> = img
            .pixels
            .iter()
            .flat_map(|p| p.to_srgba_unmultiplied())
            .collect();
        if let Some(rgba) = image::RgbaImage::from_raw(w as u32, h as u32, raw) {
            frames.push((rgba, delay.as_millis().clamp(16, 1000) as u32));
        }
    }
    if frames.is_empty() {
        return None;
    }
    Some((width, height, duration_secs, frames))
}

#[derive(Clone, Debug)]
pub struct Poster {
    pub picture: Option<image::RgbImage>,
    pub width: u32,
    pub height: u32,
    pub seconds: u32,
}

fn color_image_to_rgb(frame: ColorImage) -> Option<image::RgbImage> {
    let [frame_width, frame_height] = frame.size;
    let rgb = frame
        .pixels
        .iter()
        .flat_map(|pixel| {
            let [r, g, b, _] = pixel.to_srgba_unmultiplied();
            [r, g, b]
        })
        .collect();
    image::RgbImage::from_raw(frame_width as u32, frame_height as u32, rgb)
}

pub(crate) fn poster(bytes: &[u8]) -> Option<Poster> {
    let size = bytes.len() as u64;
    let mp4 = mp4::Mp4Reader::read_header(std::io::Cursor::new(bytes), size).ok()?;
    let track = mp4
        .tracks()
        .values()
        .find(|track| track.track_type().ok() == Some(mp4::TrackType::Video))?;
    let (width, height) = (u32::from(track.width()), u32::from(track.height()));
    let seconds = mp4.duration().as_secs_f64().round() as u32;
    let frames = (track.frame_rate().round() as usize).clamp(1, 60);
    let picture = decode_mp4_from(std::io::Cursor::new(bytes), size, frames)
        .and_then(|decoded| decoded.frames.into_iter().last())
        .and_then(|(frame, _)| color_image_to_rgb(frame));
    (width > 0 && height > 0).then_some(Poster {
        picture,
        width,
        height,
        seconds,
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct VideoProbe {
    pub duration_secs: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub has_audio: bool,
}

fn parse_ffmpeg_probe_output(stderr: &str) -> VideoProbe {
    let mut probe = VideoProbe::default();
    let mut in_video_stream = false;
    let mut rotated_quarter_turn = false;

    for line in stderr.lines() {
        if probe.duration_secs.is_none()
            && let Some(idx) = line.find("Duration:")
        {
            let rest = line[idx + "Duration:".len()..].trim();
            if let Some(token) = rest.split(',').next().map(str::trim)
                && !token.eq_ignore_ascii_case("N/A")
            {
                let parts: Vec<&str> = token.split(':').collect();
                if parts.len() == 3
                    && let (Ok(h), Ok(m), Ok(s)) = (
                        parts[0].parse::<f64>(),
                        parts[1].parse::<f64>(),
                        parts[2].parse::<f64>(),
                    )
                    && h.is_finite()
                    && m.is_finite()
                    && s.is_finite()
                    && h >= 0.0
                    && m >= 0.0
                    && s >= 0.0
                {
                    probe.duration_secs = Some(h * 3600.0 + m * 60.0 + s);
                }
            }
        }

        if line.contains("Stream #") {
            if let Some(idx) = line.find("Video:") {
                in_video_stream = true;
                if probe.width.is_none() {
                    let rest = &line[idx + "Video:".len()..];
                    'segments: for segment in rest.split(',') {
                        for raw_token in segment.split_whitespace() {
                            let token = raw_token.trim_matches(|c: char| {
                                matches!(c, '[' | ']' | '(' | ')' | ',' | ';')
                            });
                            if token.starts_with("0x") || token.contains(':') {
                                continue;
                            }
                            if let Some((w_str, h_str)) = token.split_once('x')
                                && !w_str.is_empty()
                                && !h_str.is_empty()
                                && w_str.bytes().all(|b| b.is_ascii_digit())
                                && h_str.bytes().all(|b| b.is_ascii_digit())
                                && let (Ok(w), Ok(h)) = (w_str.parse::<u32>(), h_str.parse::<u32>())
                                && (2..=32_768).contains(&w)
                                && (2..=32_768).contains(&h)
                            {
                                probe.width = Some(w);
                                probe.height = Some(h);
                                break 'segments;
                            }
                        }
                    }
                }
            } else {
                in_video_stream = false;
                if line.contains("Audio:") {
                    probe.has_audio = true;
                }
            }
        } else if in_video_stream {
            if let Some(idx) = line.find("displaymatrix: rotation of") {
                let rest = line[idx + "displaymatrix: rotation of".len()..].trim();
                if let Some(tok) = rest.split_whitespace().next()
                    && let Ok(angle) = tok.parse::<f64>()
                {
                    let a = angle.abs();
                    if (a - 90.0).abs() < 1.0 || (a - 270.0).abs() < 1.0 {
                        rotated_quarter_turn = true;
                    }
                }
            } else {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("rotate")
                    && let Some(val) = rest.split_once(':').map(|(_, rhs)| rhs.trim())
                    && let Ok(deg) = val.parse::<i32>()
                    && deg.abs() % 180 == 90
                {
                    rotated_quarter_turn = true;
                }
            }
        }
    }

    if rotated_quarter_turn {
        std::mem::swap(&mut probe.width, &mut probe.height);
    }
    probe
}

pub(crate) fn probe_video_ffmpeg(path: &Path) -> Option<VideoProbe> {
    let out = crate::ffmpeg::command()
        .args(["-hide_banner", "-i"])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .ok()?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    let probe = parse_ffmpeg_probe_output(&stderr);
    (probe.duration_secs.is_some() || (probe.width.is_some() && probe.height.is_some()))
        .then_some(probe)
}

fn decode_mp4_first_frame<R: std::io::Read + std::io::Seek>(
    mp4: &mut mp4::Mp4Reader<R>,
    track_id: u32,
    sps: &[u8],
    pps: &[u8],
    sample_count: u32,
) -> Option<image::RgbImage> {
    let mut decoder = openh264::decoder::Decoder::with_api_config(
        openh264::OpenH264API::from_source(),
        openh264::decoder::DecoderConfig::new()
            .flush_after_decode(openh264::decoder::Flush::NoFlush),
    )
    .ok()?;
    let mut parameters = Vec::new();
    push_annex_b(&mut parameters, sps);
    push_annex_b(&mut parameters, pps);
    let _ = decoder.decode(&parameters);

    let max_samples = sample_count.min(16);
    for sample_id in 1..=max_samples {
        let Ok(Some(sample)) = mp4.read_sample(track_id, sample_id) else {
            break;
        };
        let mut annex_b = Vec::with_capacity(sample.bytes.len() + 16);
        avcc_to_annex_b(&mut annex_b, &sample.bytes);
        if let Ok(Some(yuv)) = decoder.decode(&annex_b)
            && let Some(image) = frame_of(&yuv)
        {
            return color_image_to_rgb(image);
        }
    }
    if let Ok(rest) = decoder.flush_remaining() {
        for yuv in &rest {
            if let Some(image) = frame_of(yuv) {
                return color_image_to_rgb(image);
            }
        }
    }
    None
}

fn poster_mp4_file(path: &Path) -> Option<Poster> {
    let file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    if size == 0 {
        return None;
    }
    let mut mp4 = mp4::Mp4Reader::read_header(std::io::BufReader::new(file), size).ok()?;
    let (track_id, width, height, sps_pps, count) = {
        let track = mp4
            .tracks()
            .values()
            .find(|track| track.track_type().ok() == Some(mp4::TrackType::Video))?;
        let width = u32::from(track.width());
        let height = u32::from(track.height());
        let sps_pps = track
            .sequence_parameter_set()
            .ok()
            .zip(track.picture_parameter_set().ok())
            .map(|(sps, pps)| (sps.to_vec(), pps.to_vec()));
        (track.track_id(), width, height, sps_pps, track.sample_count())
    };
    if width == 0 || height == 0 {
        return None;
    }
    let seconds = mp4.duration().as_secs_f64().round() as u32;
    let picture = sps_pps
        .and_then(|(sps, pps)| decode_mp4_first_frame(&mut mp4, track_id, &sps, &pps, count));
    Some(Poster {
        picture,
        width,
        height,
        seconds,
    })
}

fn extract_jpeg_frame_ffmpeg(path: &Path, seek_secs: &str) -> Option<image::DynamicImage> {
    let out = crate::ffmpeg::command()
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            seek_secs,
            "-i",
        ])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-f",
            "image2pipe",
            "-vcodec",
            "mjpeg",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    image::load_from_memory(&out.stdout).ok()
}

fn poster_file_ffmpeg(path: &Path, existing: Option<&Poster>) -> Option<Poster> {
    let probe = probe_video_ffmpeg(path);
    let try_half_second = probe
        .and_then(|p| p.duration_secs)
        .is_none_or(|duration| duration >= 0.6);
    let decoded = if try_half_second {
        extract_jpeg_frame_ffmpeg(path, "0.5")
            .or_else(|| extract_jpeg_frame_ffmpeg(path, "0"))
    } else {
        extract_jpeg_frame_ffmpeg(path, "0")
    };
    let frame_dims = decoded
        .as_ref()
        .map(|img| (img.width(), img.height()))
        .filter(|&(w, h)| w > 0 && h > 0);
    let (width, height) = frame_dims
        .or_else(|| existing.map(|p| (p.width, p.height)))
        .or_else(|| probe.and_then(|p| p.width.zip(p.height)))?;
    if width == 0 || height == 0 {
        return None;
    }
    let seconds = existing
        .map(|p| p.seconds)
        .filter(|&s| s > 0)
        .or_else(|| probe.and_then(|p| p.duration_secs).map(|d| d.round() as u32))
        .unwrap_or(0);
    let picture = decoded.map(|img| {
        if img.width() > MAX_WIDTH || img.height() > MAX_WIDTH {
            img.thumbnail(MAX_WIDTH, MAX_WIDTH).to_rgb8()
        } else {
            img.to_rgb8()
        }
    });
    Some(Poster {
        picture,
        width,
        height,
        seconds,
    })
}

pub fn poster_file(path: &Path) -> Option<Poster> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }
    let mp4_poster = poster_mp4_file(path);
    if let Some(ref poster) = mp4_poster
        && poster.picture.is_some()
    {
        return mp4_poster;
    }
    if crate::ffmpeg::ensure_available().is_ok()
        && let Some(ff_poster) = poster_file_ffmpeg(path, mp4_poster.as_ref())
    {
        return Some(ff_poster);
    }
    mp4_poster
}

pub fn transcode_video_for_whatsapp(
    source: &Path,
    max_bytes: u64,
    dest_dir: &Path,
) -> Result<PathBuf, String> {
    let meta = std::fs::metadata(source)
        .map_err(|error| format!("Could not read source video metadata: {error}"))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err("Source video file is missing or empty.".to_owned());
    }
    if max_bytes == 0 {
        return Err("Maximum video size limit must be greater than zero.".to_owned());
    }

    crate::ffmpeg::ensure_available()?;
    std::fs::create_dir_all(dest_dir)
        .map_err(|error| format!("Could not create video destination directory: {error}"))?;

    let probe = probe_video_ffmpeg(source).unwrap_or_default();
    let duration_secs = probe
        .duration_secs
        .filter(|d| d.is_finite() && *d > 0.1)
        .or_else(|| poster_mp4_file(source).map(|p| f64::from(p.seconds.max(1))))
        .unwrap_or(10.0);

    let (initial_video_kbps, initial_audio_kbps, use_crf) =
        compute_whatsapp_bitrate_plan(max_bytes, duration_secs, probe.has_audio);

    static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stem: String = source
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .take(40)
                .collect()
        })
        .unwrap_or_else(|| "video".to_owned());
    let output = dest_dir.join(format!("{stem}-wa-{}-{seq}.mp4", std::process::id()));

    run_whatsapp_transcode(
        source,
        &output,
        1280,
        initial_video_kbps,
        initial_audio_kbps,
        use_crf,
    )?;

    let out_size = std::fs::metadata(&output)
        .map(|m| m.len())
        .unwrap_or(0);
    if out_size == 0 {
        let _ = std::fs::remove_file(&output);
        return Err("FFmpeg produced an empty video file.".to_owned());
    }

    if out_size > max_bytes {
        let scaled = ((u64::from(initial_video_kbps) * max_bytes * 78) / (out_size * 100))
            .clamp(48, u64::from(initial_video_kbps.saturating_sub(16).max(48)))
            as u32;
        let retry_audio_kbps = if initial_audio_kbps > 0 {
            initial_audio_kbps.min(48)
        } else {
            0
        };
        let retry_max_edge = if scaled < 300 { 640 } else { 1280 };
        run_whatsapp_transcode(
            source,
            &output,
            retry_max_edge,
            scaled,
            retry_audio_kbps,
            false,
        )?;
        let final_size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
        if final_size == 0 || final_size > max_bytes {
            let _ = std::fs::remove_file(&output);
            return Err(format!(
                "Transcoded video ({final_size} bytes) exceeds the {max_bytes} byte limit."
            ));
        }
    }

    Ok(output)
}

fn compute_whatsapp_bitrate_plan(
    max_bytes: u64,
    duration_secs: f64,
    has_audio: bool,
) -> (u32, u32, bool) {
    let total_bps = (max_bytes as f64 * 0.90 * 8.0) / duration_secs.max(0.5);
    let audio_kbps = if !has_audio {
        0
    } else if total_bps < 320_000.0 {
        48
    } else if total_bps < 600_000.0 {
        64
    } else if total_bps < 1_000_000.0 {
        96
    } else {
        128
    };
    let raw_video_kbps = ((total_bps - f64::from(audio_kbps) * 1000.0) / 1000.0).floor();
    let video_kbps = (raw_video_kbps.clamp(64.0, 8000.0)) as u32;
    let use_crf = raw_video_kbps >= 4000.0;
    (video_kbps, audio_kbps, use_crf)
}

fn run_whatsapp_transcode(
    source: &Path,
    output: &Path,
    max_edge: u32,
    video_kbps: u32,
    audio_kbps: u32,
    use_crf: bool,
) -> Result<(), String> {
    let scale = format!(
        "scale='min({max_edge},iw)':'min({max_edge},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2"
    );
    let maxrate = format!("{video_kbps}k");
    let bufsize = format!("{}k", (video_kbps.saturating_mul(2)).max(128));

    let mut cmd = crate::ffmpeg::command();
    cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(source)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-preset",
            "fast",
            "-profile:v",
            "high",
            "-level",
            "4.1",
            "-vf",
            &scale,
        ]);

    if use_crf {
        cmd.args(["-crf", "24", "-maxrate", &maxrate, "-bufsize", &bufsize]);
    } else {
        cmd.args([
            "-b:v",
            &maxrate,
            "-maxrate",
            &maxrate,
            "-bufsize",
            &bufsize,
        ]);
    }

    if audio_kbps > 0 {
        let abr = format!("{audio_kbps}k");
        cmd.args(["-c:a", "aac", "-b:a", &abr, "-ac", "2"]);
    } else {
        cmd.arg("-an");
    }

    cmd.args(["-movflags", "+faststart"])
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    let out = cmd
        .output()
        .map_err(|error| format!("Failed to run FFmpeg video transcode: {error}"))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(output);
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("FFmpeg transcode failed with status {}", out.status)
        } else {
            format!("FFmpeg transcode failed: {stderr}")
        });
    }
    Ok(())
}

fn frame_of(yuv: &openh264::decoder::DecodedYUV<'_>) -> Option<ColorImage> {
    use openh264::formats::YUVSource;

    let (width, height) = yuv.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    let mut rgba = vec![0u8; width * height * 4];
    yuv.write_rgba8(&mut rgba);
    let image = image::RgbaImage::from_raw(width as u32, height as u32, rgba)?;
    let out_width = (width as u32).min(MAX_WIDTH);
    let out_height = ((height as u64 * out_width as u64 / width as u64) as u32).max(1);
    let scaled = if out_width == width as u32 {
        image
    } else {
        image::imageops::resize(
            &image,
            out_width,
            out_height,
            image::imageops::FilterType::Triangle,
        )
    };
    Some(to_color_image(&scaled))
}

pub(crate) fn edit_shift(track: &mp4::Mp4Track) -> u64 {
    track
        .trak
        .edts
        .as_ref()
        .and_then(|edts| edts.elst.as_ref())
        .and_then(|elst| {
            elst.entries
                .iter()
                .map(|entry| entry.media_time)
                .find(|&time| time != u64::from(u32::MAX) && time != u64::MAX)
        })
        .unwrap_or(0)
}

pub(crate) fn push_annex_b(out: &mut Vec<u8>, nal: &[u8]) {
    out.extend_from_slice(&[0, 0, 0, 1]);
    out.extend_from_slice(nal);
}

pub(crate) fn avcc_to_annex_b(out: &mut Vec<u8>, sample: &[u8]) {
    let mut rest = sample;
    while rest.len() >= 4 {
        let length = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        rest = &rest[4..];
        if length == 0 || length > rest.len() {
            break;
        }
        push_annex_b(out, &rest[..length]);
        rest = &rest[length..];
    }
}

fn decode_with_ffmpeg(path: &Path, limit: usize) -> Option<Decoded> {
    if !ffmpeg_present() {
        return None;
    }
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .ok()?;
    let dimensions = String::from_utf8_lossy(&probe.stdout);
    let mut parts = dimensions.trim().split(',');
    let width: u32 = parts.next()?.trim().parse().ok()?;
    let height: u32 = parts.next()?.trim().parse().ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    let out_width = width.min(MAX_WIDTH);
    let out_height = ((height as u64 * out_width as u64 / width as u64) as u32).max(2) & !1;
    let fps = 15u32;
    let mut child = crate::ffmpeg::command()
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-an",
            "-vf",
            &format!("fps={fps},scale={out_width}:{out_height}"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let frame_bytes = (out_width * out_height * 4) as usize;
    let mut frames = Vec::new();
    let delay = Duration::from_millis(1000 / u64::from(fps));
    let mut buffer = vec![0u8; frame_bytes];
    while frames.len() < limit {
        if stdout.read_exact(&mut buffer).is_err() {
            break;
        }
        frames.push((
            ColorImage::from_rgba_unmultiplied([out_width as usize, out_height as usize], &buffer),
            delay,
        ));
    }
    let _ = child.kill();
    let _ = child.wait();
    (!frames.is_empty()).then_some(Decoded { frames })
}

