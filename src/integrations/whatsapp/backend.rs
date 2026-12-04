use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;

use crate::model::{
    Chat, ChatActivity, ChatId, Contact, Gif, GifError, GifPage, Message, PollDraft, StickerPack,
    StorageStats,
};
use crate::paths::AccountDirs;

pub(crate) mod picture_edit;

mod read_sync;
pub(crate) mod status_publisher;
pub(crate) mod sticker_import;
pub mod sticker_maker;
pub(crate) mod sticker_store;
mod worker;
pub use worker::{PINNED_CHATS, PLUS_PINNED_CHATS, host_owned_presence};

pub const PAGE: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageRemovalOutcome {
    Accepted,
    Uncertain,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LinkStatus {
    Starting,
    Unlinked {
        qr: Option<String>,
        pair_code: Option<String>,
        pairing_phone: Option<String>,
    },
    Connecting,
    Connected,
    Disconnected {
        reason: String,
    },
    PausedDnd,
    LoggedOut,
    Failed(String),
}

impl LinkStatus {
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected)
    }

    pub(crate) fn log_label(&self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Unlinked { .. } => "unlinked",
            Self::Connecting => "connecting",
            Self::Connected => "connected",
            Self::Disconnected { .. } => "disconnected",
            Self::PausedDnd => "paused (dnd)",
            Self::LoggedOut => "logged out",
            Self::Failed(_) => "failed",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LinkStatus;

    #[test]
    fn quitting_waits_for_the_runtime_only_until_the_deadline() {
        use std::time::{Duration, Instant};
        let (release, held) = std::sync::mpsc::channel::<()>();
        let (mut busy, _) = super::Backend::detached();
        busy.thread = Some(std::thread::spawn(move || {
            let _ = held.recv();
        }));
        assert!(!busy.wait_for_shutdown(Instant::now() + Duration::from_millis(50)));
        release.send(()).unwrap();

        let (mut done, _) = super::Backend::detached();
        done.thread = Some(std::thread::spawn(|| {}));
        assert!(done.wait_for_shutdown(Instant::now() + Duration::from_secs(60)));
        let (mut never_started, _) = super::Backend::detached();
        assert!(never_started.wait_for_shutdown(Instant::now()));
    }

    #[test]
    fn backend_waits_for_window_acknowledgement_before_touching_storage() {
        let directory = tempfile::tempdir().unwrap();
        let dirs = crate::paths::AppDirs::under(directory.path());
        let mut backend = super::Backend::spawn(dirs.as_account(), super::Waker::default());
        assert!(!dirs.session_db().exists());
        assert!(!dirs.archive_db().exists());
        backend.shutdown();
        assert!(!dirs.session_db().exists());
        assert!(!dirs.archive_db().exists());
    }

    #[test]
    fn link_logs_redact_pairing_credentials() {
        let qr = "qr-payload-that-links-an-account";
        let code = "12345678";
        let phone = "573001234567";
        let status = LinkStatus::Unlinked {
            qr: Some(qr.into()),
            pair_code: Some(code.into()),
            pairing_phone: Some(phone.into()),
        };

        let previous = format!("link: {status:?}");
        assert!(previous.contains(qr));
        assert!(previous.contains(code));
        assert!(previous.contains(phone));

        let current = format!("link: {}", status.log_label());
        assert_eq!(current, "link: unlinked");
        assert!(!current.contains(qr));
        assert!(!current.contains(code));
        assert!(!current.contains(phone));
    }
}

pub type PageKey = (i64, String);

#[derive(Clone, Debug)]
pub struct CreatedPoll {
    pub id: String,
    pub secret: Vec<u8>,
    pub creator: String,
    pub recipients: Vec<String>,
}

#[derive(Debug)]
pub struct SendTurn {
    pub done: tokio::sync::oneshot::Sender<()>,
    pub generation: u64,
    pub gate: crate::model::UploadGate,
}

