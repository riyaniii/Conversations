use serde_json::{Value, json};
use whatsapp_rust::Client;
use whatsapp_rust::Jid;
use whatsapp_rust::features::{NewsletterMetadata, NewsletterRole, NewsletterState, NewsletterVerification};
use whatsapp_rust::wacore::iq::mex::{MexDoc, MexQuerySpec};
use whatsapp_rust::wacore::iq::mex_operations as ops;
use whatsapp_rust::wacore::iq::spec::IqSpec;
use whatsapp_rust::wacore::request::InfoQuery;
use whatsapp_rust::wacore_binary::{NodeContentRef, NodeRef};

use crate::argo::{self, Wire};

#[derive(Debug)]
struct MissingResult;

impl std::fmt::Display for MissingResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the reply had no result")
    }
}

impl std::error::Error for MissingResult {}

struct RawQuery(MexQuerySpec);

enum Reply {
    Json(Value),
    Argo(Vec<u8>),
}

impl IqSpec for RawQuery {
    type Response = (bool, Vec<u8>);
    type Error = MissingResult;

    fn build_iq(&self) -> InfoQuery<'static> {
        self.0.build_iq()
    }

    fn parse_response(&self, response: &NodeRef<'_>) -> Result<Self::Response, MissingResult> {
        let result = response.get_optional_child("result").ok_or(MissingResult)?;
        let argo = result
            .attrs_iter()
            .any(|(key, value)| key.as_ref() == "format" && value.to_string() == "argo");
        let bytes = match result.content.as_ref() {
            Some(NodeContentRef::Bytes(bytes)) => bytes.to_vec(),
            Some(NodeContentRef::String(text)) => text.as_bytes().to_vec(),
            _ => return Err(MissingResult),
        };
        Ok((argo, bytes))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MexFailure {
    Code(i64, String),
    Other(String),
}

impl std::fmt::Display for MexFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Code(code, message) => write!(f, "{message} ({code})"),
            Self::Other(message) => f.write_str(message),
        }
    }
}

impl From<argo::ArgoError> for MexFailure {
    fn from(error: argo::ArgoError) -> Self {
        Self::Other(error.to_string())
    }
}

async fn send(client: &Client, name: &'static str, id: &'static str, variables: Value) -> Result<Reply, MexFailure> {
    let spec = MexQuerySpec::new(MexDoc { name, id }, &variables).map_err(|error| MexFailure::Other(error.to_string()))?;
    let (argo, bytes) = client
        .execute(RawQuery(spec))
        .await
        .map_err(|error| match &error {
            whatsapp_rust::IqError::ServerError { code, text, .. } => MexFailure::Code(i64::from(*code), text.clone()),
            _ => MexFailure::Other(error.to_string()),
        })?;
    if argo {
        return Ok(Reply::Argo(bytes));
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|error| MexFailure::Other(error.to_string()))?;
    if let Some(error) = value["errors"].as_array().and_then(|errors| errors.first()) {
        let fatal = value["data"].is_null() || error["extensions"]["severity"].as_str() == Some("CRITICAL");
        if fatal {
            let code = error["extensions"]["error_code"].as_i64().unwrap_or(500);
            let message = error["message"].as_str().unwrap_or("request failed").to_owned();
            return Err(MexFailure::Code(code, message));
        }
    }
    Ok(Reply::Json(value["data"].clone()))
}

fn picture() -> Wire {
    Wire::record(&[("id", Wire::Id), ("type", Wire::Enum("PictureType")), ("direct_path", Wire::Text)])
}

fn text_field() -> Wire {
    Wire::record(&[("id", Wire::Id), ("text", Wire::Text), ("update_time", Wire::Text)])
}

