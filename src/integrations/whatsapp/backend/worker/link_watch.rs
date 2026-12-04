use std::time::{Duration, Instant, SystemTime};

pub(super) const SLEEP_GAP: Duration = Duration::from_secs(30);

pub(super) const SILENCE_LIMIT: Duration = Duration::from_secs(120);

pub(super) const CHECK_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    Healthy,
    Slept(Duration),
    Silent(Duration),
    SocketLost,
}

pub(super) struct LinkWatch {
    clock_check: bool,
    last_tick: Option<(Instant, SystemTime)>,
    frames: Option<(u64, Instant)>,
}

impl Default for LinkWatch {
    fn default() -> Self {
        Self {
            clock_check: !RESUME_REPORTED,
            last_tick: None,
            frames: None,
        }
    }
}

const RESUME_REPORTED: bool = cfg!(any(target_os = "linux", target_os = "windows"));

impl LinkWatch {
    pub fn check(
        &mut self,
        now: Instant,
        wall: SystemTime,
        frames_received: Option<u64>,
        socket_connected: bool,
    ) -> Verdict {
        let slept = self
            .last_tick
            .replace((now, wall))
            .and_then(|(then, then_wall)| {
                let awake = now.saturating_duration_since(then);
                let passed = wall.duration_since(then_wall).unwrap_or_default();
                passed.checked_sub(awake).filter(|gap| *gap >= SLEEP_GAP)
            })
            .filter(|_| self.clock_check);
        let Some(frames) = frames_received else {
            self.frames = None;
            return Verdict::Healthy;
        };
        if !socket_connected {
            self.frames = Some((frames, now));
            return Verdict::SocketLost;
        }
        if let Some(gap) = slept {
            self.frames = Some((frames, now));
            return Verdict::Slept(gap);
        }
        match self.frames {
            Some((seen, since)) if seen == frames => {
                let quiet = now.saturating_duration_since(since);
                if quiet >= SILENCE_LIMIT {
                    self.frames = Some((frames, now));
                    return Verdict::Silent(quiet);
                }
            }
            _ => self.frames = Some((frames, now)),
        }
        Verdict::Healthy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: Duration = CHECK_INTERVAL;

    fn watch() -> LinkWatch {
        LinkWatch {
            clock_check: true,
            ..LinkWatch::default()
        }
    }

    struct Clocks {
        now: Instant,
        wall: SystemTime,
    }

    impl Clocks {
        fn new() -> Self {
            Self {
                now: Instant::now(),
                wall: SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000),
            }
        }

        fn awake(&mut self, by: Duration) {
            self.now += by;
            self.wall += by;
        }

        fn suspend(&mut self, by: Duration) {
            self.wall += by;
        }

        fn check(&self, watch: &mut LinkWatch, frames: Option<u64>) -> Verdict {
            watch.check(self.now, self.wall, frames, true)
        }
    }

    #[test]
    fn a_link_that_keeps_receiving_stays_healthy() {
        let mut clocks = Clocks::new();
        let mut watch = watch();
        for frames in 0..100 {
            assert_eq!(clocks.check(&mut watch, Some(frames)), Verdict::Healthy);
            clocks.awake(TICK);
        }
    }

    #[test]
    fn a_lost_socket_recovers_on_the_next_tick_even_with_buffered_frames() {
        let mut clocks = Clocks::new();
        let mut watch = watch();
        assert_eq!(TICK, Duration::from_secs(5));
        assert_eq!(clocks.check(&mut watch, Some(1)), Verdict::Healthy);
        clocks.awake(TICK);
        assert_eq!(
            watch.check(clocks.now, clocks.wall, Some(2), false),
            Verdict::SocketLost
        );
    }

    #[test]
    fn a_lost_socket_on_the_first_check_needs_no_previous_tick() {
        let clocks = Clocks::new();
        let mut watch = watch();
        assert_eq!(
            watch.check(clocks.now, clocks.wall, Some(1), false),
            Verdict::SocketLost
        );
    }

    #[test]
    fn a_known_disconnect_leaves_recovery_to_the_library() {
        let mut clocks = Clocks::new();
        let mut watch = watch();
        assert_eq!(clocks.check(&mut watch, Some(1)), Verdict::Healthy);
        for _ in 0..3 {
            clocks.awake(TICK);
            assert_eq!(
                watch.check(clocks.now, clocks.wall, None, false),
                Verdict::Healthy
            );
        }
        assert_eq!(clocks.check(&mut watch, Some(2)), Verdict::Healthy);
    }

