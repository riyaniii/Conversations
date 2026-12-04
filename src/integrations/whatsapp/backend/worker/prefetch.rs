use crate::model::{Chat, ChatId, ChatKind};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

pub const HISTORY_GAP: Duration = Duration::from_secs(300);
pub const HISTORY_MAX_PAGES: u32 = 5;
const HISTORY_MAX_TIMEOUTS: u32 = 3;
const RECENT_LIMIT: usize = 10;

struct HistoryRetry {
    failures: u32,
    due: Instant,
}

#[derive(Default)]
pub(super) struct State {
    pub on: bool,
    pub focused: Option<ChatId>,
    queue: VecDeque<ChatId>,
    pages: HashMap<ChatId, u32>,
    exhausted: HashSet<ChatId>,
    rebuild: bool,
    history_due: Option<Instant>,
    history_failures: u32,
    history_retries: HashMap<ChatId, HistoryRetry>,
    history_chat: Option<ChatId>,
}

impl State {
    pub fn configure(&mut self, on: bool, focused: Option<ChatId>) {
        if on != self.on || focused != self.focused {
            self.rebuild = true;
        }
        self.on = on;
        self.focused = focused;
        if !on {
            self.queue.clear();
        }
    }

    pub fn on_connected(&mut self) {
        self.exhausted.clear();
        self.history_failures = 0;
        self.history_retries.clear();
        self.history_due = None;
        self.rebuild = true;
    }

    pub fn reset_session(&mut self) {
        let on = self.on;
        *self = Self::default();
        self.on = on;
        self.rebuild = on;
    }

    pub fn needs_chats(&self) -> bool {
        self.rebuild
    }

    pub fn set_chats(&mut self, chats: &[Chat]) {
        let wanted = targets(chats, self.on, self.focused.as_deref());
        let exhausted = &self.exhausted;
        let pages = &self.pages;
        let retries = &self.history_retries;
        let askable = |chat: &ChatId| {
            !exhausted.contains(chat)
                && pages.get(chat).copied().unwrap_or(0) < HISTORY_MAX_PAGES
                && retries
                    .get(chat)
                    .is_none_or(|retry| retry.failures < HISTORY_MAX_TIMEOUTS)
        };
        self.queue
            .retain(|chat| wanted.contains(chat) && askable(chat));
        for chat in wanted {
            if !self.queue.contains(&chat) && askable(&chat) {
                self.queue.push_back(chat);
            }
        }
        self.rebuild = false;
        self.promote_focused();
    }

    fn may_ask(&self, chat: &ChatId) -> bool {
        !self.exhausted.contains(chat)
            && self.pages.get(chat).copied().unwrap_or(0) < HISTORY_MAX_PAGES
            && self
                .history_retries
                .get(chat)
                .is_none_or(|retry| retry.failures < HISTORY_MAX_TIMEOUTS)
    }

    fn promote_focused(&mut self) {
        let Some(focused) = self.focused.clone() else {
            return;
        };
        if let Some(position) = self.queue.iter().position(|chat| *chat == focused) {
            self.queue.remove(position);
            self.queue.push_front(focused);
        }
    }

    pub fn next_history(&self, now: Instant, phone_busy: bool) -> Option<ChatId> {
        if !self.on || phone_busy || self.history_chat.is_some() {
            return None;
        }
        if self.history_due.is_some_and(|due| now < due) {
            return None;
        }
        self.queue
            .iter()
            .find(|chat| {
                self.may_ask(chat)
                    && self
                        .history_retries
                        .get(*chat)
                        .is_none_or(|retry| now >= retry.due)
            })
            .cloned()
    }

    pub fn start_history(&mut self, chat: ChatId) {
        self.history_chat = Some(chat);
    }

    pub fn promote(&mut self, chat: &str) {
        if self.history_chat.as_deref() == Some(chat) {
            self.history_chat = None;
        }
    }

    pub fn holds(&self, chat: &str) -> bool {
        self.queue.iter().any(|queued| queued == chat)
    }

    pub fn touch(&mut self) {
        self.rebuild = true;
    }

