use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

pub const SUPPORTED: bool = cfg!(any(target_os = "linux", windows));

#[must_use = "media resumes as soon as the hold is dropped"]
pub struct Hold(());

pub fn hold() -> Hold {
    let mut shared = shared();
    if let Some(job) = shared.holds.acquire() {
        shared.send(job);
    }
    Hold(())
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut shared = shared();
        if let Some(job) = shared.holds.release() {
            shared.send(job);
        }
    }
}

pub fn settle(timeout: Duration) {
    let (done, finished) = mpsc::channel();
    if shared().send(Job::Settle(done)) {
        let _ = finished.recv_timeout(timeout);
    }
}

enum Job {
    Pause,
    Resume,
    Settle(mpsc::Sender<()>),
}

#[derive(Default)]
struct Holds(usize);

impl Holds {
    fn acquire(&mut self) -> Option<Job> {
        self.0 += 1;
        (self.0 == 1).then_some(Job::Pause)
    }

    fn release(&mut self) -> Option<Job> {
        self.0 = self.0.checked_sub(1)?;
        (self.0 == 0).then_some(Job::Resume)
    }
}

struct Shared {
    holds: Holds,
    worker: Option<mpsc::Sender<Job>>,
}

impl Shared {
    fn send(&mut self, job: Job) -> bool {
        if self.worker.is_none() {
            let (sender, jobs) = mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("media-pause".to_owned())
                .spawn(move || work(jobs));
            match spawned {
                Ok(_) => self.worker = Some(sender),
                Err(error) => {
                    log::warn!("could not start the media pause worker: {error}");
                    return false;
                }
            }
        }
        self.worker
            .as_ref()
            .is_some_and(|worker| worker.send(job).is_ok())
    }
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    holds: Holds(0),
    worker: None,
});

fn shared() -> MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|p| p.into_inner())
}