#[derive(Debug)]
pub enum Command {
    FetchBlocklist,
    SetBlocked {
        chat: ChatId,
        blocked: bool,
    },
    BlocklistFetched {
        generation: u64,
        result: Result<Vec<ChatId>, ()>,
    },
    BlockedSet {
        generation: u64,
        chat: ChatId,
        blocked: bool,
        result: Result<(), ()>,
    },
    RefreshPoll {
        chat: ChatId,
        message: String,
    },
    PollHistoryFailed {
        chat: ChatId,
        message: String,
        requested: std::time::Instant,
    },
    CreatePoll {
        chat: ChatId,
        draft: PollDraft,
    },
    PollCreated {
        chat: ChatId,
        draft: PollDraft,
        result: Result<CreatedPoll, String>,
    },
    VotePoll {
        chat: ChatId,
        message: String,
        choices: Vec<usize>,
    },
    PollVoted {
        chat: ChatId,
        message: String,
        choices: Vec<usize>,
        at: i64,
        result: Result<String, String>,
    },
    SendContact {
        chat: ChatId,
        name: String,
        phone: String,
    },
    CreateEvent {
        chat: ChatId,
        name: String,
        description: Option<String>,
        start: i64,
        end: Option<i64>,
        place: Option<String>,
        call: bool,
    },
    EventCreated {
        chat: ChatId,
        content: crate::model::Content,
        result: Result<(String, Vec<u8>, String), String>,
    },
    RespondEvent {
        chat: ChatId,
        message: String,
        answer: crate::model::EventAnswer,
    },
    PollDecoded {
        vote: crate::archive::PollVote,
        choices: Option<Vec<usize>>,
    },
    SendText {
        chat: ChatId,
        text: String,
        quoting: Option<crate::model::ReplyTarget>,
        mentions: Vec<String>,
        preview: Option<crate::model::ComposedPreview>,
    },
    FetchLinkPreview {
        url: String,
    },
    SubscribePresence(Vec<ChatId>),
    Report {
        chat: ChatId,
        message: Option<String>,
    },
    FollowChannel {
        code: String,
    },
    CreateCallLink {
        video: bool,
    },
    FindUsername {
        username: String,
        key: Option<String>,
    },
    SetDefaultTimer(u32),
    ChannelPosts {
        chat: ChatId,
        posts: Vec<(String, u64, i64, bool, Vec<u8>)>,
    },
    ReplyToStatus {
        status: Box<crate::extras::StatusEntry>,
        text: String,
    },
    SendLocation {
        chat: ChatId,
        latitude: f64,
        longitude: f64,
        quoting: Option<crate::model::ReplyTarget>,
    },
    ReplyInteractive {
        chat: ChatId,
        message: String,
        button: usize,
        choice: Option<usize>,
    },
    Forward {
        from_chat: ChatId,
        messages: Vec<String>,
        to_chats: Vec<ChatId>,
    },
    ForwardLimit {
        from_chat: ChatId,
        messages: Vec<String>,
    },
    Composing {
        chat: ChatId,
        composing: bool,
    },
    SetChatExportAllowed(bool),
    ExportChat {
        request: u64,
        chat: ChatId,
        include_media: bool,
    },
    CancelChatExport,
    ChatExportTarget {
        request: u64,
        include_media: bool,
        target: Option<PathBuf>,
    },
    ChatExportProgress {
        request: u64,
        counts: crate::archive::chat_export::Counts,
    },
    ChatExportFinished {
        request: u64,
        result: Result<Option<(PathBuf, crate::archive::chat_export::Counts)>, String>,
    },
    SaveDraft {
        chat: ChatId,
        text: String,
    },
    MarkRead {
        chat: ChatId,
        receipts: bool,
        defer_receipts: bool,
    },
    MarkUnread(ChatId),
    WatchReceipts(Option<(ChatId, String)>),
    ReadSyncFinished {
        chat: ChatId,
        through: i64,
        success: bool,
    },
    UnreadSyncFinished {
        chat: ChatId,
        marked_at: i64,
        success: bool,
    },
    LoadChat {
        chat: ChatId,
        before: Option<PageKey>,
    },
    LoadPins(ChatId),
    FetchOlder {
        chat: ChatId,
        explicit: bool,
    },
    ReloadHistory {
        chat: ChatId,
        message: String,
    },
    SetHistoryPrefetch {
        on: bool,
        focused: Option<ChatId>,
    },
    LoadChatMedia {
        chat: ChatId,
        around: Option<String>,
    },
    Download {
        manual: bool,
        card: Option<usize>,
        chat: ChatId,
        message: String,
    },
    DownloadMotion {
        chat: ChatId,
        message: String,
    },
    DownloadStickerAudio {
        chat: ChatId,
        message: String,
    },
    FetchAvatar {
        id: String,
        full: bool,
    },
    LoadUntil {
        chat: ChatId,
        id: String,
        before: PageKey,
    },
    SearchMessages {
        query: String,
        kind: Option<String>,
    },
    SearchChatMessages {
        chat: ChatId,
        query: String,
        from: Option<i64>,
        until: Option<i64>,
    },
    SetStar {
        chat: ChatId,
        message: String,
        starred: bool,
    },
    LoadStarred,
    Starred {
        chat: ChatId,
        message: String,
        starred: bool,
        generation: u64,
        session: u64,
        result: Result<(), String>,
    },
    ListChatShared {
        chat: ChatId,
        request: u64,
    },
    EnsureChat {
        chat: ChatId,
        name: String,
    },
    OlderSent {
        chat: ChatId,
        serial: u64,
        request: String,
    },
    OlderFailed {
        chat: ChatId,
        serial: u64,
        error: String,
    },
    GroupInfoFailed {
        chat: ChatId,
        request_generation: u64,
        permanent: bool,
    },
    EditText {
        chat: ChatId,
        id: String,
        text: String,
        mentions: Vec<String>,
    },
    EditSettled {
        chat: ChatId,
        id: String,
        generation: u64,
        accepted: Result<(crate::model::Content, Vec<crate::model::MentionRef>), String>,
    },
    Revoke {
        chat: ChatId,
        id: String,
    },
    DeleteLocal {
        chat: ChatId,
        id: String,
    },
    MessageDeletedForMe {
        generation: u64,
        chat: ChatId,
        id: String,
        outcome: MessageRemovalOutcome,
    },
    PickFiles {
        chat: ChatId,
        documents: bool,
    },
    SendFiles {
        chat: ChatId,
        paths: Vec<PathBuf>,
        documents: bool,
        view_once: bool,
        caption: Option<String>,
        mentions: Vec<String>,
        quoting: Option<crate::model::ReplyTarget>,
    },
    SendVideoNote {
        chat: ChatId,
        path: PathBuf,
        quoting: Option<crate::model::ReplyTarget>,
    },
    SendImage {
        chat: ChatId,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        view_once: bool,
        caption: Option<String>,
        mentions: Vec<String>,
        quoting: Option<crate::model::ReplyTarget>,
    },
    SetMuted(ChatId, Option<i64>),
    SetLocked(ChatId, bool),
    CreateLabel {
        name: String,
        color_hex: String,
    },
    UpdateLabel {
        id: String,
        name: String,
        color_hex: String,
    },
    DeleteLabel(String),
    SetChatLabels {
        chat: ChatId,
        labels: Vec<String>,
    },
    SendVoice {
        chat: ChatId,
        samples: Vec<f32>,
        quoting: Option<crate::model::ReplyTarget>,
    },
    StartCall {
        chat: ChatId,
        video: bool,
        generation: u64,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    },
    InviteToCall(Vec<ChatId>),
    StartPeopleCall {
        people: Vec<ChatId>,
        video: bool,
        generation: u64,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    },
    JoinCallLink {
        token: String,
        video: bool,
        generation: u64,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    },
    AnswerCall,
    DeclineCall,
    HangupCall,
    SetCallMuted(bool),
    SetCallCamera(bool),
    SetCallMicrophone(Option<String>),
    SetCallSpeaker(Option<String>),
    SetCallCameraDevice(Option<String>),
    SetCallHand(bool),
    SendCallReaction(String),
    RefreshCallDevices,
    LoadCallLog,
    MarkPlayed {
        chat: ChatId,
        message: String,
        sender: String,
        receipts: bool,
    },
    SendSticker {
        chat: ChatId,
        path: PathBuf,
        quoting: Option<crate::model::ReplyTarget>,
    },
    SaveSticker {
        path: PathBuf,
    },
    FavoritePushed {
        hash: String,
        updated_at: i64,
        result: Result<Vec<u8>, String>,
    },
    FavoritesPushed,
    FavoritesRecovered {
        complete: bool,
    },
    FirstNamesRecovered {
        complete: bool,
    },
    StarsRecovered {
        complete: bool,
    },
    FavoriteFetched {
        hash: String,
        result: Result<PathBuf, String>,
    },
    RemoveRecentSticker {
        path: PathBuf,
    },
    ForgetSticker {
        path: PathBuf,
    },
    ImportStickerUrl {
        url: String,
    },
    PickStickerArchive,
    PickNotificationSound {
        mention: bool,
    },
    SetChatSound {
        chat: ChatId,
        sound: Option<crate::settings::NotificationSound>,
    },
    PickChatSound(ChatId),
    SetChatVoiceSpeed {
        chat: ChatId,
        speed: Option<f32>,
    },
    SetDisappearingTimer {
        chat: ChatId,
        seconds: u32,
    },
    TimerSet {
        chat: ChatId,
        session: u64,
        seconds: u32,
        result: Result<(String, i64), String>,
    },
    PickDownloadFolder,
    PickWallpaperImage,
    RemoveWallpaperImage,
    SetProfile {
        name: Option<String>,
        about: Option<String>,
    },
    PickProfilePicture,
    SetProfilePicture(Vec<u8>),
    SetGroupName {
        chat: ChatId,
        name: String,
    },
    SetGroupDescription {
        chat: ChatId,
        description: String,
    },
    PickGroupPicture(ChatId),
    SetGroupPicture {
        chat: ChatId,
        jpeg: Option<Vec<u8>>,
    },
    PickNewGroupPicture,
    CreateGroup {
        request: u64,
        subject: String,
        members: Vec<ChatId>,
        picture: Option<std::path::PathBuf>,
    },
    GroupCreated {
        request: u64,
        result: Result<CreatedGroup, crate::new_group::CreateFailure>,
        picture: Option<std::path::PathBuf>,
    },
    GroupInviteLink {
        chat: ChatId,
        reset: bool,
    },
    AddGroupMembers {
        chat: ChatId,
        members: Vec<ChatId>,
    },
    SetGroupPermission {
        chat: ChatId,
        permission: crate::group_admin::Permission,
        members: bool,
    },
    ChangeGroupMember {
        chat: ChatId,
        member: ChatId,
        change: crate::group_admin::MemberChange,
    },
    GroupManaged {
        chat: ChatId,
        answer: GroupAnswer,
    },
    GroupEdited {
        chat: ChatId,
        edit: GroupEdit,
        session: u64,
        result: Result<(), String>,
    },
    ProfileSaved {
        name: Option<String>,
        about: Option<String>,
        picture: bool,
    },
    SetDownloadFolder(Option<std::path::PathBuf>),
    SetKeepChatsArchived(bool),
    Resumed,
    SaveAttachmentAs {
        source: std::path::PathBuf,
        name: String,
    },
    AttachmentMissing {
        chat: ChatId,
        message: String,
        card: Option<usize>,
        path: PathBuf,
    },
    OpenLog(PathBuf),
    SaveAttachments {
        files: Vec<(std::path::PathBuf, String)>,
    },
    PrepareClipboardImage(PathBuf),
    DeleteStickerPack {
        dir: PathBuf,
    },
    StickerPackImported {
        result: Result<String, String>,
    },
    ViewStickerPack {
        chat: ChatId,
        message: String,
    },
    StickerPackViewed {
        result: Result<(StickerPack, String), String>,
    },
    AddStickerPack {
        dir: PathBuf,
        name: String,
    },
    SendStickerPack {
        chat: ChatId,
        dir: PathBuf,
    },
    PickStickerPicture,
    StickerPicturePicked {
        result: Result<(PathBuf, u32, u32, bool), String>,
    },
    MakeSticker {
        source: PathBuf,
        crop: crate::model::StickerCrop,
        transparent: bool,
        emojis: Vec<String>,
        chat: Option<ChatId>,
        quoting: Option<crate::model::ReplyTarget>,
    },
    StickerMade {
        result: Result<PathBuf, String>,
        chat: Option<ChatId>,
        quoting: Option<crate::model::ReplyTarget>,
    },
    PreparePicturePreview {
        target: crate::model::AttachmentId,
        width: usize,
        height: usize,
        rgba: Arc<Vec<u8>>,
    },
    PicturePreviewReady {
        target: crate::model::AttachmentId,
        image: Option<crate::pixels::ColorImage>,
    },
    InspectPicture {
        target: crate::model::AttachmentId,
        path: PathBuf,
    },
    PictureInspected {
        target: crate::model::AttachmentId,
        result: Result<(u32, u32), String>,
    },
    ApplyPictureEdit {
        target: crate::model::AttachmentId,
        source: crate::model::PictureSource,
        width: u32,
        height: u32,
        crop: crate::model::PictureCrop,
        turns: u8,
    },
    PictureEdited {
        target: crate::model::AttachmentId,
        result: Result<PathBuf, String>,
    },
    CreateStickerPack {
        name: String,
    },
    SetStickerPack {
        pack: PathBuf,
        sticker: PathBuf,
        member: bool,
    },
    SaveContact {
        id: String,
        full_name: String,
        first_name: Option<String>,
        to_phone: bool,
    },
    ContactSaved {
        generation: u64,
        id: String,
        name: String,
        first_name: Option<String>,
        error: Option<String>,
    },
    NewContact {
        request: u64,
        phone: String,
        full_name: Option<String>,
        first_name: Option<String>,
        to_phone: bool,
    },
    ContactChecked {
        generation: u64,
        request: u64,
        phone: String,
        full_name: Option<String>,
        first_name: Option<String>,
        to_phone: bool,
        registered: Result<Option<String>, String>,
    },
    SendGif {
        chat: ChatId,
        gif: Gif,
        quoting: Option<crate::model::ReplyTarget>,
    },
    SearchGifs {
        query: String,
        key: String,
        offset: usize,
        request: u64,
    },
    FetchGifAnimation {
        id: String,
        url: String,
        extension: String,
    },
    RecentStickers,
    React {
        chat: ChatId,
        message: String,
        emoji: String,
    },
    SetArchived(ChatId, bool),
    Archived {
        chat: ChatId,
        archived: bool,
        at: i64,
        request: u64,
        result: Result<(), ()>,
    },
    LeaveGroup {
        chat: ChatId,
        archive: bool,
    },
    DeleteChat(ChatId),
    ChatDeleted {
        chat: ChatId,
        deleted: bool,
        through: i64,
    },
    ClearChat(ChatId),
    ChatCleared {
        chat: ChatId,
        cleared: bool,
        through: i64,
    },
    SetPinned(ChatId, bool),
    SetMessagePinned {
        chat: ChatId,
        message: String,
        pinned: bool,
    },
    MessagePinned {
        chat: ChatId,
        message: String,
        pinned: bool,
        at: i64,
        generation: u64,
        session: u64,
        expires_at: i64,
        result: Result<(), String>,
    },
    SetFavorite(ChatId, bool),
    FavoritesSent {
        through: i64,
        at: i64,
        success: bool,
    },
    PairWithPhone(String),
    Unlink,
    RemoveAccount,
    Reconnect,
    Relink,
    SetProxy(String),
    StartOverArchive,
    SetOnline(bool),
    Shutdown,
    Sent {
        chat: ChatId,
        id: String,
        error: Option<String>,
    },
    DownloadPreview {
        chat: ChatId,
        message: String,
    },
    PreviewReady {
        chat: ChatId,
        id: String,
        thumbnail: Option<Vec<u8>>,
    },
    Downloaded {
        card: Option<usize>,
        chat: ChatId,
        id: String,
        result: Result<PathBuf, String>,
    },
    MotionDownloaded {
        chat: ChatId,
        id: String,
        result: Result<PathBuf, String>,
    },
    StickerAudioDownloaded {
        chat: ChatId,
        id: String,
        result: Result<PathBuf, String>,
    },
    StickerFetched {
        hash: String,
        result: Result<PathBuf, String>,
    },
    AvatarFetched {
        id: String,
        full: bool,
        path: Option<PathBuf>,
    },
    AvatarFailed {
        id: String,
        full: bool,
    },
    MeInfo {
        about: Option<String>,
    },
    MeUsername(Option<(String, Option<String>)>),
    GifResults {
        query: String,
        offset: usize,
        request: u64,
        results: Result<GifPage, GifError>,
    },
    GifAnimated {
        id: String,
        path: Option<PathBuf>,
    },
    LoadStorageStats {
        token: u64,
    },
    ClearMediaCache {
        token: u64,
    },
    StorageMeasured {
        stats: Option<StorageStats>,
        token: u64,
        cleared: bool,
    },
    Picked {
        chat: ChatId,
        paths: Vec<PathBuf>,
        documents: bool,
    },
    Outbound {
        chat: ChatId,
        row: Box<Message>,
        raw: Vec<u8>,
        turn: Option<SendTurn>,
    },
    LearnNumbers(Vec<(String, String)>),
    GroupRecipients {
        chat: ChatId,
        id: String,
        recipients: Vec<String>,
        lids: Vec<(String, String)>,
        stored: tokio::sync::mpsc::UnboundedSender<bool>,
    },
    GroupInfo {
        chat: ChatId,
        request_generation: u64,
        name: Option<String>,
        description: String,
        description_generation: u64,
        participants: Vec<String>,
        read_only: bool,
        ephemeral_expiration: Option<u32>,
        ephemeral_setting_timestamp: Option<i64>,
        leave_generation: u64,
        info_locked: bool,
        admin: bool,
        subject_generation: u64,
        settings: crate::model::GroupSettings,
        settings_generation: u64,
    },
    PairCode {
        result: Result<String, String>,
    },
    ReceiptsPrivacy {
        disabled: bool,
    },
    AccountPrivacy {
        values: Vec<(crate::privacy::PrivacyKind, crate::privacy::PrivacyChoice)>,
        failed: bool,
    },
    FetchAccountPrivacy,
    SetAccountPrivacy {
        kind: crate::privacy::PrivacyKind,
        choice: crate::privacy::PrivacyChoice,
    },
    AccountPrivacySaved {
        kind: crate::privacy::PrivacyKind,
    },
    AccountPrivacyFailed {
        kind: crate::privacy::PrivacyKind,
    },
    ChannelMutes(Vec<(String, bool)>),
    ChannelGone(ChatId),
    ChannelLearned {
        chat: ChatId,
        name: String,
        can_post: bool,
    },
    ChannelRoles(Vec<(String, bool)>),
    CreateChannel {
        name: String,
        description: String,
    },
    UpdateChannel {
        chat: ChatId,
        name: Option<String>,
        description: Option<String>,
        picture: Option<Vec<u8>>,
    },
    ChannelEdited {
        chat: ChatId,
        name: Option<String>,
        description: Option<String>,
    },
    DeleteChannel(ChatId),
    ChannelDeleted(ChatId),
    ChannelNames {
        generation: u64,
        names: Vec<(String, String)>,
    },
    ChannelPictures(Option<Vec<(ChatId, ChannelPicture)>>),
    PreviewInvite(String),
    LoadCommunities,
    LoadStatusPrivacy,
    CreateCommunity {
        name: String,
        description: String,
    },
    SetStatusPrivacy {
        audience: crate::model::StatusAudience,
        people: Vec<ChatId>,
    },
    JoinCommunityGroup {
        community: ChatId,
        group: ChatId,
    },
    CommunityGroupJoined {
        group: ChatId,
        result: Result<(), String>,
    },
    JoinInvite(String),
    InviteJoined {
        code: String,
        result: Result<(ChatId, bool), String>,
    },
    PickStickerSource(crate::model::StickerSourceKind),
    StickerSourcePicked(Result<crate::model::StickerSourceInspection, String>),
    CreateSticker {
        source: PathBuf,
        kind: crate::model::StickerSourceKind,
        crop: crate::model::StickerCrop,
        transparent: bool,
        trim_start: f32,
        trim_duration: f32,
        include_audio: bool,
        pack_name: String,
        emojis: Vec<String>,
    },
    StickerCreated(Result<(PathBuf, bool, usize, Option<PathBuf>), String>),
    PreviewStickerLive {
        source: PathBuf,
        crop: crate::model::StickerCrop,
        trim_start: f32,
        trim_duration: f32,
        include_audio: bool,
    },
    StickerLivePreview(Result<(PathBuf, Option<PathBuf>), String>),
    SeekStickerPreviewFrame {
        source: PathBuf,
        at: f32,
    },
    StickerPreviewFrame(PathBuf),
    AddCreatedStickerToWhatsApp(PathBuf),
    SyncStickers,
    StickersSynced {
        complete: bool,
        manual: bool,
    },
    SetExtrasConfig(crate::extras::ExtrasConfig),
    FlushDeferredReceipts(ChatId),
    MarkStatusViewed {
        id: String,
        sender: String,
    },
    ForwardWithOptions {
        from_chat: ChatId,
        messages: Vec<String>,
        to_chats: Vec<ChatId>,
        strip_tag: bool,
        audio_as_voice: bool,
    },
    ForwardAudioAsVoice {
        from_chat: ChatId,
        message_id: String,
        to_chats: Vec<ChatId>,
    },
    SendVoiceWithEffect {
        chat: ChatId,
        samples: Vec<f32>,
        quoting: Option<crate::model::ReplyTarget>,
        effect: crate::voice::VoiceEffect,
    },
    PreviewVoiceEffect {
        samples: Vec<f32>,
        effect: crate::voice::VoiceEffect,
    },
    PublishStatusText {
        text: String,
        background_argb: Option<u32>,
        font: i32,
        recipients_override: Option<Vec<ChatId>>,
    },
    PublishStatusVoice {
        samples: Vec<f32>,
        background_argb: u32,
        recipients_override: Option<Vec<ChatId>>,
    },
    PublishStatusMedia {
        path: PathBuf,
        caption: Option<String>,
        hd: bool,
        segment_secs: u32,
        recipients_override: Option<Vec<ChatId>>,
    },
    PreviewSelectiveCleanup {
        filter: crate::archive::cleanup::SelectiveCleanFilter,
    },
    ExecuteSelectiveCleanup {
        filter: crate::archive::cleanup::SelectiveCleanFilter,
    },
    CancelDownload {
        chat: ChatId,
        message: String,
        card: Option<usize>,
    },
    PauseDownloads(bool),
    SetDownloadRules(crate::extras::DownloadRules),
    SetMediaVisibility(std::collections::HashSet<ChatId>),
    ChangeGroupMembers {
        chat: ChatId,
        members: Vec<ChatId>,
        change: crate::group_admin::MemberChange,
    },
    GroupMembersManaged {
        chat: ChatId,
        change: crate::group_admin::MemberChange,
        result: Result<Vec<MemberAnswer>, crate::group_admin::Failure>,
    },
    FetchGroupJoinRequests(ChatId),
    HandleGroupJoinRequest {
        chat: ChatId,
        participant: ChatId,
        approve: bool,
    },
    RefreshGroupInfo(ChatId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum UsernameResult {
    Found { chat: ChatId, name: String },
    KeyRequired,
    NotFound,
    Failed(String),
}

#[derive(Debug)]
pub enum Event {
    Blocklist {
        state: crate::blocking::Blocklist,
        error: Option<crate::blocking::Failure>,
    },
    BlocklistMapped {
        from: ChatId,
        to: ChatId,
        chats: Vec<Chat>,
        state: crate::blocking::Blocklist,
    },
    LinkPreviewsDisabled(bool),
    LinkPreview {
        url: String,
        preview: Option<crate::model::ComposedPreview>,
    },
    InteractiveReplyState {
        chat: ChatId,
        message: String,
        pending: bool,
    },
    PollCreated {
        chat: ChatId,
        error: Option<String>,
    },
    ForwardLimit {
        from_chat: ChatId,
        messages: Vec<String>,
        limit: usize,
    },
    PollVoted {
        chat: ChatId,
        message: String,
        error: Option<String>,
    },
    Link(LinkStatus),
    Me {
        id: String,
        lid: Option<String>,
        name: Option<String>,
        about: Option<String>,
    },
    Chats(Vec<Chat>),
    Labels(Vec<crate::model::Label>),
    Drafts(Vec<(ChatId, String)>),
    Stars {
        chat: ChatId,
        ids: Vec<String>,
    },
    StarChanged {
        chat: ChatId,
        message: String,
        starred: bool,
        local: bool,
    },
    StarredList(Vec<crate::archive::Starred>),
    ChatHits {
        chat: ChatId,
        query: String,
        from: Option<i64>,
        until: Option<i64>,
        messages: Vec<Message>,
        truncated: bool,
    },
    ChatShared {
        request: u64,
        result: Result<crate::model::ChatMedia, String>,
    },
    ChatSharedChanged(ChatId),
    ChatMedia {
        chat: ChatId,
        around: Option<String>,
        items: Vec<crate::model::MediaItem>,
    },
    ChatUpdated(Box<Chat>),
    Pins {
        chat: ChatId,
        items: Vec<crate::archive::Pinned>,
    },
    PinChanged {
        chat: ChatId,
        message: String,
        pinned: bool,
    },
    Messages {
        chat: ChatId,
        messages: Vec<Message>,
        older: bool,
        complete: bool,
    },
    HistoryUnavailable {
        chat: ChatId,
        error: String,
    },
    MessageUpdated(Box<Message>),
    Reacted {
        chat: ChatId,
        id: String,
        sender: String,
        emoji: String,
    },
    ChatExportProgress {
        request: u64,
        counts: crate::archive::chat_export::Counts,
    },
    ChatExportFinished {
        request: u64,
        result: Result<Option<(PathBuf, crate::archive::chat_export::Counts)>, String>,
    },
    StorageStats {
        stats: Option<StorageStats>,
        token: u64,
        cleared: bool,
    },
    Picked {
        chat: ChatId,
        paths: Vec<PathBuf>,
        documents: bool,
    },
    Incoming {
        chat: ChatId,
        message: Box<Message>,
    },
    Contacts(Vec<Contact>),
    MemberLabels(Vec<(ChatId, String, String)>),
    IdAliases(Vec<(String, String)>),
    SearchHits {
        query: String,
        messages: Vec<Message>,
    },
    Typing {
        chat: ChatId,
        sender: String,
        activity: Option<ChatActivity>,
    },
    Presence {
        id: String,
        online: bool,
        last_seen: Option<i64>,
    },
    Avatar {
        id: String,
        full: bool,
        path: Option<PathBuf>,
    },
    MessageDeleted {
        chat: ChatId,
        id: String,
    },
    ChatRemoved {
        chat: ChatId,
    },
    ChatCleared {
        chat: ChatId,
        through: i64,
    },
    Gifs {
        query: String,
        offset: usize,
        request: u64,
        results: Result<GifPage, GifError>,
    },
    GifAnimated {
        id: String,
        path: Option<PathBuf>,
    },
    StickerPicture {
        path: PathBuf,
        width: u32,
        height: u32,
        transparent: bool,
    },
    PicturePreviewReady {
        target: crate::model::AttachmentId,
        image: Option<crate::pixels::ColorImage>,
    },
    PictureInspected {
        target: crate::model::AttachmentId,
        result: Result<(u32, u32), String>,
    },
    PictureEdited {
        target: crate::model::AttachmentId,
        result: Result<PathBuf, String>,
    },
    StickerPackPreview(Result<(StickerPack, String), String>),
    Stickers {
        favorites: Vec<PathBuf>,
        packs: Vec<StickerPack>,
        recent: Vec<PathBuf>,
        received: Vec<PathBuf>,
        emojis: std::collections::HashMap<PathBuf, Vec<String>>,
    },
    Media {
        card: Option<usize>,
        chat: ChatId,
        message: String,
        result: Result<PathBuf, String>,
    },
    DownloadProgress {
        chat: ChatId,
        message: String,
        percent: u8,
    },
    PreviewCached {
        chat: ChatId,
        message: String,
        thumbnail: Vec<u8>,
    },
    UploadProgress {
        id: u64,
        gate: crate::model::UploadGate,
        chat: ChatId,
        name: String,
        percent: u8,
        seconds_left: Option<u32>,
    },
    UploadEnded {
        id: u64,
    },
    Motion {
        chat: ChatId,
        message: String,
        result: Result<PathBuf, String>,
    },
    StickerAudio {
        chat: ChatId,
        message: String,
        result: Result<PathBuf, String>,
    },
    Syncing(bool),
    SyncProgress(u32),
    OlderFetched {
        chat: ChatId,
        more: bool,
        silent: bool,
    },
    ReceiptsPrivacy {
        disabled: bool,
    },
    AccountPrivacy {
        values: Vec<(crate::privacy::PrivacyKind, crate::privacy::PrivacyChoice)>,
        failed: bool,
    },
    AccountPrivacySaved {
        kind: crate::privacy::PrivacyKind,
    },
    AccountPrivacyFailed {
        kind: crate::privacy::PrivacyKind,
    },
    PinLimit(usize),
    Receipts(crate::model::MessageReceipts),
    ChatSoundPicked {
        chat: ChatId,
        path: std::path::PathBuf,
    },
    DownloadFolderPicked(std::path::PathBuf),
    WallpaperImagePicked(Result<std::path::PathBuf, String>),
    NotificationSoundPicked {
        mention: bool,
        path: std::path::PathBuf,
    },
    InvitePreview {
        code: String,
        result: Result<crate::model::InviteInfo, String>,
    },
    Communities(Result<Vec<crate::model::Community>, String>),
    StatusPrivacy {
        audience: crate::model::StatusAudience,
        people: Vec<ChatId>,
    },
    CommunityGroupJoined {
        group: ChatId,
        result: Result<(), String>,
    },
    InviteJoined {
        code: String,
        result: Result<(ChatId, bool), String>,
    },
    NewGroupPicture(Result<std::path::PathBuf, String>),
    GroupInviteLink {
        chat: ChatId,
        reset: bool,
        result: Result<crate::group_admin::InviteLink, crate::group_admin::Failure>,
    },
    GroupMembersAdded {
        chat: ChatId,
        result: Result<crate::group_admin::Added, crate::group_admin::Failure>,
    },
    GroupPermissionSaved {
        chat: ChatId,
        permission: crate::group_admin::Permission,
        result: Result<(), crate::group_admin::Failure>,
    },
    GroupMemberChanged {
        chat: ChatId,
        member: ChatId,
        change: crate::group_admin::MemberChange,
        result: Result<(), crate::group_admin::Failure>,
    },
    GroupCreated {
        request: u64,
        result: Result<crate::new_group::Created, crate::new_group::CreateFailure>,
    },
    ContactFailed {
        request: u64,
        error: String,
    },
    ContactReady {
        request: u64,
        id: String,
        name: Option<String>,
    },
    Call(Box<crate::calls::CallUpdate>),
    PhoneOnlyCall(Box<crate::calls::CallUpdate>),
    CallDevices(Box<crate::calls::DeviceList>),
    CallLog(Vec<Message>),
    CallVideo {
        local: Option<Arc<crate::pixels::ColorImage>>,
        remote: Option<Arc<crate::pixels::ColorImage>>,
        from: Option<String>,
    },
    Info(String),
    ClipboardImage(Result<crate::model::DecodedImage, String>),
    StickerSourcePicked(Result<crate::model::StickerSourceInspection, String>),
    StickerCreated(Result<(PathBuf, bool, usize, Option<PathBuf>), String>),
    StickerLivePreview(Result<(PathBuf, Option<PathBuf>), String>),
    StickerPreviewFrame(PathBuf),
    StickerAddedToWhatsApp(PathBuf),
    StickerSyncing(bool),
    SendRefused {
        chat: ChatId,
        quoting: Option<crate::model::ReplyTarget>,
        unsent: Unsent,
        reason: Refusal,
    },
    AccountRemoved,
    DefaultTimer(u32),
    CallLinkCreated {
        url: String,
        token: String,
        video: bool,
    },
    OwnUsername {
        username: Option<String>,
        key: Option<String>,
    },
    ChannelCreated {
        chat: ChatId,
    },
    UsernameFound {
        username: String,
        result: UsernameResult,
    },
    ArchiveFailed {
        archived: bool,
        failure: ArchiveFailure,
    },
    Error(String),
    GroupSaving {
        chat: ChatId,
        saving: bool,
    },
    TimerSaving {
        chat: ChatId,
        saving: bool,
    },
    MessageRevokeBlocked {
        chat: ChatId,
        id: String,
    },
    StatusUpdate(crate::extras::StatusEntry),
    StatusesSeen(Vec<String>),
    StatusViewed {
        ids: Vec<String>,
        viewer: ChatId,
        at: i64,
    },
    StatusRevoked {
        id: String,
    },
    VoiceEffectPreviewReady {
        effect: crate::voice::VoiceEffect,
        result: Result<Vec<f32>, String>,
    },
    StatusPublishProgress {
        part: usize,
        total: usize,
    },
    StatusPublished(Result<usize, String>),
    SelectiveCleanupPreview(Result<crate::archive::cleanup::SelectiveCleanupPreview, String>),
    SelectiveCleanupDone(Result<crate::archive::cleanup::SelectiveCleanupResult, String>),
    DownloadsSnapshot(Vec<crate::extras::DownloadItemSnapshot>),
    GroupJoinRequests {
        chat: ChatId,
        result: Result<Vec<crate::model::GroupJoinRequest>, String>,
    },
    GroupJoinRequestHandled {
        chat: ChatId,
        participant: ChatId,
        approve: bool,
        result: Result<(), String>,
    },
    GroupMembersChanged {
        chat: ChatId,
        change: crate::group_admin::MemberChange,
        succeeded: Vec<ChatId>,
        failed: Vec<(ChatId, String)>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupEdit {
    Name(String),
    Description(String),
    Picture { removed: bool },
    Timer(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupAnswer {
    Link {
        reset: bool,
        result: Result<crate::group_admin::InviteLink, crate::group_admin::Failure>,
    },
    Added(Result<Vec<MemberAnswer>, crate::group_admin::Failure>),
    Permission {
        permission: crate::group_admin::Permission,
        members: bool,
        result: Result<(), crate::group_admin::Failure>,
    },
    Member {
        member: ChatId,
        change: crate::group_admin::MemberChange,
        result: Result<Vec<MemberAnswer>, crate::group_admin::Failure>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberAnswer {
    pub id: ChatId,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreatedGroup {
    pub chat: ChatId,
    pub subject: String,
    pub participants: Vec<String>,
    pub admin: bool,
    pub info_locked: bool,
    pub read_only: bool,
    pub settings: crate::model::GroupSettings,
    pub created_at: i64,
    pub unadded: Vec<ChatId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelPicture {
    pub full: Option<String>,
    pub preview: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveFailure {
    Offline,
    Read,
    Sync,
    Write,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Blocked,
    Offline,
    QuoteUnavailable,
    UnsupportedViewOnce,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Unsent {
    Text(String),
    Location {
        latitude: f64,
        longitude: f64,
    },
    Voice(Vec<f32>),
    Files {
        paths: Vec<PathBuf>,
        documents: bool,
        view_once: bool,
        caption: Option<String>,
    },
    Image {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        view_once: bool,
        caption: Option<String>,
    },
    Sticker,
    Gif,
}

#[derive(Clone)]
pub struct Waker(Arc<dyn Fn() + Send + Sync>);

impl Waker {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(wake))
    }

    pub fn wake(&self) {
        (self.0)();
    }
}

impl Default for Waker {
    fn default() -> Self {
        Self::new(|| {})
    }
}

impl std::fmt::Debug for Waker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Waker")
    }
}

pub struct Backend {
    startup: Option<tokio::sync::oneshot::Sender<()>>,
    commands: mpsc::UnboundedSender<Command>,
    events: std::sync::mpsc::Receiver<Event>,
    thread: Option<std::thread::JoinHandle<()>>,
    offline: bool,
    #[cfg(any(test, feature = "demo"))]
    demo_commands: Option<std::sync::Mutex<Vec<Command>>>,
    #[cfg(any(test, feature = "demo"))]
    demo_events: Option<std::sync::mpsc::Sender<Event>>,
    #[cfg(any(test, feature = "demo"))]
    demo_waker: Waker,
}

impl Backend {
    pub fn spawn(dirs: AccountDirs, waker: Waker) -> Self {
        Self::spawn_with_extras(dirs, waker, crate::extras::ExtrasConfig::default())
    }

    pub fn spawn_with_extras(
        dirs: AccountDirs,
        waker: Waker,
        initial_extras: crate::extras::ExtrasConfig,
    ) -> Self {
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("conversations-runtime")
            .enable_all()
            .build()
            .expect("unable to start the async runtime");
        let worker_commands = command_tx.clone();
        let (startup, started) = tokio::sync::oneshot::channel();
        let thread = std::thread::Builder::new()
            .name("conversations-backend".to_string())
            .spawn(move || {
                runtime.block_on(async move {
                    if started.await.is_ok() {
                        worker::run(
                            dirs,
                            event_tx,
                            worker_commands,
                            command_rx,
                            waker,
                            initial_extras,
                        )
                        .await;
                    }
                });
                runtime.shutdown_timeout(Duration::from_secs(3));
            })
            .expect("unable to start the backend thread");

        Self {
            startup: Some(startup),
            commands: command_tx,
            events: event_rx,
            thread: Some(thread),
            offline: false,
            #[cfg(any(test, feature = "demo"))]
            demo_commands: None,
            #[cfg(any(test, feature = "demo"))]
            demo_events: None,
            #[cfg(any(test, feature = "demo"))]
            demo_waker: Waker::default(),
        }
    }

    pub fn detached() -> (Self, std::sync::mpsc::Sender<Event>) {
        let (command_tx, _command_rx) = mpsc::unbounded_channel();
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        (
            Self {
                startup: None,
                commands: command_tx,
                events: event_rx,
                thread: None,
                offline: true,
                #[cfg(any(test, feature = "demo"))]
                demo_commands: None,
                #[cfg(any(test, feature = "demo"))]
                demo_events: Some(event_tx.clone()),
                #[cfg(any(test, feature = "demo"))]
                demo_waker: Waker::default(),
            },
            event_tx,
        )
    }

    #[cfg(test)]
    pub(crate) fn detached_with_startup() -> (Self, tokio::sync::oneshot::Receiver<()>) {
        let (mut backend, _) = Self::detached();
        let (startup, started) = tokio::sync::oneshot::channel();
        backend.startup = Some(startup);
        (backend, started)
    }

    #[cfg(test)]
    pub(crate) fn recording() -> (Self, mpsc::UnboundedReceiver<Command>) {
        let (backend, inbox, _) = Self::recording_with_events();
        (backend, inbox)
    }

    #[cfg(test)]
    pub(crate) fn recording_with_events() -> (
        Self,
        mpsc::UnboundedReceiver<Command>,
        std::sync::mpsc::Sender<Event>,
    ) {
        let (mut backend, events) = Self::detached();
        let (commands, inbox) = mpsc::unbounded_channel();
        backend.commands = commands;
        backend.offline = false;
        (backend, inbox, events)
    }

    pub fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
    }

    pub fn is_offline(&self) -> bool {
        self.offline
    }

    pub fn send(&self, command: Command) {
        if self.offline && !matches!(command, Command::Shutdown) {
            #[cfg(any(test, feature = "demo"))]
            if let Command::PreparePicturePreview {
                target,
                width,
                height,
                rgba,
            } = &command
                && let Some(events) = &self.demo_events
            {
                let (target, width, height, rgba) = (*target, *width, *height, Arc::clone(rgba));
                let events = events.clone();
                let waker = self.demo_waker.clone();
                std::thread::Builder::new()
                    .name("demo-picture-preview".into())
                    .spawn(move || {
                        let image = picture_edit::preview(width, height, &rgba);
                        let _ = events.send(Event::PicturePreviewReady { target, image });
                        waker.wake();
                    })
                    .ok();
                return;
            }
            #[cfg(any(test, feature = "demo"))]
            if let Some(commands) = &self.demo_commands {
                commands
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .push(command);
            }
            return;
        }
        let _ = self.commands.send(command);
    }

    #[cfg(any(test, feature = "demo"))]
    pub(crate) fn record_demo_commands(&mut self) {
        assert!(self.offline && self.thread.is_none());
        self.demo_commands = Some(Default::default());
    }

    #[cfg(any(test, feature = "demo"))]
    pub(crate) fn take_demo_commands(&self) -> Vec<Command> {
        self.demo_commands
            .as_ref()
            .map_or_else(Vec::new, |commands| {
                std::mem::take(&mut *commands.lock().unwrap_or_else(|p| p.into_inner()))
            })
    }

    #[cfg(any(test, feature = "demo"))]
    pub(crate) fn deliver_demo_event(&self, event: Event) {
        if let Some(events) = &self.demo_events {
            let _ = events.send(event);
            self.demo_waker.wake();
        }
    }

    pub fn poll(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    pub fn take_startup(&mut self) -> Option<tokio::sync::oneshot::Sender<()>> {
        self.startup.take()
    }

    pub fn request_shutdown(&mut self) {
        self.startup.take();
        self.send(Command::Shutdown);
    }

    pub fn shutdown(&mut self) {
        self.request_shutdown();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    pub fn wait_for_shutdown(&mut self, deadline: Instant) -> bool {
        let Some(thread) = self.thread.take() else {
            return true;
        };
        while !thread.is_finished() {
            if Instant::now() >= deadline {
                log::warn!("the backend was still busy when Conversations quit");
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = thread.join();
        true
    }
}