fn thread(subscribers: bool, settings: bool, conditional: usize) -> Wire {
    let mut fields = vec![
        ("creation_time", Wire::Text),
        ("name", text_field()),
        ("picture", picture()),
        ("preview", picture()),
        ("description", text_field()),
        ("invite", Wire::Text),
        ("handle", Wire::Text),
    ];
    if subscribers {
        fields.push(("subscribers_count", Wire::Text));
    }
    fields.push(("verification", Wire::Enum("NewsletterVerification")));
    if settings {
        fields.push(("settings", Wire::record(&[("reaction_codes", Wire::record(&[("value", Wire::Enum("ReactionCodes"))]))])));
    }
    fields.extend(std::iter::repeat_n(("conditional", Wire::Absent), conditional));
    Wire::Record(fields)
}

fn viewers(wamo: bool) -> Vec<Wire> {
    let mut out = Vec::new();
    let settings = [
        Wire::record(&[("type", Wire::Enum("SettingType")), ("value", Wire::Enum("SettingValue"))]),
        Wire::record(&[("value", Wire::Enum("SettingValue")), ("type", Wire::Enum("SettingType"))]),
    ];
    let strict = settings.iter().map(|wire| match wire {
        Wire::Record(fields) => Wire::Strict(fields.clone()),
        other => other.clone(),
    });
    let items: Vec<Wire> = settings.iter().cloned().chain(strict).collect();
    for item in items {
        let role = ("role", Wire::Enum("NewsletterRole"));
        let list = ("settings", Wire::list(item));
        let mut orders = vec![vec![role.clone(), list.clone()], vec![list.clone(), role.clone()]];
        if wamo {
            orders = vec![
                vec![role.clone(), list.clone(), ("wamo_sub_status", Wire::Absent)],
                vec![list.clone(), role.clone(), ("wamo_sub_status", Wire::Absent)],
                vec![role.clone(), ("wamo_sub_status", Wire::Absent), list.clone()],
                vec![list.clone(), ("wamo_sub_status", Wire::Absent), role.clone()],
                vec![("wamo_sub_status", Wire::Absent), role.clone(), list.clone()],
                vec![("wamo_sub_status", Wire::Absent), list.clone(), role.clone()],
            ];
        }
        out.extend(orders.into_iter().map(Wire::Record));
    }
    out
}

fn newsletter(thread: Wire, viewer: Wire, status: bool) -> Wire {
    let mut fields = vec![
        ("id", Wire::Id),
        ("state", Wire::record(&[("type", Wire::Enum("NewsletterState"))])),
        ("thread_metadata", thread),
        ("viewer_metadata", viewer),
    ];
    if status {
        fields.push(("status_metadata", Wire::Absent));
    }
    Wire::Record(fields)
}

fn fetched_shapes() -> Vec<Wire> {
    viewers(true)
        .into_iter()
        .map(|viewer| Wire::record(&[("xwa2_newsletter", newsletter(thread(true, true, 2), viewer, true))]))
        .collect()
}

fn subscribed_shapes() -> Vec<Wire> {
    viewers(true)
        .into_iter()
        .flat_map(|viewer| {
            let item = newsletter(thread(false, true, 1), viewer, true);
            let strict = match &item {
                Wire::Record(fields) => Wire::Strict(fields.clone()),
                other => other.clone(),
            };
            [item, strict]
        })
        .map(|item| Wire::record(&[("xwa2_newsletter_subscribed", Wire::list(item))]))
        .collect()
}

fn plausible(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.iter().all(|(key, value)| {
            let ok = match key.as_str() {
                "role" => value.as_str().is_none_or(|role| {
                    ["owner", "admin", "subscriber", "guest"].iter().any(|known| role.eq_ignore_ascii_case(known))
                }),
                "value" if map.contains_key("type") => value.as_str().is_none_or(|value| !value.contains('_')),
                "type" if map.contains_key("value") => value.as_str().is_none_or(|kind| kind.contains('_')),
                _ => true,
            };
            ok && plausible(value)
        }),
        Value::Array(items) => items.iter().all(plausible),
        _ => true,
    }
}

