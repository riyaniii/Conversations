use std::collections::HashMap;

use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedValue, Value};

pub const DESTINATION: &str = "org.freedesktop.portal.Desktop";
pub const PATH: &str = "/org/freedesktop/portal/desktop";

pub fn token() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("conversations{}_{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

pub fn options(token: &str) -> HashMap<&'static str, Value<'static>> {
    let mut options = HashMap::new();
    options.insert("handle_token", Value::from(token.to_owned()));
    options
}

pub fn request<B>(
    connection: &Connection,
    interface: &str,
    method: &str,
    token: &str,
    body: &B,
    cancelled: &str,
) -> Result<HashMap<String, OwnedValue>, String>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    let sender = connection
        .unique_name()
        .ok_or("no bus name")?
        .as_str()
        .trim_start_matches(':')
        .replace('.', "_");
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .and_then(|rule| rule.member("Response"))
        .and_then(|rule| rule.path(path))
        .map_err(|error| error.to_string())?
        .build();
    let mut responses = MessageIterator::for_match_rule(rule, connection, Some(4)).map_err(|error| error.to_string())?;
    connection
        .call_method(Some(DESTINATION), PATH, Some(interface), method, body)
        .map_err(|error| format!("{method} failed: {error}"))?;
    let message = responses
        .next()
        .ok_or_else(|| format!("{method} got no answer"))?
        .map_err(|error| error.to_string())?;
    let (code, results): (u32, HashMap<String, OwnedValue>) =
        message.body().deserialize().map_err(|error| error.to_string())?;
    match code {
        0 => Ok(results),
        1 => Err(cancelled.to_owned()),
        _ => Err(format!("{method} was refused")),
    }
}