    pub fn finish_history(&mut self, chat: &str, more: bool, now: Instant) -> bool {
        if self.history_chat.as_deref() != Some(chat) {
            return false;
        }
        self.history_chat = None;
        self.history_failures = 0;
        self.history_retries.remove(chat);
        self.history_due = Some(now + HISTORY_GAP);
        self.count_page(chat);
        if more {
            self.rotate(chat);
        } else {
            self.exhausted.insert(chat.to_owned());
            self.leave(chat);
        }
        true
    }

    pub fn answered_late(&mut self, chat: &str) {
        if self.history_retries.remove(chat).is_some() {
            self.touch();
        }
    }

    pub fn timeout_history(&mut self, chat: &str, now: Instant) -> bool {
        if self.history_chat.as_deref() != Some(chat) {
            return false;
        }
        self.history_chat = None;
        let retry = self
            .history_retries
            .entry(chat.to_owned())
            .or_insert(HistoryRetry {
                failures: 0,
                due: now,
            });
        retry.failures = retry.failures.saturating_add(1);
        let shift = (retry.failures - 1).min(5);
        let delay = (30 * (1_u64 << shift)).min(900);
        retry.due = now + Duration::from_secs(delay);
        self.history_due = Some(now + HISTORY_GAP);
        self.rotate(chat);
        true
    }

    pub fn fail_history(&mut self, chat: &str, now: Instant) -> bool {
        if self.history_chat.as_deref() != Some(chat) {
            return false;
        }
        self.history_chat = None;
        self.history_failures = self.history_failures.saturating_add(1);
        let shift = (self.history_failures - 1).min(5);
        let delay = (30 * (1_u64 << shift)).min(900);
        self.history_due = Some(now + Duration::from_secs(delay));
        self.rotate(chat);
        true
    }

    pub fn forget_chat(&mut self, chat: &str) {
        if self.history_chat.as_deref() == Some(chat) {
            self.history_chat = None;
        }
        self.queue.retain(|queued| queued != chat);
        self.pages.remove(chat);
        self.exhausted.remove(chat);
        self.history_retries.remove(chat);
    }

    fn count_page(&mut self, chat: &str) {
        let pages = self.pages.entry(chat.to_owned()).or_insert(0);
        *pages = pages.saturating_add(1);
    }

    pub fn defer(&mut self, chat: &str) {
        self.rotate(chat);
    }

    pub fn exhaust(&mut self, chat: &str) {
        self.exhausted.insert(chat.to_owned());
        self.leave(chat);
    }

    fn rotate(&mut self, chat: &str) {
        self.leave(chat);
        if self.may_ask(&chat.to_owned()) {
            self.queue.push_back(chat.to_owned());
        }
    }

    fn leave(&mut self, chat: &str) {
        self.queue.retain(|queued| queued != chat);
    }
}

pub(super) fn targets(chats: &[Chat], on: bool, focused: Option<&str>) -> Vec<ChatId> {
    if !on {
        return Vec::new();
    }
    let chats: Vec<&Chat> = chats
        .iter()
        .filter(|chat| ChatKind::from_id(&chat.id) != ChatKind::Broadcast)
        .collect();
    let mut out = Vec::new();
    if let Some(id) = focused
        && chats.iter().any(|chat| chat.id == id)
    {
        out.push(id.to_owned());
    }
    let mut pinned: Vec<&Chat> = chats.iter().copied().filter(|chat| chat.pinned).collect();
    pinned.sort_by_key(|chat| std::cmp::Reverse(chat.pinned_at));
    for chat in pinned {
        push_unique(&mut out, &chat.id);
    }
    let mut recent: Vec<&Chat> = chats
        .iter()
        .copied()
        .filter(|chat| !chat.pinned && !chat.archived)
        .collect();
    recent.sort_by_key(|chat| std::cmp::Reverse(chat.last_activity));
    for chat in recent.into_iter().take(RECENT_LIMIT) {
        push_unique(&mut out, &chat.id);
    }
    out
}