fn work(jobs: mpsc::Receiver<Job>) {
    let mut players = platform::Players::new();
    let mut paused: Vec<String> = Vec::new();
    for job in jobs {
        match job {
            Job::Pause => paused.extend(players.pause_playing()),
            Job::Resume => players.resume(std::mem::take(&mut paused)),
            Job::Settle(done) => {
                let _ = done.send(());
            }
        }
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn pausable_player(bus_name: &str) -> bool {
    let Some(player) = bus_name.strip_prefix("org.mpris.MediaPlayer2.") else {
        return false;
    };
    let app = player.split('.').next().unwrap_or_default();
    !player.is_empty() && app != "playerctld" && app != "conversations"
}

#[cfg(target_os = "linux")]
mod platform {
    use zbus::{Connection, Proxy, fdo::DBusProxy};

    const PATH: &str = "/org/mpris/MediaPlayer2";
    const INTERFACE: &str = "org.mpris.MediaPlayer2.Player";

    pub struct Players {
        runtime: Option<tokio::runtime::Runtime>,
    }

    impl Players {
        pub fn new() -> Self {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .inspect_err(|error| log::warn!("could not start the media pause runtime: {error}"))
                .ok();
            Self { runtime }
        }

        pub fn pause_playing(&mut self) -> Vec<String> {
            let Some(runtime) = &self.runtime else {
                return Vec::new();
            };
            runtime.block_on(async {
                let connection = match Connection::session().await {
                    Ok(connection) => connection,
                    Err(error) => {
                        log::warn!("could not reach the session bus to pause media: {error}");
                        return Vec::new();
                    }
                };
                let names = match list_players(&connection).await {
                    Ok(names) => names,
                    Err(error) => {
                        log::warn!("could not list media players: {error}");
                        return Vec::new();
                    }
                };
                let mut paused = Vec::new();
                for name in names {
                    match status(&connection, &name).await {
                        Ok(status) if status == "Playing" => {
                            match call(&connection, &name, "Pause").await {
                                Ok(()) => paused.push(name),
                                Err(error) => log::warn!("could not pause {name}: {error}"),
                            }
                        }
                        Ok(_) => {}
                        Err(error) => log::debug!("could not read {name}'s status: {error}"),
                    }
                }
                if !paused.is_empty() {
                    log::info!("paused {}", paused.join(", "));
                }
                paused
            })
        }

        pub fn resume(&mut self, names: Vec<String>) {
            let Some(runtime) = &self.runtime else {
                return;
            };
            if names.is_empty() {
                return;
            }
            runtime.block_on(async {
                let connection = match Connection::session().await {
                    Ok(connection) => connection,
                    Err(error) => {
                        log::warn!("could not reach the session bus to resume media: {error}");
                        return;
                    }
                };
                for name in names {
                    match call(&connection, &name, "Play").await {
                        Ok(()) => log::info!("resumed {name}"),
                        Err(error) => log::warn!("could not resume {name}: {error}"),
                    }
                }
            });
        }
    }

    pub(super) async fn list_players(connection: &Connection) -> zbus::Result<Vec<String>> {
        let names = DBusProxy::new(connection).await?.list_names().await?;
        Ok(names
            .into_iter()
            .map(|name| name.to_string())
            .filter(|name| super::pausable_player(name))
            .collect())
    }

    async fn status(connection: &Connection, name: &str) -> zbus::Result<String> {
        let proxy = Proxy::new(connection, name, PATH, INTERFACE).await?;
        proxy.get_property::<String>("PlaybackStatus").await
    }

    async fn call(connection: &Connection, name: &str, method: &'static str) -> zbus::Result<()> {
        let proxy = Proxy::new(connection, name, PATH, INTERFACE).await?;
        proxy.call::<_, _, ()>(method, &()).await
    }
}

#[cfg(windows)]
mod platform {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };

    pub struct Players;

    impl Players {
        pub fn new() -> Self {
            Self
        }

        pub fn pause_playing(&mut self) -> Vec<String> {
            let sessions = match sessions() {
                Ok(sessions) => sessions,
                Err(error) => {
                    log::warn!("could not list media sessions: {error}");
                    return Vec::new();
                }
            };
            let mut paused = Vec::new();
            for session in sessions {
                let playing = session
                    .GetPlaybackInfo()
                    .and_then(|info| info.PlaybackStatus())
                    .is_ok_and(|status| status == Status::Playing);
                if !playing {
                    continue;
                }
                let Ok(app) = session.SourceAppUserModelId().map(|id| id.to_string()) else {
                    continue;
                };
                match session.TryPauseAsync().and_then(|pause| pause.join()) {
                    Ok(true) => paused.push(app),
                    Ok(false) => log::warn!("{app} refused to pause"),
                    Err(error) => log::warn!("could not pause {app}: {error}"),
                }
            }
            if !paused.is_empty() {
                log::info!("paused {}", paused.join(", "));
            }
            paused
        }

        pub fn resume(&mut self, apps: Vec<String>) {
            if apps.is_empty() {
                return;
            }
            let sessions = match sessions() {
                Ok(sessions) => sessions,
                Err(error) => {
                    log::warn!("could not list media sessions to resume: {error}");
                    return;
                }
            };
            for session in sessions {
                let Ok(app) = session.SourceAppUserModelId().map(|id| id.to_string()) else {
                    continue;
                };
                if !apps.contains(&app) {
                    continue;
                }
                match session.TryPlayAsync().and_then(|play| play.join()) {
                    Ok(true) => log::info!("resumed {app}"),
                    Ok(false) => log::warn!("{app} refused to resume"),
                    Err(error) => log::warn!("could not resume {app}: {error}"),
                }
            }
        }
    }

    fn sessions() -> windows::core::Result<Vec<Session>> {
        let sessions = Manager::RequestAsync()?.join()?.GetSessions()?;
        (0..sessions.Size()?)
            .map(|index| sessions.GetAt(index))
            .collect()
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    pub struct Players;

    impl Players {
        pub fn new() -> Self {
            Self
        }

        pub fn pause_playing(&mut self) -> Vec<String> {
            Vec::new()
        }

        pub fn resume(&mut self, _apps: Vec<String>) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pauses(job: Option<Job>) -> bool {
        matches!(job, Some(Job::Pause))
    }

    fn resumes(job: Option<Job>) -> bool {
        matches!(job, Some(Job::Resume))
    }

    #[test]
    fn only_the_first_hold_pauses_and_only_the_last_resumes() {
        let mut holds = Holds::default();
        assert!(pauses(holds.acquire()));
        assert!(
            holds.acquire().is_none(),
            "recording while a voice message plays"
        );
        assert!(
            holds.release().is_none(),
            "the other hold still wants quiet"
        );
        assert!(resumes(holds.release()));
        assert!(pauses(holds.acquire()), "the next recording pauses again");
    }

    #[test]
    fn an_extra_release_does_not_resume_again() {
        let mut holds = Holds::default();
        assert!(holds.release().is_none());
        assert!(pauses(holds.acquire()));
        assert!(resumes(holds.release()));
        assert!(holds.release().is_none());
    }

    #[test]
    fn players_are_mpris_names_except_the_aggregator_and_ourselves() {
        assert!(pausable_player("org.mpris.MediaPlayer2.spotify"));
        assert!(pausable_player("org.mpris.MediaPlayer2.cliamp"));
        assert!(pausable_player(
            "org.mpris.MediaPlayer2.chromium.instance1872063"
        ));
        assert!(pausable_player("org.mpris.MediaPlayer2.playerctldish"));
        assert!(!pausable_player("org.mpris.MediaPlayer2.playerctld"));
        assert!(!pausable_player("org.mpris.MediaPlayer2.conversations"));
        assert!(!pausable_player(
            "org.mpris.MediaPlayer2.conversations.instance42"
        ));
        assert!(!pausable_player("org.mpris.MediaPlayer2."));
        assert!(!pausable_player("org.freedesktop.Notifications"));
        assert!(!pausable_player(":1.42"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs a private D-Bus session"]
    fn pauses_and_resumes_a_player_on_a_private_bus() {
        use super::platform::list_players;
        use std::sync::{Arc, Mutex};
        use zbus::interface;

        struct Fake(Arc<Mutex<Vec<&'static str>>>, &'static str);

        #[interface(name = "org.mpris.MediaPlayer2.Player")]
        impl Fake {
            #[zbus(property)]
            fn playback_status(&self) -> String {
                self.1.to_owned()
            }
            fn pause(&self) {
                self.0.lock().unwrap().push("Pause");
            }
            fn play(&self) {
                self.0.lock().unwrap().push("Play");
            }
        }

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let playing: Arc<Mutex<Vec<&str>>> = Default::default();
        let stopped: Arc<Mutex<Vec<&str>>> = Default::default();
        let connections = runtime.block_on(async {
            let serve = |name: &'static str, fake: Fake| async move {
                zbus::connection::Builder::session()
                    .unwrap()
                    .name(name)
                    .unwrap()
                    .serve_at("/org/mpris/MediaPlayer2", fake)
                    .unwrap()
                    .build()
                    .await
                    .unwrap()
            };
            let music = serve(
                "org.mpris.MediaPlayer2.music",
                Fake(Arc::clone(&playing), "Playing"),
            )
            .await;
            let podcast = serve(
                "org.mpris.MediaPlayer2.podcast",
                Fake(Arc::clone(&stopped), "Paused"),
            )
            .await;
            let mut players = list_players(&music).await.unwrap();
            players.sort();
            assert_eq!(
                players,
                [
                    "org.mpris.MediaPlayer2.music",
                    "org.mpris.MediaPlayer2.podcast"
                ],
                "run under dbus-run-session, away from real players"
            );
            (music, podcast)
        });
        let (quit, quitting) = tokio::sync::oneshot::channel::<()>();
        let serving = std::thread::spawn(move || {
            runtime.block_on(async {
                let _ = quitting.await;
            });
            drop(connections);
        });

        let first = hold();
        let second = hold();
        drop(first);
        settle(Duration::from_secs(5));
        assert_eq!(*playing.lock().unwrap(), ["Pause"]);
        drop(second);
        settle(Duration::from_secs(5));
        assert_eq!(*playing.lock().unwrap(), ["Pause", "Play"]);
        assert!(
            stopped.lock().unwrap().is_empty(),
            "a paused player stays paused"
        );

        let _ = quit.send(());
        serving.join().unwrap();
    }
}
