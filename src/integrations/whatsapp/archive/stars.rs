use std::collections::HashSet;

use rusqlite::params;

use super::{Archive, Result};
use crate::model::Content;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS stars (
    chat TEXT NOT NULL,
    id TEXT NOT NULL,
    starred INTEGER NOT NULL,
    starred_at INTEGER NOT NULL,
    PRIMARY KEY (chat, id)
);
CREATE INDEX IF NOT EXISTS stars_by_time ON stars (starred_at);
";

#[derive(Clone, Debug)]
pub struct Starred {
    pub message: crate::model::Message,
    pub starred_at: i64,
}

impl Archive {
    pub fn set_star(
        &self,
        chat: &str,
        id: &str,
        starred: bool,
        at: i64,
        replayed: bool,
    ) -> Result<bool> {
        let changed = self.connection.execute(
            "INSERT INTO stars (chat, id, starred, starred_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(chat, id) DO UPDATE SET
                starred = excluded.starred,
                starred_at = excluded.starred_at
             WHERE excluded.starred_at > stars.starred_at
                OR (excluded.starred_at = stars.starred_at AND ?5 = 0)",
            params![chat, id, starred, at, replayed],
        )?;
        Ok(changed > 0)
    }

    pub fn star(&self, chat: &str, id: &str, at: i64) -> Result<()> {
        self.set_star(chat, id, true, at, false)?;
        Ok(())
    }

    pub fn unstar(&self, chat: &str, id: &str, at: i64) -> Result<()> {
        self.set_star(chat, id, false, at, false)?;
        Ok(())
    }

    pub fn starred_ids(&self, chat: &str) -> Result<HashSet<String>> {
        let mut statement = self
            .connection
            .prepare("SELECT id FROM stars WHERE chat = ?1 AND starred = 1")?;
        let rows = statement.query_map(params![chat], |row| row.get::<_, String>(0))?;
        let mut ids = HashSet::new();
        for row in rows {
            ids.insert(row?);
        }
        Ok(ids)
    }

    pub fn starred(&self, limit: usize) -> Result<Vec<Starred>> {
        let rows: Vec<(i64, String, String)> = {
            let mut statement = self.connection.prepare(
                "SELECT s.starred_at, s.chat, s.id
                 FROM stars s
                 JOIN chats c ON c.id = s.chat AND c.locked = 0
                 WHERE s.starred = 1
                 ORDER BY s.starred_at DESC, s.rowid DESC LIMIT ?1",
            )?;
            let rows = statement.query_map(params![limit as i64], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
            rows.collect::<Result<_>>()?
        };
        let mut list = Vec::new();
        for (starred_at, chat, id) in rows {
            if let Some(message) = self.message(&chat, &id)? {
                if matches!(message.content, Content::Revoked) {
                    continue;
                }
                list.push(Starred {
                    message,
                    starred_at,
                });
            }
        }
        Ok(list)
    }
}
