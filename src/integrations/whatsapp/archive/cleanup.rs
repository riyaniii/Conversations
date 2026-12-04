use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;

use rusqlite::{params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};

use super::{Archive, Batch, Result};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectiveCleanFilter {
    #[serde(default)]
    pub chat: Option<String>,
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub older_than_days: Option<u32>,
    #[serde(default)]
    pub sender: Option<String>,
    #[serde(default)]
    pub from_me_only: bool,
    #[serde(default)]
    pub exclude_starred: bool,
    #[serde(default)]
    pub exclude_pinned: bool,
    #[serde(default)]
    pub delete_media_files: bool,
    #[serde(default)]
    pub prevent_replay: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectiveCleanupPreview {
    pub message_count: usize,
    pub media_count: usize,
    pub estimated_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectiveCleanupResult {
    pub deleted_messages: usize,
    pub deleted_media_files: usize,
    pub freed_bytes: u64,
    pub affected_chats: Vec<String>,
    pub media_paths: Vec<PathBuf>,
}

const SECONDS_PER_DAY: i64 = 86_400;

fn build_filter_clause(filter: &SelectiveCleanFilter, now_secs: i64) -> (String, Vec<Value>) {
    let mut clauses: Vec<String> = Vec::new();
    let mut values: Vec<Value> = Vec::new();

    if let Some(chat) = filter
        .chat
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        values.push(Value::Text(chat.to_owned()));
        clauses.push(format!("m.chat = ?{}", values.len()));
    }

    let kinds: Vec<String> = filter
        .kinds
        .iter()
        .map(|k| k.trim().to_ascii_lowercase())
        .filter(|k| !k.is_empty())
        .collect();
    if !kinds.is_empty() {
        let mut placeholders = Vec::with_capacity(kinds.len());
        for kind in kinds {
            values.push(Value::Text(kind));
            placeholders.push(format!("?{}", values.len()));
        }
        clauses.push(format!(
            "json_valid(m.content) AND lower(json_extract(m.content, '$.kind')) IN ({})",
            placeholders.join(", ")
        ));
    }

    if let Some(days) = filter.older_than_days {
        let cutoff = now_secs.saturating_sub(i64::from(days).saturating_mul(SECONDS_PER_DAY));
        values.push(Value::Integer(cutoff));
        clauses.push(format!("m.timestamp < ?{}", values.len()));
    }

    if let Some(sender) = filter
        .sender
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        values.push(Value::Text(sender.to_owned()));
        clauses.push(format!("m.sender = ?{}", values.len()));
    }

    if filter.from_me_only {
        clauses.push("m.from_me = 1".to_owned());
    }

    if filter.exclude_starred {
        clauses.push(
            "NOT EXISTS (SELECT 1 FROM stars s WHERE s.chat = m.chat AND s.id = m.id AND s.starred = 1)"
                .to_owned(),
        );
    }

    if filter.exclude_pinned {
        values.push(Value::Integer(now_secs));
        clauses.push(format!(
            "NOT EXISTS (SELECT 1 FROM message_pins p WHERE p.chat = m.chat AND p.id = m.id AND p.pinned = 1 AND p.expires_at > ?{})",
            values.len()
        ));
    }

    let where_clause = if clauses.is_empty() {
        "1 = 1".to_owned()
    } else {
        clauses.join(" AND ")
    };
    (where_clause, values)
}

fn dedup_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::with_capacity(paths.len());
    let mut unique = Vec::with_capacity(paths.len());
    for path in paths {
        if seen.insert(path.clone()) {
            unique.push(path);
        }
    }
    unique
}