fn data(reply: Reply, shapes: &[Wire]) -> Result<Value, MexFailure> {
    match reply {
        Reply::Json(value) => Ok(value),
        Reply::Argo(bytes) => argo::decode_first(&bytes, shapes, plausible).map_err(|error| {
            log::warn!("a channel reply could not be read: {error}");
            MexFailure::from(error)
        }),
    }
}

fn role(raw: &str) -> Option<NewsletterRole> {
    match raw.to_ascii_lowercase().as_str() {
        "owner" => Some(NewsletterRole::Owner),
        "admin" => Some(NewsletterRole::Admin),
        "subscriber" => Some(NewsletterRole::Subscriber),
        "guest" => Some(NewsletterRole::Guest),
        _ => None,
    }
}

fn state(raw: &str) -> NewsletterState {
    match raw.to_ascii_lowercase().as_str() {
        "active" => NewsletterState::Active,
        "suspended" => NewsletterState::Suspended,
        "geosuspended" => NewsletterState::Geosuspended,
        _ => NewsletterState::Other(raw.to_owned()),
    }
}

fn verification(raw: &str) -> NewsletterVerification {
    match raw.to_ascii_lowercase().as_str() {
        "verified" => NewsletterVerification::Verified,
        "unverified" => NewsletterVerification::Unverified,
        _ => NewsletterVerification::Other(raw.to_owned()),
    }
}

fn number(value: &Value) -> Option<u64> {
    match value {
        Value::String(text) => text.parse().ok(),
        Value::Number(number) => number.as_u64(),
        _ => None,
    }
}

fn mute(settings: &Value, kind: &str) -> Option<bool> {
    let setting = settings.as_array()?.iter().find(|setting| setting["type"].as_str() == Some(kind))?;
    match setting["value"].as_str()? {
        "ON" => Some(true),
        "OFF" => Some(false),
        _ => None,
    }
}

pub fn metadata(value: &Value) -> Result<NewsletterMetadata, MexFailure> {
    let id = value["id"].as_str().ok_or_else(|| MexFailure::Other("the channel has no id".into()))?;
    let jid: Jid = id.parse().map_err(|_| MexFailure::Other(format!("{id} is not a channel id")))?;
    let thread = &value["thread_metadata"];
    let text = |value: &Value| value.as_str().filter(|text| !text.is_empty()).map(str::to_owned);
    let settings = &value["viewer_metadata"]["settings"];
    Ok(NewsletterMetadata::builder()
        .jid(jid)
        .name(thread["name"]["text"].as_str().unwrap_or_default().to_owned())
        .maybe_description(text(&thread["description"]["text"]))
        .subscriber_count(number(&thread["subscribers_count"]).unwrap_or(0))
        .verification(thread["verification"].as_str().map_or(NewsletterVerification::Unverified, verification))
        .state(value["state"]["type"].as_str().map_or(NewsletterState::Active, state))
        .maybe_picture_url(text(&thread["picture"]["direct_path"]))
        .maybe_preview_url(text(&thread["preview"]["direct_path"]))
        .maybe_invite_code(text(&thread["invite"]))
        .maybe_role(value["viewer_metadata"]["role"].as_str().and_then(role))
        .maybe_creation_time(number(&thread["creation_time"]))
        .maybe_muted(mute(settings, "MUTE_ADMIN_ACTIVITY"))
        .maybe_follower_activity_muted(mute(settings, "MUTE_FOLLOWER_ACTIVITY"))
        .build())
}

fn missing(value: &Value) -> bool {
    value.is_null() || value["id"].is_null()
}

pub async fn subscribed(client: &Client) -> Result<Vec<NewsletterMetadata>, MexFailure> {
    let reply = send(
        client,
        ops::fetch_all_newsletters_metadata::NAME,
        ops::fetch_all_newsletters_metadata::DOC_ID,
        json!({"fetch_status_metadata": false, "fetch_wamo_sub": false}),
    )
    .await?;
    let data = data(reply, &subscribed_shapes())?;
    let list = data["xwa2_newsletter_subscribed"]
        .as_array()
        .ok_or_else(|| MexFailure::Other("the channel list is missing".into()))?;
    list.iter().filter(|item| !missing(item)).map(metadata).collect()
}

