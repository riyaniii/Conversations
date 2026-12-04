use std::collections::HashMap;
use std::os::fd::OwnedFd;

use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use crate::pipewire_stream::PipeWireStream;
use crate::portal::{DESTINATION, PATH, options, request, token};

pub const DEVICE: &str = "screen";

const SCREEN_CAST: &str = "org.freedesktop.portal.ScreenCast";
const SOURCE_MONITOR: u32 = 1;
const SOURCE_WINDOW: u32 = 2;
const CURSOR_EMBEDDED: u32 = 2;
const CANCELLED: &str = "Screen sharing was cancelled";

fn negotiate() -> Result<(Connection, OwnedFd, u32, Option<(usize, usize)>), String> {
    let connection = Connection::session().map_err(|error| format!("no session bus: {error}"))?;

    let create_token = token();
    let mut create = options(&create_token);
    create.insert("session_handle_token", Value::from(token()));
    let created = request(&connection, SCREEN_CAST, "CreateSession", &create_token, &(create,), CANCELLED)?;
    let session: String = created
        .get("session_handle")
        .and_then(|value| String::try_from(value.clone()).ok())
        .ok_or("the portal opened no session")?;
    let session = OwnedObjectPath::try_from(session).map_err(|error| error.to_string())?;

    let select_token = token();
    let mut select = options(&select_token);
    select.insert("types", Value::U32(SOURCE_MONITOR | SOURCE_WINDOW));
    select.insert("multiple", Value::Bool(false));
    select.insert("cursor_mode", Value::U32(CURSOR_EMBEDDED));
    request(&connection, SCREEN_CAST, "SelectSources", &select_token, &(&session, select), CANCELLED)?;

    let start_token = token();
    let started = request(
        &connection,
        SCREEN_CAST,
        "Start",
        &start_token,
        &(&session, "", options(&start_token)),
        CANCELLED,
    )?;
    let streams: Vec<(u32, HashMap<String, OwnedValue>)> = started
        .get("streams")
        .and_then(|value| <Vec<(u32, HashMap<String, OwnedValue>)>>::try_from(value.clone()).ok())
        .ok_or("the portal shared no screen")?;
    let (node, properties) = streams.into_iter().next().ok_or("the portal shared no screen")?;
    let size = properties
        .get("size")
        .and_then(|value| <(i32, i32)>::try_from(value.clone()).ok())
        .and_then(|(width, height)| Some((usize::try_from(width).ok()?, usize::try_from(height).ok()?)));

    let empty: HashMap<&str, Value> = HashMap::new();
    let reply = connection
        .call_method(Some(DESTINATION), PATH, Some(SCREEN_CAST), "OpenPipeWireRemote", &(&session, empty))
        .map_err(|error| format!("could not open the screen stream: {error}"))?;
    let fd: zbus::zvariant::OwnedFd = reply.body().deserialize().map_err(|error| error.to_string())?;
    Ok((connection, fd.into(), node, size))
}

pub fn open(budget: (usize, usize), fps: u32) -> Result<PipeWireStream, String> {
    let (portal, fd, node, size) = negotiate()?;
    let size = crate::camera::fit_even(size.unwrap_or((1920, 1080)), budget);
    let stream = PipeWireStream::open(portal, fd, &format!("path={node}"), size, fps)?;
    log::info!("[CALL] screen sharing started {}x{} at {fps} fps", size.0, size.1);
    Ok(stream)
}