impl Archive {
    pub fn preview_selective_cleanup(
        &self,
        filter: &SelectiveCleanFilter,
        now_secs: i64,
    ) -> Result<SelectiveCleanupPreview> {
        let (where_clause, values) = build_filter_clause(filter, now_secs);
        let message_count: i64 = self.connection.query_row(
            &format!("SELECT COUNT(*) FROM messages m WHERE {where_clause}"),
            params_from_iter(values.iter()),
            |row| row.get(0),
        )?;
        if message_count <= 0 {
            return Ok(SelectiveCleanupPreview::default());
        }

        let candidate_media =
            dedup_paths(self.cached_media(&where_clause, params_from_iter(values.iter()))?);
        let reclaimable_media = if candidate_media.is_empty() {
            Vec::new()
        } else {
            let surviving_filter = format!("NOT coalesce(({where_clause}), 0)");
            let surviving: HashSet<PathBuf> = self
                .cached_media(&surviving_filter, params_from_iter(values.iter()))?
                .into_iter()
                .collect();
            candidate_media
                .into_iter()
                .filter(|path| !surviving.contains(path))
                .collect()
        };

        let estimated_bytes = reclaimable_media
            .iter()
            .filter_map(|path| std::fs::metadata(path).ok())
            .filter(|meta| meta.is_file())
            .fold(0u64, |acc, meta| acc.saturating_add(meta.len()));

        Ok(SelectiveCleanupPreview {
            message_count: usize::try_from(message_count).unwrap_or(0),
            media_count: reclaimable_media.len(),
            estimated_bytes,
        })
    }