async fn fetch(client: &Client, key: &str, kind: &str) -> Result<NewsletterMetadata, MexFailure> {
    let reply = send(
        client,
        ops::fetch_newsletter::NAME,
        ops::fetch_newsletter::DOC_ID,
        json!({
            "input": {"key": key, "type": kind, "view_role": "GUEST"},
            "fetch_viewer_metadata": true,
            "fetch_full_image": true,
            "fetch_creation_time": true,
            "fetch_pinned_messages": false,
            "fetch_status_metadata": false,
            "fetch_wamo_sub": false,
        }),
    )
    .await?;
    let data = data(reply, &fetched_shapes())?;
    let newsletter = &data["xwa2_newsletter"];
    if missing(newsletter) {
        return Err(MexFailure::Code(404, "Channel not found".into()));
    }
    metadata(newsletter)
}

pub async fn channel(client: &Client, jid: &Jid) -> Result<NewsletterMetadata, MexFailure> {
    fetch(client, &jid.to_string(), "JID").await
}

pub async fn channel_by_invite(client: &Client, code: &str) -> Result<NewsletterMetadata, MexFailure> {
    fetch(client, code, "INVITE").await
}

fn changed(reply: Reply, field: &str) -> Result<Option<String>, MexFailure> {
    match reply {
        Reply::Json(data) => {
            let value = &data[field];
            if value.is_null() {
                return Err(MexFailure::Other("the server did not make the change".into()));
            }
            Ok(value["id"].as_str().map(str::to_owned))
        }
        Reply::Argo(bytes) => {
            if !argo::succeeded(&bytes)? {
                return Err(MexFailure::Other("the server did not make the change".into()));
            }
            Ok(argo::leading_id(&bytes)?)
        }
    }
}

pub async fn create(client: &Client, name: &str, description: Option<&str>) -> Result<NewsletterMetadata, MexFailure> {
    let reply = send(
        client,
        ops::create_newsletter::NAME,
        ops::create_newsletter::DOC_ID,
        json!({"input": {"name": name, "description": description}}),
    )
    .await?;
    let id = changed(reply, "xwa2_newsletter_create")?.ok_or_else(|| MexFailure::Other("the new channel has no id".into()))?;
    let jid: Jid = id.parse().map_err(|_| MexFailure::Other(format!("{id} is not a channel id")))?;
    channel(client, &jid).await
}

pub async fn join(client: &Client, jid: &Jid) -> Result<(), MexFailure> {
    let reply = send(client, ops::join_newsletter::NAME, ops::join_newsletter::DOC_ID, json!({"newsletter_id": jid.to_string()})).await?;
    changed(reply, "xwa2_newsletter_join_v2").map(drop)
}

pub async fn leave(client: &Client, jid: &Jid) -> Result<(), MexFailure> {
    let reply = send(client, ops::leave_newsletter::NAME, ops::leave_newsletter::DOC_ID, json!({"newsletter_id": jid.to_string()})).await?;
    changed(reply, "xwa2_newsletter_leave_v2").map(drop)
}

pub async fn delete(client: &Client, jid: &Jid) -> Result<(), MexFailure> {
    let reply = send(client, ops::delete_newsletter::NAME, ops::delete_newsletter::DOC_ID, json!({"newsletter_id": jid.to_string()})).await?;
    changed(reply, "xwa2_newsletter_delete_v2").map(drop)
}

