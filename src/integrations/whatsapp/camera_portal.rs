use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::sync::Mutex;
use std::time::Duration;

use pipewire as pw;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedValue, Value};

use crate::pipewire_stream::PipeWireStream;
use crate::portal::{DESTINATION, PATH, options, request, token};

pub const PREFIX: &str = "portal:";

const CAMERA: &str = "org.freedesktop.portal.Camera";

static REMOTE: Mutex<Option<(Connection, OwnedFd)>> = Mutex::new(None);

pub fn sandboxed() -> bool {
    std::path::Path::new("/.flatpak-info").exists()
}

fn camera_present(connection: &Connection) -> bool {
    connection
        .call_method(
            Some(DESTINATION),
            PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(CAMERA, "IsCameraPresent"),
        )
        .ok()
        .and_then(|reply| reply.body().deserialize::<OwnedValue>().ok())
        .and_then(|value| bool::try_from(value).ok())
        .unwrap_or(false)
}

fn remote() -> Result<(Connection, OwnedFd), String> {
    let mut cached = REMOTE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((connection, fd)) = cached.as_ref() {
        if let Ok(fd) = fd.try_clone() {
            return Ok((connection.clone(), fd));
        }
    }
    let connection = Connection::session().map_err(|error| format!("no session bus: {error}"))?;
    if !camera_present(&connection) {
        return Err("no camera is connected".to_owned());
    }
    let access = token();
    request(
        &connection,
        CAMERA,
        "AccessCamera",
        &access,
        &(options(&access),),
        "Camera access was denied",
    )?;
    let empty: HashMap<&str, Value> = HashMap::new();
    let reply = connection
        .call_method(Some(DESTINATION), PATH, Some(CAMERA), "OpenPipeWireRemote", &(empty,))
        .map_err(|error| format!("could not open the camera: {error}"))?;
    let fd: zbus::zvariant::OwnedFd = reply.body().deserialize().map_err(|error| error.to_string())?;
    let fd: OwnedFd = fd.into();
    let copy = fd.try_clone().map_err(|error| error.to_string())?;
    *cached = Some((connection.clone(), fd));
    Ok((connection, copy))
}

fn forget() {
    *REMOTE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

fn nodes(fd: OwnedFd) -> Result<Vec<(String, String)>, String> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(|error| error.to_string())?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(|error| error.to_string())?;
    let core = context.connect_fd_rc(fd, None).map_err(|error| error.to_string())?;
    let registry = core.get_registry_rc().map_err(|error| error.to_string())?;
    let found: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
    let done = Rc::new(Cell::new(false));
    let pending = core.sync(0).map_err(|error| error.to_string())?;
    let _core_listener = core
        .add_listener_local()
        .done({
            let done = done.clone();
            let mainloop = mainloop.clone();
            move |id, seq| {
                if id == pw::core::PW_ID_CORE && seq == pending {
                    done.set(true);
                    mainloop.quit();
                }
            }
        })
        .register();
    let _registry_listener = registry
        .add_listener_local()
        .global({
            let found = found.clone();
            move |global| {
                let Some(props) = global.props else {
                    return;
                };
                if props.get("media.class") != Some("Video/Source") {
                    return;
                }
                let Some(serial) = props.get("object.serial") else {
                    return;
                };
                let name = props
                    .get("node.description")
                    .or_else(|| props.get("node.nick"))
                    .or_else(|| props.get("node.name"))
                    .unwrap_or("Camera")
                    .to_owned();
                found.borrow_mut().push((format!("{PREFIX}{serial}"), name));
            }
        })
        .register();
    let timer = mainloop.loop_().add_timer({
        let done = done.clone();
        let mainloop = mainloop.clone();
        move |_| {
            done.set(true);
            mainloop.quit();
        }
    });
    let _ = timer.update_timer(Some(Duration::from_secs(3)), None);
    while !done.get() {
        mainloop.run();
    }
    let list = found.borrow().clone();
    Ok(list)
}

pub fn list() -> Vec<(String, String)> {
    let result = remote().and_then(|(_, fd)| nodes(fd));
    match result {
        Ok(cameras) => cameras,
        Err(error) => {
            log::info!("[CALL] no portal cameras: {error}");
            forget();
            Vec::new()
        }
    }
}

pub fn open(id: &str, budget: (usize, usize), fps: u32) -> Result<PipeWireStream, String> {
    let serial = id.strip_prefix(PREFIX).unwrap_or(id);
    let (connection, fd) = remote()?;
    let size = crate::camera::fit_even((1280, 720), budget);
    let target = if serial.is_empty() { String::new() } else { format!("target-object={serial}") };
    match PipeWireStream::open(connection, fd, &target, size, fps) {
        Ok(stream) => {
            log::info!("[CALL] portal camera {serial} opened, delivering {}x{}", size.0, size.1);
            Ok(stream)
        }
        Err(error) => {
            forget();
            Err(error)
        }
    }
}

pub fn pipewire_source(id: Option<&str>) -> Result<(OwnedFd, String), String> {
    let (_, fd) = remote()?;
    let target = id
        .and_then(|id| id.strip_prefix(PREFIX))
        .filter(|serial| !serial.is_empty())
        .map(|serial| format!("target-object={serial}"))
        .unwrap_or_default();
    Ok((fd, target))
}
