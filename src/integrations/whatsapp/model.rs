use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde::{Deserialize, Serialize};

pub type ChatId = String;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatActivity {
    Typing,
    RecordingAudio,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AccountId(pub String);

impl AccountId {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn first() -> Self {
        Self("1".into())
    }

    pub fn is_safe(value: &str) -> bool {
        let mut chars = value.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        first.is_ascii_digit() && first != '0' && chars.all(|character| character.is_ascii_digit())
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::is_safe(value).then(|| Self(value.to_owned()))
    }
}

impl std::fmt::Display for AccountId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for AccountId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyTarget {
    pub id: String,
    pub chat: Option<ChatId>,
}

impl ReplyTarget {
    pub fn source_chat<'a>(&'a self, destination: &'a str) -> &'a str {
        self.chat.as_deref().unwrap_or(destination)
    }
}

impl From<String> for ReplyTarget {
    fn from(id: String) -> Self {
        Self { id, chat: None }
    }
}

impl From<&str> for ReplyTarget {
    fn from(id: &str) -> Self {
        id.to_owned().into()
    }
}

impl std::ops::Deref for ReplyTarget {
    type Target = str;

    fn deref(&self) -> &str {
        &self.id
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatKind {
    Direct,
    Group,
    Broadcast,
}

impl ChatKind {
    pub fn from_id(id: &str) -> Self {
        match id.rsplit('@').next() {
            Some("g.us") => Self::Group,
            Some("newsletter") | Some("broadcast") => Self::Broadcast,
            _ => Self::Direct,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    pub id: String,
    pub name: String,
    pub color_hex: String,
    pub created_at: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatFilter {
    #[default]
    All,
    Unread,
    Private,
    Favorites,
    Groups,
    Channels,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListFilter {
    Chip(ChatFilter),
    Label(String),
}

impl ListFilter {
    const LABEL: &'static str = "label:";

    pub fn key(chip: ChatFilter, label: Option<&str>) -> Option<String> {
        if let Some(label) = label {
            return Some(format!("{}{label}", Self::LABEL));
        }
        let key = match chip {
            ChatFilter::All => return None,
            ChatFilter::Unread => "unread",
            ChatFilter::Private => "private",
            ChatFilter::Favorites => "favorites",
            ChatFilter::Groups => "groups",
            ChatFilter::Channels => "channels",
        };
        Some(key.to_owned())
    }

    pub fn parse(key: &str) -> Option<Self> {
        if let Some(label) = key.strip_prefix(Self::LABEL) {
            return (!label.is_empty()).then(|| Self::Label(label.to_owned()));
        }
        let chip = match key {
            "unread" => ChatFilter::Unread,
            "private" => ChatFilter::Private,
            "favorites" => ChatFilter::Favorites,
            "groups" => ChatFilter::Groups,
            "channels" => ChatFilter::Channels,
            _ => return None,
        };
        Some(Self::Chip(chip))
    }
}

impl ChatFilter {
    pub const EVERY: [Self; 6] = [
        Self::All,
        Self::Unread,
        Self::Private,
        Self::Favorites,
        Self::Groups,
        Self::Channels,
    ];

    pub fn label(self, locale: crate::i18n::Locale) -> std::borrow::Cow<'static, str> {
        use crate::i18n::gettext;
        match self {
            Self::All => gettext(locale, "All"),
            Self::Unread => gettext(locale, "Unread"),
            Self::Private => gettext(locale, "Private"),
            Self::Favorites => gettext(locale, "Favorites"),
            Self::Groups => gettext(locale, "Groups"),
            Self::Channels => gettext(locale, "Channels"),
        }
    }

    pub fn matches(self, chat: &Chat) -> bool {
        match self {
            Self::All => !chat.is_channel(),
            Self::Unread => chat.looks_unread() && !chat.is_channel(),
            Self::Private => chat.kind == ChatKind::Direct,
            Self::Favorites => chat.favorite && !chat.is_channel(),
            Self::Groups => chat.kind == ChatKind::Group,
            Self::Channels => chat.is_channel(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CallFilter {
    #[default]
    All,
    Missed,
}

impl CallFilter {
    pub const EVERY: [Self; 2] = [Self::All, Self::Missed];

    pub fn label(self, locale: crate::i18n::Locale) -> std::borrow::Cow<'static, str> {
        use crate::i18n::gettext;
        match self {
            Self::All => gettext(locale, "All"),
            Self::Missed => gettext(locale, "Missed"),
        }
    }

    pub fn key(self) -> Option<String> {
        match self {
            Self::All => None,
            Self::Missed => Some("missed".to_owned()),
        }
    }

    pub fn parse(key: Option<&str>) -> Self {
        match key {
            Some("missed") => Self::Missed,
            _ => Self::All,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chat {
    pub id: ChatId,
    pub name: String,
    pub group_subject_known: bool,
    pub kind: ChatKind,
    pub last_activity: i64,
    pub unread: u32,
    pub marked_unread: bool,
    pub archived: bool,
    pub pinned: bool,
    pub pinned_at: i64,
    pub muted_until: Option<i64>,
    pub last: Option<LastMessage>,
    pub favorite: bool,
    pub favorite_position: u32,
    pub participants: Vec<String>,
    pub group_description: Option<String>,
    pub read_only: bool,
    pub left: bool,
    pub info_locked: Option<bool>,
    pub admin: bool,
    pub group_settings: Option<GroupSettings>,
    pub locked: bool,
    pub ephemeral_expiration: Option<u32>,
    pub labels: Vec<String>,
    pub notification_sound: Option<crate::settings::NotificationSound>,
    pub unread_mention: Option<String>,
    pub voice_speed: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupSettings {
    pub announce: bool,
    pub members_add: bool,
    pub approval: bool,
    pub members_share_link: bool,
    pub admins: Vec<String>,
    pub super_admins: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupJoinRequest {
    pub jid: String,
    pub requested_at: Option<i64>,
    pub request_method: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LastMessage {
    pub from_me: bool,
    pub sender: String,
    pub sender_name: Option<String>,
    pub summary: String,
    pub full: String,
    pub labelled: bool,
    pub status: Delivery,
}

impl LastMessage {
    pub fn summary_in(&self, locale: crate::i18n::Locale) -> std::borrow::Cow<'_, str> {
        self.localized(locale, &self.summary)
    }

    pub fn full_in(&self, locale: crate::i18n::Locale) -> std::borrow::Cow<'_, str> {
        self.localized(locale, &self.full)
    }

    fn localized<'a>(
        &self,
        locale: crate::i18n::Locale,
        text: &'a str,
    ) -> std::borrow::Cow<'a, str> {
        if self.labelled {
            localized_summary(locale, text)
        } else {
            std::borrow::Cow::Borrowed(text)
        }
    }
}

impl Chat {
    pub fn new(id: ChatId, name: String) -> Self {
        let kind = ChatKind::from_id(&id);
        Self {
            id,
            name,
            group_subject_known: false,
            kind,
            last_activity: 0,
            unread: 0,
            marked_unread: false,
            archived: false,
            pinned: false,
            pinned_at: 0,
            muted_until: None,
            last: None,
            favorite: false,
            favorite_position: 0,
            participants: Vec::new(),
            group_description: None,
            read_only: false,
            left: false,
            info_locked: None,
            admin: false,
            group_settings: None,
            locked: false,
            ephemeral_expiration: None,
            labels: Vec::new(),
            notification_sound: None,
            unread_mention: None,
            voice_speed: None,
        }
    }

    pub fn can_send(&self) -> bool {
        !self.read_only && !self.left && (self.kind != ChatKind::Broadcast || self.is_channel())
    }

    pub fn is_channel(&self) -> bool {
        self.id.ends_with("@newsletter")
    }

    pub fn is_group(&self) -> bool {
        self.kind == ChatKind::Group
    }

    pub fn never_messaged(&self) -> bool {
        self.last.is_none() && self.last_activity == 0
    }

    pub fn looks_unread(&self) -> bool {
        self.unread > 0 || self.marked_unread
    }

    pub fn can_leave(&self, ours: &[&str]) -> bool {
        if self.left {
            return false;
        }
        if self.is_channel() {
            return !self.read_only;
        }
        if !self.is_group() {
            return false;
        }
        ours.is_empty() || self.participants.is_empty() || self.lists_any(ours)
    }

    pub fn can_edit_info(&self) -> bool {
        self.is_group() && !self.left && (self.admin || self.info_locked == Some(false))
    }

    pub fn can_add_members(&self) -> bool {
        self.is_group()
            && !self.left
            && (self.admin
                || self
                    .group_settings
                    .as_ref()
                    .is_some_and(|settings| settings.members_add))
    }

    pub fn can_share_invite_link(&self) -> bool {
        self.is_group()
            && !self.left
            && (self.admin
                || self
                    .group_settings
                    .as_ref()
                    .is_some_and(|settings| settings.members_share_link))
    }

    pub fn can_manage_group(&self) -> bool {
        self.is_group() && !self.left && self.admin
    }

    pub fn is_group_admin(&self, member: &str) -> bool {
        self.group_settings
            .as_ref()
            .is_some_and(|settings| settings.admins.iter().any(|id| id == member))
    }

    pub fn is_group_creator(&self, member: &str) -> bool {
        self.group_settings
            .as_ref()
            .is_some_and(|settings| settings.super_admins.iter().any(|id| id == member))
    }

    pub fn can_mention_everyone(&self) -> bool {
        self.is_group()
            && self.can_send()
            && !self.participants.is_empty()
            && (self.participants.len() <= crate::mentions::OPEN_LIMIT || self.admin)
    }

    pub fn lists_any(&self, ours: &[&str]) -> bool {
        self.participants
            .iter()
            .any(|id| ours.contains(&id.as_str()))
    }

    pub fn muted(&self, now: i64) -> bool {
        matches!(self.muted_until, Some(0)) || self.muted_until.is_some_and(|until| until > now)
    }

    pub fn disappearing_timer(&self) -> Option<u32> {
        self.ephemeral_expiration.filter(|seconds| *seconds > 0)
    }

    pub fn phone(&self) -> Option<&str> {
        phone_of(&self.id)
    }
}

pub const DELETE_FOR_EVERYONE_WINDOW: i64 = 60 * 60 * 60;

pub const PHONE_ONLY_MEDIA: &str = "Only on your phone";

pub fn can_delete_for_everyone(message: &Message, now: i64) -> bool {
    message.from_me
        && !matches!(message.content, Content::Revoked)
        && !message.id.starts_with(CALL_ENTRY_PREFIX)
        && now - message.timestamp < DELETE_FOR_EVERYONE_WINDOW
}

pub fn phone_of(id: &str) -> Option<&str> {
    let (user, server) = id.split_once('@')?;
    (server == "s.whatsapp.net" && user.chars().all(|c| c.is_ascii_digit())).then_some(user)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Delivery {
    #[default]
    None,
    Pending,
    Sent,
    Delivered,
    Read,
    Played,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub chat: ChatId,
    pub sender: String,
    pub sender_name: Option<String>,
    pub from_me: bool,
    pub timestamp: i64,
    #[serde(default)]
    pub history_order: Option<i64>,
    pub content: Content,
    pub status: Delivery,
    #[serde(default)]
    pub delivered_at: Option<i64>,
    #[serde(default)]
    pub read_at: Option<i64>,
    pub quoted: Option<Quoted>,
    pub reactions: Vec<Reaction>,
    pub edited: bool,
    #[serde(default)]
    pub mentions: Vec<MentionRef>,
    #[serde(default)]
    pub forwarded: bool,
    #[serde(default)]
    pub forwarded_many: bool,
    #[serde(default)]
    pub thumbnail: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MentionRef {
    pub user: String,
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LinkPreview {
    pub url: String,
    pub title: Option<String>,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComposedPreview {
    pub preview: LinkPreview,
    pub thumbnail: Option<Vec<u8>>,
}

impl Message {
    pub fn known_to_phone(&self) -> bool {
        !timer_notice_id(&self.id)
            && !(self.from_me && matches!(self.status, Delivery::Pending | Delivery::Failed))
    }

    pub fn private_reply_recipient(&self) -> Option<&str> {
        (!self.from_me
            && ChatKind::from_id(&self.chat) == ChatKind::Group
            && !matches!(self.content, Content::Revoked)
            && self.sender.split_once('@').is_some_and(|(user, server)| {
                !user.is_empty() && matches!(server, "s.whatsapp.net" | "lid")
            }))
        .then_some(self.sender.as_str())
    }
    pub fn summary(&self) -> String {
        self.content.summary()
    }

    pub fn summary_in(&self, locale: crate::i18n::Locale) -> String {
        self.content.summary_in(locale)
    }

    pub fn text_matching(&self, query: &str) -> Option<String> {
        self.content.text_matching(query)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatLink {
    pub message: String,
    pub timestamp: i64,
    pub url: String,
    pub title: Option<String>,
}

pub const MEDIA_LIST_LIMIT: usize = 500;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatMedia {
    pub chat: ChatId,
    pub media: Vec<Message>,
    pub docs: Vec<Message>,
    pub links: Vec<ChatLink>,
    pub media_truncated: bool,
    pub docs_truncated: bool,
    pub links_truncated: bool,
}

impl ChatMedia {
    pub fn collect(chat: ChatId, mut rows: Vec<Message>, limit: usize) -> Self {
        rows.sort_by_key(|row| std::cmp::Reverse(row.timestamp));
        let mut media = Self {
            chat,
            ..Self::default()
        };
        for row in rows {
            match &row.content {
                Content::Image { .. } | Content::Video { .. } => media.media.push(row),
                Content::Document { .. } => media.docs.push(row),
                Content::Text { .. } => {
                    for (url, title) in row.content.web_links() {
                        media.links.push(ChatLink {
                            message: row.id.clone(),
                            timestamp: row.timestamp,
                            url,
                            title,
                        });
                    }
                }
                _ => {}
            }
        }
        media.media_truncated = media.media.len() > limit;
        media.docs_truncated = media.docs.len() > limit;
        media.links_truncated = media.links.len() > limit;
        media.media.truncate(limit);
        media.docs.truncate(limit);
        media.links.truncate(limit);
        media
    }

    pub fn truncated(&self) -> bool {
        self.media_truncated || self.docs_truncated || self.links_truncated
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Quoted {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<ChatId>,
    pub id: String,
    pub sender: String,
    pub sender_name: Option<String>,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labelled: Option<bool>,
    #[serde(default)]
    pub mentions: Vec<MentionRef>,
}

impl Quoted {
    pub fn summary_in(&self, locale: crate::i18n::Locale) -> std::borrow::Cow<'_, str> {
        if self.labelled == Some(false) {
            std::borrow::Cow::Borrowed(&self.summary)
        } else {
            localized_summary(locale, &self.summary)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reaction {
    pub sender: String,
    pub from_me: bool,
    pub emoji: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Content {
    Text {
        text: String,
        #[serde(default)]
        preview: Option<LinkPreview>,
    },
    Interactive {
        text: String,
        #[serde(default)]
        card: Option<Box<InteractiveCard>>,
    },
    Image {
        caption: Option<String>,
        media: Media,
        #[serde(default)]
        motion: Option<Motion>,
    },
    Video {
        caption: Option<String>,
        media: Media,
        seconds: Option<u32>,
        gif: bool,
        #[serde(default)]
        note: bool,
    },
    Audio {
        media: Media,
        seconds: Option<u32>,
        voice_note: bool,
        #[serde(default)]
        waveform: Vec<u8>,
    },
    Document {
        media: Media,
        file_name: String,
        caption: Option<String>,
        pages: Option<u32>,
    },
    Sticker {
        media: Media,
        animated: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        audio: Option<StickerAudio>,
    },
    #[serde(rename = "sticker_pack")]
    StickerPack {
        name: String,
        publisher: String,
        count: u32,
        caption: Option<String>,
    },
    Location {
        latitude: f64,
        longitude: f64,
        name: Option<String>,
        address: Option<String>,
    },
    LiveLocation {
        latitude: f64,
        longitude: f64,
        #[serde(default)]
        accuracy_m: Option<u32>,
        #[serde(default)]
        speed_mps: Option<f32>,
        #[serde(default)]
        heading_deg: Option<u32>,
        #[serde(default)]
        sequence: i64,
        #[serde(default)]
        ended: bool,
        #[serde(default)]
        updated: i64,
        #[serde(default)]
        newer_on_phone: bool,
    },
    Contact {
        display_name: String,
        vcard: String,
    },
    Poll {
        question: String,
        options: Vec<String>,
        #[serde(default)]
        state: PollState,
    },
    Revoked,
    #[serde(rename = "disappearing_timer")]
    DisappearingTimer {
        seconds: u32,
    },
    Unsupported {
        what: String,
    },
    PhoneOnly {
        view_once: bool,
        #[serde(default)]
        live_location: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        once: Option<OnceMedia>,
    },
    Call {
        video: bool,
        status: CallStatus,
        #[serde(default)]
        duration: u64,
        #[serde(default)]
        group: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        participants: Option<u32>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        joined: Vec<String>,
    },
    GroupNotice {
        event: GroupEvent,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        targets: Vec<String>,
    },
    Event {
        name: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        start: Option<i64>,
        #[serde(default)]
        end: Option<i64>,
        #[serde(default)]
        place: Option<String>,
        #[serde(default)]
        join_link: Option<String>,
        #[serde(default)]
        canceled: bool,
        #[serde(default)]
        call: bool,
        #[serde(default)]
        responses: Vec<EventResponse>,
    },
    GroupInvite {
        group: String,
        name: String,
        code: String,
        #[serde(default)]
        expires: Option<i64>,
        #[serde(default)]
        caption: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StatusAudience {
    #[default]
    Contacts,
    ContactsExcept,
    OnlyShareWith,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventAnswer {
    Going,
    Maybe,
    NotGoing,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventResponse {
    pub who: String,
    pub answer: EventAnswer,
    pub at: i64,
    #[serde(default)]
    pub guests: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupEvent {
    Created { subject: String },
    Added,
    Removed,
    Left,
    Joined,
    Promoted,
    Demoted,
    Renamed { subject: String },
    DescriptionChanged,
    PictureChanged,
    InfoLocked,
    InfoUnlocked,
    AdminsOnly,
    EveryoneSends,
    ApprovalOn,
    ApprovalOff,
    InviteLinkReset,
    NumberChanged,
    SecurityCodeChanged,
}

impl GroupEvent {
    pub fn summary(&self) -> &'static str {
        match self {
            Self::Created { .. } => "Group created",
            Self::Added => "Members were added",
            Self::Removed => "Members were removed",
            Self::Left => "Someone left",
            Self::Joined => "Someone joined using an invite link",
            Self::Promoted => "New admins",
            Self::Demoted => "Admins changed",
            Self::Renamed { .. } => "Group name changed",
            Self::DescriptionChanged => "Group description changed",
            Self::PictureChanged => "Group picture changed",
            Self::InfoLocked => "Only admins can edit the group info",
            Self::InfoUnlocked => "All members can edit the group info",
            Self::AdminsOnly => "Only admins can send messages",
            Self::EveryoneSends => "All members can send messages",
            Self::ApprovalOn => "New members need admin approval",
            Self::ApprovalOff => "New members no longer need approval",
            Self::InviteLinkReset => "The invite link was reset",
            Self::NumberChanged => "A member changed their number",
            Self::SecurityCodeChanged => "Security code changed",
        }
    }
}

pub const CALL_ENTRY_PREFIX: &str = "zapfast-call-";

pub const CALL_LINK_CHAT: &str = "zapfast-call-link";

pub const TIMER_NOTICE_PREFIX: &str = "zapfast-timer-";

pub fn local_message_id(id: &str) -> bool {
    id.starts_with(CALL_ENTRY_PREFIX) || timer_notice_id(id)
}

pub fn timer_notice_id(id: &str) -> bool {
    id.starts_with(TIMER_NOTICE_PREFIX)
}

pub const CALL_ENTRY_WINDOW: i64 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallStatus {
    Answered,
    AnsweredElsewhere,
    Missed,
    Declined,
    DeclinedElsewhere,
    Busy,
    Failed,
    NoAnswer,
    ConnectionLost,
}

impl CallStatus {
    pub fn is_bad(self) -> bool {
        !matches!(self, Self::Answered | Self::AnsweredElsewhere)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnceMedia {
    Photo,
    Video,
    Voice,
    Audio,
}

impl OnceMedia {
    pub fn of(content: &Content) -> Option<Self> {
        match content {
            Content::Image { .. } => Some(Self::Photo),
            Content::Video { .. } => Some(Self::Video),
            Content::Audio {
                voice_note: true, ..
            } => Some(Self::Voice),
            Content::Audio { .. } => Some(Self::Audio),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InteractiveCard {
    pub body: String,
    pub buttons: Vec<InteractiveButton>,
    pub image: Option<Media>,
    pub needs_phone: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carousel: Vec<InteractiveCard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InteractiveButton {
    pub label: String,
    pub url: Option<String>,
    #[serde(default)]
    pub action: InteractiveAction,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum InteractiveAction {
    #[default]
    Unavailable,
    Reply,
    Copy(String),
    Select(Vec<InteractiveOption>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InteractiveOption {
    pub section: String,
    pub title: String,
    pub description: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PollState {
    pub selectable: usize,
    pub counts: Vec<usize>,
    pub selected: Vec<usize>,
    pub voters: usize,
    pub can_vote: bool,
    pub history_complete: bool,
    pub refresh_needed: bool,
    pub refreshing: bool,
    pub refresh_failed: bool,
    #[serde(skip)]
    pub votes: Vec<PollVoter>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PollVoter {
    pub id: String,
    pub name: String,
    pub from_me: bool,
    pub timestamp: i64,
    pub choices: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PollDraft {
    pub question: String,
    pub options: Vec<String>,
    pub multiple: bool,
}

impl Default for PollDraft {
    fn default() -> Self {
        Self {
            question: String::new(),
            options: vec![String::new(); 2],
            multiple: true,
        }
    }
}

impl PollDraft {
    pub fn validated(&self) -> Result<Self, &'static str> {
        let question = self.question.trim().to_owned();
        let options: Vec<String> = self
            .options
            .iter()
            .map(|option| option.trim().to_owned())
            .collect();
        if question.is_empty() || question.chars().count() > 255 {
            return Err("Enter a question of up to 255 characters.");
        }
        if !(2..=12).contains(&options.len())
            || options
                .iter()
                .any(|option| option.is_empty() || option.chars().count() > 100)
        {
            return Err("Add 2–12 answers, each with 1–100 characters.");
        }
        let mut unique = std::collections::HashSet::new();
        if options.iter().any(|option| !unique.insert(option)) {
            return Err("Each answer must be different.");
        }
        Ok(Self {
            question,
            options,
            multiple: self.multiple,
        })
    }

    pub fn selectable(&self) -> usize {
        if self.multiple { self.options.len() } else { 1 }
    }
}

pub const GROUP_NAME_LIMIT: usize = whatsapp_rust::wacore::iq::groups::GROUP_SUBJECT_MAX_LENGTH;
pub const GROUP_DESCRIPTION_LIMIT: usize =
    whatsapp_rust::wacore::iq::groups::GROUP_DESCRIPTION_MAX_LENGTH;

pub const LIVE_LOCATION_LIMIT: i64 = 8 * 60 * 60;

#[derive(Clone, Debug)]
pub struct MediaItem {
    pub id: String,
    pub card: Option<usize>,
    pub timestamp: i64,
    pub video: bool,
    pub view_once: bool,
    pub path: Option<std::path::PathBuf>,
    pub thumbnail: Option<Vec<u8>>,
}

impl MediaItem {
    pub fn of_content(
        id: &str,
        timestamp: i64,
        content: &Content,
        thumbnail: Option<&[u8]>,
        exists: impl Fn(&Path) -> bool,
    ) -> Vec<MediaItem> {
        let item = |card, video, view_once, path, thumbnail: Option<&[u8]>| MediaItem {
            id: id.to_owned(),
            card,
            timestamp,
            video,
            view_once,
            path,
            thumbnail: thumbnail.map(<[u8]>::to_vec),
        };
        if let Some(kind) = content.gallery_kind() {
            let path = content
                .media()
                .and_then(|media| media.path.clone())
                .filter(|path| exists(path));
            if path
                .as_ref()
                .is_some_and(|path| gallery_kind_for_path(path).is_none())
            {
                return Vec::new();
            }
            return vec![item(
                None,
                kind == GalleryKind::Video,
                content.is_view_once_media(),
                path,
                thumbnail,
            )];
        }
        let Content::Interactive {
            card: Some(card), ..
        } = content
        else {
            return Vec::new();
        };
        std::iter::once((None, &**card))
            .chain(
                card.carousel
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| (Some(index), entry)),
            )
            .filter_map(|(index, entry)| {
                let path = entry.image.as_ref()?.path.clone().filter(|path| {
                    gallery_kind_for_path(path) == Some(GalleryKind::Photo) && exists(path)
                })?;
                let preview = entry
                    .thumbnail
                    .as_deref()
                    .or(thumbnail.filter(|_| index.is_none()));
                Some(item(index, false, false, Some(path), preview))
            })
            .collect()
    }

    pub fn of_message(message: &Message) -> Vec<MediaItem> {
        Self::of_content(
            &message.id,
            message.timestamp,
            &message.content,
            message.thumbnail.as_deref(),
            Path::is_file,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GalleryKind {
    Photo,
    Video,
}

impl Content {
    pub fn live_location_over(&self, sent: i64, now: i64) -> bool {
        match self {
            Self::LiveLocation { ended, .. } => *ended || now - sent > LIVE_LOCATION_LIMIT,
            _ => false,
        }
    }

    pub fn text(text: impl Into<String>) -> Self {
        Self::Text {
            text: text.into(),
            preview: None,
        }
    }

    pub fn text_matching(&self, query: &str) -> Option<String> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return None;
        }
        self.searchable_fields()
            .into_iter()
            .flat_map(str::lines)
            .find(|line| line.to_lowercase().contains(&needle))
            .map(|line| line.trim().to_owned())
    }

    fn searchable_fields(&self) -> Vec<&str> {
        match self {
            Self::Text { text, .. } | Self::Interactive { text, .. } => vec![text],
            Self::Image { caption, .. } | Self::Video { caption, .. } => {
                caption.as_deref().into_iter().collect()
            }
            Self::Document {
                file_name, caption, ..
            } => std::iter::once(file_name.as_str())
                .chain(caption.as_deref())
                .collect(),
            Self::StickerPack { name, caption, .. } => std::iter::once(name.as_str())
                .chain(caption.as_deref())
                .collect(),
            Self::Poll { question, .. } => vec![question],
            Self::Contact { display_name, .. } => vec![display_name],
            Self::Location { name, .. } => name.as_deref().into_iter().collect(),
            _ => Vec::new(),
        }
    }

    pub fn full_summary(&self) -> String {
        let captioned = |label: &str, caption: &Option<String>| match caption.as_deref() {
            Some(caption) if !caption.trim().is_empty() => format!("{label}: {caption}"),
            _ => label.to_owned(),
        };
        match self {
            Self::Text { text, .. } | Self::Interactive { text, .. } => text.clone(),
            Self::Image { caption, media, .. } => captioned(
                if media.view_once {
                    "View once photo"
                } else {
                    "Photo"
                },
                caption,
            ),
            Self::Video {
                caption,
                media,
                gif,
                note,
                ..
            } => captioned(
                if media.view_once {
                    "View once video"
                } else {
                    video_label(*gif, *note)
                },
                caption,
            ),
            _ => self.summary(),
        }
    }

    pub fn web_links(&self) -> Vec<(String, Option<String>)> {
        let Self::Text { text, preview } = self else {
            return Vec::new();
        };
        let normalise =
            |url: &str| crate::safety::preview_url(url).unwrap_or_else(|| url.to_owned());
        let mut links: Vec<(String, Option<String>)> = Vec::new();
        if let Some(preview) = preview {
            let title = preview
                .title
                .clone()
                .filter(|title| !title.trim().is_empty());
            links.push((normalise(&preview.url), title));
        }
        for url in crate::markup::links(text) {
            let url = normalise(&url);
            if !links.iter().any(|(known, _)| *known == url) {
                links.push((url, None));
            }
        }
        links
    }

    pub fn listable(&self) -> bool {
        match self {
            Self::Image { .. } | Self::Video { .. } | Self::Document { .. } => true,
            Self::Text { .. } => !self.web_links().is_empty(),
            _ => false,
        }
    }

    pub fn labelled(&self) -> bool {
        !matches!(self, Self::Text { .. } | Self::Interactive { .. })
    }

    pub fn summary_in(&self, locale: crate::i18n::Locale) -> String {
        if let Self::DisappearingTimer { seconds } = self {
            return disappearing_summary(locale, *seconds);
        }
        let summary = self.summary();
        if self.labelled() {
            localized_summary(locale, &summary).into_owned()
        } else {
            summary
        }
    }

    pub fn full_summary_in(&self, locale: crate::i18n::Locale) -> String {
        if matches!(self, Self::DisappearingTimer { .. }) {
            return self.summary_in(locale);
        }
        let summary = self.full_summary();
        if self.labelled() {
            localized_summary(locale, &summary).into_owned()
        } else {
            summary
        }
    }

    pub fn summary(&self) -> String {
        match self {
            Self::Text { text, .. } | Self::Interactive { text, .. } => {
                text.lines().next().unwrap_or_default().to_owned()
            }
            Self::Image { caption, media, .. } => with_caption(
                if media.view_once {
                    "View once photo"
                } else {
                    "Photo"
                },
                caption,
            ),
            Self::Video {
                caption,
                media,
                gif,
                note,
                ..
            } => with_caption(
                if media.view_once {
                    "View once video"
                } else {
                    video_label(*gif, *note)
                },
                caption,
            ),
            Self::Audio {
                media,
                voice_note,
                seconds,
                ..
            } => {
                let label = match (media.view_once, *voice_note) {
                    (true, true) => "View once voice message",
                    (true, false) => "View once audio",
                    (false, true) => "Voice message",
                    (false, false) => "Audio",
                };
                match seconds {
                    Some(seconds) => format!("{label} ({})", crate::util::duration(*seconds)),
                    None => label.to_owned(),
                }
            }
            Self::Document { file_name, .. } => format!("Document: {file_name}"),
            Self::Sticker { audio: Some(_), .. } => "Audio sticker".to_owned(),
            Self::Sticker { .. } => "Sticker".to_owned(),
            Self::StickerPack { name, .. } => format!("Sticker pack: {name}"),
            Self::Location { name, .. } => match name {
                Some(name) => format!("Location: {name}"),
                None => "Location".to_owned(),
            },
            Self::LiveLocation { ended, .. } => {
                if *ended {
                    "Live location ended".to_owned()
                } else {
                    "Live location".to_owned()
                }
            }
            Self::Contact { display_name, .. } => format!("Contact: {display_name}"),
            Self::Poll { question, .. } => format!("Poll: {question}"),
            Self::DisappearingTimer { seconds } => {
                crate::util::disappearing_line(crate::i18n::Locale::English, Some(*seconds))
                    .unwrap_or_else(|| "Disappearing messages changed".to_owned())
            }
            Self::Revoked => "This message was deleted".to_owned(),
            Self::GroupNotice { event, .. } => event.summary().to_owned(),
            Self::Event { name, .. } => format!("Event: {name}"),
            Self::GroupInvite { name, .. } => format!("Group invite: {name}"),
            Self::Unsupported { what } if what.starts_with("Waiting for this message") => {
                "Waiting for this message".to_owned()
            }
            Self::Unsupported { what } => format!("Unsupported message ({what})"),
            Self::PhoneOnly {
                live_location: true,
                ..
            } => "Live location".to_owned(),
            Self::PhoneOnly {
                once: Some(kind), ..
            } => match kind {
                OnceMedia::Photo => "View once photo",
                OnceMedia::Video => "View once video",
                OnceMedia::Voice => "View once voice message",
                OnceMedia::Audio => "View once audio",
            }
            .to_owned(),
            Self::PhoneOnly {
                view_once: true, ..
            } => "View once message".to_owned(),
            Self::PhoneOnly { .. } => "Not delivered to linked devices".to_owned(),
            Self::Call {
                video,
                status,
                duration,
                ..
            } => {
                let label = match (status, video) {
                    (CallStatus::Missed, false) => "Missed voice call",
                    (CallStatus::Missed, true) => "Missed video call",
                    (_, false) => "Voice call",
                    (_, true) => "Video call",
                };
                if *status == CallStatus::Answered && *duration > 0 {
                    format!(
                        "{label} ({})",
                        crate::util::call_length(crate::i18n::Locale::English, *duration)
                    )
                } else {
                    label.to_owned()
                }
            }
        }
    }

    pub fn is_placeholder(&self) -> bool {
        matches!(self, Self::Unsupported { .. } | Self::PhoneOnly { .. })
    }

    pub fn is_view_once_media(&self) -> bool {
        self.media().is_some_and(|media| media.view_once)
    }

    pub fn media(&self) -> Option<&Media> {
        match self {
            Self::Image { media, .. }
            | Self::Video { media, .. }
            | Self::Audio { media, .. }
            | Self::Document { media, .. }
            | Self::Sticker { media, .. } => Some(media),
            Self::Interactive {
                card: Some(card), ..
            } => card.image.as_ref(),
            _ => None,
        }
    }

    pub fn media_at_mut(&mut self, card_index: Option<usize>) -> Option<&mut Media> {
        match card_index {
            None => self.media_mut(),
            Some(index) => match self {
                Self::Interactive {
                    card: Some(card), ..
                } => card.carousel.get_mut(index)?.image.as_mut(),
                _ => None,
            },
        }
    }

    pub fn place_of_file(&self, path: &std::path::Path) -> Option<Option<usize>> {
        let holds = |media: &Media| media.path.as_deref() == Some(path);
        if self.media().is_some_and(holds) {
            return Some(None);
        }
        let Self::Interactive {
            card: Some(card), ..
        } = self
        else {
            return None;
        };
        card.carousel
            .iter()
            .position(|item| item.image.as_ref().is_some_and(holds))
            .map(Some)
    }

    pub fn gallery_kind(&self) -> Option<GalleryKind> {
        match self {
            Self::Image { .. } => Some(GalleryKind::Photo),
            Self::Video { gif: false, .. } => Some(GalleryKind::Video),
            _ => None,
        }
    }

    pub fn keep_local_paths(&mut self, old: &Content) {
        if let (Some(new), Some(old)) = (self.media_mut(), old.media()) {
            new.path = old.path.clone();
            new.view_once |= old.view_once;
        }
        if let (
            Self::Image { motion: new, .. },
            Self::Image {
                motion: Some(old), ..
            },
        ) = (&mut *self, old)
        {
            *new = Some(old.clone());
        }
        if let (
            Self::Sticker {
                audio: Some(new), ..
            },
            Self::Sticker {
                audio: Some(old), ..
            },
        ) = (&mut *self, old)
        {
            new.path = old.path.clone();
        }
        if let (
            Self::Interactive {
                card: Some(new), ..
            },
            Self::Interactive {
                card: Some(old), ..
            },
        ) = (self, old)
        {
            for (new, old) in new.carousel.iter_mut().zip(&old.carousel) {
                if let (Some(new), Some(old)) = (&mut new.image, &old.image) {
                    new.path = old.path.clone();
                }
            }
        }
    }

    pub fn fill_local_paths(&mut self, other: &Content) {
        if let (Some(new), Some(old)) = (self.media_mut(), other.media()) {
            if new.path.is_none() {
                new.path = old.path.clone();
            }
            new.view_once |= old.view_once;
        }
        if let (
            Self::Image { motion: new, .. },
            Self::Image {
                motion: Some(old), ..
            },
        ) = (&mut *self, other)
            && new
                .as_ref()
                .is_none_or(|new| new.path.is_none() && old.path.is_some())
        {
            *new = Some(old.clone());
        }
        if let (
            Self::Sticker { audio: new, .. },
            Self::Sticker {
                audio: Some(old), ..
            },
        ) = (&mut *self, other)
            && new
                .as_ref()
                .is_none_or(|new| new.path.is_none() && old.path.is_some())
        {
            *new = Some(old.clone());
        }
        if let (
            Self::Interactive {
                card: Some(new), ..
            },
            Self::Interactive {
                card: Some(old), ..
            },
        ) = (self, other)
        {
            for (new, old) in new.carousel.iter_mut().zip(&old.carousel) {
                if let (Some(new), Some(old)) = (&mut new.image, &old.image)
                    && new.path.is_none()
                {
                    new.path = old.path.clone();
                }
            }
        }
    }

    pub fn forget_files_in(&mut self, dir: &std::path::Path) {
        let forget = |path: &mut Option<PathBuf>, state: &mut MediaState| {
            if path.as_deref().is_some_and(|path| path.starts_with(dir)) {
                *path = None;
                *state = MediaState::Idle;
            }
        };
        if let Some(media) = self.media_mut() {
            forget(&mut media.path, &mut media.state);
        }
        match self {
            Self::Image {
                motion: Some(motion),
                ..
            } => forget(&mut motion.path, &mut motion.state),
            Self::Sticker {
                audio: Some(audio), ..
            } => forget(&mut audio.path, &mut audio.state),
            Self::Interactive {
                card: Some(card), ..
            } => {
                for item in &mut card.carousel {
                    if let Some(media) = item.image.as_mut() {
                        forget(&mut media.path, &mut media.state);
                    }
                }
            }
            _ => {}
        }
    }

    pub fn media_mut(&mut self) -> Option<&mut Media> {
        match self {
            Self::Image { media, .. }
            | Self::Video { media, .. }
            | Self::Audio { media, .. }
            | Self::Document { media, .. }
            | Self::Sticker { media, .. } => Some(media),
            Self::Interactive {
                card: Some(card), ..
            } => card.image.as_mut(),
            _ => None,
        }
    }
}

pub(crate) fn gallery_kind_for_path(path: &Path) -> Option<GalleryKind> {
    gallery_file(&path.file_name()?.to_string_lossy())
}

fn gallery_file(file_name: &str) -> Option<GalleryKind> {
    let ext = Path::new(file_name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())?;
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "webp" => Some(GalleryKind::Photo),
        "mp4" | "m4v" | "mov" | "webm" | "mkv" | "3gp" | "3gpp" => Some(GalleryKind::Video),
        _ => None,
    }
}

fn video_label(gif: bool, note: bool) -> &'static str {
    if gif {
        "GIF"
    } else if note {
        "Video message"
    } else {
        "Video"
    }
}

const SUMMARY_LABELS: [&str; 27] = [
    "Photo",
    "Video",
    "GIF",
    "Video message",
    "Voice message",
    "Audio",
    "Document",
    "Sticker",
    "Sticker pack",
    "Location",
    "Live location",
    "Live location ended",
    "Contact",
    "Poll",
    "This message was deleted",
    "Unsupported message",
    "Waiting for this message",
    "View once photo",
    "View once video",
    "View once voice message",
    "View once audio",
    "View once message",
    "Not delivered to linked devices",
    "Missed voice call",
    "Missed video call",
    "Voice call",
    "Video call",
];

fn summary_label(
    locale: crate::i18n::Locale,
    label: &'static str,
) -> std::borrow::Cow<'static, str> {
    use crate::i18n::gettext;
    match label {
        "Photo" => gettext(locale, "Photo"),
        "Video" => gettext(locale, "Video"),
        "GIF" => gettext(locale, "GIF"),
        "Video message" => gettext(locale, "Video message"),
        "Voice message" => gettext(locale, "Voice message"),
        "Audio" => gettext(locale, "Audio"),
        "Document" => gettext(locale, "Document"),
        "Sticker" => gettext(locale, "Sticker"),
        "Sticker pack" => gettext(locale, "Sticker pack"),
        "Location" => gettext(locale, "Location"),
        "Live location" => gettext(locale, "Live location"),
        "Live location ended" => gettext(locale, "Live location ended"),
        "Contact" => gettext(locale, "Contact"),
        "Poll" => gettext(locale, "Poll"),
        "This message was deleted" => gettext(locale, "This message was deleted"),
        "Unsupported message" => gettext(locale, "Unsupported message"),
        "Waiting for this message" => gettext(locale, "Waiting for this message"),
        "View once photo" => gettext(locale, "View once photo"),
        "View once video" => gettext(locale, "View once video"),
        "View once voice message" => gettext(locale, "View once voice message"),
        "View once audio" => gettext(locale, "View once audio"),
        "View once message" => gettext(locale, "View once message"),
        "Not delivered to linked devices" => gettext(locale, "Not delivered to linked devices"),
        "Missed voice call" => gettext(locale, "Missed voice call"),
        "Missed video call" => gettext(locale, "Missed video call"),
        "Voice call" => gettext(locale, "Voice call"),
        "Video call" => gettext(locale, "Video call"),
        _ => std::borrow::Cow::Borrowed(label),
    }
}

fn disappearing_summary(locale: crate::i18n::Locale, seconds: u32) -> String {
    crate::util::disappearing_line(locale, Some(seconds))
        .unwrap_or_else(|| crate::i18n::gettext(locale, "Disappearing messages").into_owned())
}

pub fn localized_summary(locale: crate::i18n::Locale, summary: &str) -> std::borrow::Cow<'_, str> {
    let label = SUMMARY_LABELS
        .into_iter()
        .filter(|label| {
            summary.strip_prefix(label).is_some_and(|rest| {
                rest.is_empty() || rest.starts_with(": ") || rest.starts_with(" (")
            })
        })
        .max_by_key(|label| label.len());
    let Some(label) = label else {
        return std::borrow::Cow::Borrowed(summary);
    };
    let translated = summary_label(locale, label);
    if translated == label {
        return std::borrow::Cow::Borrowed(summary);
    }
    std::borrow::Cow::Owned(format!("{translated}{}", &summary[label.len()..]))
}

fn with_caption(label: &str, caption: &Option<String>) -> String {
    match caption
        .as_deref()
        .and_then(|caption| caption.lines().next())
    {
        Some(caption) if !caption.is_empty() => format!("{label}: {caption}"),
        _ => label.to_owned(),
    }
}

pub(crate) const ATTACHMENT_DOWNLOAD_LIMIT: u64 = 64 * 1024 * 1024;

pub const WHATSAPP_MAX_DOCUMENT_BYTES: u64 = 2 * 1024 * 1024 * 1024;

pub const STREAM_UPLOAD_THRESHOLD: u64 = 16 * 1024 * 1024;

pub const MAX_BATCH_ATTACHMENTS: usize = 90;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub mime: String,
    pub size: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default)]
    pub path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub view_once: bool,
    #[serde(skip)]
    pub state: MediaState,
}

impl Media {
    pub fn is_within_download_limit(&self) -> bool {
        self.size <= ATTACHMENT_DOWNLOAD_LIMIT
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    #[serde(default)]
    pub path: Option<PathBuf>,
    #[serde(skip)]
    pub state: MediaState,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StickerAudio {
    #[serde(default)]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub mime: String,
    #[serde(default)]
    pub seconds: Option<u32>,
    #[serde(default)]
    pub size: u64,
    #[serde(skip)]
    pub state: MediaState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StorageStats {
    pub images: u64,
    pub image_bytes: u64,
    pub videos: u64,
    pub video_bytes: u64,
    pub stickers: u64,
    pub sticker_bytes: u64,
    pub other: u64,
    pub other_bytes: u64,
}

impl StorageStats {
    pub fn add(&mut self, path: &std::path::Path, bytes: u64) {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let (count, total) = match extension.as_str() {
            "jpg" | "jpeg" | "png" | "heic" | "heif" | "bmp" | "tif" | "tiff" => {
                (&mut self.images, &mut self.image_bytes)
            }
            "mp4" | "m4v" | "mov" | "3gp" | "3gpp" | "webm" | "mkv" | "gif" => {
                (&mut self.videos, &mut self.video_bytes)
            }
            "webp" => (&mut self.stickers, &mut self.sticker_bytes),
            _ => (&mut self.other, &mut self.other_bytes),
        };
        *count += 1;
        *total = total.saturating_add(bytes);
    }

    pub fn bytes_total(self) -> u64 {
        self.image_bytes
            .saturating_add(self.video_bytes)
            .saturating_add(self.sticker_bytes)
            .saturating_add(self.other_bytes)
    }

    pub fn files_total(self) -> u64 {
        self.images + self.videos + self.stickers + self.other
    }

    pub fn bar_width(bytes: u64, total: u64, track: f32) -> f32 {
        if total == 0 || track <= 0.0 {
            0.0
        } else {
            track * (bytes as f32 / total as f32)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum MediaState {
    #[default]
    Idle,
    Downloading,
    Failed(String),
}

#[derive(Clone, Debug, Default)]
pub struct UploadGate(std::sync::Arc<std::sync::atomic::AtomicU8>);

impl UploadGate {
    const OPEN: u8 = 0;
    const CANCELLED: u8 = 1;
    const COMMITTED: u8 = 2;

    fn settle(&self, outcome: u8) -> bool {
        use std::sync::atomic::Ordering::{AcqRel, Acquire};
        self.0
            .compare_exchange(Self::OPEN, outcome, AcqRel, Acquire)
            .is_ok()
    }

    pub fn cancel(&self) -> bool {
        self.settle(Self::CANCELLED) || self.is_cancelled()
    }

    pub fn commit(&self) -> bool {
        self.settle(Self::COMMITTED) || !self.is_cancelled()
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire) == Self::CANCELLED
    }
}

#[derive(Clone, Debug)]
pub struct Upload {
    pub id: u64,
    pub gate: UploadGate,
    pub chat: ChatId,
    pub name: String,
    pub percent: u8,
    pub seconds_left: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: usize,
    pub height: usize,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contact {
    pub id: String,
    pub full_name: Option<String>,
    pub first_name: Option<String>,
    pub push_name: Option<String>,
}

impl Contact {
    pub fn display_name(&self) -> Option<&str> {
        self.full_name
            .as_deref()
            .filter(|name| !name.is_empty())
            .or(self.push_name.as_deref().filter(|name| !name.is_empty()))
    }

    pub fn first_name(&self) -> Option<&str> {
        self.full_name.as_deref().filter(|name| !name.is_empty())?;
        self.first_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
    }

    pub fn label(&self) -> Option<String> {
        if let Some(name) = self.full_name.as_deref().filter(|name| !name.is_empty()) {
            return Some(name.to_owned());
        }
        self.push_name
            .as_deref()
            .filter(|name| !name.is_empty())
            .map(|name| format!("~{name}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Chats,
    Calls,
    Settings,
    Wallpaper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallDirection {
    Incoming,
    Outgoing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerTab {
    Emoji,
    Gifs,
    Stickers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidebarDisplayMode {
    #[default]
    Expanded,
    CollapsedIconsOnly,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum StickerShelf {
    #[default]
    Recent,
    Favorites,
    Received,
    Pack(PathBuf),
    Add,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StickerCrop {
    pub x: u32,
    pub y: u32,
    pub side: u32,
}

impl StickerCrop {
    pub fn centered(width: u32, height: u32) -> Self {
        let side = width.min(height).max(1);
        Self {
            x: width.saturating_sub(side) / 2,
            y: height.saturating_sub(side) / 2,
            side,
        }
    }

    pub fn clamped(self, width: u32, height: u32) -> Self {
        let side = self.side.clamp(1, width.min(height).max(1));
        Self {
            x: self.x.min(width.saturating_sub(side)),
            y: self.y.min(height.saturating_sub(side)),
            side,
        }
    }

    pub fn moved(self, dx: i64, dy: i64, width: u32, height: u32) -> Self {
        let shift = |at: u32, by: i64| (i64::from(at) + by).max(0) as u32;
        Self {
            x: shift(self.x, dx),
            y: shift(self.y, dy),
            ..self
        }
        .clamped(width, height)
    }

    pub fn resized(self, side: u32, width: u32, height: u32) -> Self {
        let center = |at: u32| i64::from(at) + i64::from(self.side) / 2;
        let half = i64::from(side) / 2;
        Self {
            x: (center(self.x) - half).max(0) as u32,
            y: (center(self.y) - half).max(0) as u32,
            side,
        }
        .clamped(width, height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropEdge {
    Inside,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl CropEdge {
    fn moves_left(self) -> bool {
        matches!(self, Self::Left | Self::TopLeft | Self::BottomLeft)
    }

    fn moves_right(self) -> bool {
        matches!(self, Self::Right | Self::TopRight | Self::BottomRight)
    }

    fn moves_top(self) -> bool {
        matches!(self, Self::Top | Self::TopLeft | Self::TopRight)
    }

    fn moves_bottom(self) -> bool {
        matches!(self, Self::Bottom | Self::BottomLeft | Self::BottomRight)
    }
}

pub const CROP_MIN_SIDE: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureCrop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PictureCrop {
    pub fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width: width.max(1),
            height: height.max(1),
        }
    }

    pub fn clamped(self, width: u32, height: u32) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let crop_width = self.width.clamp(1, width);
        let crop_height = self.height.clamp(1, height);
        Self {
            x: self.x.min(width - crop_width),
            y: self.y.min(height - crop_height),
            width: crop_width,
            height: crop_height,
        }
    }

    pub fn drag(self, edge: CropEdge, dx: i64, dy: i64, width: u32, height: u32) -> Self {
        let (width, height) = (i64::from(width.max(1)), i64::from(height.max(1)));
        let (mut left, mut top) = (i64::from(self.x), i64::from(self.y));
        let (mut right, mut bottom) = (left + i64::from(self.width), top + i64::from(self.height));
        if edge == CropEdge::Inside {
            return self.moved(dx, dy, width as u32, height as u32);
        }
        if edge.moves_left() {
            left += dx;
        }
        if edge.moves_right() {
            right += dx;
        }
        if edge.moves_top() {
            top += dy;
        }
        if edge.moves_bottom() {
            bottom += dy;
        }
        left = left.clamp(0, width);
        right = right.clamp(0, width);
        top = top.clamp(0, height);
        bottom = bottom.clamp(0, height);
        let least = i64::from(CROP_MIN_SIDE).min(width).min(height);
        if edge.moves_left() {
            left = left.min(right - least).max(0);
        }
        if edge.moves_right() {
            right = right.max(left + least).min(width);
        }
        if edge.moves_top() {
            top = top.min(bottom - least).max(0);
        }
        if edge.moves_bottom() {
            bottom = bottom.max(top + least).min(height);
        }
        Self {
            x: left as u32,
            y: top as u32,
            width: (right - left).max(1) as u32,
            height: (bottom - top).max(1) as u32,
        }
    }

    pub fn moved(self, dx: i64, dy: i64, width: u32, height: u32) -> Self {
        let shift = |at: u32, by: i64| (i64::from(at) + by).max(0) as u32;
        Self {
            x: shift(self.x, dx),
            y: shift(self.y, dy),
            ..self
        }
        .clamped(width, height)
    }

    pub fn turned_clockwise(self, old_height: u32) -> Self {
        Self {
            x: old_height.saturating_sub(self.y + self.height),
            y: self.x,
            width: self.height,
            height: self.width,
        }
    }

    pub fn turned_counter_clockwise(self, old_width: u32) -> Self {
        Self {
            x: self.y,
            y: old_width.saturating_sub(self.x + self.width),
            width: self.height,
            height: self.width,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PictureSource {
    File(PathBuf),
    Pasted(Arc<Vec<u8>>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PictureEdit {
    pub target: crate::model::AttachmentId,
    pub source: PictureSource,
    pub width: u32,
    pub height: u32,
    pub crop: PictureCrop,
    pub turns: u8,
}

impl PictureEdit {
    pub fn new(
        target: crate::model::AttachmentId,
        source: PictureSource,
        width: u32,
        height: u32,
    ) -> Self {
        Self {
            target,
            source,
            width: width.max(1),
            height: height.max(1),
            crop: PictureCrop::full(width, height),
            turns: 0,
        }
    }

    pub fn displayed_size(&self) -> (u32, u32) {
        if self.turns.is_multiple_of(2) {
            (self.width, self.height)
        } else {
            (self.height, self.width)
        }
    }

    pub fn turned(self, clockwise: bool) -> Self {
        let (width, height) = self.displayed_size();
        let crop = if clockwise {
            self.crop.turned_clockwise(height)
        } else {
            self.crop.turned_counter_clockwise(width)
        };
        Self {
            turns: if clockwise {
                (self.turns + 1) % 4
            } else {
                (self.turns + 3) % 4
            },
            crop,
            ..self
        }
    }

    pub fn reset(self) -> Self {
        Self {
            crop: PictureCrop::full(self.width, self.height),
            turns: 0,
            ..self
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PictureOrigin {
    pub source: PictureSource,
    pub width: u32,
    pub height: u32,
    pub crop: PictureCrop,
    pub turns: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StickerSourceKind {
    #[default]
    Static,
    Animated,
    Video,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StickerSourceInspection {
    pub source: PathBuf,
    pub preview: PathBuf,
    pub kind: StickerSourceKind,
    pub width: u32,
    pub height: u32,
    pub transparent: bool,
    pub duration_secs: Option<f32>,
    pub has_audio: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreatedSticker {
    pub path: PathBuf,
    pub animated: bool,
    pub bytes: usize,
    pub audio_path: Option<PathBuf>,
    pub pack_name: String,
    pub added_to_whatsapp: bool,
    pub sent_to_self: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StickerDraft {
    pub source: PathBuf,
    pub preview: PathBuf,
    pub kind: StickerSourceKind,
    pub width: u32,
    pub height: u32,
    pub duration_secs: Option<f32>,
    pub trim_start: f32,
    pub trim_duration: f32,
    pub has_audio: bool,
    pub include_audio: bool,
    pub transparent: bool,
    pub crop: StickerCrop,
    pub keep_transparent: bool,
    pub pack_name: String,
    pub emojis: String,
    pub converting: bool,
    pub error: Option<String>,
    pub live_preview_webp: Option<PathBuf>,
    pub live_preview_audio: Option<PathBuf>,
    pub live_preview_loading: bool,
    pub live_preview_active: bool,
    pub live_preview_params: Option<(StickerCrop, i32, i32, bool)>,
    pub preview_start_tenths: i32,
    pub seeking_frame: bool,
    pub created: Option<CreatedSticker>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StickerPack {
    pub name: String,
    pub dir: PathBuf,
    pub stickers: Vec<PathBuf>,
    pub local: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerFormat {
    Bold,
    Italic,
    Strikethrough,
    Monospace,
}

impl ComposerFormat {
    pub fn marker(self) -> &'static str {
        match self {
            Self::Bold => "*",
            Self::Italic => "_",
            Self::Strikethrough => "~",
            Self::Monospace => "```",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GifError {
    pub message: String,
    pub bad_key: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GifPage {
    pub gifs: Vec<Gif>,
    pub next_offset: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gif {
    pub id: String,
    pub still: Option<PathBuf>,
    pub animated: Option<PathBuf>,
    pub animated_source: Option<(String, String)>,
    pub mp4: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaTab {
    Media,
    Docs,
    Links,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InfoView {
    Overview,
    Media(MediaTab),
    Permissions,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InfoPanel {
    pub chat: ChatId,
    pub view: InfoView,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    Shortcuts,
    About,
    ConfirmUnlink,
    ConfirmRemoveAccount(AccountId),
    ConfirmClearMediaCache(AccountId),
    PairWithPhone,
    NewChat,
    NewContact,
    UnlockLockedChats,
    ConfirmLockChat(ChatId),
    BlockedContacts,
    ConfirmBlock {
        chat: ChatId,
        blocked: bool,
        from_list: bool,
    },
    Labels,
    ConfirmDeleteChat(ChatId),
    ConfirmClearChat(ChatId),
    ExportChat {
        chat: ChatId,
        include_media: bool,
    },
    ConfirmLeaveGroup(ChatId),
    ConfirmDeleteMessage {
        chat: ChatId,
        message: String,
        for_everyone: bool,
    },
    ConfirmRemoveStickerPack {
        name: String,
        dir: PathBuf,
    },
    ConfirmDeleteSelection {
        chat: ChatId,
        messages: Vec<String>,
        for_everyone: bool,
    },
    Forward {
        chat: ChatId,
        messages: Vec<String>,
    },
    CreatePoll(ChatId),
    SendLocation(ChatId),
    PollResults {
        chat: ChatId,
        message: String,
    },
    InteractiveList {
        chat: ChatId,
        message: String,
        button: usize,
    },
    JoinGroup,
    ConfirmStartOver,
    StickerPack,
    StickerMaker,
    MessageInfo {
        chat: ChatId,
        message: String,
    },
    AddGroupMembers(ChatId),
    ConfirmResetInviteLink(ChatId),
    ConfirmRemoveMember {
        chat: ChatId,
        member: ChatId,
    },
    ExtrasStatuses,
    ExtrasBroadcast,
    ExtrasScheduleMessage(ChatId),
    ExtrasConfirmSticker,
    ExtrasConfirmVoice,
    ExtrasConfirmCall {
        chat: ChatId,
        video: bool,
    },
    ExtrasSelectText(String),
    ExtrasChatWallpaper(ChatId),
    ExtrasBrowser,
    ExtrasChatPrivacy(ChatId),
    CallBlocker,
    ExtrasSelectiveCleanup,
    ExtrasDownloads,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recipient {
    pub id: String,
    pub expected: bool,
    pub delivered_at: Option<i64>,
    pub read_at: Option<i64>,
    pub played_at: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MessageReceipts {
    pub chat: ChatId,
    pub message: String,
    pub recipients: Vec<Recipient>,
}

impl MessageReceipts {
    pub fn audience_known(&self) -> bool {
        self.recipients.iter().any(|recipient| recipient.expected)
    }

    pub fn played(&self) -> Vec<&Recipient> {
        self.newest_first(|recipient| recipient.played_at)
    }

    pub fn read(&self) -> Vec<&Recipient> {
        self.newest_first(|recipient| recipient.read_at.filter(|_| recipient.played_at.is_none()))
    }

    pub fn delivered(&self) -> Vec<&Recipient> {
        self.newest_first(|recipient| {
            recipient
                .delivered_at
                .filter(|_| recipient.read_at.is_none() && recipient.played_at.is_none())
        })
    }

    pub fn remaining(&self) -> usize {
        self.recipients
            .iter()
            .filter(|recipient| {
                recipient.expected
                    && recipient.delivered_at.is_none()
                    && recipient.read_at.is_none()
                    && recipient.played_at.is_none()
            })
            .count()
    }

    fn newest_first(&self, at: impl Fn(&Recipient) -> Option<i64>) -> Vec<&Recipient> {
        let mut rows: Vec<_> = self
            .recipients
            .iter()
            .filter_map(|recipient| Some((at(recipient)?, recipient)))
            .collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
        rows.into_iter().map(|(_, recipient)| recipient).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupInvite {
    pub code: String,
    pub state: InviteState,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InviteState {
    Loading,
    Ready(InviteInfo),
    Joining(InviteInfo),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct InviteInfo {
    pub id: ChatId,
    pub subject: String,
    pub description: Option<String>,
    pub members: usize,
    pub approval: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Error,
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub message: String,
    pub kind: ToastKind,
    pub created: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    PageUp,
    PageDown,
    Top,
    Bottom,
}

pub const FORWARD_LIMIT: usize = 5;

pub fn forward_limit(frequently_forwarded: bool) -> usize {
    if frequently_forwarded {
        1
    } else {
        FORWARD_LIMIT
    }
}

pub type AttachmentId = u64;

pub fn is_view_once_photo_file(path: &std::path::Path) -> bool {
    mime_guess2::from_path(path)
        .first_raw()
        .is_some_and(|mime| matches!(mime, "image/jpeg" | "image/png" | "image/webp"))
}

#[cfg(test)]
mod storage_tests {
    use super::StorageStats;

    #[test]
    fn cached_files_are_counted_by_kind() {
        let mut stats = StorageStats::default();
        for (name, bytes) in [
            ("a.jpg", 10),
            ("b.PNG", 5),
            ("c.mp4", 100),
            ("d.webp", 3),
            ("e.pdf", 7),
            ("f", 1),
        ] {
            stats.add(std::path::Path::new(name), bytes);
        }
        assert_eq!((stats.images, stats.image_bytes), (2, 15));
        assert_eq!((stats.videos, stats.video_bytes), (1, 100));
        assert_eq!((stats.stickers, stats.sticker_bytes), (1, 3));
        assert_eq!((stats.other, stats.other_bytes), (2, 8));
        assert_eq!(stats.bytes_total(), 126);
        assert_eq!(stats.files_total(), 6);
    }

    #[test]
    fn a_storage_bar_is_empty_when_there_is_nothing_to_measure() {
        assert_eq!(StorageStats::bar_width(0, 0, 100.0), 0.0);
        assert_eq!(StorageStats::bar_width(50, 0, 100.0), 0.0);
        assert_eq!(StorageStats::bar_width(50, 100, 200.0), 100.0);
    }

    #[test]
    fn forgetting_the_cache_keeps_files_kept_elsewhere() {
        let media = |path: &str| super::Media {
            mime: "image/jpeg".into(),
            size: 1,
            width: None,
            height: None,
            album: None,
            path: Some(path.into()),
            view_once: false,
            state: super::MediaState::Idle,
        };
        let mut cached = super::Content::Image {
            caption: None,
            media: media("/cache/media/a.jpg"),
            motion: None,
        };
        let mut kept = super::Content::Image {
            caption: None,
            media: media("/home/me/Downloads/b.jpg"),
            motion: None,
        };
        for content in [&mut cached, &mut kept] {
            content.forget_files_in(std::path::Path::new("/cache/media"));
        }
        assert_eq!(cached.media().unwrap().path, None);
        assert!(kept.media().unwrap().path.is_some());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn archived_quotes_without_a_source_chat_remain_readable() {
        let old = r#"{"id":"original","sender":"sender@lid","sender_name":null,"summary":"Fixture","mentions":[]}"#;
        let mut quote: super::Quoted = serde_json::from_str(old).unwrap();
        assert_eq!(quote.chat, None);
        quote.chat = Some("fixture@g.us".into());
        let stored = serde_json::to_string(&quote).unwrap();
        assert_eq!(
            serde_json::from_str::<super::Quoted>(&stored).unwrap(),
            quote
        );
    }

    use super::StickerCrop;

    #[test]
    fn a_preview_comes_from_the_line_the_query_matched() {
        let text = super::Content::Text {
            text: "first line\nsecond line with Zebra\nthird".into(),
            preview: None,
        };
        assert_eq!(
            text.text_matching("zebra").as_deref(),
            Some("second line with Zebra"),
            "the matching line, not the first one"
        );
        assert_eq!(
            text.text_matching("First").as_deref(),
            Some("first line"),
            "case does not matter"
        );
        assert_eq!(text.text_matching("nowhere"), None);
        assert_eq!(
            text.text_matching("  "),
            None,
            "an empty query matches nothing"
        );
        let photo = super::Content::Image {
            motion: None,
            caption: Some("a photo of a Zebra".into()),
            media: media(),
        };
        assert_eq!(
            photo.text_matching("zebra").as_deref(),
            Some("a photo of a Zebra")
        );
        let file = super::Content::Document {
            media: media(),
            file_name: "Zebra report.pdf".into(),
            caption: None,
            pages: None,
        };
        assert_eq!(
            file.text_matching("zebra").as_deref(),
            Some("Zebra report.pdf")
        );
    }

    #[test]
    fn channels_take_posts_only_when_not_read_only() {
        let mut channel = super::Chat::new("1@newsletter".into(), "News".into());
        channel.read_only = true;
        assert!(!channel.can_send(), "a follower cannot post");
        channel.read_only = false;
        assert!(channel.can_send(), "an owner or admin can post");
        let list = super::Chat::new("1@broadcast".into(), "List".into());
        assert!(!list.can_send(), "a broadcast list is still not a chat to post in");
    }

    #[test]
    fn a_left_chat_stops_offering_leave_even_without_members() {
        let me = "me@s.whatsapp.net";
        let mut chat = super::Chat::new("1-2@g.us".into(), "Rust".into());
        assert!(chat.can_leave(&[me]));
        chat.left = true;
        assert!(!chat.can_leave(&[me]), "we already left");
        assert!(!chat.can_send(), "and we cannot post in it");
        chat.left = false;
        chat.participants = vec![me.into()];
        assert!(chat.can_leave(&[me]));
    }

    #[test]
    fn group_info_is_editable_when_open_or_by_admins() {
        let mut chat = super::Chat::new("1-2@g.us".into(), "Rust".into());
        assert!(!chat.can_edit_info(), "unknown until the metadata says");
        chat.info_locked = Some(false);
        assert!(chat.can_edit_info(), "an open group lets every member edit");
        chat.info_locked = Some(true);
        assert!(!chat.can_edit_info(), "a locked group is for admins");
        chat.admin = true;
        assert!(chat.can_edit_info(), "which we are");
        chat.left = true;
        assert!(!chat.can_edit_info(), "a group we left is not ours to edit");

        let mut direct = super::Chat::new("1@s.whatsapp.net".into(), "Ada".into());
        direct.info_locked = Some(false);
        direct.admin = true;
        assert!(!direct.can_edit_info(), "only groups have group info");
    }

    #[test]
    fn mentioning_everyone_is_open_to_small_groups_and_admins() {
        let mut chat = super::Chat::new("1-2@g.us".into(), "Rust".into());
        assert!(
            !chat.can_mention_everyone(),
            "an unknown member list offers nothing"
        );
        chat.participants = vec!["1@s.whatsapp.net".into()];
        assert!(chat.can_mention_everyone());
        chat.participants = (0..32).map(|n| format!("{n}@s.whatsapp.net")).collect();
        assert!(
            chat.can_mention_everyone(),
            "32 people still count as small"
        );
        chat.participants.push("32@s.whatsapp.net".into());
        assert!(!chat.can_mention_everyone(), "a larger group is for admins");
        chat.admin = true;
        assert!(chat.can_mention_everyone());
        chat.read_only = true;
        assert!(!chat.can_mention_everyone(), "a chat we cannot post in");
        chat.read_only = false;
        chat.left = true;
        assert!(!chat.can_mention_everyone());

        let mut direct = super::Chat::new("1@s.whatsapp.net".into(), "Ada".into());
        direct.participants = vec!["1@s.whatsapp.net".into()];
        direct.admin = true;
        assert!(!direct.can_mention_everyone());
    }

    #[test]
    fn looks_unread_covers_counts_and_the_empty_dot() {
        let mut chat = Chat::new("1@s.whatsapp.net".into(), "A".into());
        assert!(!chat.looks_unread());
        chat.marked_unread = true;
        assert!(chat.looks_unread());
        chat.marked_unread = false;
        chat.unread = 2;
        assert!(chat.looks_unread());
    }

    #[test]
    fn a_sticker_crop_stays_square_and_inside_the_picture() {
        let crop = StickerCrop::centered(800, 600);
        assert_eq!(
            crop,
            StickerCrop {
                x: 100,
                y: 0,
                side: 600
            }
        );
        assert_eq!(
            crop.moved(-500, 40, 800, 600),
            StickerCrop {
                x: 0,
                y: 0,
                side: 600
            }
        );
        let small = crop.resized(200, 800, 600);
        assert_eq!(
            small,
            StickerCrop {
                x: 300,
                y: 200,
                side: 200
            }
        );
        assert_eq!(
            small.moved(1000, 1000, 800, 600),
            StickerCrop {
                x: 600,
                y: 400,
                side: 200
            }
        );
        assert_eq!(small.resized(5000, 800, 600).side, 600);
        assert_eq!(StickerCrop::centered(0, 0).side, 1);
    }

    use super::{CropEdge, PictureCrop, PictureEdit, PictureSource};

    #[test]
    fn a_crop_keeps_its_size_and_stays_inside_the_picture() {
        let full = PictureCrop::full(800, 600);
        assert_eq!((full.x, full.y, full.width, full.height), (0, 0, 800, 600));
        let huge = PictureCrop {
            x: 900,
            y: 900,
            width: 4000,
            height: 4000,
        };
        assert_eq!(huge.clamped(800, 600), PictureCrop::full(800, 600));
        let off = PictureCrop {
            x: 700,
            y: 500,
            width: 400,
            height: 300,
        };
        assert_eq!(
            off.clamped(800, 600),
            PictureCrop {
                x: 400,
                y: 300,
                width: 400,
                height: 300
            }
        );
    }

    #[test]
    fn dragging_an_edge_moves_that_side_only() {
        let full = PictureCrop::full(800, 600);
        assert_eq!(
            full.drag(CropEdge::Left, 100, 0, 800, 600),
            PictureCrop {
                x: 100,
                y: 0,
                width: 700,
                height: 600
            }
        );
        assert_eq!(
            full.drag(CropEdge::TopLeft, 100, 50, 800, 600),
            PictureCrop {
                x: 100,
                y: 50,
                width: 700,
                height: 550
            }
        );
        assert_eq!(full.drag(CropEdge::Left, -100, 0, 800, 600), full);
        assert_eq!(
            full.drag(CropEdge::Left, 1000, 0, 800, 600),
            PictureCrop {
                x: 800 - CROP_MIN_SIDE,
                y: 0,
                width: CROP_MIN_SIDE,
                height: 600
            }
        );
        assert_eq!(
            full.drag(CropEdge::BottomRight, -1000, -1000, 800, 600),
            PictureCrop {
                x: 0,
                y: 0,
                width: CROP_MIN_SIDE,
                height: CROP_MIN_SIDE
            }
        );
    }

    #[test]
    fn dragging_inside_moves_the_region_without_resizing_it() {
        let crop = PictureCrop {
            x: 100,
            y: 100,
            width: 200,
            height: 200,
        };
        assert_eq!(
            crop.drag(CropEdge::Inside, 50, 25, 800, 600),
            PictureCrop {
                x: 150,
                y: 125,
                width: 200,
                height: 200
            }
        );
        assert_eq!(
            crop.drag(CropEdge::Inside, 1000, 1000, 800, 600),
            PictureCrop {
                x: 600,
                y: 400,
                width: 200,
                height: 200
            }
        );
        assert_eq!(
            PictureCrop::full(800, 600).drag(CropEdge::Inside, 40, 40, 800, 600),
            PictureCrop::full(800, 600)
        );
    }

    #[test]
    fn turning_carries_the_selection_round_with_the_picture() {
        let crop = PictureCrop {
            x: 10,
            y: 5,
            width: 20,
            height: 10,
        };
        let clockwise = crop.turned_clockwise(50);
        assert_eq!(
            clockwise,
            PictureCrop {
                x: 35,
                y: 10,
                width: 10,
                height: 20
            }
        );
        assert!(clockwise.x + clockwise.width <= 50);
        assert!(clockwise.y + clockwise.height <= 100);
        let counter = crop.turned_counter_clockwise(100);
        assert_eq!(
            counter,
            PictureCrop {
                x: 5,
                y: 70,
                width: 10,
                height: 20
            }
        );
        assert!(counter.x + counter.width <= 50);
        assert!(counter.y + counter.height <= 100);
        assert_eq!(clockwise.turned_counter_clockwise(50), crop);
    }

    #[test]
    fn an_edit_turns_the_picture_underneath_the_crop() {
        let edit = PictureEdit::new(0, PictureSource::File(PathBuf::from("photo.jpg")), 800, 600);
        assert_eq!(edit.displayed_size(), (800, 600));
        let turned = edit.clone().turned(true);
        assert_eq!(turned.turns, 1);
        assert_eq!(turned.displayed_size(), (600, 800));
        assert_eq!(turned.crop, PictureCrop::full(600, 800));
        let round = turned.clone().turned(true).turned(true).turned(true);
        assert_eq!(round.turns, 0);
        assert_eq!(round.displayed_size(), (800, 600));
        assert_eq!(round.crop, PictureCrop::full(800, 600));
        let left = edit.clone().turned(false);
        assert_eq!(left.turns, 3);
        assert_eq!(left.displayed_size(), (600, 800));
    }

    #[test]
    fn resetting_puts_the_picture_back_the_way_it_started() {
        let edit = PictureEdit::new(0, PictureSource::File(PathBuf::from("photo.jpg")), 800, 600)
            .turned(true)
            .reset();
        assert_eq!(edit.turns, 0, "the turn goes back too");
        assert_eq!(edit.displayed_size(), (800, 600));
        assert_eq!(edit.crop, PictureCrop::full(800, 600));
    }

    use super::*;

    #[test]
    fn list_filters_survive_their_stored_form() {
        for chip in ChatFilter::EVERY {
            let key = ListFilter::key(chip, None);
            let read = key.as_deref().and_then(ListFilter::parse);
            match chip {
                ChatFilter::All => assert_eq!(read, None),
                _ => assert_eq!(read, Some(ListFilter::Chip(chip))),
            }
        }
        let key = ListFilter::key(ChatFilter::All, Some("label-7")).unwrap();
        assert_eq!(
            ListFilter::parse(&key),
            Some(ListFilter::Label("label-7".into()))
        );
        assert_eq!(ListFilter::parse("something-newer"), None);
        assert_eq!(ListFilter::parse("label:"), None);
    }

    #[test]
    fn call_filters_survive_their_stored_form() {
        for chip in CallFilter::EVERY {
            assert_eq!(CallFilter::parse(chip.key().as_deref()), chip);
        }
        assert_eq!(CallFilter::All.key(), None);
        assert_eq!(CallFilter::parse(Some("something-newer")), CallFilter::All);
    }

    #[test]
    fn message_receipts_sort_each_recipient_into_one_list() {
        let recipient = |id: &str, expected, delivered, read, played| Recipient {
            id: id.into(),
            expected,
            delivered_at: delivered,
            read_at: read,
            played_at: played,
        };
        let receipts = MessageReceipts {
            chat: "g@g.us".into(),
            message: "m".into(),
            recipients: vec![
                recipient("a", true, Some(10), Some(20), None),
                recipient("b", true, Some(11), Some(30), None),
                recipient("c", true, Some(12), None, None),
                recipient("d", true, None, None, None),
                recipient("e", true, Some(13), Some(14), Some(15)),
                recipient("f", false, Some(16), None, None),
            ],
        };
        let ids = |rows: Vec<&Recipient>| rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();
        assert!(receipts.audience_known());
        assert_eq!(ids(receipts.played()), ["e"]);
        assert_eq!(ids(receipts.read()), ["b", "a"]);
        assert_eq!(ids(receipts.delivered()), ["f", "c"]);
        assert_eq!(receipts.remaining(), 1);
        let unknown = MessageReceipts {
            recipients: vec![recipient("a", false, Some(1), None, None)],
            ..Default::default()
        };
        assert!(!unknown.audience_known());
        assert_eq!(unknown.remaining(), 0);
    }

    #[test]
    fn rederived_interactive_content_keeps_every_downloaded_image() {
        let image = |path: Option<&str>| Media {
            mime: "image/jpeg".into(),
            size: 1,
            width: None,
            height: None,
            album: None,
            path: path.map(PathBuf::from),
            view_once: false,
            state: MediaState::Idle,
        };
        let content = |main: Option<&str>, cards: [Option<&str>; 2]| Content::Interactive {
            text: String::new(),
            card: Some(Box::new(InteractiveCard {
                image: Some(image(main)),
                carousel: cards
                    .map(|path| InteractiveCard {
                        image: Some(image(path)),
                        ..Default::default()
                    })
                    .into(),
                ..Default::default()
            })),
        };
        let old = content(Some("/main.jpg"), [None, Some("/second.jpg")]);
        let mut new = content(None, [None, None]);
        new.keep_local_paths(&old);
        assert_eq!(new, old);
    }

    #[test]
    fn polls_validate_trimmed_questions_and_distinct_bounded_answers() {
        let mut draft = PollDraft {
            question: " Lunch? ".into(),
            options: vec![" Pizza ".into(), "Pasta".into()],
            multiple: false,
        };
        let valid = draft.validated().unwrap();
        assert_eq!(valid.question, "Lunch?");
        assert_eq!(valid.options, ["Pizza", "Pasta"]);
        assert_eq!(valid.selectable(), 1);
        draft.options[1] = "Pizza".into();
        assert!(draft.validated().is_err());
        draft.options[1].clear();
        assert!(draft.validated().is_err());
        draft.options = (0..13).map(|i| format!("Answer {i}")).collect();
        assert!(draft.validated().is_err());
        draft.options.pop();
        draft.multiple = true;
        assert_eq!(draft.validated().unwrap().selectable(), 12);
        draft.question = "🍕".repeat(256);
        assert!(draft.validated().is_err());
    }

    fn media() -> Media {
        Media {
            mime: "image/jpeg".into(),
            size: 1,
            width: None,
            height: None,
            album: None,
            path: None,
            view_once: false,
            state: MediaState::Idle,
        }
    }

    #[test]
    fn the_album_holds_photos_and_playable_clips() {
        use super::{Content, GalleryKind};
        let picture = Content::Image {
            caption: None,
            media: media(),
            motion: None,
        };
        assert_eq!(picture.gallery_kind(), Some(GalleryKind::Photo));
        let clip = |gif: bool| Content::Video {
            caption: None,
            media: media(),
            seconds: None,
            gif,
            note: false,
        };
        assert_eq!(clip(false).gallery_kind(), Some(GalleryKind::Video));
        assert_eq!(clip(true).gallery_kind(), None, "a GIF plays inline");
        let file = Content::Document {
            media: media(),
            file_name: "holiday.jpg".into(),
            caption: None,
            pages: None,
        };
        assert_eq!(file.gallery_kind(), None);
    }

    #[test]
    fn attachment_download_limit_includes_the_boundary() {
        let mut item = media();
        item.size = ATTACHMENT_DOWNLOAD_LIMIT;
        assert!(item.is_within_download_limit());
        item.size += 1;
        assert!(!item.is_within_download_limit());
    }

    #[test]
    fn kinds_come_from_the_server_part() {
        assert_eq!(ChatKind::from_id("1@s.whatsapp.net"), ChatKind::Direct);
        assert_eq!(ChatKind::from_id("1@lid"), ChatKind::Direct);
        assert_eq!(ChatKind::from_id("1-2@g.us"), ChatKind::Group);
        assert_eq!(ChatKind::from_id("1@newsletter"), ChatKind::Broadcast);
    }

    #[test]
    fn a_group_can_be_left_until_we_are_no_longer_a_member() {
        let me = "me@s.whatsapp.net";
        let mut chat = Chat::new("1-2@g.us".into(), "Rust".into());
        assert!(
            chat.can_leave(&[me]),
            "unknown membership still offers leave"
        );
        chat.participants = vec![me.into(), "other@s.whatsapp.net".into()];
        assert!(chat.can_leave(&[me]));
        chat.participants.retain(|id| id != me);
        assert!(!chat.can_leave(&[me]));
        chat.participants.push("98765@lid".into());
        assert!(chat.can_leave(&[me, "98765@lid"]));
        assert!(!chat.can_leave(&[me]));
        assert!(!Chat::new("1@s.whatsapp.net".into(), "Ada".into()).can_leave(&[me]));
        assert!(!Chat::new("1@broadcast".into(), "List".into()).can_leave(&[me]));
    }

    #[test]
    fn a_channel_can_be_left_until_it_is_read_only() {
        let me = "me@s.whatsapp.net";
        let mut chat = Chat::new("1@newsletter".into(), "News".into());
        assert!(chat.is_channel());
        assert!(chat.can_leave(&[me]));
        chat.read_only = true;
        assert!(!chat.can_leave(&[me]));
    }

    #[test]
    fn a_broadcast_list_is_not_a_channel() {
        assert!(!Chat::new("1@broadcast".into(), "List".into()).is_channel());
        assert!(Chat::new("1@newsletter".into(), "News".into()).is_channel());
    }

    #[test]
    fn summaries_read_like_whatsapp() {
        assert_eq!(Content::text("hi\nthere").summary(), "hi");
        assert_eq!(
            Content::Image {
                motion: None,
                caption: Some("look".into()),
                media: media()
            }
            .summary(),
            "Photo: look"
        );
        assert_eq!(
            Content::Image {
                motion: None,
                caption: None,
                media: media()
            }
            .summary(),
            "Photo"
        );
        assert_eq!(
            Content::Audio {
                media: media(),
                seconds: Some(65),
                voice_note: true,
                waveform: Vec::new()
            }
            .summary(),
            "Voice message (1:05)"
        );
    }

    #[test]
    fn full_summaries_keep_every_line_behind_the_summary_label() {
        assert_eq!(Content::text("hi\nthere").full_summary(), "hi\nthere");
        assert_eq!(
            Content::Image {
                motion: None,
                caption: Some("look\nat this".into()),
                media: media()
            }
            .full_summary(),
            "Photo: look\nat this"
        );
        let voice = Content::Audio {
            media: media(),
            seconds: Some(65),
            voice_note: true,
            waveform: Vec::new(),
        };
        assert_eq!(voice.full_summary(), voice.summary());
    }

    #[test]
    fn phones_only_come_from_phone_ids() {
        assert_eq!(
            phone_of("393331234567@s.whatsapp.net"),
            Some("393331234567")
        );
        assert_eq!(phone_of("12345@lid"), None);
        assert_eq!(phone_of("1-2@g.us"), None);
    }

    #[test]
    fn labels_mark_names_people_chose_themselves() {
        let saved = Contact {
            id: "1".into(),
            full_name: Some("Ada".into()),
            first_name: None,
            push_name: Some("ada l".into()),
        };
        assert_eq!(saved.label().as_deref(), Some("Ada"));
        let stranger = Contact {
            id: "2".into(),
            full_name: None,
            first_name: None,
            push_name: Some("Bob".into()),
        };
        assert_eq!(stranger.label().as_deref(), Some("~Bob"));
        assert_eq!(Contact::default().label(), None);
    }

    #[test]
    fn old_text_content_still_parses() {
        let old: Content = serde_json::from_str(r#"{"kind":"text","text":"hi"}"#).expect("parses");
        assert_eq!(old, Content::text("hi"));
    }

    #[test]
    fn content_survives_json() {
        let content = Content::Document {
            media: media(),
            file_name: "a.pdf".into(),
            caption: None,
            pages: Some(3),
        };
        let json = serde_json::to_string(&content).expect("serializes");
        let back: Content = serde_json::from_str(&json).expect("parses");
        assert_eq!(back, content);
    }

    #[test]
    fn live_location_content_survives_json() {
        let content = Content::LiveLocation {
            latitude: 51.5,
            longitude: -0.12,
            accuracy_m: Some(10),
            speed_mps: Some(1.1),
            heading_deg: Some(45),
            sequence: 7,
            ended: true,
            updated: 1_700_000_000,
            newer_on_phone: true,
        };
        let json = serde_json::to_string(&content).expect("serializes");
        let back: Content = serde_json::from_str(&json).expect("parses");
        assert_eq!(back, content);
        let sparse: Content =
            serde_json::from_str(r#"{"kind":"livelocation","latitude":1.0,"longitude":2.0}"#)
                .expect("parses sparse");
        assert_eq!(
            sparse,
            Content::LiveLocation {
                latitude: 1.0,
                longitude: 2.0,
                accuracy_m: None,
                speed_mps: None,
                heading_deg: None,
                sequence: 0,
                ended: false,
                updated: 0,
                newer_on_phone: false,
            }
        );
    }

    #[test]
    fn live_location_is_over_when_ended_or_older_than_the_longest_share() {
        let live = |ended| Content::LiveLocation {
            latitude: 0.0,
            longitude: 0.0,
            accuracy_m: None,
            speed_mps: None,
            heading_deg: None,
            sequence: 1,
            ended,
            updated: 0,
            newer_on_phone: false,
        };
        assert!(!live(false).live_location_over(1_000, 1_000 + LIVE_LOCATION_LIMIT));
        assert!(live(false).live_location_over(1_000, 1_001 + LIVE_LOCATION_LIMIT));
        assert!(live(true).live_location_over(1_000, 1_000));
        assert!(!Content::text("hi").live_location_over(0, i64::MAX));
    }

    fn row(id: &str, timestamp: i64, content: Content) -> Message {
        Message {
            id: id.into(),
            chat: "1@s.whatsapp.net".into(),
            sender: "1@s.whatsapp.net".into(),
            sender_name: None,
            from_me: false,
            timestamp,
            content,
            status: Delivery::None,
            delivered_at: None,
            read_at: None,
            quoted: None,
            reactions: Vec::new(),
            history_order: None,
            edited: false,
            mentions: Vec::new(),
            forwarded: false,
            forwarded_many: false,
            thumbnail: None,
        }
    }

    #[test]
    fn chat_media_files_pictures_documents_and_links_newest_first() {
        let video = |seconds| Content::Video {
            caption: None,
            media: media(),
            seconds,
            gif: false,
            note: false,
        };
        let document = |name: &str| Content::Document {
            media: media(),
            file_name: name.into(),
            caption: None,
            pages: None,
        };
        let rows = vec![
            row(
                "old-photo",
                10,
                Content::Image {
                    motion: None,
                    caption: None,
                    media: media(),
                },
            ),
            row(
                "sticker",
                11,
                Content::Sticker {
                    media: media(),
                    animated: false,
                    audio: None,
                },
            ),
            row(
                "voice",
                12,
                Content::Audio {
                    media: media(),
                    seconds: None,
                    voice_note: true,
                    waveform: Vec::new(),
                },
            ),
            row("deleted", 13, Content::Revoked),
            row(
                "view-once",
                14,
                Content::PhoneOnly {
                    view_once: true,
                    live_location: false,
                    once: None,
                },
            ),
            row("plain", 15, Content::text("no link here")),
            row("notes", 16, document("Notes.pdf")),
            row(
                "bare",
                17,
                Content::text("read engine.rocks and https://a.b/c"),
            ),
            row("clip", 18, video(Some(5))),
            row(
                "preview",
                19,
                Content::Text {
                    text: "see example.rocks".into(),
                    preview: Some(LinkPreview {
                        url: "https://example.rocks/".into(),
                        title: Some("Example".into()),
                        description: None,
                    }),
                },
            ),
            row(
                "new-photo",
                20,
                Content::Image {
                    motion: None,
                    caption: None,
                    media: media(),
                },
            ),
        ];
        let listed = ChatMedia::collect("1@s.whatsapp.net".into(), rows, 10);
        let ids = |rows: &[Message]| rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&listed.media), ["new-photo", "clip", "old-photo"]);
        assert_eq!(ids(&listed.docs), ["notes"]);
        assert_eq!(
            listed
                .links
                .iter()
                .map(|link| (
                    link.message.as_str(),
                    link.url.as_str(),
                    link.title.as_deref()
                ))
                .collect::<Vec<_>>(),
            [
                ("preview", "https://example.rocks/", Some("Example")),
                ("bare", "https://engine.rocks/", None),
                ("bare", "https://a.b/c", None),
            ]
        );
        assert!(!listed.media_truncated && !listed.docs_truncated && !listed.links_truncated);
        let rows = (0..4)
            .map(|index| {
                row(
                    &format!("photo-{index}"),
                    index,
                    Content::Image {
                        motion: None,
                        caption: None,
                        media: media(),
                    },
                )
            })
            .collect();
        let cut = ChatMedia::collect("1@s.whatsapp.net".into(), rows, 3);
        assert_eq!(ids(&cut.media), ["photo-3", "photo-2", "photo-1"]);
        assert!(cut.media_truncated, "the pictures were cut");
        assert!(
            !cut.docs_truncated && !cut.links_truncated,
            "the others were not"
        );
    }

    #[test]
    fn links_are_capped_per_address_and_each_list_reports_its_own_cut() {
        let rows = (0..300)
            .map(|index| {
                row(
                    &format!("linked-{index}"),
                    index,
                    Content::text(format!("https://a.b/{index} and https://c.d/{index}")),
                )
            })
            .collect();
        let listed = ChatMedia::collect("1@s.whatsapp.net".into(), rows, MEDIA_LIST_LIMIT);
        assert_eq!(listed.links.len(), MEDIA_LIST_LIMIT, "cut to what is shown");
        assert!(listed.links_truncated, "600 addresses do not fit");
        assert!(!listed.media_truncated && !listed.docs_truncated);
    }

    #[test]
    fn view_once_media_json_compat_summaries_and_path_retention() {
        let legacy_json = r#"{"kind":"image","caption":null,"media":{"mime":"image/jpeg","size":42,"width":10,"height":20,"path":null}}"#;
        let legacy: Content = serde_json::from_str(legacy_json).unwrap();
        assert!(!legacy.is_view_once_media());
        let reencoded = serde_json::to_string(&legacy).unwrap();
        assert!(
            !reencoded.contains("view_once"),
            "non-view-once media must omit view_once in JSON"
        );

        let mut vo_media = media();
        vo_media.view_once = true;
        vo_media.path = Some(PathBuf::from("/cache/once.jpg"));
        let vo_photo = Content::Image {
            caption: Some("Secret".into()),
            media: vo_media.clone(),
            motion: None,
        };
        assert!(vo_photo.is_view_once_media());
        assert_eq!(vo_photo.summary(), "View once photo: Secret");
        assert_eq!(vo_photo.full_summary(), "View once photo: Secret");

        let roundtrip: Content =
            serde_json::from_str(&serde_json::to_string(&vo_photo).unwrap()).unwrap();
        assert_eq!(roundtrip, vo_photo);
        assert!(roundtrip.is_view_once_media());

        let mut edited = Content::Image {
            caption: Some("Updated".into()),
            media: media(),
            motion: None,
        };
        edited.keep_local_paths(&vo_photo);
        assert!(edited.is_view_once_media());
        assert_eq!(
            edited.media().unwrap().path.as_deref(),
            Some(std::path::Path::new("/cache/once.jpg"))
        );

        let mut merged = Content::Image {
            caption: None,
            media: media(),
            motion: None,
        };
        merged.fill_local_paths(&vo_photo);
        assert!(merged.is_view_once_media());
        assert_eq!(
            merged.media().unwrap().path.as_deref(),
            Some(std::path::Path::new("/cache/once.jpg"))
        );

        let vo_video = Content::Video {
            caption: None,
            media: vo_media.clone(),
            seconds: Some(5),
            gif: false,
            note: false,
        };
        assert_eq!(vo_video.summary(), "View once video");
        let vo_voice = Content::Audio {
            media: vo_media.clone(),
            seconds: Some(12),
            voice_note: true,
            waveform: Vec::new(),
        };
        assert_eq!(vo_voice.summary(), "View once voice message (0:12)");
        let vo_audio = Content::Audio {
            media: vo_media,
            seconds: None,
            voice_note: false,
            waveform: Vec::new(),
        };
        assert_eq!(vo_audio.summary(), "View once audio");

        let items = MediaItem::of_content("m1", 100, &vo_photo, None, |_| true);
        assert_eq!(items.len(), 1);
        assert!(items[0].view_once);
    }
}

#[derive(Clone, Debug, Default)]
pub struct Community {
    pub id: ChatId,
    pub name: String,
    pub groups: Vec<CommunityGroup>,
}

#[derive(Clone, Debug, Default)]
pub struct CommunityGroup {
    pub id: ChatId,
    pub name: String,
    pub members: Option<u32>,
    pub announcements: bool,
    pub general: bool,
    pub joined: bool,
}