pub async fn set_admin_mute(client: &Client, jid: &Jid, muted: bool) -> Result<(), MexFailure> {
    let reply = send(
        client,
        ops::update_newsletter_user_setting::NAME,
        ops::update_newsletter_user_setting::DOC_ID,
        json!({"input": {"newsletter_id": jid.to_string(), "type": "MUTE_ADMIN_ACTIVITY", "value": if muted { "ON" } else { "OFF" }}}),
    )
    .await?;
    changed(reply, "xwa2_newsletter_update_user_setting").map(drop)
}

async fn update(client: &Client, jid: &Jid, updates: Value) -> Result<NewsletterMetadata, MexFailure> {
    let reply = send(
        client,
        ops::update_newsletter::NAME,
        ops::update_newsletter::DOC_ID,
        json!({"newsletter_id": jid.to_string(), "updates": updates}),
    )
    .await?;
    changed(reply, "xwa2_newsletter_update")?;
    channel(client, jid).await
}

pub async fn rename(client: &Client, jid: &Jid, name: Option<&str>, description: Option<&str>) -> Result<NewsletterMetadata, MexFailure> {
    let mut updates = serde_json::Map::new();
    if let Some(name) = name {
        updates.insert("name".into(), json!(name));
    }
    if let Some(description) = description {
        updates.insert("description".into(), json!(description));
    }
    update(client, jid, Value::Object(updates)).await
}

pub async fn set_picture(client: &Client, jid: &Jid, jpeg: &[u8]) -> Result<NewsletterMetadata, MexFailure> {
    use base64::Engine as _;
    if jpeg.is_empty() {
        return Err(MexFailure::Other("the picture is empty".into()));
    }
    update(client, jid, json!({"picture": base64::engine::general_purpose::STANDARD.encode(jpeg)})).await
}

pub struct OwnUsername {
    pub username: Option<String>,
    pub key: Option<String>,
}

fn username_shape() -> Wire {
    Wire::record(&[(
        "xwa2_username_get",
        Wire::record(&[(
            "username_info",
            Wire::record(&[("username", Wire::Text), ("state", Wire::Enum("UsernameState")), ("pin", Wire::Text)]),
        )]),
    )])
}

