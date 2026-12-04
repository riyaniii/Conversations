use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{ChatId, GroupJoinRequest, Message};
use crate::settings::WallpaperColor;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BroadcastList {
    pub name: String,
    pub chats: Vec<ChatId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickReply {
    pub shortcut: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledMessage {
    pub id: u64,
    pub chat: ChatId,
    pub chat_label: String,
    pub text: String,
    pub send_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoReplyRule {
    pub id: u64,
    pub enabled: bool,
    pub keyword: String,
    pub reply: String,
    pub start_hour: u8,
    pub end_hour: u8,
    pub allow_groups: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageReminder {
    pub id: u64,
    pub chat: ChatId,
    pub chat_label: String,
    pub message_id: String,
    pub preview: String,
    pub remind_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatWallpaper {
    #[serde(default)]
    pub color: Option<WallpaperColor>,
    #[serde(default)]
    pub image: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusKind {
    Text,
    Image,
    Video,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusEntry {
    pub id: String,
    pub sender: String,
    pub sender_name: Option<String>,
    pub timestamp: i64,
    pub kind: StatusKind,
    pub text: Option<String>,
    pub media_path: Option<PathBuf>,
    pub mime: Option<String>,
    #[serde(default)]
    pub deleted_by_sender: bool,
    #[serde(default)]
    pub viewed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewOncePairingProfile {
    #[default]
    AndroidBaileys,
    AndroidWeb,
    Ios,
    Business,
}

impl ViewOncePairingProfile {
    pub const ALL: [Self; 4] = [
        Self::AndroidBaileys,
        Self::AndroidWeb,
        Self::Ios,
        Self::Business,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::AndroidBaileys => "Android (Baileys)",
            Self::AndroidWeb => "Android (Chrome)",
            Self::Ios => "iOS (iPhone)",
            Self::Business => "WhatsApp Business",
        }
    }

    pub const fn log_name(self) -> &'static str {
        match self {
            Self::AndroidBaileys => "android_baileys",
            Self::AndroidWeb => "android_web",
            Self::Ios => "ios",
            Self::Business => "business",
        }
    }

    pub const fn hint(self) -> &'static str {
        match self {
            Self::AndroidBaileys => {
                "Android 13 Baileys profile (Platform::ANDROID without web_info, passive_login=true, QR type 9). Recommended for personal WhatsApp."
            }
            Self::AndroidWeb => {
                "Android + Chrome hybrid profile (Platform::ANDROID with web_info, passive_login=true, QR type 1). Alternative for personal WhatsApp."
            }
            Self::Ios => {
                "iOS + Chrome hybrid profile (Platform::IOS with web_info, passive_login=true, QR type 1). Alternative for personal accounts on iPhone."
            }
            Self::Business => {
                "WhatsApp Business profile (Platform::SMB_ANDROID with web_info, QR type 1). Use when your primary phone runs WhatsApp Business."
            }
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_max_inline_video_mb() -> u32 {
    64
}

fn default_max_batch_attachments() -> usize {
    crate::model::MAX_BATCH_ATTACHMENTS
}

fn default_max_auto_mb() -> u32 {
    64
}

fn default_max_concurrent() -> u8 {
    3
}

fn default_status_video_segment_secs() -> u32 {
    30
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoSendMode {
    #[default]
    AutoSmart,
    CompressToFit,
    SendLargeAsDocument,
}

impl VideoSendMode {
    pub const ALL: [Self; 3] = [
        Self::AutoSmart,
        Self::CompressToFit,
        Self::SendLargeAsDocument,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::AutoSmart => "Smart (compress or send as document)",
            Self::CompressToFit => "Always compress to fit inline",
            Self::SendLargeAsDocument => "Send large videos as document",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatMediaVisibility {
    pub hide_in_chat: bool,
    pub skip_external_save: bool,
    pub skip_media_export: bool,
}

impl ChatMediaVisibility {
    pub const fn is_default(self) -> bool {
        !self.hide_in_chat && !self.skip_external_save && !self.skip_media_export
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadMediaKind {
    Photo,
    Audio,
    Video,
    Document,
    Sticker,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatDownloadPolicy {
    #[default]
    Inherit,
    AlwaysAuto,
    ManualOnly,
    WifiLight,
}

impl ChatDownloadPolicy {
    pub const ALL: [Self; 4] = [
        Self::Inherit,
        Self::AlwaysAuto,
        Self::ManualOnly,
        Self::WifiLight,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Inherit => "Follow global rules",
            Self::AlwaysAuto => "Always auto-download",
            Self::ManualOnly => "Manual only",
            Self::WifiLight => "Light (photos & audio only)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadRules {
    #[serde(default = "default_true")]
    pub auto_photos: bool,
    #[serde(default = "default_true")]
    pub auto_audio: bool,
    pub auto_videos: bool,
    pub auto_documents: bool,
    #[serde(default = "default_true")]
    pub auto_stickers: bool,
    #[serde(default = "default_max_auto_mb")]
    pub max_auto_mb: u32,
    #[serde(default = "default_max_concurrent")]
    pub max_concurrent: u8,
    pub paused: bool,
    pub chat_overrides: BTreeMap<ChatId, ChatDownloadPolicy>,
}

impl Default for DownloadRules {
    fn default() -> Self {
        Self {
            auto_photos: true,
            auto_audio: true,
            auto_videos: false,
            auto_documents: false,
            auto_stickers: true,
            max_auto_mb: 64,
            max_concurrent: 3,
            paused: false,
            chat_overrides: BTreeMap::new(),
        }
    }
}

impl DownloadRules {
    pub fn max_auto_bytes(&self) -> u64 {
        u64::from(self.max_auto_mb.clamp(1, 512)) * 1024 * 1024
    }

    pub fn effective_max_concurrent(&self) -> usize {
        usize::from(self.max_concurrent.clamp(1, 8))
    }

    pub fn policy_for(&self, chat: &str) -> ChatDownloadPolicy {
        self.chat_overrides
            .get(chat)
            .copied()
            .unwrap_or(ChatDownloadPolicy::Inherit)
    }

    pub fn allows_auto(
        &self,
        global_auto: bool,
        chat: &str,
        kind: DownloadMediaKind,
        size: u64,
    ) -> bool {
        if self.paused {
            return false;
        }
        if size > self.max_auto_bytes() {
            return false;
        }
        match self.policy_for(chat) {
            ChatDownloadPolicy::ManualOnly => false,
            ChatDownloadPolicy::AlwaysAuto => true,
            ChatDownloadPolicy::WifiLight => matches!(
                kind,
                DownloadMediaKind::Photo | DownloadMediaKind::Audio | DownloadMediaKind::Sticker
            ),
            ChatDownloadPolicy::Inherit => {
                if matches!(kind, DownloadMediaKind::Sticker) {
                    return self.auto_stickers;
                }
                if !global_auto {
                    return false;
                }
                match kind {
                    DownloadMediaKind::Photo => self.auto_photos,
                    DownloadMediaKind::Audio => self.auto_audio,
                    DownloadMediaKind::Video => self.auto_videos,
                    DownloadMediaKind::Document => self.auto_documents,
                    DownloadMediaKind::Sticker => self.auto_stickers,
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadItemSnapshot {
    pub chat: ChatId,
    pub message: String,
    pub card: Option<usize>,
    pub name: String,
    pub size: u64,
    pub percent: u8,
    pub manual: bool,
    pub queued: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatPrivacyOverride {
    pub hide_blue_ticks: bool,
    pub hide_second_tick: bool,
    pub hide_typing_recording: bool,
    pub hide_status_view: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_view_once: Option<bool>,
    pub ghost_mode: bool,
}

impl ChatPrivacyOverride {
    pub const fn is_default(self) -> bool {
        !self.hide_blue_ticks
            && !self.hide_second_tick
            && !self.hide_typing_recording
            && !self.hide_status_view
            && self.hide_view_once.is_none()
            && !self.ghost_mode
    }

    pub const fn merge(self, other: Self) -> Self {
        Self {
            hide_blue_ticks: self.hide_blue_ticks || other.hide_blue_ticks,
            hide_second_tick: self.hide_second_tick || other.hide_second_tick,
            hide_typing_recording: self.hide_typing_recording || other.hide_typing_recording,
            hide_status_view: self.hide_status_view || other.hide_status_view,
            hide_view_once: match (self.hide_view_once, other.hide_view_once) {
                (Some(a), Some(b)) => Some(a || b),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            },
            ghost_mode: self.ghost_mode || other.ghost_mode,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallBlockAction {
    #[default]
    Reject,
    Silence,
}

impl CallBlockAction {
    pub const ALL: [Self; 2] = [Self::Reject, Self::Silence];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Reject => "Reject call",
            Self::Silence => "Silence (ignore)",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupMemberFilter {
    #[default]
    All,
    Admins,
    Members,
}

pub const GHOST_SAVED_PRIVACY_META_KEY: &str = "ghost_saved_privacy";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GhostSavedPrivacy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub online: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_receipts: Option<String>,
}

fn ghost_privacy_value_to_wire(
    category: &whatsapp_rust::wacore::iq::privacy::PrivacyCategory,
    value: &whatsapp_rust::wacore::iq::privacy::PrivacyValue,
) -> Option<String> {
    use whatsapp_rust::wacore::iq::privacy::{PrivacyCategory, PrivacyValue};
    match (category, value) {
        (PrivacyCategory::Last, PrivacyValue::All) => Some("all".into()),
        (PrivacyCategory::Last, PrivacyValue::Contacts) => Some("contacts".into()),
        (PrivacyCategory::Last, PrivacyValue::None) => Some("none".into()),
        (PrivacyCategory::Last, PrivacyValue::ContactBlacklist) => None,
        (PrivacyCategory::Online, PrivacyValue::All) => Some("all".into()),
        (PrivacyCategory::Online, PrivacyValue::MatchLastSeen) => Some("match_last_seen".into()),
        (PrivacyCategory::ReadReceipts, PrivacyValue::All) => Some("all".into()),
        (PrivacyCategory::ReadReceipts, PrivacyValue::None) => Some("none".into()),
        _ => None,
    }
}

fn ghost_privacy_value_from_wire(
    category: &whatsapp_rust::wacore::iq::privacy::PrivacyCategory,
    raw: &str,
) -> Option<whatsapp_rust::wacore::iq::privacy::PrivacyValue> {
    use whatsapp_rust::wacore::iq::privacy::{PrivacyCategory, PrivacyValue};
    match (category, raw) {
        (PrivacyCategory::Last, "all") => Some(PrivacyValue::All),
        (PrivacyCategory::Last, "contacts") => Some(PrivacyValue::Contacts),
        (PrivacyCategory::Last, "none") => Some(PrivacyValue::None),
        (PrivacyCategory::Online, "all") => Some(PrivacyValue::All),
        (PrivacyCategory::Online, "match_last_seen") => Some(PrivacyValue::MatchLastSeen),
        (PrivacyCategory::ReadReceipts, "all") => Some(PrivacyValue::All),
        (PrivacyCategory::ReadReceipts, "none") => Some(PrivacyValue::None),
        _ => None,
    }
}

impl GhostSavedPrivacy {
    pub fn from_response(
        response: &whatsapp_rust::wacore::iq::privacy::PrivacySettingsResponse,
    ) -> Self {
        use whatsapp_rust::wacore::iq::privacy::PrivacyCategory;
        Self {
            last: response
                .get_value(&PrivacyCategory::Last)
                .and_then(|v| ghost_privacy_value_to_wire(&PrivacyCategory::Last, v)),
            online: response
                .get_value(&PrivacyCategory::Online)
                .and_then(|v| ghost_privacy_value_to_wire(&PrivacyCategory::Online, v)),
            read_receipts: response
                .get_value(&PrivacyCategory::ReadReceipts)
                .and_then(|v| ghost_privacy_value_to_wire(&PrivacyCategory::ReadReceipts, v)),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.last.is_none() && self.online.is_none() && self.read_receipts.is_none()
    }

    pub fn to_json(&self) -> Option<String> {
        serde_json::to_string(self).ok()
    }

    pub fn from_json(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        serde_json::from_str(trimmed).ok()
    }

    pub fn merge_missing(&mut self, fresh: &Self) -> bool {
        let mut changed = false;
        if self.last.is_none() && fresh.last.is_some() {
            self.last = fresh.last.clone();
            changed = true;
        }
        if self.online.is_none() && fresh.online.is_some() {
            self.online = fresh.online.clone();
            changed = true;
        }
        if self.read_receipts.is_none() && fresh.read_receipts.is_some() {
            self.read_receipts = fresh.read_receipts.clone();
            changed = true;
        }
        changed
    }

    pub fn apply_ops(
        &self,
        current: &whatsapp_rust::wacore::iq::privacy::PrivacySettingsResponse,
    ) -> Vec<(
        whatsapp_rust::wacore::iq::privacy::PrivacyCategory,
        whatsapp_rust::wacore::iq::privacy::PrivacyValue,
    )> {
        use whatsapp_rust::wacore::iq::privacy::{PrivacyCategory, PrivacyValue};
        let mut ops = Vec::with_capacity(3);
        let current_last = current.get_value(&PrivacyCategory::Last);
        if self.last.is_some()
            && !matches!(
                current_last,
                Some(PrivacyValue::ContactBlacklist | PrivacyValue::None)
            )
        {
            ops.push((PrivacyCategory::Last, PrivacyValue::None));
        }
        if self.online.is_some()
            && !matches!(
                current.get_value(&PrivacyCategory::Online),
                Some(PrivacyValue::MatchLastSeen)
            )
        {
            ops.push((PrivacyCategory::Online, PrivacyValue::MatchLastSeen));
        }
        if self.read_receipts.is_some()
            && !matches!(
                current.get_value(&PrivacyCategory::ReadReceipts),
                Some(PrivacyValue::None)
            )
        {
            ops.push((PrivacyCategory::ReadReceipts, PrivacyValue::None));
        }
        ops
    }

    pub fn restore_ops(
        &self,
    ) -> Vec<(
        whatsapp_rust::wacore::iq::privacy::PrivacyCategory,
        whatsapp_rust::wacore::iq::privacy::PrivacyValue,
    )> {
        use whatsapp_rust::wacore::iq::privacy::PrivacyCategory;
        let mut ops = Vec::with_capacity(3);
        if let Some(raw) = self.last.as_deref()
            && let Some(val) = ghost_privacy_value_from_wire(&PrivacyCategory::Last, raw)
        {
            ops.push((PrivacyCategory::Last, val));
        }
        if let Some(raw) = self.online.as_deref()
            && let Some(val) = ghost_privacy_value_from_wire(&PrivacyCategory::Online, raw)
        {
            ops.push((PrivacyCategory::Online, val));
        }
        if let Some(raw) = self.read_receipts.as_deref()
            && let Some(val) = ghost_privacy_value_from_wire(&PrivacyCategory::ReadReceipts, raw)
        {
            ops.push((PrivacyCategory::ReadReceipts, val));
        }
        ops
    }

    pub fn clear_restored(
        &mut self,
        restored: &[whatsapp_rust::wacore::iq::privacy::PrivacyCategory],
    ) {
        use whatsapp_rust::wacore::iq::privacy::PrivacyCategory;
        for category in restored {
            match category {
                PrivacyCategory::Last => self.last = None,
                PrivacyCategory::Online => self.online = None,
                PrivacyCategory::ReadReceipts => self.read_receipts = None,
                _ => {}
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtrasConfig {
    pub freeze_last_seen: bool,
    pub hide_second_tick: bool,
    pub ghost_mode: bool,
    pub ghost_sync_account_privacy: bool,
    pub read_receipts_on_reply: bool,
    pub anti_delete_messages: bool,
    pub anti_delete_status: bool,
    pub anonymous_status_view: bool,
    pub send_images_hd: bool,
    pub preserve_view_once: bool,
    pub view_once_android_pairing: bool,
    pub view_once_android_business: bool,
    pub view_once_pairing_profile: ViewOncePairingProfile,
    pub chat_privacy: BTreeMap<ChatId, ChatPrivacyOverride>,
    pub blocked_callers: BTreeMap<ChatId, CallBlockAction>,
    pub block_unknown_callers: bool,
    pub always_online: bool,
    pub dnd_mode: bool,
    pub strip_forward_tag: bool,
    pub forward_audio_as_voice: bool,
    pub voice_changer: crate::voice::VoiceEffect,
    pub video_send_mode: VideoSendMode,
    pub max_inline_video_mb: u32,
    pub private_media_chats: HashSet<ChatId>,
    pub download_rules: DownloadRules,
    pub status_hd_quality: bool,
    pub status_video_segment_secs: u32,
}

impl Default for ExtrasConfig {
    fn default() -> Self {
        Self {
            freeze_last_seen: false,
            hide_second_tick: false,
            ghost_mode: false,
            ghost_sync_account_privacy: true,
            read_receipts_on_reply: false,
            anti_delete_messages: false,
            anti_delete_status: false,
            anonymous_status_view: false,
            send_images_hd: false,
            preserve_view_once: false,
            view_once_android_pairing: true,
            view_once_android_business: false,
            view_once_pairing_profile: ViewOncePairingProfile::default(),
            chat_privacy: BTreeMap::new(),
            blocked_callers: BTreeMap::new(),
            block_unknown_callers: false,
            always_online: false,
            dnd_mode: false,
            strip_forward_tag: false,
            forward_audio_as_voice: false,
            voice_changer: crate::voice::VoiceEffect::default(),
            video_send_mode: VideoSendMode::default(),
            max_inline_video_mb: 64,
            private_media_chats: HashSet::new(),
            download_rules: DownloadRules::default(),
            status_hd_quality: true,
            status_video_segment_secs: 30,
        }
    }
}

impl ExtrasConfig {
    pub fn effective_privacy(&self, chat: &str) -> ChatPrivacyOverride {
        let ov = self.chat_privacy.get(chat).copied().unwrap_or_default();
        let ghost = self.ghost_mode || ov.ghost_mode;
        ChatPrivacyOverride {
            hide_blue_ticks: ghost
                || self.hide_second_tick
                || ov.hide_blue_ticks
                || ov.hide_second_tick,
            hide_second_tick: false,
            hide_typing_recording: ghost || ov.hide_typing_recording,
            hide_status_view: ghost || self.anonymous_status_view || ov.hide_status_view,
            hide_view_once: Some(self.preserve_view_once_for(chat)),
            ghost_mode: ghost,
        }
    }

    pub fn hide_blue_ticks_for(&self, chat: &str) -> bool {
        let ov = self.chat_privacy.get(chat).copied().unwrap_or_default();
        self.ghost_mode
            || self.hide_second_tick
            || ov.ghost_mode
            || ov.hide_blue_ticks
            || ov.hide_second_tick
    }

    pub fn hide_second_tick_for(&self, _chat: &str) -> bool {
        false
    }

    pub fn any_hide_second_tick(&self) -> bool {
        false
    }

    pub fn hide_typing_for(&self, chat: &str) -> bool {
        let ov = self.chat_privacy.get(chat).copied().unwrap_or_default();
        self.ghost_mode || ov.ghost_mode || ov.hide_typing_recording
    }

    pub fn hide_status_view_for(&self, sender: &str) -> bool {
        let ov = self.chat_privacy.get(sender).copied().unwrap_or_default();
        self.ghost_mode || self.anonymous_status_view || ov.ghost_mode || ov.hide_status_view
    }

    pub fn preserve_view_once_for(&self, chat: &str) -> bool {
        let ov = self.chat_privacy.get(chat).copied().unwrap_or_default();
        match ov.hide_view_once {
            Some(explicit) => explicit,
            None => self.preserve_view_once || ov.ghost_mode,
        }
    }

    pub fn call_block_for(&self, chat: &str, is_known_contact: bool) -> Option<CallBlockAction> {
        if let Some(&action) = self.blocked_callers.get(chat) {
            return Some(action);
        }
        if self.block_unknown_callers && !is_known_contact {
            return Some(CallBlockAction::Reject);
        }
        None
    }

    pub fn effective_always_online(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtrasSettings {
    pub freeze_last_seen: bool,
    pub hide_second_tick: bool,
    pub read_receipts_on_reply: bool,
    pub ghost_mode: bool,
    #[serde(default = "default_true")]
    pub ghost_sync_account_privacy: bool,
    pub anti_delete_messages: bool,
    pub anti_delete_status: bool,
    pub anonymous_status_view: bool,
    pub privacy_blur_mode: bool,
    pub privacy_blur_messages: bool,
    pub preserve_view_once: bool,
    pub view_once_reveal_on_click: bool,
    pub view_once_android_pairing: bool,
    pub view_once_android_business: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_once_pairing_profile: Option<ViewOncePairingProfile>,

    pub scheduled_messages: Vec<ScheduledMessage>,
    pub auto_reply_enabled: bool,
    pub auto_reply_rules: Vec<AutoReplyRule>,
    pub quick_replies: Vec<QuickReply>,
    pub broadcast_lists: Vec<BroadcastList>,
    pub muted_statuses: Vec<ChatId>,
    pub confirm_before_send_sticker: bool,
    pub confirm_before_send_voice: bool,
    pub hide_call_buttons: bool,
    pub confirm_before_call: bool,
    pub reminders: Vec<MessageReminder>,

    pub cycle_all_voice_speeds: bool,
    pub send_images_hd: bool,

    pub classic_chat_tabs: bool,
    pub unlimited_local_pins: bool,
    pub local_pinned_chats: Vec<ChatId>,
    pub notify_online_contacts: Vec<ChatId>,
    pub bubble_corner_radius: f32,
    pub message_font_scale: f32,
    pub monospace_messages: bool,
    pub chat_wallpapers: BTreeMap<ChatId, ChatWallpaper>,

    pub strip_forward_tag: bool,
    pub forward_audio_as_voice: bool,
    pub voice_changer: crate::voice::VoiceEffect,
    pub integrated_browser: bool,
    pub video_send_mode: VideoSendMode,
    #[serde(default = "default_max_inline_video_mb")]
    pub max_inline_video_mb: u32,
    #[serde(default = "default_max_batch_attachments")]
    pub max_batch_attachments: usize,
    pub chat_media_visibility: BTreeMap<ChatId, ChatMediaVisibility>,
    pub download_rules: DownloadRules,

    #[serde(default = "default_true")]
    pub status_hd_quality: bool,
    #[serde(default = "default_status_video_segment_secs")]
    pub status_video_segment_secs: u32,
    pub notify_new_status: bool,
    pub notify_status_contacts: Vec<ChatId>,
    pub chat_privacy: BTreeMap<ChatId, ChatPrivacyOverride>,
    pub blocked_callers: BTreeMap<ChatId, CallBlockAction>,
    pub block_unknown_callers: bool,
    pub always_online: bool,
    pub notify_hide_sender: bool,
    pub notify_hide_preview: bool,
    pub notify_hide_caller: bool,
    pub emoji_style: crate::emoji::EmojiStyle,
    pub emoji_custom_dir: Option<PathBuf>,
    pub dnd_mode: bool,
}

impl Default for ExtrasSettings {
    fn default() -> Self {
        Self {
            freeze_last_seen: false,
            hide_second_tick: false,
            read_receipts_on_reply: false,
            ghost_mode: false,
            ghost_sync_account_privacy: true,
            anti_delete_messages: false,
            anti_delete_status: true,
            anonymous_status_view: true,
            privacy_blur_mode: false,
            privacy_blur_messages: false,
            preserve_view_once: true,
            view_once_reveal_on_click: true,
            view_once_android_pairing: true,
            view_once_android_business: false,
            view_once_pairing_profile: None,
            scheduled_messages: Vec::new(),
            auto_reply_enabled: false,
            auto_reply_rules: Vec::new(),
            broadcast_lists: Vec::new(),
            muted_statuses: Vec::new(),
            quick_replies: vec![
                QuickReply {
                    shortcut: "/hi".into(),
                    text: "Hi! I'll get back to you soon.".into(),
                },
                QuickReply {
                    shortcut: "/busy".into(),
                    text: "I'm busy right now, I'll reply as soon as I can.".into(),
                },
            ],
            confirm_before_send_sticker: false,
            confirm_before_send_voice: false,
            hide_call_buttons: false,
            confirm_before_call: false,
            reminders: Vec::new(),
            cycle_all_voice_speeds: true,
            send_images_hd: true,
            classic_chat_tabs: false,
            unlimited_local_pins: true,
            local_pinned_chats: Vec::new(),
            notify_online_contacts: Vec::new(),
            bubble_corner_radius: 0.0,
            message_font_scale: 1.0,
            monospace_messages: false,
            chat_wallpapers: BTreeMap::new(),
            strip_forward_tag: false,
            forward_audio_as_voice: false,
            voice_changer: crate::voice::VoiceEffect::default(),
            integrated_browser: false,
            video_send_mode: VideoSendMode::default(),
            max_inline_video_mb: 64,
            max_batch_attachments: crate::model::MAX_BATCH_ATTACHMENTS,
            chat_media_visibility: BTreeMap::new(),
            download_rules: DownloadRules::default(),
            status_hd_quality: true,
            status_video_segment_secs: 30,
            notify_new_status: false,
            notify_status_contacts: Vec::new(),
            chat_privacy: BTreeMap::new(),
            blocked_callers: BTreeMap::new(),
            block_unknown_callers: false,
            always_online: false,
            notify_hide_sender: false,
            notify_hide_preview: false,
            notify_hide_caller: false,
            emoji_style: crate::emoji::EmojiStyle::default(),
            emoji_custom_dir: None,
            dnd_mode: false,
        }
    }
}

impl ExtrasSettings {
    pub fn effective_view_once_pairing_profile(&self) -> ViewOncePairingProfile {
        match self.view_once_pairing_profile {
            Some(profile) => profile,
            None if self.view_once_android_business => ViewOncePairingProfile::Business,
            None => ViewOncePairingProfile::default(),
        }
    }

    pub fn set_view_once_pairing_profile(&mut self, profile: ViewOncePairingProfile) {
        self.view_once_pairing_profile = Some(profile);
        self.view_once_android_business = profile == ViewOncePairingProfile::Business;
    }

    pub fn effective_max_inline_video_mb(&self) -> u32 {
        self.max_inline_video_mb.clamp(16, 100)
    }

    pub fn effective_status_segment_secs(&self) -> u32 {
        self.status_video_segment_secs.clamp(15, 60)
    }

    pub fn media_visibility_for(&self, chat: &str) -> ChatMediaVisibility {
        self.chat_media_visibility
            .get(chat)
            .copied()
            .unwrap_or_default()
    }

    pub fn private_media_chats(&self) -> HashSet<ChatId> {
        self.chat_media_visibility
            .iter()
            .filter(|(_, vis)| vis.skip_external_save)
            .map(|(chat, _)| chat.clone())
            .collect()
    }

    pub fn chat_privacy_for(&self, chat: &str) -> ChatPrivacyOverride {
        self.chat_privacy.get(chat).copied().unwrap_or_default()
    }

    pub fn is_status_muted(&self, sender: &str) -> bool {
        self.muted_statuses.iter().any(|id| id == sender)
    }

    pub fn toggle_status_mute(&mut self, sender: &str) -> bool {
        if let Some(pos) = self.muted_statuses.iter().position(|id| id == sender) {
            self.muted_statuses.remove(pos);
            false
        } else {
            self.muted_statuses.push(sender.to_owned());
            true
        }
    }

    pub fn should_notify_status(&self, sender: &str) -> bool {
        !self.is_status_muted(sender)
            && self.notify_new_status
            && (self.notify_status_contacts.is_empty()
                || self.notify_status_contacts.iter().any(|id| id == sender))
    }

    pub fn toggle_watch_status(&mut self, chat: &str) -> bool {
        if let Some(pos) = self.notify_status_contacts.iter().position(|id| id == chat) {
            self.notify_status_contacts.remove(pos);
            false
        } else {
            self.notify_status_contacts.push(chat.to_owned());
            true
        }
    }

    pub fn worker_config(&self) -> ExtrasConfig {
        let view_once_pairing_profile = self.effective_view_once_pairing_profile();
        ExtrasConfig {
            freeze_last_seen: self.freeze_last_seen || self.ghost_mode,
            hide_second_tick: self.hide_second_tick || self.ghost_mode,
            ghost_mode: self.ghost_mode,
            ghost_sync_account_privacy: self.ghost_sync_account_privacy,
            read_receipts_on_reply: self.read_receipts_on_reply,
            anti_delete_messages: self.anti_delete_messages,
            anti_delete_status: self.anti_delete_status,
            anonymous_status_view: self.anonymous_status_view || self.ghost_mode,
            send_images_hd: self.send_images_hd,
            preserve_view_once: self.preserve_view_once,
            view_once_android_pairing: true,
            view_once_android_business: view_once_pairing_profile
                == ViewOncePairingProfile::Business,
            view_once_pairing_profile,
            chat_privacy: self.chat_privacy.clone(),
            blocked_callers: self.blocked_callers.clone(),
            block_unknown_callers: self.block_unknown_callers,
            always_online: self.always_online,
            dnd_mode: self.dnd_mode,
            strip_forward_tag: self.strip_forward_tag,
            forward_audio_as_voice: self.forward_audio_as_voice,
            voice_changer: self.voice_changer,
            video_send_mode: self.video_send_mode,
            max_inline_video_mb: self.effective_max_inline_video_mb(),
            private_media_chats: self.private_media_chats(),
            download_rules: self.download_rules.clone(),
            status_hd_quality: self.status_hd_quality,
            status_video_segment_secs: self.effective_status_segment_secs(),
        }
    }

    pub fn is_locally_pinned(&self, chat: &str) -> bool {
        self.unlimited_local_pins && self.local_pinned_chats.iter().any(|id| id == chat)
    }

    pub fn toggle_local_pin(&mut self, chat: &str) -> bool {
        if let Some(pos) = self.local_pinned_chats.iter().position(|id| id == chat) {
            self.local_pinned_chats.remove(pos);
            false
        } else {
            self.local_pinned_chats.push(chat.to_owned());
            true
        }
    }

    pub fn is_watching_online(&self, chat: &str) -> bool {
        self.notify_online_contacts.iter().any(|id| id == chat)
    }

    pub fn toggle_watch_online(&mut self, chat: &str) -> bool {
        if let Some(pos) = self.notify_online_contacts.iter().position(|id| id == chat) {
            self.notify_online_contacts.remove(pos);
            false
        } else {
            self.notify_online_contacts.push(chat.to_owned());
            true
        }
    }

    pub fn next_id(&self) -> u64 {
        let max_sched = self.scheduled_messages.iter().map(|m| m.id).max().unwrap_or(0);
        let max_rule = self.auto_reply_rules.iter().map(|r| r.id).max().unwrap_or(0);
        let max_rem = self.reminders.iter().map(|r| r.id).max().unwrap_or(0);
        max_sched.max(max_rule).max(max_rem).saturating_add(1)
    }
}

pub struct ExtrasRuntimeState {
    pub pending_read_receipts: HashSet<ChatId>,
    pub revoked_preserved: HashSet<(ChatId, String)>,
    pub revealed_view_once: HashSet<(ChatId, String)>,
    pub revealed_hidden_media: HashSet<(ChatId, String)>,
    pub cleanup_filter: crate::archive::cleanup::SelectiveCleanFilter,
    pub cleanup_preview: Option<crate::archive::cleanup::SelectiveCleanupPreview>,
    pub cleanup_busy: bool,
    pub cleanup_status: Option<String>,
    pub backup_passphrase: String,
    pub backup_include_media: bool,
    pub backup_include_stickers: bool,
    pub backup_busy: bool,
    pub backup_status: Option<String>,
    pub transfer_passphrase: String,
    pub transfer_include_media: bool,
    pub transfer_busy: bool,
    pub transfer_status: Option<String>,
    pub status_publish_busy: bool,
    pub status_publish_progress: Option<(usize, usize)>,
    pub status_publish_caption: String,
    pub status_publish_hd: bool,
    pub status_publish_seg_secs: u32,
    pub status_publish_text: String,
    pub privacy_edit_chat: Option<ChatId>,
    pub active_downloads: Vec<DownloadItemSnapshot>,
    pub voice_preview_samples: Option<Vec<f32>>,
    pub voice_preview_effect: crate::voice::VoiceEffect,
    pub voice_preview_busy: bool,
    pub forward_strip_tag: bool,
    pub forward_audio_as_voice: bool,
    pub group_member_search: String,
    pub group_member_filter: GroupMemberFilter,
    pub group_member_selected: HashSet<ChatId>,
    pub group_join_requests: HashMap<ChatId, Vec<GroupJoinRequest>>,
    pub group_requests_loading: HashSet<ChatId>,
    pub show_invite_qr: bool,
    pub call_blocker_search: String,
    pub statuses: Vec<StatusEntry>,
    pub bg_tx: Option<std::sync::mpsc::Sender<ExtrasEvent>>,
    pub bg_rx: Option<std::sync::mpsc::Receiver<ExtrasEvent>>,
    pub auto_reply_cooldowns: HashMap<ChatId, i64>,
    pub active_reminders: Vec<MessageReminder>,
    pub known_online: HashSet<ChatId>,
    pub chat_wallpaper: crate::wallpaper::CustomImage,
    pub pending_sticker_confirm: Option<PathBuf>,
    pub pending_voice_confirm: Option<(ChatId, Vec<f32>)>,
    pub pending_call_confirm: Option<(ChatId, bool)>,
    pub draft_phone: String,
    pub draft_phone_msg: String,
    pub draft_sched_chat: String,
    pub draft_sched_text: String,
    pub draft_sched_minutes: u32,
    pub draft_qr_shortcut: String,
    pub draft_qr_text: String,
    pub draft_ar_keyword: String,
    pub draft_ar_reply: String,
    pub draft_ar_start_hour: u8,
    pub draft_ar_end_hour: u8,
    pub draft_ar_groups: bool,
    pub draft_broadcast_text: String,
    pub draft_broadcast_search: String,
    pub draft_broadcast_targets: HashSet<ChatId>,
    pub status_selected: Option<String>,
    pub status_reply_draft: String,
    pub status_story_started: Option<std::time::Instant>,
    pub status_story_paused: bool,
    pub status_show_composer: bool,
    pub status_video_started: Option<String>,
    pub status_video_failed: Option<String>,
    pub last_tick_sec: i64,
}

impl Default for ExtrasRuntimeState {
    fn default() -> Self {
        Self {
            pending_read_receipts: HashSet::new(),
            revoked_preserved: HashSet::new(),
            revealed_view_once: HashSet::new(),
            revealed_hidden_media: HashSet::new(),
            cleanup_filter: crate::archive::cleanup::SelectiveCleanFilter {
                exclude_starred: true,
                exclude_pinned: true,
                delete_media_files: true,
                ..Default::default()
            },
            cleanup_preview: None,
            cleanup_busy: false,
            cleanup_status: None,
            backup_passphrase: String::new(),
            backup_include_media: false,
            backup_include_stickers: true,
            backup_busy: false,
            backup_status: None,
            transfer_passphrase: String::new(),
            transfer_include_media: true,
            transfer_busy: false,
            transfer_status: None,
            status_publish_busy: false,
            status_publish_progress: None,
            status_publish_caption: String::new(),
            status_publish_hd: true,
            status_publish_seg_secs: 30,
            status_publish_text: String::new(),
            privacy_edit_chat: None,
            active_downloads: Vec::new(),
            voice_preview_samples: None,
            voice_preview_effect: crate::voice::VoiceEffect::default(),
            voice_preview_busy: false,
            forward_strip_tag: false,
            forward_audio_as_voice: false,
            group_member_search: String::new(),
            group_member_filter: GroupMemberFilter::default(),
            group_member_selected: HashSet::new(),
            group_join_requests: HashMap::new(),
            group_requests_loading: HashSet::new(),
            show_invite_qr: false,
            call_blocker_search: String::new(),
            statuses: Vec::new(),
            bg_tx: None,
            bg_rx: None,
            auto_reply_cooldowns: HashMap::new(),
            active_reminders: Vec::new(),
            known_online: HashSet::new(),
            chat_wallpaper: Default::default(),
            pending_sticker_confirm: None,
            pending_voice_confirm: None,
            pending_call_confirm: None,
            draft_phone: String::new(),
            draft_phone_msg: String::new(),
            draft_sched_chat: String::new(),
            draft_sched_text: String::new(),
            draft_sched_minutes: 0,
            draft_qr_shortcut: String::new(),
            draft_qr_text: String::new(),
            draft_ar_keyword: String::new(),
            draft_ar_reply: String::new(),
            draft_ar_start_hour: 0,
            draft_ar_end_hour: 0,
            draft_ar_groups: false,
            draft_broadcast_text: String::new(),
            draft_broadcast_search: String::new(),
            draft_broadcast_targets: HashSet::new(),
            status_selected: None,
            status_reply_draft: String::new(),
            status_story_started: None,
            status_story_paused: false,
            status_show_composer: false,
            status_video_started: None,
            status_video_failed: None,
            last_tick_sec: 0,
        }
    }
}

pub enum ExtrasEvent {
    ToastOk(String),
    ToastErr(String),
    ChatMediaExported {
        chat: ChatId,
        copied: usize,
        missing: Vec<String>,
        folder: PathBuf,
    },
    ChatWallpaperPicked {
        chat: ChatId,
        path: PathBuf,
    },
    EmojiDirPicked(PathBuf),
    StatusMediaPicked {
        path: PathBuf,
        hd: bool,
        segment_secs: u32,
        caption: String,
    },
}

impl ExtrasRuntimeState {
    pub fn ensure_bg_channel(&mut self) -> std::sync::mpsc::Sender<ExtrasEvent> {
        if let Some(tx) = &self.bg_tx {
            return tx.clone();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.bg_tx = Some(tx.clone());
        self.bg_rx = Some(rx);
        tx
    }

    pub fn drain_bg_events(&mut self) -> Vec<ExtrasEvent> {
        let Some(rx) = &self.bg_rx else {
            return Vec::new();
        };
        let mut out = Vec::new();
        while let Ok(item) = rx.try_recv() {
            out.push(item);
        }
        out
    }

    pub fn load_statuses(&mut self, path: &Path) {
        if let Ok(raw) = std::fs::read_to_string(path)
            && let Ok(list) = serde_json::from_str::<Vec<StatusEntry>>(&raw)
        {
            self.statuses = list;
        }
    }

    pub fn statuses_json(&mut self) -> Option<String> {
        if self.statuses.len() > 200 {
            self.statuses.truncate(200);
        }
        serde_json::to_string_pretty(&self.statuses).ok()
    }

    pub fn upsert_status(&mut self, entry: StatusEntry) -> bool {
        if let Some(existing) = self.statuses.iter_mut().find(|s| s.id == entry.id) {
            if entry.media_path.is_some() {
                existing.media_path = entry.media_path;
            }
            if entry.text.is_some() {
                existing.text = entry.text;
            }
            if entry.sender_name.is_some() {
                existing.sender_name = entry.sender_name;
            }
            return false;
        }
        self.statuses.insert(0, entry);
        if self.statuses.len() > 200 {
            self.statuses.truncate(200);
        }
        true
    }

    pub fn handle_status_revoke(&mut self, status_id: &str, anti_delete: bool) -> bool {
        if anti_delete {
            if let Some(entry) = self.statuses.iter_mut().find(|s| s.id == status_id) {
                entry.deleted_by_sender = true;
                return true;
            }
            false
        } else {
            let before = self.statuses.len();
            self.statuses.retain(|s| s.id != status_id);
            self.statuses.len() != before
        }
    }
}

pub fn normalize_phone_jid(raw: &str) -> Option<ChatId> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 7 || digits.len() > 16 {
        return None;
    }
    Some(format!("{digits}@s.whatsapp.net"))
}

pub fn expand_quick_reply(text: &str, replies: &[QuickReply], on_send: bool) -> Option<String> {
    if replies.is_empty() || text.is_empty() {
        return None;
    }
    if on_send {
        let trimmed = text.trim();
        for qr in replies {
            let key = qr.shortcut.trim();
            if !key.is_empty() && trimmed.eq_ignore_ascii_case(key) {
                return Some(qr.text.clone());
            }
        }
        return None;
    }
    if let Some(without_space) = text.strip_suffix(' ') {
        for qr in replies {
            let key = qr.shortcut.trim();
            if key.is_empty() {
                continue;
            }
            if let Some(prefix) = without_space.strip_suffix(key)
                && (prefix.is_empty() || prefix.ends_with(char::is_whitespace))
            {
                return Some(format!("{prefix}{} ", qr.text));
            }
        }
    }
    None
}

pub fn hour_in_window(hour: u8, start: u8, end: u8) -> bool {
    if start == end || (start == 0 && end >= 24) {
        return true;
    }
    let start = start % 24;
    let end = end % 24;
    if start < end {
        hour >= start && hour < end
    } else {
        hour >= start || hour < end
    }
}

pub fn match_auto_reply<'a>(
    rules: &'a [AutoReplyRule],
    text: &str,
    is_group: bool,
    local_hour: u8,
) -> Option<&'a AutoReplyRule> {
    let lower = text.to_lowercase();
    rules.iter().find(|rule| {
        if !rule.enabled || rule.reply.trim().is_empty() {
            return false;
        }
        if is_group && !rule.allow_groups {
            return false;
        }
        if !hour_in_window(local_hour, rule.start_hour, rule.end_hour) {
            return false;
        }
        let kw = rule.keyword.trim().to_lowercase();
        kw.is_empty() || lower.contains(&kw)
    })
}

pub fn current_local_hour() -> u8 {
    jiff::Zoned::now().hour().clamp(0, 23) as u8
}

pub const AUTO_REPLY_COOLDOWN_SECS: i64 = 300;


pub fn resolve_downloads_dir(configured: Option<&Path>) -> PathBuf {
    if let Some(dir) = configured {
        return dir.to_path_buf();
    }
    if let Some(dl) = directories::UserDirs::new().and_then(|u| u.download_dir().map(Path::to_path_buf))
    {
        return dl;
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let dl = PathBuf::from(home).join("Downloads");
        if dl.exists() {
            return dl;
        }
    }
    std::env::temp_dir()
}

pub fn export_sticker_file(
    source: &Path,
    dest_dir: &Path,
    as_png: bool,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dest_dir).map_err(|e| format!("Could not create the folder: {e}"))?;
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("sticker");
    let ts = crate::util::now();
    if as_png {
        let img = image::open(source)
            .map_err(|e| format!("Could not decode the sticker: {e}"))?;
        let dest = dest_dir.join(format!("sticker-{stem}-{ts}.png"));
        img.save_with_format(&dest, image::ImageFormat::Png)
            .map_err(|e| format!("Could not save the PNG: {e}"))?;
        Ok(dest)
    } else {
        let ext = source
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("webp");
        let dest = dest_dir.join(format!("sticker-{stem}-{ts}.{ext}"));
        std::fs::copy(source, &dest).map_err(|e| format!("Could not copy the sticker: {e}"))?;
        Ok(dest)
    }
}

pub fn save_status_media(entry: &StatusEntry, dest_dir: &Path) -> Result<PathBuf, String> {
    let source = entry
        .media_path
        .as_ref()
        .ok_or_else(|| "This status has not downloaded yet".to_owned())?;
    if !source.exists() {
        return Err("The status file was not found".into());
    }
    std::fs::create_dir_all(dest_dir).map_err(|e| format!("Could not create the folder: {e}"))?;
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or(match entry.kind {
            StatusKind::Video => "mp4",
            StatusKind::Image => "jpg",
            StatusKind::Text => "txt",
        });
    let safe_sender: String = entry
        .sender_name
        .as_deref()
        .unwrap_or(&entry.sender)
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .take(24)
        .collect();
    let dest = dest_dir.join(format!("status-{safe_sender}-{}.{ext}", entry.timestamp));
    std::fs::copy(source, &dest).map_err(|e| format!("Could not save the status: {e}"))?;
    Ok(dest)
}

pub fn export_chat_media(
    chat_label: &str,
    messages: &[Message],
    dest_root: &Path,
) -> Result<(usize, Vec<String>, PathBuf), String> {
    let safe_name: String = chat_label
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' })
        .take(32)
        .collect();
    let folder = dest_root.join(format!(
        "Conversations-Media-{}",
        if safe_name.is_empty() { "chat" } else { &safe_name }
    ));
    std::fs::create_dir_all(&folder).map_err(|e| format!("Could not create the folder: {e}"))?;

    let mut copied = 0usize;
    let mut missing = Vec::new();
    for msg in messages {
        let Some(media) = msg.content.media() else {
            continue;
        };
        if let Some(src) = &media.path
            && src.exists()
        {
            let name = src
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("{}.bin", msg.id));
            let dst = folder.join(format!("{}-{name}", msg.timestamp));
            if std::fs::copy(src, &dst).is_ok() {
                copied += 1;
            }
        } else {
            missing.push(msg.id.clone());
        }
    }
    Ok((copied, missing, folder))
}

pub fn format_local_short(ts: i64) -> String {
    jiff::Timestamp::from_second(ts)
        .map(|t| t.to_zoned(jiff::tz::TimeZone::system()))
        .map(|z| format!("{:02}/{:02} {:02}:{:02}", z.day(), z.month(), z.hour(), z.minute()))
        .unwrap_or_else(|_| ts.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_reply_expands_on_space_and_on_send() {
        let list = vec![
            QuickReply {
                shortcut: "/mail".into(),
                text: "ada@example.com".into(),
            },
            QuickReply {
                shortcut: "/hi".into(),
                text: "Hello!".into(),
            },
        ];
        assert_eq!(
            expand_quick_reply("/mail ", &list, false).as_deref(),
            Some("ada@example.com ")
        );
        assert_eq!(
            expand_quick_reply("here /mail ", &list, false).as_deref(),
            Some("here ada@example.com ")
        );
        assert_eq!(
            expand_quick_reply("/mail", &list, true).as_deref(),
            Some("ada@example.com")
        );
        assert_eq!(expand_quick_reply("foo/mail ", &list, false), None);
    }

    #[test]
    fn auto_reply_matches_keyword_and_wrap_around_hours() {
        let rules = vec![AutoReplyRule {
            id: 1,
            enabled: true,
            keyword: "café".into(),
            reply: "The menu is on our website.".into(),
            start_hour: 22,
            end_hour: 8,
            allow_groups: false,
        }];
        assert!(match_auto_reply(&rules, "Is the CAFÉ open?", false, 23).is_some());
        assert!(match_auto_reply(&rules, "Is the café open?", false, 7).is_some());
        assert!(match_auto_reply(&rules, "Is the café open?", false, 14).is_none());
        assert!(match_auto_reply(&rules, "Is the café open?", true, 23).is_none());
    }

    #[test]
    fn phone_jid_normalization() {
        assert_eq!(
            normalize_phone_jid("+55 (11) 99999-8888").as_deref(),
            Some("5511999998888@s.whatsapp.net")
        );
        assert_eq!(normalize_phone_jid("123"), None);
    }


    #[test]
    fn status_store_respects_anti_delete() {
        let mut rt = ExtrasRuntimeState::default();
        rt.upsert_status(StatusEntry {
            id: "st1".into(),
            sender: "5511@s.whatsapp.net".into(),
            sender_name: Some("Ana".into()),
            timestamp: 100,
            kind: StatusKind::Text,
            text: Some("Good morning".into()),
            media_path: None,
            mime: None,
            deleted_by_sender: false,
            viewed: false,
        });
        assert!(rt.handle_status_revoke("st1", true));
        assert_eq!(rt.statuses.len(), 1);
        assert!(rt.statuses[0].deleted_by_sender);
        assert!(rt.handle_status_revoke("st1", false));
        assert!(rt.statuses.is_empty());
    }

    #[test]
    fn hide_second_tick_propagates_to_worker_config() {
        let mut settings = ExtrasSettings::default();
        assert!(!settings.worker_config().hide_second_tick);
        settings.hide_second_tick = true;
        assert!(settings.worker_config().hide_second_tick);
        settings.hide_second_tick = false;
        settings.ghost_mode = true;
        assert!(settings.worker_config().hide_second_tick);
    }

    #[test]
    fn view_once_extras_settings_defaults_and_worker_config() {
        let worker_default = ExtrasConfig::default();
        assert!(!worker_default.preserve_view_once);
        assert!(worker_default.view_once_android_pairing);
        assert!(!worker_default.view_once_android_business);
        assert_eq!(
            worker_default.view_once_pairing_profile,
            ViewOncePairingProfile::AndroidBaileys
        );

        let mut settings = ExtrasSettings::default();
        assert!(settings.preserve_view_once);
        assert!(settings.view_once_reveal_on_click);
        assert!(settings.view_once_android_pairing);
        assert!(!settings.view_once_android_business);
        assert_eq!(settings.view_once_pairing_profile, None);
        assert_eq!(
            settings.effective_view_once_pairing_profile(),
            ViewOncePairingProfile::AndroidBaileys
        );

        let cfg = settings.worker_config();
        assert!(cfg.preserve_view_once);
        assert!(cfg.view_once_android_pairing);
        assert!(!cfg.view_once_android_business);
        assert_eq!(
            cfg.view_once_pairing_profile,
            ViewOncePairingProfile::AndroidBaileys
        );

        settings.preserve_view_once = false;
        settings.view_once_android_pairing = true;
        settings.set_view_once_pairing_profile(ViewOncePairingProfile::Business);
        let cfg = settings.worker_config();
        assert!(!cfg.preserve_view_once);
        assert!(cfg.view_once_android_pairing);
        assert!(cfg.view_once_android_business);
        assert_eq!(
            cfg.view_once_pairing_profile,
            ViewOncePairingProfile::Business
        );

        settings.set_view_once_pairing_profile(ViewOncePairingProfile::Ios);
        assert!(!settings.view_once_android_business);
        assert_eq!(
            settings.effective_view_once_pairing_profile(),
            ViewOncePairingProfile::Ios
        );
        let cfg = settings.worker_config();
        assert!(!cfg.view_once_android_business);
        assert_eq!(cfg.view_once_pairing_profile, ViewOncePairingProfile::Ios);

        let parsed: ExtrasSettings = serde_json::from_str("{}").unwrap();
        assert!(parsed.preserve_view_once);
        assert!(parsed.view_once_reveal_on_click);
        assert!(parsed.view_once_android_pairing);
        assert!(!parsed.view_once_android_business);
        assert_eq!(
            parsed.effective_view_once_pairing_profile(),
            ViewOncePairingProfile::AndroidBaileys
        );
    }

    #[test]
    fn view_once_legacy_business_json_migrates_to_business_profile() {
        let legacy: ExtrasSettings = serde_json::from_str(
            r#"{"view_once_android_pairing": true, "view_once_android_business": true}"#,
        )
        .unwrap();
        assert!(legacy.view_once_android_pairing);
        assert!(legacy.view_once_android_business);
        assert_eq!(legacy.view_once_pairing_profile, None);
        assert_eq!(
            legacy.effective_view_once_pairing_profile(),
            ViewOncePairingProfile::Business
        );
        let cfg = legacy.worker_config();
        assert!(cfg.view_once_android_pairing);
        assert!(cfg.view_once_android_business);
        assert_eq!(
            cfg.view_once_pairing_profile,
            ViewOncePairingProfile::Business
        );

        let legacy_non_biz: ExtrasSettings = serde_json::from_str(
            r#"{"view_once_android_pairing": true, "view_once_android_business": false}"#,
        )
        .unwrap();
        assert_eq!(
            legacy_non_biz.effective_view_once_pairing_profile(),
            ViewOncePairingProfile::AndroidBaileys
        );

        let explicit: ExtrasSettings = serde_json::from_str(
            r#"{"view_once_android_pairing": true, "view_once_android_business": true, "view_once_pairing_profile": "android_web"}"#,
        )
        .unwrap();
        assert_eq!(
            explicit.effective_view_once_pairing_profile(),
            ViewOncePairingProfile::AndroidWeb
        );
        let explicit_cfg = explicit.worker_config();
        assert_eq!(
            explicit_cfg.view_once_pairing_profile,
            ViewOncePairingProfile::AndroidWeb
        );
        assert!(!explicit_cfg.view_once_android_business);

        let mut settings = ExtrasSettings::default();
        settings.view_once_android_pairing = true;
        settings.set_view_once_pairing_profile(ViewOncePairingProfile::Ios);
        let json = serde_json::to_string(&settings).unwrap();
        let roundtrip: ExtrasSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(
            roundtrip.effective_view_once_pairing_profile(),
            ViewOncePairingProfile::Ios
        );
        assert!(!roundtrip.view_once_android_business);
    }

    #[test]
    fn ghost_sync_account_privacy_defaults_true_and_propagates() {
        assert!(ExtrasConfig::default().ghost_sync_account_privacy);
        let mut settings = ExtrasSettings::default();
        assert!(settings.ghost_sync_account_privacy);
        assert!(settings.worker_config().ghost_sync_account_privacy);

        let legacy: ExtrasSettings = serde_json::from_str("{}").unwrap();
        assert!(legacy.ghost_sync_account_privacy);

        settings.ghost_sync_account_privacy = false;
        assert!(!settings.worker_config().ghost_sync_account_privacy);
        let json = serde_json::to_string(&settings).unwrap();
        let roundtrip: ExtrasSettings = serde_json::from_str(&json).unwrap();
        assert!(!roundtrip.ghost_sync_account_privacy);
    }

    #[test]
    fn ghost_saved_privacy_serialization_and_apply_restore_ops() {
        use whatsapp_rust::wacore::iq::privacy::{
            PrivacyCategory, PrivacySetting, PrivacySettingsResponse, PrivacyValue,
        };
        let resp = PrivacySettingsResponse {
            settings: vec![
                PrivacySetting {
                    category: PrivacyCategory::Last,
                    value: PrivacyValue::Contacts,
                },
                PrivacySetting {
                    category: PrivacyCategory::Online,
                    value: PrivacyValue::All,
                },
                PrivacySetting {
                    category: PrivacyCategory::ReadReceipts,
                    value: PrivacyValue::All,
                },
            ],
        };
        let mut snap = GhostSavedPrivacy::from_response(&resp);
        assert_eq!(snap.last.as_deref(), Some("contacts"));
        assert_eq!(snap.online.as_deref(), Some("all"));
        assert_eq!(snap.read_receipts.as_deref(), Some("all"));
        assert!(!snap.is_empty());

        let json = snap.to_json().unwrap();
        let parsed = GhostSavedPrivacy::from_json(&json).unwrap();
        assert_eq!(parsed, snap);
        assert_eq!(GhostSavedPrivacy::from_json("   "), None);

        assert_eq!(
            snap.apply_ops(&resp),
            vec![
                (PrivacyCategory::Last, PrivacyValue::None),
                (PrivacyCategory::Online, PrivacyValue::MatchLastSeen),
                (PrivacyCategory::ReadReceipts, PrivacyValue::None),
            ]
        );
        assert_eq!(
            snap.restore_ops(),
            vec![
                (PrivacyCategory::Last, PrivacyValue::Contacts),
                (PrivacyCategory::Online, PrivacyValue::All),
                (PrivacyCategory::ReadReceipts, PrivacyValue::All),
            ]
        );

        snap.clear_restored(&[PrivacyCategory::Last, PrivacyCategory::Online]);
        assert!(!snap.is_empty());
        assert_eq!(
            snap.restore_ops(),
            vec![(PrivacyCategory::ReadReceipts, PrivacyValue::All)]
        );
        snap.clear_restored(&[PrivacyCategory::ReadReceipts]);
        assert!(snap.is_empty());
        assert!(snap.restore_ops().is_empty());
    }

    #[test]
    fn ghost_saved_privacy_preserves_contact_blacklist_for_last_seen() {
        use whatsapp_rust::wacore::iq::privacy::{
            PrivacyCategory, PrivacySetting, PrivacySettingsResponse, PrivacyValue,
        };
        let resp = PrivacySettingsResponse {
            settings: vec![
                PrivacySetting {
                    category: PrivacyCategory::Last,
                    value: PrivacyValue::ContactBlacklist,
                },
                PrivacySetting {
                    category: PrivacyCategory::Online,
                    value: PrivacyValue::All,
                },
                PrivacySetting {
                    category: PrivacyCategory::ReadReceipts,
                    value: PrivacyValue::All,
                },
            ],
        };
        let snap = GhostSavedPrivacy::from_response(&resp);
        assert_eq!(
            snap.last, None,
            "ContactBlacklist must never be captured or overwritten"
        );
        assert_eq!(snap.online.as_deref(), Some("all"));
        assert_eq!(snap.read_receipts.as_deref(), Some("all"));

        assert_eq!(
            snap.apply_ops(&resp),
            vec![
                (PrivacyCategory::Online, PrivacyValue::MatchLastSeen),
                (PrivacyCategory::ReadReceipts, PrivacyValue::None),
            ]
        );
        assert_eq!(
            snap.restore_ops(),
            vec![
                (PrivacyCategory::Online, PrivacyValue::All),
                (PrivacyCategory::ReadReceipts, PrivacyValue::All),
            ]
        );
        let tampered = GhostSavedPrivacy {
            last: Some("contact_blacklist".into()),
            online: Some("all".into()),
            read_receipts: None,
        };
        assert_eq!(
            tampered.restore_ops(),
            vec![(PrivacyCategory::Online, PrivacyValue::All)]
        );
    }

    #[test]
    fn ghost_saved_privacy_merge_missing_and_apply_ops_guard_unsaved_fields() {
        use whatsapp_rust::wacore::iq::privacy::{
            PrivacyCategory, PrivacySetting, PrivacySettingsResponse, PrivacyValue,
        };
        let all_open = PrivacySettingsResponse {
            settings: vec![
                PrivacySetting {
                    category: PrivacyCategory::Last,
                    value: PrivacyValue::All,
                },
                PrivacySetting {
                    category: PrivacyCategory::Online,
                    value: PrivacyValue::All,
                },
                PrivacySetting {
                    category: PrivacyCategory::ReadReceipts,
                    value: PrivacyValue::All,
                },
            ],
        };
        let only_last = GhostSavedPrivacy {
            last: Some("all".into()),
            online: None,
            read_receipts: None,
        };
        assert_eq!(
            only_last.apply_ops(&all_open),
            vec![(PrivacyCategory::Last, PrivacyValue::None)]
        );

        let mut partial = GhostSavedPrivacy {
            last: Some("contacts".into()),
            online: None,
            read_receipts: None,
        };
        let fresh = GhostSavedPrivacy::from_response(&all_open);
        assert!(partial.merge_missing(&fresh));
        assert_eq!(partial.last.as_deref(), Some("contacts"));
        assert_eq!(partial.online.as_deref(), Some("all"));
        assert_eq!(partial.read_receipts.as_deref(), Some("all"));
        assert!(!partial.merge_missing(&fresh));

        let mut blacklist_snap = GhostSavedPrivacy {
            last: None,
            online: Some("all".into()),
            read_receipts: None,
        };
        let blacklist_fresh = GhostSavedPrivacy::from_response(&PrivacySettingsResponse {
            settings: vec![
                PrivacySetting {
                    category: PrivacyCategory::Last,
                    value: PrivacyValue::ContactBlacklist,
                },
                PrivacySetting {
                    category: PrivacyCategory::Online,
                    value: PrivacyValue::MatchLastSeen,
                },
                PrivacySetting {
                    category: PrivacyCategory::ReadReceipts,
                    value: PrivacyValue::All,
                },
            ],
        });
        assert!(blacklist_snap.merge_missing(&blacklist_fresh));
        assert_eq!(blacklist_snap.last, None);
        assert_eq!(blacklist_snap.online.as_deref(), Some("all"));
        assert_eq!(blacklist_snap.read_receipts.as_deref(), Some("all"));
    }

    #[test]
    fn upsert_status_returns_true_only_for_new_ids() {
        let mut rt = ExtrasRuntimeState::default();
        let entry = StatusEntry {
            id: "st-new".into(),
            sender: "5511@s.whatsapp.net".into(),
            sender_name: Some("Ana".into()),
            timestamp: 100,
            kind: StatusKind::Image,
            text: None,
            media_path: None,
            mime: Some("image/jpeg".into()),
            deleted_by_sender: false,
            viewed: false,
        };
        assert!(rt.upsert_status(entry.clone()));
        let mut updated = entry;
        updated.media_path = Some(PathBuf::from("/tmp/status.jpg"));
        assert!(!rt.upsert_status(updated));
        assert_eq!(rt.statuses.len(), 1);
        assert_eq!(
            rt.statuses[0].media_path.as_deref(),
            Some(Path::new("/tmp/status.jpg"))
        );
    }

    #[test]
    fn new_extras_settings_fields_deserialize_with_defaults_from_legacy_json() {
        let legacy: ExtrasSettings = serde_json::from_str("{}").unwrap();
        assert!(!legacy.strip_forward_tag);
        assert!(!legacy.forward_audio_as_voice);
        assert_eq!(legacy.voice_changer, crate::voice::VoiceEffect::None);
        assert!(!legacy.integrated_browser);
        assert_eq!(legacy.video_send_mode, VideoSendMode::AutoSmart);
        assert_eq!(legacy.max_inline_video_mb, 64);
        assert_eq!(legacy.max_batch_attachments, crate::model::MAX_BATCH_ATTACHMENTS);
        assert!(legacy.chat_media_visibility.is_empty());
        assert!(legacy.download_rules.auto_photos);
        assert!(legacy.download_rules.auto_audio);
        assert!(!legacy.download_rules.auto_videos);
        assert!(!legacy.download_rules.auto_documents);
        assert!(legacy.download_rules.auto_stickers);
        assert_eq!(legacy.download_rules.max_auto_mb, 64);
        assert_eq!(legacy.download_rules.max_concurrent, 3);
        assert!(!legacy.download_rules.paused);
        assert!(legacy.status_hd_quality);
        assert_eq!(legacy.status_video_segment_secs, 30);
        assert!(!legacy.notify_new_status);
        assert!(legacy.notify_status_contacts.is_empty());
        assert!(legacy.chat_privacy.is_empty());
        assert!(legacy.blocked_callers.is_empty());
        assert!(!legacy.block_unknown_callers);
        assert!(!legacy.always_online);
        assert!(!legacy.notify_hide_sender);
        assert!(!legacy.notify_hide_preview);
        assert!(!legacy.notify_hide_caller);
        assert_eq!(legacy.emoji_style, crate::emoji::EmojiStyle::System);
        assert_eq!(legacy.emoji_custom_dir, None);
        assert!(!legacy.dnd_mode);
    }

    #[test]
    fn download_rules_allows_auto_enforces_pause_limit_and_per_chat_policies() {
        let mut rules = DownloadRules::default();
        rules.max_auto_mb = 10;
        rules.auto_videos = false;
        rules
            .chat_overrides
            .insert("always@s.whatsapp.net".into(), ChatDownloadPolicy::AlwaysAuto);
        rules
            .chat_overrides
            .insert("manual@s.whatsapp.net".into(), ChatDownloadPolicy::ManualOnly);
        rules
            .chat_overrides
            .insert("light@g.us".into(), ChatDownloadPolicy::WifiLight);

        rules.auto_photos = true;
        let five_mb = 5 * 1024 * 1024;
        let eleven_mb = 11 * 1024 * 1024;

        assert!(rules.allows_auto(true, "other@s.whatsapp.net", DownloadMediaKind::Photo, five_mb));
        assert!(rules.allows_auto(false, "other@s.whatsapp.net", DownloadMediaKind::Sticker, five_mb));
        assert!(!rules.allows_auto(true, "other@s.whatsapp.net", DownloadMediaKind::Video, five_mb));
        assert!(!rules.allows_auto(false, "other@s.whatsapp.net", DownloadMediaKind::Photo, five_mb));
        assert!(!rules.allows_auto(true, "other@s.whatsapp.net", DownloadMediaKind::Photo, eleven_mb));

        assert!(rules.allows_auto(false, "always@s.whatsapp.net", DownloadMediaKind::Video, five_mb));
        assert!(!rules.allows_auto(true, "always@s.whatsapp.net", DownloadMediaKind::Video, eleven_mb));

        assert!(!rules.allows_auto(true, "manual@s.whatsapp.net", DownloadMediaKind::Photo, five_mb));

        assert!(rules.allows_auto(false, "light@g.us", DownloadMediaKind::Photo, five_mb));
        assert!(rules.allows_auto(false, "light@g.us", DownloadMediaKind::Audio, five_mb));
        assert!(!rules.allows_auto(true, "light@g.us", DownloadMediaKind::Video, five_mb));
        assert!(!rules.allows_auto(true, "light@g.us", DownloadMediaKind::Document, five_mb));

        rules.paused = true;
        assert!(!rules.allows_auto(true, "always@s.whatsapp.net", DownloadMediaKind::Photo, five_mb));
    }

    #[test]
    fn worker_config_privacy_and_call_blocker_helpers_work_per_chat() {
        let mut settings = ExtrasSettings::default();
        settings.preserve_view_once = true;
        settings.always_online = true;
        settings.chat_privacy.insert(
            "alice@s.whatsapp.net".into(),
            ChatPrivacyOverride {
                hide_blue_ticks: true,
                hide_second_tick: false,
                hide_typing_recording: true,
                hide_status_view: true,
                hide_view_once: Some(false),
                ghost_mode: false,
            },
        );
        assert!(!settings.worker_config().any_hide_second_tick());

        settings.chat_privacy.insert(
            "group@g.us".into(),
            ChatPrivacyOverride {
                ghost_mode: true,
                ..Default::default()
            },
        );
        settings
            .blocked_callers
            .insert("spam@s.whatsapp.net".into(), CallBlockAction::Silence);
        settings.block_unknown_callers = true;

        let cfg = settings.worker_config();
        assert!(!cfg.effective_always_online(), "no presence heartbeat");
        assert!(cfg.hide_blue_ticks_for("alice@s.whatsapp.net"));
        assert!(!cfg.hide_second_tick_for("alice@s.whatsapp.net"));
        assert!(!cfg.hide_second_tick_for("group@g.us"), "delivery receipts always go out");
        assert!(!cfg.any_hide_second_tick());
        assert!(cfg.hide_typing_for("alice@s.whatsapp.net"));
        assert!(cfg.hide_status_view_for("alice@s.whatsapp.net"));
        assert!(!cfg.preserve_view_once_for("alice@s.whatsapp.net"));

        assert!(cfg.hide_blue_ticks_for("group@g.us"));
        assert!(cfg.hide_typing_for("group@g.us"));
        assert!(cfg.preserve_view_once_for("group@g.us"));

        let merged = ChatPrivacyOverride {
            hide_blue_ticks: true,
            hide_view_once: Some(false),
            ..Default::default()
        }
        .merge(ChatPrivacyOverride {
            hide_typing_recording: true,
            ghost_mode: true,
            hide_view_once: Some(true),
            ..Default::default()
        });
        assert!(merged.hide_blue_ticks);
        assert!(merged.hide_typing_recording);
        assert!(merged.ghost_mode);
        assert_eq!(merged.hide_view_once, Some(true));

        assert!(!cfg.hide_blue_ticks_for("bob@s.whatsapp.net"));
        assert!(cfg.preserve_view_once_for("bob@s.whatsapp.net"));

        assert_eq!(
            cfg.call_block_for("spam@s.whatsapp.net", true),
            Some(CallBlockAction::Silence)
        );
        assert_eq!(
            cfg.call_block_for("unknown@s.whatsapp.net", false),
            Some(CallBlockAction::Reject)
        );
        assert_eq!(cfg.call_block_for("friend@s.whatsapp.net", true), None);

        settings.dnd_mode = true;
        assert!(!settings.worker_config().effective_always_online());
    }
}
