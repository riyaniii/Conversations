use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

pub const DUMP_VARIABLE: &str = "CONVERSATIONS_CALL_VIDEO_DUMP";

pub fn nal_units(access_unit: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = access_unit;
    std::iter::from_fn(move || {
        let start = start_code_end(rest)?;
        rest = &rest[start..];
        let end = next_start_code(rest).unwrap_or(rest.len());
        let (unit, tail) = rest.split_at(end);
        rest = tail;
        let unit = unit.strip_suffix(&[0]).unwrap_or(unit);
        Some(unit)
    })
}

fn start_code_end(data: &[u8]) -> Option<usize> {
    data.windows(3)
        .position(|window| window == [0, 0, 1])
        .map(|at| at + 3)
}

fn next_start_code(data: &[u8]) -> Option<usize> {
    data.windows(3).position(|window| window == [0, 0, 1])
}

pub fn has_idr(access_unit: &[u8]) -> bool {
    nal_units(access_unit).any(|unit| unit.first().is_some_and(|header| header & 0x1f == 5))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamProfile {
    pub profile: u8,
    pub constraints: u8,
    pub level: u8,
}

impl StreamProfile {
    pub fn name(self) -> &'static str {
        match self.profile {
            66 if self.constraints & 0x40 != 0 => "Constrained Baseline",
            66 => "Baseline",
            77 => "Main",
            88 => "Extended",
            100 => "High",
            110 => "High 10",
            122 => "High 4:2:2",
            244 => "High 4:4:4",
            _ => "other",
        }
    }
}

pub fn stream_profile(access_unit: &[u8]) -> Option<StreamProfile> {
    nal_units(access_unit)
        .find(|unit| unit.first().is_some_and(|header| header & 0x1f == 7))
        .and_then(|sps| match sps {
            [_, profile, constraints, level, ..] => Some(StreamProfile {
                profile: *profile,
                constraints: *constraints,
                level: *level,
            }),
            _ => None,
        })
}

#[derive(Debug, Default)]
pub struct VideoCounters {
    sent_frames: AtomicU32,
    sent_keyframes: AtomicU32,
    largest_keyframe: AtomicU32,
    decoded: AtomicU32,
    undecodable: AtomicU32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VideoCounts {
    pub sent_frames: u32,
    pub sent_keyframes: u32,
    pub largest_keyframe: u32,
    pub decoded: u32,
    pub undecodable: u32,
}

impl VideoCounters {
    pub fn sent(&self, access_unit: &[u8]) {
        self.sent_frames.fetch_add(1, Ordering::Relaxed);
        if has_idr(access_unit) {
            self.sent_keyframes.fetch_add(1, Ordering::Relaxed);
            let bytes = u32::try_from(access_unit.len()).unwrap_or(u32::MAX);
            self.largest_keyframe.fetch_max(bytes, Ordering::Relaxed);
        }
    }

    pub fn decoded(&self) {
        self.decoded.fetch_add(1, Ordering::Relaxed);
    }

    pub fn undecodable(&self) {
        self.undecodable.fetch_add(1, Ordering::Relaxed);
    }

    pub fn take(&self) -> VideoCounts {
        VideoCounts {
            sent_frames: self.sent_frames.swap(0, Ordering::Relaxed),
            sent_keyframes: self.sent_keyframes.swap(0, Ordering::Relaxed),
            largest_keyframe: self.largest_keyframe.swap(0, Ordering::Relaxed),
            decoded: self.decoded.swap(0, Ordering::Relaxed),
            undecodable: self.undecodable.swap(0, Ordering::Relaxed),
        }
    }
}

pub struct CallVideo {
    pub counters: VideoCounters,
    pub sent: Dump,
    pub received: Dump,
}

impl CallVideo {
    pub fn new(call_id: &str) -> Self {
        Self {
            counters: VideoCounters::default(),
            sent: Dump::open(call_id, "sent"),
            received: Dump::open(call_id, "received"),
        }
    }
}

pub struct Dump {
    file: Mutex<Option<std::io::BufWriter<std::fs::File>>>,
}

impl Dump {
    pub fn open(call_id: &str, direction: &str) -> Self {
        let file = std::env::var_os(DUMP_VARIABLE)
            .filter(|folder| !folder.is_empty())
            .and_then(|folder| Self::create(Path::new(&folder), call_id, direction));
        Self {
            file: Mutex::new(file),
        }
    }