pub async fn own_username(client: &Client) -> Result<Option<OwnUsername>, MexFailure> {
    let reply = match send(client, ops::get_username::NAME, ops::get_username::DOC_ID, json!({})).await {
        Err(MexFailure::Code(404, _)) => return Ok(None),
        other => other?,
    };
    let data = data(reply, &[username_shape()])?;
    let info = &data["xwa2_username_get"]["username_info"];
    if info.is_null() {
        return Ok(None);
    }
    let text = |value: &Value| value.as_str().map(str::to_owned);
    Ok(Some(OwnUsername { username: text(&info["username"]), key: text(&info["pin"]) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHATSAPP_CHANNEL: &[u8] = include_bytes!("fixtures/channel-by-invite.argo");
    const WHATSAPP_CHANNEL_JSON: &[u8] = include_bytes!("fixtures/channel-by-invite.json");
    const SECOND_CHANNEL: &[u8] = include_bytes!("fixtures/second-channel-by-invite.argo");
    const SECOND_CHANNEL_JSON: &[u8] = include_bytes!("fixtures/second-channel-by-invite.json");
    const EMPTY_LIST: &[u8] = &[0x04, 0x08, 0x00, 0x00, 0x03, 0x03];

    fn same(argo: &[u8], json: &[u8]) {
        let decoded = data(Reply::Argo(argo.to_vec()), &fetched_shapes()).unwrap();
        let expected: Value = serde_json::from_slice(json).unwrap();
        let mut decoded = metadata(&decoded["xwa2_newsletter"]).unwrap();
        let expected = metadata(&expected["data"]["xwa2_newsletter"]).unwrap();
        assert!(decoded.subscriber_count.abs_diff(expected.subscriber_count) < 10_000);
        decoded.subscriber_count = expected.subscriber_count;
        assert_eq!(decoded, expected);
    }

    #[test]
    fn a_channel_reads_the_same_from_argo_and_json() {
        same(WHATSAPP_CHANNEL, WHATSAPP_CHANNEL_JSON);
        same(SECOND_CHANNEL, SECOND_CHANNEL_JSON);
    }

    #[test]
    fn the_decoded_channel_has_its_details() {
        let decoded = data(Reply::Argo(WHATSAPP_CHANNEL.to_vec()), &fetched_shapes()).unwrap();
        let channel = metadata(&decoded["xwa2_newsletter"]).unwrap();
        assert_eq!(channel.name, "WhatsApp");
        assert_eq!(channel.invite_code.as_deref(), Some("0029Va4K0PZ5a245NkngBA2M"));
        assert_eq!(channel.verification, NewsletterVerification::Verified);
        assert!(channel.subscriber_count > 1_000_000);
        assert!(channel.preview_url.is_some());
    }

    #[test]
    fn an_owned_channel_list_decodes_with_role_and_mutes() {
        let decoded = data(Reply::Argo(include_bytes!("fixtures/owned-channel-list.argo").to_vec()), &subscribed_shapes()).unwrap();
        let list = decoded["xwa2_newsletter_subscribed"].as_array().unwrap();
        assert_eq!(list.len(), 1);
        let channel = metadata(&list[0]).unwrap();
        assert_eq!(channel.name, "A");
        assert_eq!(channel.role, Some(NewsletterRole::Owner));
        assert_eq!(channel.muted, Some(false));
        assert_eq!(channel.follower_activity_muted, Some(false));
        assert_eq!(channel.invite_code.as_deref(), Some("0029Vb9mIRKH5JM6P469td41"));
    }

    #[test]
    fn an_owned_channel_fetched_by_id_has_its_role() {
        let decoded = data(Reply::Argo(include_bytes!("fixtures/owned-channel.argo").to_vec()), &fetched_shapes()).unwrap();
        let channel = metadata(&decoded["xwa2_newsletter"]).unwrap();
        assert_eq!(channel.name, "A");
        assert_eq!(channel.role, Some(NewsletterRole::Owner));
        assert_eq!(channel.muted, Some(false));
    }

    #[test]
    fn a_deleted_channel_reads_as_missing() {
        let decoded = data(Reply::Argo(include_bytes!("fixtures/deleted-channel.argo").to_vec()), &fetched_shapes()).unwrap();
        assert!(missing(&decoded["xwa2_newsletter"]));
        assert_eq!(decoded["xwa2_newsletter"]["state"]["type"], "NON_EXISTING");
    }

    #[test]
    fn an_empty_channel_list_decodes() {
        let decoded = data(Reply::Argo(EMPTY_LIST.to_vec()), &subscribed_shapes()).unwrap();
        assert_eq!(decoded["xwa2_newsletter_subscribed"], json!([]));
    }

    #[test]
    fn a_followed_channel_shape_is_found_among_the_candidates() {
        let mut bytes = WHATSAPP_CHANNEL.to_vec();
        let core_start = bytes.len() - 36;
        let viewer_null = core_start + 1 + 31;
        assert_eq!(bytes[viewer_null], 0x01);
        let mut blocks = bytes[..core_start].to_vec();
        for block in [&b"OWNER"[..], b"MUTE_ADMIN_ACTIVITY", b"ON"] {
            blocks.push((block.len() * 2) as u8);
            blocks.extend(block);
        }
        let mut core = bytes[core_start + 1..viewer_null].to_vec();
        core.extend([0x00, 0x0a, 0x02, 0x26, 0x04, 0x03]);
        core.extend(&bytes[viewer_null + 1..]);
        bytes = blocks;
        bytes.push((core.len() * 2) as u8);
        bytes.extend(core);
        let decoded = data(Reply::Argo(bytes), &fetched_shapes()).unwrap();
        let channel = metadata(&decoded["xwa2_newsletter"]).unwrap();
        assert_eq!(channel.role, Some(NewsletterRole::Owner));
        assert_eq!(channel.muted, Some(true));
    }
}