    pub fn execute_selective_cleanup(
        &self,
        filter: &SelectiveCleanFilter,
        now_secs: i64,
        account_pn: Option<&str>,
    ) -> Result<SelectiveCleanupResult> {
        let (where_clause, values) = build_filter_clause(filter, now_secs);
        let transaction = Batch::begin(&self.connection)?;

        let matched: Vec<(String, String)> = {
            let mut stmt = transaction.prepare(&format!(
                "SELECT m.chat, m.id FROM messages m WHERE {where_clause}"
            ))?;
            let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            rows.collect::<Result<Vec<_>>>()?
        };

        if matched.is_empty() {
            transaction.commit()?;
            return Ok(SelectiveCleanupResult::default());
        }

        let candidate_media = if filter.delete_media_files {
            dedup_paths(self.cached_media(&where_clause, params_from_iter(values.iter()))?)
        } else {
            Vec::new()
        };

        let mut affected_set = BTreeSet::new();
        for (chat, _) in &matched {
            affected_set.insert(chat.clone());
        }

        let replay_account = if filter.prevent_replay {
            account_pn.map(str::trim).filter(|s| !s.is_empty())
        } else {
            None
        };

        let mut insert_removal = transaction.prepare(
            "INSERT INTO message_removals (account, chat, id)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(chat, id) DO UPDATE SET account = excluded.account",
        )?;
        let mut delete_message =
            transaction.prepare("DELETE FROM messages WHERE chat = ?1 AND id = ?2")?;
        let mut delete_pending = transaction
            .prepare("DELETE FROM pending_message_removals WHERE chat = ?1 AND id = ?2")?;
        let mut delete_star =
            transaction.prepare("DELETE FROM stars WHERE chat = ?1 AND id = ?2")?;
        let mut delete_pin =
            transaction.prepare("DELETE FROM message_pins WHERE chat = ?1 AND id = ?2")?;

        let mut deleted_messages = 0usize;
        for (chat, id) in &matched {
            if let Some(account) = replay_account {
                insert_removal.execute(params![account, chat, id])?;
            }
            deleted_messages += delete_message.execute(params![chat, id])?;
            delete_pending.execute(params![chat, id])?;
            delete_star.execute(params![chat, id])?;
            delete_pin.execute(params![chat, id])?;
        }
        drop(insert_removal);
        drop(delete_message);
        drop(delete_pending);
        drop(delete_star);
        drop(delete_pin);

        let mut recompute_chat = transaction.prepare(
            "UPDATE chats
             SET unread = MIN(
                     unread,
                     (SELECT COUNT(*) FROM messages
                      WHERE chat = ?1 AND from_me = 0 AND id NOT LIKE 'zapfast-timer-%'
                        AND timestamp > COALESCE(read_through, 0))
                 ),
                 last_activity = COALESCE(
                     (SELECT MAX(timestamp) FROM messages WHERE chat = ?1),
                     0
                 )
             WHERE id = ?1",
        )?;
        for chat in &affected_set {
            recompute_chat.execute(params![chat])?;
        }
        drop(recompute_chat);

        let unreferenced_media = if candidate_media.is_empty() {
            Vec::new()
        } else {
            let surviving: HashSet<PathBuf> = self.cached_media("1 = 1", [])?.into_iter().collect();
            candidate_media
                .into_iter()
                .filter(|path| !surviving.contains(path))
                .collect()
        };

        transaction.commit()?;

        let mut deleted_media_files = 0usize;
        let mut freed_bytes = 0u64;
        if filter.delete_media_files {
            for path in &unreferenced_media {
                if let Ok(meta) = std::fs::metadata(path)
                    && meta.is_file()
                {
                    let size = meta.len();
                    if std::fs::remove_file(path).is_ok() {
                        deleted_media_files += 1;
                        freed_bytes = freed_bytes.saturating_add(size);
                    }
                }
            }
        }

        Ok(SelectiveCleanupResult {
            deleted_messages,
            deleted_media_files,
            freed_bytes,
            affected_chats: affected_set.into_iter().collect(),
            media_paths: unreferenced_media,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::tests::message;
    use crate::model::{Content, Media, MediaState};

    const NOW: i64 = 1_750_000_000;

    fn image_message(
        chat: &str,
        id: &str,
        timestamp: i64,
        from_me: bool,
        path: Option<PathBuf>,
    ) -> crate::model::Message {
        let mut msg = message(chat, id, timestamp, from_me);
        msg.content = Content::Image {
            caption: Some("pic".into()),
            media: Media {
                mime: "image/jpeg".into(),
                size: 128,
                width: Some(100),
                height: Some(100),
                album: None,
                path,
                view_once: false,
                state: MediaState::Idle,
            },
            motion: None,
        };
        msg
    }

    fn video_message(
        chat: &str,
        id: &str,
        timestamp: i64,
        from_me: bool,
        path: Option<PathBuf>,
    ) -> crate::model::Message {
        let mut msg = message(chat, id, timestamp, from_me);
        msg.content = Content::Video {
            caption: None,
            media: Media {
                mime: "video/mp4".into(),
                size: 512,
                width: Some(640),
                height: Some(360),
                album: None,
                path,
                view_once: false,
                state: MediaState::Idle,
            },
            seconds: Some(10),
            gif: false,
            note: false,
        };
        msg
    }

    #[test]
    fn filters_by_chat_kind_age_sender_and_from_me() {
        let archive = Archive::in_memory().unwrap();
        let chat_a = "alice@s.whatsapp.net";
        let chat_b = "bob@s.whatsapp.net";
        archive.ensure_chat(chat_a, "Alice").unwrap();
        archive.ensure_chat(chat_b, "Bob").unwrap();

        let old_ts = NOW - 40 * SECONDS_PER_DAY;
        let recent_ts = NOW - 5 * SECONDS_PER_DAY;

        let mut old_text = message(chat_a, "m1", old_ts, false);
        old_text.sender = chat_a.into();
        let mut old_img = image_message(chat_a, "m2", old_ts, false, None);
        old_img.sender = chat_a.into();
        let mut old_me_img = image_message(chat_a, "m3", old_ts, true, None);
        old_me_img.sender = "me@s.whatsapp.net".into();
        let mut recent_img = image_message(chat_a, "m4", recent_ts, false, None);
        recent_img.sender = chat_a.into();
        let mut other_chat_img = image_message(chat_b, "m5", old_ts, false, None);
        other_chat_img.sender = chat_b.into();

        for msg in [
            &old_text,
            &old_img,
            &old_me_img,
            &recent_img,
            &other_chat_img,
        ] {
            archive.insert_message(msg, None).unwrap();
        }

        let filter = SelectiveCleanFilter {
            chat: Some(chat_a.into()),
            kinds: vec!["image".into()],
            older_than_days: Some(30),
            sender: Some(chat_a.into()),
            ..Default::default()
        };
        let preview = archive.preview_selective_cleanup(&filter, NOW).unwrap();
        assert_eq!(preview.message_count, 1);

        let result = archive
            .execute_selective_cleanup(&filter, NOW, None)
            .unwrap();
        assert_eq!(result.deleted_messages, 1);
        assert_eq!(result.affected_chats, vec![chat_a.to_owned()]);
        assert!(archive.message(chat_a, "m2").unwrap().is_none());
        assert!(archive.message(chat_a, "m1").unwrap().is_some());
        assert!(archive.message(chat_a, "m3").unwrap().is_some());
        assert!(archive.message(chat_a, "m4").unwrap().is_some());
        assert!(archive.message(chat_b, "m5").unwrap().is_some());

        let from_me_filter = SelectiveCleanFilter {
            from_me_only: true,
            ..Default::default()
        };
        let res2 = archive
            .execute_selective_cleanup(&from_me_filter, NOW, None)
            .unwrap();
        assert_eq!(res2.deleted_messages, 1);
        assert!(archive.message(chat_a, "m3").unwrap().is_none());
    }

    #[test]
    fn excludes_active_stars_and_pins_only_and_cleans_deleted_stars_and_pins() {
        let archive = Archive::in_memory().unwrap();
        let chat = "group@g.us";
        archive.ensure_chat(chat, "Team").unwrap();

        for id in ["starred", "unstarred", "pinned", "expired_pin", "plain"] {
            archive
                .insert_message(&message(chat, id, NOW - 1000, false), None)
                .unwrap();
        }
        archive.star(chat, "starred", NOW - 500).unwrap();
        archive.star(chat, "unstarred", NOW - 500).unwrap();
        archive.unstar(chat, "unstarred", NOW - 400).unwrap();
        archive.pin(chat, "pinned", NOW - 500, NOW + 3600).unwrap();
        archive
            .pin(chat, "expired_pin", NOW - 500, NOW - 10)
            .unwrap();

        let filter = SelectiveCleanFilter {
            chat: Some(chat.into()),
            exclude_starred: true,
            exclude_pinned: true,
            ..Default::default()
        };
        let preview = archive.preview_selective_cleanup(&filter, NOW).unwrap();
        assert_eq!(preview.message_count, 3);

        let res = archive
            .execute_selective_cleanup(&filter, NOW, None)
            .unwrap();
        assert_eq!(res.deleted_messages, 3);
        assert!(archive.message(chat, "starred").unwrap().is_some());
        assert!(archive.message(chat, "pinned").unwrap().is_some());
        assert!(archive.message(chat, "unstarred").unwrap().is_none());
        assert!(archive.message(chat, "expired_pin").unwrap().is_none());
        assert!(archive.message(chat, "plain").unwrap().is_none());

        let purge_all = SelectiveCleanFilter {
            chat: Some(chat.into()),
            ..Default::default()
        };
        let res2 = archive
            .execute_selective_cleanup(&purge_all, NOW, None)
            .unwrap();
        assert_eq!(res2.deleted_messages, 2);
        assert!(archive.starred_ids(chat).unwrap().is_empty());
        assert!(archive.pinned_ids(chat, NOW).unwrap().is_empty());
    }

    #[test]
    fn media_deletion_respects_flag_and_shared_references() {
        let dir = tempfile::tempdir().unwrap();
        let img_a = dir.path().join("a.jpg");
        let img_shared = dir.path().join("shared.jpg");
        let vid_b = dir.path().join("b.mp4");
        std::fs::write(&img_a, vec![1u8; 300]).unwrap();
        std::fs::write(&img_shared, vec![2u8; 500]).unwrap();
        std::fs::write(&vid_b, vec![3u8; 900]).unwrap();

        let archive = Archive::in_memory().unwrap();
        let chat = "media@s.whatsapp.net";
        archive.ensure_chat(chat, "Media").unwrap();

        archive
            .insert_message(
                &image_message(
                    chat,
                    "i1",
                    NOW - 10 * SECONDS_PER_DAY,
                    false,
                    Some(img_a.clone()),
                ),
                None,
            )
            .unwrap();
        archive
            .insert_message(
                &image_message(
                    chat,
                    "i2",
                    NOW - 10 * SECONDS_PER_DAY,
                    false,
                    Some(img_shared.clone()),
                ),
                None,
            )
            .unwrap();
        archive
            .insert_message(
                &image_message(chat, "i3", NOW - 100, false, Some(img_shared.clone())),
                None,
            )
            .unwrap();
        archive
            .insert_message(
                &video_message(
                    chat,
                    "v1",
                    NOW - 10 * SECONDS_PER_DAY,
                    false,
                    Some(vid_b.clone()),
                ),
                None,
            )
            .unwrap();

        let old_images = SelectiveCleanFilter {
            kinds: vec!["image".into()],
            older_than_days: Some(5),
            delete_media_files: false,
            ..Default::default()
        };
        let preview = archive.preview_selective_cleanup(&old_images, NOW).unwrap();
        assert_eq!(preview.message_count, 2);
        assert_eq!(preview.media_count, 1);
        assert_eq!(preview.estimated_bytes, 300);

        let res_keep = archive
            .execute_selective_cleanup(&old_images, NOW, None)
            .unwrap();
        assert_eq!(res_keep.deleted_messages, 2);
        assert_eq!(res_keep.deleted_media_files, 0);
        assert_eq!(res_keep.freed_bytes, 0);
        assert!(res_keep.media_paths.is_empty());
        assert!(img_a.exists());
        assert!(img_shared.exists());

        let old_videos = SelectiveCleanFilter {
            kinds: vec!["video".into()],
            older_than_days: Some(5),
            delete_media_files: true,
            ..Default::default()
        };
        let res_del = archive
            .execute_selective_cleanup(&old_videos, NOW, None)
            .unwrap();
        assert_eq!(res_del.deleted_messages, 1);
        assert_eq!(res_del.deleted_media_files, 1);
        assert_eq!(res_del.freed_bytes, 900);
        assert_eq!(res_del.media_paths, vec![vid_b.clone()]);
        assert!(!vid_b.exists());
        assert!(img_shared.exists());
    }

    #[test]
    fn records_replay_barriers_and_recomputes_unread_and_last_activity() {
        let archive = Archive::in_memory().unwrap();
        let chat = "replay@s.whatsapp.net";
        archive.set_meta("me_pn", "5511999990000").unwrap();
        archive.ensure_chat(chat, "Replay").unwrap();

        archive
            .insert_message(&message(chat, "m1", 1000, false), None)
            .unwrap();
        archive
            .insert_message(&message(chat, "m2", 2000, false), None)
            .unwrap();
        archive
            .insert_message(&image_message(chat, "m3", 3000, false, None), None)
            .unwrap();
        archive
            .connection
            .execute(
                "UPDATE chats SET unread = 3, last_activity = 3000 WHERE id = ?1",
                params![chat],
            )
            .unwrap();

        let filter = SelectiveCleanFilter {
            chat: Some(chat.into()),
            kinds: vec!["image".into()],
            prevent_replay: true,
            ..Default::default()
        };
        let res = archive
            .execute_selective_cleanup(&filter, NOW, Some("5511999990000"))
            .unwrap();
        assert_eq!(res.deleted_messages, 1);
        assert!(archive.message_removed(chat, "m3").unwrap());
        assert!(!archive.message_removed(chat, "m2").unwrap());

        let updated = archive.chat(chat).unwrap().unwrap();
        assert_eq!(updated.last_activity, 2000);
        assert_eq!(updated.unread, 2);

        let all = SelectiveCleanFilter {
            chat: Some(chat.into()),
            prevent_replay: false,
            ..Default::default()
        };
        let res2 = archive
            .execute_selective_cleanup(&all, NOW, Some("5511999990000"))
            .unwrap();
        assert_eq!(res2.deleted_messages, 2);
        assert!(!archive.message_removed(chat, "m1").unwrap());
        let empty = archive.chat(chat).unwrap().unwrap();
        assert_eq!(empty.last_activity, 0);
        assert_eq!(empty.unread, 0);
    }

    #[test]
    fn filter_serde_roundtrip() {
        let filter = SelectiveCleanFilter {
            chat: Some("123@s.whatsapp.net".into()),
            kinds: vec!["image".into(), "video".into()],
            older_than_days: Some(90),
            sender: None,
            from_me_only: true,
            exclude_starred: true,
            exclude_pinned: true,
            delete_media_files: true,
            prevent_replay: true,
        };
        let json = serde_json::to_string(&filter).unwrap();
        let decoded: SelectiveCleanFilter = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, filter);
    }
}