fn push_unique(out: &mut Vec<ChatId>, id: &str) {
    if !out.iter().any(|known| known == id) {
        out.push(id.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: &str, last_activity: i64, pinned: bool, pinned_at: i64, archived: bool) -> Chat {
        let mut chat = Chat::new(id.into(), id.into());
        chat.last_activity = last_activity;
        chat.pinned = pinned;
        chat.pinned_at = pinned_at;
        chat.archived = archived;
        chat
    }

    #[test]
    fn a_chat_leaves_the_queue_at_the_page_cap() {
        let mut state = State::default();
        state.configure(true, Some("a".into()));
        state.set_chats(&[chat("a", 1, false, 0, false)]);
        let mut now = Instant::now();
        let mut asked = 0;
        while let Some(chat) = state.next_history(now, false) {
            state.start_history(chat.clone());
            assert!(state.finish_history(&chat, true, now));
            asked += 1;
            assert!(asked <= HISTORY_MAX_PAGES + 1, "the cap has to hold");
            now += HISTORY_GAP;
        }
        assert_eq!(asked, HISTORY_MAX_PAGES);
        assert!(
            state.next_history(now, false).is_none(),
            "the chat is done for the session"
        );
    }

    #[test]
    fn a_failing_chat_goes_to_the_back_of_the_queue() {
        let mut state = State::default();
        state.configure(true, None);
        state.set_chats(&[
            chat("a", 30, false, 0, false),
            chat("b", 20, false, 0, false),
            chat("c", 10, false, 0, false),
        ]);
        let now = Instant::now();
        assert_eq!(state.next_history(now, false).as_deref(), Some("a"));
        state.start_history("a".into());
        assert!(state.fail_history("a", now));
        assert_eq!(
            state
                .next_history(now + Duration::from_secs(30), false)
                .as_deref(),
            Some("b"),
            "the chat that did not answer does not hold the head"
        );
        state.start_history("b".into());
        assert!(state.fail_history("b", now + Duration::from_secs(30)));
        assert_eq!(
            state
                .next_history(now + Duration::from_secs(90), false)
                .as_deref(),
            Some("c"),
            "the second failure backs off longer, and the chat behind it is not held up"
        );
        state.start_history("c".into());
        assert!(state.finish_history("c", true, now + Duration::from_secs(90)));
        assert_eq!(
            state
                .next_history(now + Duration::from_secs(90) + HISTORY_GAP, false)
                .as_deref(),
            Some("a"),
            "a chat comes back after its backoff, behind the others"
        );
    }

    #[test]
    fn silent_chats_do_not_extend_the_gap_for_other_chats() {
        let mut state = State::default();
        state.configure(true, None);
        let chats: Vec<_> = (0..8)
            .map(|index| chat(&format!("chat-{index}"), 8 - index, false, 0, false))
            .collect();
        state.set_chats(&chats);
        let mut now = Instant::now();
        for index in 0..7 {
            let id = format!("chat-{index}");
            assert_eq!(state.next_history(now, false).as_deref(), Some(id.as_str()));
            state.start_history(id.clone());
            assert!(state.timeout_history(&id, now));
            assert!(
                state
                    .next_history(now + HISTORY_GAP - Duration::from_millis(1), false)
                    .is_none()
            );
            now += HISTORY_GAP;
        }
        assert_eq!(state.next_history(now, false).as_deref(), Some("chat-7"));
    }

    #[test]
    fn send_failures_keep_the_account_backoff() {
        let mut state = State::default();
        state.configure(true, None);
        state.set_chats(&[chat("a", 2, false, 0, false), chat("b", 1, false, 0, false)]);
        let mut now = Instant::now();
        for delay in [30, 60, 120] {
            let id = state.next_history(now, false).unwrap();
            state.start_history(id.clone());
            assert!(state.fail_history(&id, now));
            now += Duration::from_secs(delay);
            assert!(
                state
                    .next_history(now - Duration::from_millis(1), false)
                    .is_none()
            );
        }
        assert!(state.next_history(now, false).is_some());
        assert!(state.history_retries.is_empty());
    }

    #[test]
    fn successful_pages_reset_only_their_own_chat() {
        let mut state = State::default();
        state.configure(true, None);
        state.set_chats(&[chat("a", 2, false, 0, false), chat("b", 1, false, 0, false)]);
        let now = Instant::now();
        state.start_history("a".into());
        assert!(state.timeout_history("a", now));
        state.start_history("b".into());
        assert!(state.timeout_history("b", now + HISTORY_GAP));
        state.start_history("a".into());
        assert!(state.timeout_history("a", now + HISTORY_GAP * 2));
        state.start_history("b".into());
        assert!(state.finish_history("b", true, now + HISTORY_GAP * 3));
        assert!(!state.history_retries.contains_key("b"));
        assert_eq!(state.history_retries["a"].failures, 2);
        assert_eq!(
            state.history_retries["a"].due,
            now + HISTORY_GAP * 2 + Duration::from_secs(60)
        );
        assert_eq!(
            state.next_history(now + HISTORY_GAP * 5, false).as_deref(),
            Some("a")
        );
    }

    #[test]
    fn repeated_timeouts_pause_only_their_chat_until_reconnect() {
        let mut state = State::default();
        state.configure(true, None);
        let chats = [chat("a", 2, false, 0, false), chat("b", 1, false, 0, false)];
        state.set_chats(&chats);
        let mut now = Instant::now();
        for _ in 0..HISTORY_MAX_TIMEOUTS {
            state.start_history("a".into());
            assert!(state.timeout_history("a", now));
            now += Duration::from_secs(900);
        }
        state.configure(false, None);
        assert!(state.next_history(now, false).is_none());
        state.configure(true, Some("a".into()));
        state.set_chats(&chats);
        assert!(!state.holds("a"));
        assert!(!state.exhausted.contains("a"));
        assert_eq!(state.next_history(now, false).as_deref(), Some("b"));
        assert!(state.next_history(now, true).is_none());
        state.on_connected();
        state.set_chats(&chats);
        assert_eq!(state.next_history(now, false).as_deref(), Some("a"));
    }

    #[test]
    fn a_late_answer_reopens_only_its_chats_timeout_pause() {
        let mut state = State::default();
        state.configure(true, None);
        let chats = [chat("a", 2, false, 0, false), chat("b", 1, false, 0, false)];
        state.set_chats(&chats);
        let mut now = Instant::now();
        for _ in 0..HISTORY_MAX_TIMEOUTS {
            state.start_history("a".into());
            assert!(state.timeout_history("a", now));
            now += Duration::from_secs(900);
        }
        assert!(!state.holds("a"));
        state.start_history("b".into());
        assert!(state.fail_history("b", now));
        let due = state.history_due;
        now += Duration::from_secs(30);
        assert_eq!(state.next_history(now, false).as_deref(), Some("b"));
        state.start_history("b".into());
        state.answered_late("a");
        assert!(state.needs_chats());
        assert_eq!(state.history_failures, 1);
        assert_eq!(state.history_due, due);
        state.set_chats(&chats);
        assert!(state.holds("a"));
        assert!(state.next_history(now, false).is_none());
        assert!(state.finish_history("b", true, now));
        assert_eq!(
            state.next_history(now + HISTORY_GAP, false).as_deref(),
            Some("a")
        );
        assert!(
            !state.pages.contains_key("a"),
            "a late page does not spend the page budget"
        );
    }

    #[test]
    fn forgetting_a_chat_removes_its_retry_and_rejects_stale_failures() {
        let mut state = State::default();
        state.configure(true, None);
        let chats = [chat("a", 2, false, 0, false), chat("b", 1, false, 0, false)];
        state.set_chats(&chats);
        let now = Instant::now();
        state.start_history("a".into());
        assert!(!state.timeout_history("b", now));
        assert!(state.history_retries.is_empty());
        assert!(state.timeout_history("a", now));
        state.forget_chat("a");
        assert!(!state.history_retries.contains_key("a"));
        state.start_history("b".into());
        assert!(!state.timeout_history("a", now));
        assert!(!state.history_retries.contains_key("a"));
        assert!(state.finish_history("b", true, now));
        state.set_chats(&chats);
        assert_eq!(
            state.next_history(now + HISTORY_GAP, false).as_deref(),
            Some("b")
        );
        state.defer("b");
        assert_eq!(
            state.next_history(now + HISTORY_GAP, false).as_deref(),
            Some("a")
        );
    }

    #[test]
    fn a_chat_the_phone_has_no_more_of_leaves_the_queue() {
        let mut state = State::default();
        state.configure(true, None);
        state.set_chats(&[
            chat("a", 30, false, 0, false),
            chat("b", 20, false, 0, false),
        ]);
        let now = Instant::now();
        state.start_history("a".into());
        assert!(state.finish_history("a", false, now));
        assert_eq!(
            state.next_history(now + HISTORY_GAP, false).as_deref(),
            Some("b")
        );
        state.start_history("b".into());
        assert!(state.finish_history("b", false, now + HISTORY_GAP));
        assert!(
            state
                .next_history(now + Duration::from_secs(60), false)
                .is_none(),
            "nothing is left to ask"
        );
        state.on_connected();
        state.set_chats(&[
            chat("a", 30, false, 0, false),
            chat("b", 20, false, 0, false),
        ]);
        assert_eq!(
            state
                .next_history(now + Duration::from_secs(60), false)
                .as_deref(),
            Some("a")
        );
    }

    #[test]
    fn the_chat_list_refreshes_the_queue_without_undoing_the_rotation() {
        let mut state = State::default();
        state.configure(true, None);
        state.set_chats(&[
            chat("a", 30, false, 0, false),
            chat("b", 20, false, 0, false),
        ]);
        assert!(!state.needs_chats(), "the list has just been read");
        let now = Instant::now();
        state.start_history("a".into());
        assert!(state.finish_history("a", true, now));
        state.set_chats(&[
            chat("a", 30, false, 0, false),
            chat("b", 20, false, 0, false),
            chat("new", 40, false, 0, false),
        ]);
        assert_eq!(
            state.next_history(now + HISTORY_GAP, false).as_deref(),
            Some("b"),
            "the chat that already had its page waits"
        );
        state.set_chats(&[
            chat("b", 20, false, 0, false),
            chat("new", 40, false, 0, false),
        ]);
        assert!(
            !state.queue.contains(&"a".to_owned()),
            "a chat that is gone is not asked again"
        );
    }

    #[test]
    fn targets_put_focused_then_pinned_then_recent() {
        let chats = vec![
            chat("pin-low", 1, true, 1, false),
            chat("pin-high", 2, true, 9, false),
            chat("old", 10, false, 0, false),
            chat("focus", 50, false, 0, false),
            chat("archived", 90, false, 0, true),
            chat("r1", 40, false, 0, false),
        ];
        assert!(targets(&chats, false, Some("focus")).is_empty());
        assert_eq!(
            targets(&chats, true, Some("focus")),
            vec![
                "focus".to_owned(),
                "pin-high".to_owned(),
                "pin-low".to_owned(),
                "r1".to_owned(),
                "old".to_owned(),
            ]
        );
        assert_eq!(
            targets(&chats, true, None),
            vec![
                "pin-high".to_owned(),
                "pin-low".to_owned(),
                "focus".to_owned(),
                "r1".to_owned(),
                "old".to_owned(),
            ],
            "with nothing open the recent order decides"
        );
    }

    #[test]
    fn recent_order_keeps_every_pin_and_ten_unpinned() {
        let mut chats = vec![chat("pin", 1, true, 1, false)];
        for index in 0..12 {
            chats.push(chat(&format!("r{index}"), 100 - index, false, 0, false));
        }
        let ids = targets(&chats, true, None);
        assert_eq!(ids[0], "pin");
        assert_eq!(ids.len(), 11);
        assert!(!ids.iter().any(|id| id == "r10" || id == "r11"));
    }

    #[test]
    fn history_waits_for_user_and_backs_off_on_failure() {
        let mut state = State::default();
        state.configure(true, None);
        state.set_chats(&[chat("a", 2, false, 0, false), chat("b", 1, false, 0, false)]);
        let now = Instant::now();
        assert!(state.next_history(now, true).is_none());
        assert_eq!(state.next_history(now, false).as_deref(), Some("a"));
        state.start_history("a".into());
        assert!(state.next_history(now, false).is_none());
        assert!(state.fail_history("a", now));
        assert!(state.next_history(now, false).is_none());
        assert_eq!(
            state
                .next_history(now + Duration::from_secs(30), false)
                .as_deref(),
            Some("b"),
            "the failed chat went to the back"
        );
        state.start_history("b".into());
        assert!(state.finish_history("b", false, now + Duration::from_secs(30)));
        assert!(
            state
                .next_history(now + Duration::from_secs(31), false)
                .is_none(),
            "the gap after a page still holds"
        );
        assert_eq!(
            state
                .next_history(now + Duration::from_secs(30) + HISTORY_GAP, false)
                .as_deref(),
            Some("a"),
            "and comes back after its backoff"
        );
    }

    #[test]
    fn a_foreign_history_ack_does_not_advance_the_queue() {
        let mut state = State::default();
        state.configure(true, Some("a".into()));
        state.set_chats(&[chat("a", 1, false, 0, false)]);
        state.start_history("a".into());
        assert!(!state.finish_history("other", true, Instant::now()));
        assert!(
            state.next_history(Instant::now(), false).is_none(),
            "the request in flight still holds the turn"
        );
    }

    #[test]
    fn a_focused_chat_that_is_gone_is_not_asked_for() {
        let chats = vec![chat("a", 1, false, 0, false)];
        assert_eq!(
            targets(&chats, true, Some("gone")),
            vec!["a".to_owned()],
            "the chat that is gone is skipped, the others still have a turn"
        );
        assert_eq!(targets(&chats, true, Some("a")), vec!["a".to_owned()]);
    }

    #[test]
    fn turning_the_switch_off_stops_the_queue() {
        let mut state = State::default();
        state.configure(true, None);
        state.set_chats(&[chat("a", 1, false, 0, false)]);
        let now = Instant::now();
        assert_eq!(state.next_history(now, false).as_deref(), Some("a"));
        state.start_history("a".into());
        state.configure(false, None);
        assert!(state.next_history(now, false).is_none());
        assert!(
            state.finish_history("a", true, now),
            "the request that was in flight is still the one that answers"
        );
        assert!(state.next_history(now + HISTORY_GAP, false).is_none());
    }

    #[test]
    fn opening_another_chat_moves_the_pump_to_it() {
        let mut state = State::default();
        state.configure(true, Some("a".into()));
        state.set_chats(&[chat("a", 1, false, 0, false), chat("b", 2, false, 0, false)]);
        assert!(!state.needs_chats());
        state.configure(true, Some("b".into()));
        assert!(
            state.needs_chats(),
            "the wanted chats changed, so the queue is built again"
        );
        state.set_chats(&[chat("a", 1, false, 0, false), chat("b", 2, false, 0, false)]);
        assert_eq!(
            state.next_history(Instant::now(), false).as_deref(),
            Some("b"),
            "the chat that is open is asked first"
        );
    }

    #[test]
    fn a_relink_forgets_the_pages_of_the_session() {
        let mut state = State::default();
        state.configure(true, Some("a".into()));
        state.set_chats(&[chat("a", 1, false, 0, false)]);
        let now = Instant::now();
        for _ in 0..HISTORY_MAX_PAGES {
            state.start_history("a".into());
            assert!(state.finish_history("a", true, now));
        }
        assert!(state.next_history(now + HISTORY_GAP, false).is_none());
        state.reset_session();
        assert!(state.on, "the switch survived the relink");
        assert_eq!(
            state.focused, None,
            "the app has no chat open after a relink either"
        );
        assert!(state.needs_chats(), "the queue is built again");
        state.set_chats(&[chat("a", 1, false, 0, false)]);
        assert_eq!(
            state.next_history(now + HISTORY_GAP, false).as_deref(),
            Some("a"),
            "the new session may ask again"
        );
    }

    #[test]
    fn reconnect_keeps_the_inflight_chat_so_the_timeout_rotates_it() {
        let mut state = State::default();
        state.configure(true, None);
        state.set_chats(&[
            chat("a", 30, false, 0, false),
            chat("b", 20, false, 0, false),
        ]);
        let now = Instant::now();
        let first = state.next_history(now, false).unwrap();
        assert_eq!(first, "a");
        state.start_history(first.clone());
        state.on_connected();
        assert_eq!(state.history_chat.as_deref(), Some("a"));
        assert!(state.fail_history("a", now));
        assert_eq!(
            state
                .next_history(now + Duration::from_secs(31), false)
                .as_deref(),
            Some("b")
        );
    }

    #[test]
    fn a_promoted_request_stops_being_the_backgrounds() {
        let mut state = State::default();
        state.configure(true, None);
        state.set_chats(&[chat("a", 1, false, 0, false), chat("b", 2, false, 0, false)]);
        let now = Instant::now();
        state.start_history("a".into());
        state.promote("a");
        assert!(
            !state.finish_history("a", true, now),
            "the page the reader waits for is not the background's"
        );
        assert!(
            state.next_history(now, false).is_some(),
            "the pump is free to ask the next chat"
        );
    }

    #[test]
    fn a_failed_request_does_not_spend_the_page_budget() {
        let mut state = State::default();
        state.configure(true, None);
        state.set_chats(&[chat("a", 1, false, 0, false), chat("b", 2, false, 0, false)]);
        let mut now = Instant::now();
        for _ in 0..(HISTORY_MAX_PAGES * 3) {
            state.start_history("a".into());
            assert!(state.fail_history("a", now));
            now += Duration::from_secs(900);
        }
        assert!(state.may_ask(&"a".to_owned()), "the budget is untouched");
    }

    #[test]
    fn the_open_chat_is_promoted_after_the_rebuild() {
        let mut state = State::default();
        state.configure(true, None);
        state.set_chats(&[chat("a", 1, false, 0, false), chat("b", 2, false, 0, false)]);
        state.configure(true, Some("c".into()));
        state.set_chats(&[
            chat("a", 1, false, 0, false),
            chat("b", 2, false, 0, false),
            chat("c", 3, false, 0, false),
        ]);
        assert_eq!(
            state.next_history(Instant::now(), false).as_deref(),
            Some("c"),
            "the chat that is open is asked first"
        );
    }
    #[test]
    fn defer_moves_the_head_behind_the_others() {
        let mut state = State::default();
        state.configure(true, None);
        state.set_chats(&[
            chat("a", 30, false, 0, false),
            chat("b", 20, false, 0, false),
        ]);
        let now = Instant::now();
        assert_eq!(state.next_history(now, false).as_deref(), Some("a"));
        state.defer("a");
        assert_eq!(state.next_history(now, false).as_deref(), Some("b"));
    }

    #[test]
    fn an_exhausted_chat_leaves_the_queue() {
        let mut state = State::default();
        state.configure(true, None);
        state.set_chats(&[chat("a", 2, false, 0, false), chat("b", 1, false, 0, false)]);
        state.exhaust("a");
        let now = Instant::now();
        assert_eq!(state.next_history(now, false).as_deref(), Some("b"));
        state.set_chats(&[chat("a", 2, false, 0, false), chat("b", 1, false, 0, false)]);
        assert!(!state.holds("a"), "a new chat list does not bring it back");
    }

    #[test]
    fn channels_are_never_asked() {
        let chats = vec![
            chat("1@newsletter", 9, true, 9, false),
            chat("status@broadcast", 8, false, 0, false),
            chat("a@s.whatsapp.net", 1, false, 0, false),
        ];
        assert_eq!(
            targets(&chats, true, Some("1@newsletter")),
            vec!["a@s.whatsapp.net".to_owned()]
        );
    }
}