    fn create(
        folder: &Path,
        call_id: &str,
        direction: &str,
    ) -> Option<std::io::BufWriter<std::fs::File>> {
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let path = dump_path(folder, started, call_id, direction);
        let created = std::fs::create_dir_all(folder).and_then(|()| std::fs::File::create(&path));
        match created {
            Ok(file) => {
                log::info!("[CALL] writing the {direction} video to {}", path.display());
                Some(std::io::BufWriter::new(file))
            }
            Err(error) => {
                log::warn!("[CALL] the {direction} video cannot be dumped: {error}");
                None
            }
        }
    }

    pub fn write(&self, access_unit: &[u8]) {
        let mut file = self.file.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(writer) = file.as_mut()
            && let Err(error) = writer.write_all(access_unit)
        {
            log::warn!("[CALL] the video dump stopped: {error}");
            *file = None;
        }
    }
}

fn dump_path(folder: &Path, started: u64, call_id: &str, direction: &str) -> PathBuf {
    let call: String = call_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(32)
        .collect();
    let name = if call.is_empty() {
        format!("{started}-{direction}.h264")
    } else {
        format!("{started}-{call}-{direction}.h264")
    };
    folder.join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyframe() -> Vec<u8> {
        let mut unit = vec![0, 0, 0, 1, 0x09, 0xf0];
        unit.extend([0, 0, 0, 1, 0x67, 66, 0xc0, 31, 0xaa]);
        unit.extend([0, 0, 1, 0x68, 0xce]);
        unit.extend([0, 0, 1, 0x65, 0x88, 0x84]);
        unit
    }

    #[test]
    fn an_access_unit_splits_into_its_nal_units() {
        let unit = keyframe();
        let headers: Vec<u8> = nal_units(&unit).map(|nal| nal[0] & 0x1f).collect();
        assert_eq!(headers, [9, 7, 8, 5]);
        assert_eq!(
            nal_units(&unit).nth(1),
            Some(&[0x67, 66, 0xc0, 31, 0xaa][..])
        );
    }

    #[test]
    fn a_keyframe_is_told_from_a_delta_frame() {
        assert!(has_idr(&keyframe()));
        assert!(!has_idr(&[0, 0, 0, 1, 0x09, 0xf0, 0, 0, 1, 0x41, 0x9a]));
    }

    #[test]
    fn the_stream_profile_is_read_from_its_parameter_set() {
        let profile = stream_profile(&keyframe()).expect("an SPS");
        assert_eq!(
            profile,
            StreamProfile {
                profile: 66,
                constraints: 0xc0,
                level: 31
            }
        );
        assert_eq!(profile.name(), "Constrained Baseline");
        assert_eq!(stream_profile(&[0, 0, 1, 0x41, 0x9a]), None);
    }

    #[test]
    fn counters_count_keyframes_and_reset_when_read() {
        let counters = VideoCounters::default();
        counters.sent(&keyframe());
        counters.sent(&[0, 0, 1, 0x41, 0x9a]);
        counters.decoded();
        counters.undecodable();
        let counts = counters.take();
        assert_eq!(counts.sent_frames, 2);
        assert_eq!(counts.sent_keyframes, 1);
        assert_eq!(counts.largest_keyframe, keyframe().len() as u32);
        assert_eq!((counts.decoded, counts.undecodable), (1, 1));
        assert_eq!(counters.take(), VideoCounts::default());
    }

    #[test]
    fn a_dump_file_is_named_by_the_call_and_the_direction() {
        let path = dump_path(
            Path::new("/dumps"),
            1_760_000_000,
            "00CA6C61/../x",
            "received",
        );
        assert_eq!(path, Path::new("/dumps/1760000000-00CA6C61x-received.h264"));
        let path = dump_path(Path::new("/dumps"), 1_760_000_000, "", "sent");
        assert_eq!(path, Path::new("/dumps/1760000000-sent.h264"));
    }

    #[test]
    fn a_dump_writes_what_it_is_given() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = Dump::create(folder.path(), "call", "sent").expect("created");
        let dump = Dump {
            file: Mutex::new(Some(file)),
        };
        dump.write(&keyframe());
        drop(dump);
        let written = std::fs::read_dir(folder.path())
            .expect("listed")
            .flatten()
            .map(|entry| std::fs::read(entry.path()).expect("read"))
            .next()
            .expect("written");
        assert_eq!(written, keyframe());
    }
}
