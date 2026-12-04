use std::collections::HashSet;

use rusqlite::params;

use super::{Archive, Result};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS message_pins (
    chat TEXT NOT NULL,
    id TEXT NOT NULL,
    pinned INTEGER NOT NULL,
    pinned_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    by_me INTEGER NOT NULL DEFAULT 0,
    sender TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (chat, id)
);
CREATE INDEX IF NOT EXISTS message_pins_by_chat ON message_pins (chat, pinned_at);
";

pub const MAX_ACTIVE: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pinner {
    pub by_me: bool,
    pub sender: String,
}

impl Pinner {
    pub fn here() -> Self {
        Self {
            by_me: true,
            sender: String::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Pinned {
    pub chat: String,
    pub id: String,
    pub pinned_at: i64,
    pub expires_at: i64,
    pub text: String,
    pub from_me: bool,
    pub sent_at: i64,
    pub pinner: Pinner,
}

impl Archive {
    pub fn pin_full(&self, chat: &str, id: &str, now: i64) -> Result<bool> {
        let ids = self.pinned_ids(chat, now)?;
        Ok(!ids.contains(id) && ids.len() >= MAX_ACTIVE)
    }

    pub fn set_pin(
        &self,
        chat: &str,
        id: &str,
        pinned: bool,
        at: i64,
        expires_at: i64,
        by: &Pinner,
    ) -> Result<bool> {
        if pinned && self.pin_target_gone(chat, id)? {
            return Ok(false);
        }
        let changed = self.connection.execute(
            "INSERT INTO message_pins (chat, id, pinned, pinned_at, expires_at, by_me, sender)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(chat, id) DO UPDATE SET
                pinned = excluded.pinned,
                pinned_at = excluded.pinned_at,
                expires_at = excluded.expires_at,
                by_me = excluded.by_me,
                sender = excluded.sender
             WHERE excluded.pinned_at >= message_pins.pinned_at",
            params![chat, id, pinned, at, expires_at, by.by_me, by.sender],
        )?;
        Ok(changed > 0)
    }

    pub fn pin(&self, chat: &str, id: &str, at: i64, expires_at: i64) -> Result<bool> {
        self.set_pin(chat, id, true, at, expires_at, &Pinner::here())
    }

    pub fn pin_from(
        &self,
        chat: &str,
        id: &str,
        at: i64,
        expires_at: i64,
        by: &Pinner,
    ) -> Result<bool> {
        self.set_pin(chat, id, true, at, expires_at, by)
    }

    pub fn unpin(&self, chat: &str, id: &str, at: i64) -> Result<bool> {
        self.set_pin(chat, id, false, at, 0, &Pinner::here())
    }

    pub fn delete_pin(&self, chat: &str, id: &str) -> Result<()> {
        self.connection.execute(
            "DELETE FROM message_pins WHERE chat = ?1 AND id = ?2",
            params![chat, id],
        )?;
        Ok(())
    }

    fn pin_target_gone(&self, chat: &str, id: &str) -> Result<bool> {
        if self.message_removed(chat, id)? {
            return Ok(true);
        }
        Ok(self
            .message(chat, id)?
            .is_some_and(|message| matches!(message.content, crate::model::Content::Revoked)))
    }

    pub fn pinned_ids(&self, chat: &str, now: i64) -> Result<HashSet<String>> {
        let mut statement = self.connection.prepare(
            "SELECT id FROM message_pins
             WHERE chat = ?1 AND pinned = 1 AND expires_at > ?2
             ORDER BY pinned_at DESC, rowid DESC",
        )?;
        let rows = statement.query_map(params![chat, now], |row| row.get::<_, String>(0))?;
        let mut ids = HashSet::new();
        for row in rows {
            let id = row?;
            if ids.len() < MAX_ACTIVE && !self.pin_target_gone(chat, &id)? {
                ids.insert(id);
            }
        }
        Ok(ids)
    }

    pub fn chat_pins(&self, chat: &str, now: i64) -> Result<Vec<Pinned>> {
        self.pinned_rows(
            "SELECT p.chat, p.id, p.pinned_at, p.expires_at, m.content, m.from_me, m.timestamp,
                    p.by_me, p.sender
             FROM message_pins p JOIN messages m ON m.chat = p.chat AND m.id = p.id
             WHERE p.chat = ?1 AND p.pinned = 1 AND p.expires_at > ?2
             ORDER BY p.pinned_at DESC, p.rowid DESC LIMIT ?3",
            params![chat, now, MAX_ACTIVE as i64],
        )
    }

    fn pinned_rows(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<Pinned>> {
        let mut statement = self.connection.prepare(sql)?;
        let rows = statement.query_map(params, |row| {
            let raw: String = row.get(4)?;
            let content: crate::model::Content =
                serde_json::from_str(&raw).unwrap_or(crate::model::Content::Unsupported {
                    what: "pinned".to_owned(),
                });
            Ok(Pinned {
                chat: row.get(0)?,
                id: row.get(1)?,
                pinned_at: row.get(2)?,
                expires_at: row.get(3)?,
                text: content.full_summary(),
                from_me: row.get(5)?,
                sent_at: row.get(6)?,
                pinner: Pinner {
                    by_me: row.get(7)?,
                    sender: row.get(8)?,
                },
            })
        })?;
        let mut list = Vec::new();
        for row in rows {
            list.push(row?);
        }
        Ok(list)
    }
}
