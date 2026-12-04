use std::path::Path;

pub fn open_or_reveal(path: &Path) -> Result<(), String> {
    first_success(&attempts(path)).map_err(|error| {
        format!(
            "Could not open {}: {error}. Open it from its folder instead.",
            path.display()
        )
    })
}

type Attempt<'a> = Box<dyn Fn() -> Result<(), String> + 'a>;

fn first_success(attempts: &[Attempt<'_>]) -> Result<(), String> {
    let mut last = String::from("no way to open files was found");
    for attempt in attempts {
        match attempt() {
            Ok(()) => return Ok(()),
            Err(error) => {
                log::warn!("an open attempt failed: {error}");
                last = error;
            }
        }
    }
    Err(last)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn attempts(path: &Path) -> Vec<Attempt<'_>> {
    use std::process::Command;
    let mut attempts: Vec<Attempt<'_>> = vec![
        Box::new(move || linux::launch(Command::new("gio").arg("open").arg(path))),
        Box::new(move || linux::show_items(path)),
    ];
    if let Some(folder) = path.parent() {
        attempts.push(Box::new(move || {
            linux::launch(Command::new("xdg-open").arg(folder))
        }));
    }
    attempts
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn attempts(path: &Path) -> Vec<Attempt<'_>> {
    let mut attempts: Vec<Attempt<'_>> = vec![Box::new(move || {
        open::that(path).map_err(|error| error.to_string())
    })];
    if let Some(folder) = path.parent() {
        attempts.push(Box::new(move || {
            open::that(folder).map_err(|error| error.to_string())
        }));
    }
    attempts
}

#[cfg(all(unix, not(target_os = "macos")))]
mod linux {
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    pub(super) const LAUNCH_GRACE: Duration = Duration::from_secs(3);

    pub(super) fn launch(command: &mut Command) -> Result<(), String> {
        let program = command.get_program().to_string_lossy().into_owned();
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("{program}: {error}"))?;
        let deadline = Instant::now() + LAUNCH_GRACE;
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => return Err(format!("{program} failed ({status})")),
                Ok(None) if Instant::now() >= deadline => {
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    return Ok(());
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(error) => return Err(format!("{program}: {error}")),
            }
        }
    }

    pub(super) fn show_items(path: &Path) -> Result<(), String> {
        let uri = file_uri(path);
        let connection =
            zbus::blocking::Connection::session().map_err(|error| error.to_string())?;
        connection
            .call_method(
                Some("org.freedesktop.FileManager1"),
                "/org/freedesktop/FileManager1",
                Some("org.freedesktop.FileManager1"),
                "ShowItems",
                &(vec![uri.as_str()], ""),
            )
            .map(|_| ())
            .map_err(|error| format!("the file manager: {error}"))
    }

    pub(super) fn file_uri(path: &Path) -> String {
        use std::fmt::Write;
        let mut uri = String::from("file://");
        for byte in path.as_os_str().as_encoded_bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                    uri.push(char::from(*byte));
                }
                _ => {
                    let _ = write!(uri, "%{byte:02X}");
                }
            }
        }
        uri
    }
}