    #[test]
    fn a_link_that_receives_nothing_is_reconnected_once_per_limit() {
        let mut clocks = Clocks::new();
        let mut watch = watch();
        assert_eq!(clocks.check(&mut watch, Some(7)), Verdict::Healthy);
        let mut waited = Duration::ZERO;
        while waited + TICK < SILENCE_LIMIT {
            clocks.awake(TICK);
            waited += TICK;
            assert_eq!(clocks.check(&mut watch, Some(7)), Verdict::Healthy);
        }
        clocks.awake(TICK);
        assert_eq!(
            clocks.check(&mut watch, Some(7)),
            Verdict::Silent(SILENCE_LIMIT)
        );
        clocks.awake(TICK);
        assert_eq!(clocks.check(&mut watch, Some(7)), Verdict::Healthy);
    }

    #[test]
    fn silence_is_only_counted_while_connected() {
        let mut clocks = Clocks::new();
        let mut watch = watch();
        assert_eq!(clocks.check(&mut watch, Some(3)), Verdict::Healthy);
        clocks.awake(SILENCE_LIMIT);
        assert_eq!(clocks.check(&mut watch, None), Verdict::Healthy);
        clocks.awake(TICK);
        assert_eq!(clocks.check(&mut watch, Some(3)), Verdict::Healthy);
        clocks.awake(SILENCE_LIMIT - TICK);
        assert_eq!(clocks.check(&mut watch, Some(3)), Verdict::Healthy);
    }

    #[test]
    fn a_suspend_is_noticed_on_the_first_tick_after_resume() {
        let mut clocks = Clocks::new();
        let mut watch = watch();
        assert_eq!(clocks.check(&mut watch, Some(1)), Verdict::Healthy);
        clocks.awake(TICK);
        clocks.suspend(Duration::from_secs(1_560));
        assert_eq!(
            clocks.check(&mut watch, Some(1)),
            Verdict::Slept(Duration::from_secs(1_560))
        );
        clocks.awake(TICK);
        assert_eq!(clocks.check(&mut watch, Some(1)), Verdict::Healthy);
    }

    #[test]
    fn where_the_wake_is_reported_the_clock_is_not_asked() {
        let mut clocks = Clocks::new();
        let mut watch = LinkWatch {
            clock_check: false,
            ..LinkWatch::default()
        };
        assert_eq!(clocks.check(&mut watch, Some(1)), Verdict::Healthy);
        clocks.awake(TICK);
        clocks.suspend(Duration::from_secs(1_560));
        assert_eq!(clocks.check(&mut watch, Some(2)), Verdict::Healthy);
        assert_eq!(LinkWatch::default().clock_check, !RESUME_REPORTED);
    }

    #[test]
    fn a_short_suspend_or_a_small_clock_step_is_not_a_sleep() {
        let mut clocks = Clocks::new();
        let mut watch = watch();
        assert_eq!(clocks.check(&mut watch, Some(1)), Verdict::Healthy);
        clocks.awake(TICK);
        clocks.suspend(SLEEP_GAP - Duration::from_secs(1));
        assert_eq!(clocks.check(&mut watch, Some(2)), Verdict::Healthy);
        clocks.awake(TICK);
        clocks.wall -= Duration::from_secs(3_600);
        assert_eq!(clocks.check(&mut watch, Some(3)), Verdict::Healthy);
    }

    #[test]
    fn a_slow_worker_is_not_a_sleep() {
        let mut clocks = Clocks::new();
        let mut watch = watch();
        assert_eq!(clocks.check(&mut watch, Some(1)), Verdict::Healthy);
        clocks.awake(Duration::from_secs(300));
        assert_eq!(clocks.check(&mut watch, Some(2)), Verdict::Healthy);
    }

    #[test]
    fn a_sleep_while_disconnected_leaves_the_library_to_reconnect() {
        let mut clocks = Clocks::new();
        let mut watch = watch();
        assert_eq!(clocks.check(&mut watch, None), Verdict::Healthy);
        clocks.suspend(Duration::from_secs(600));
        assert_eq!(clocks.check(&mut watch, None), Verdict::Healthy);
        clocks.awake(TICK);
        assert_eq!(clocks.check(&mut watch, Some(1)), Verdict::Healthy);
    }

    #[test]
    fn a_suspend_counted_by_the_monotonic_clock_is_caught_as_silence() {
        let mut clocks = Clocks::new();
        let mut watch = watch();
        assert_eq!(clocks.check(&mut watch, Some(1)), Verdict::Healthy);
        clocks.awake(Duration::from_secs(1_560));
        assert_eq!(
            clocks.check(&mut watch, Some(1)),
            Verdict::Silent(Duration::from_secs(1_560))
        );
    }
}
