use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;

use whatsapp::extras::{ExtrasSettings, StatusEntry};

const SETTINGS_FILE: &str = "extras.json";

pub struct Extras {
    dir: PathBuf,
    settings: RefCell<ExtrasSettings>,
    statuses: RefCell<Vec<StatusEntry>>,
    kept: RefCell<BTreeSet<(String, String)>>,
    edits: RefCell<std::collections::BTreeMap<String, Vec<(i64, String)>>>,
    views: RefCell<std::collections::BTreeMap<String, Vec<(String, i64)>>>,
}

impl Extras {
    pub fn load(dir: PathBuf) -> Self {
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
        let mut settings: ExtrasSettings = read(SETTINGS_FILE)
            .or_else(|| read("plus.json"))
            .and_then(|text| serde_json::from_str(&text).map_err(|error| log::warn!("{SETTINGS_FILE} is unreadable: {error}")).ok())
            .unwrap_or_default();
        settings.view_once_android_pairing = true;
        let statuses = read("statuses.json")
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let kept = read("kept.json")
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let edits = read("edits.json")
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let views = read("status-views.json")
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            dir,
            views: RefCell::new(views),
            settings: RefCell::new(settings),
            statuses: RefCell::new(statuses),
            kept: RefCell::new(kept),
            edits: RefCell::new(edits),
        }
    }

    pub fn settings(&self) -> std::cell::Ref<'_, ExtrasSettings> {
        self.settings.borrow()
    }

    pub fn update(&self, change: impl FnOnce(&mut ExtrasSettings)) {
        change(&mut self.settings.borrow_mut());
        self.save(SETTINGS_FILE, &*self.settings.borrow());
    }

    pub fn statuses(&self) -> Vec<StatusEntry> {
        let day_ago = whatsapp::util::now() - 24 * 60 * 60;
        self.statuses.borrow().iter().filter(|status| status.timestamp >= day_ago).cloned().collect()
    }

    pub fn add_status(&self, entry: StatusEntry) {
        let mut statuses = self.statuses.borrow_mut();
        match statuses.iter_mut().find(|known| known.id == entry.id) {
            Some(known) => {
                let viewed = known.viewed;
                *known = entry;
                known.viewed |= viewed;
            }
            None => statuses.push(entry),
        }
        let day_ago = whatsapp::util::now() - 24 * 60 * 60;
        statuses.retain(|status| status.timestamp >= day_ago);
        statuses.sort_by_key(|status| status.timestamp);
        drop(statuses);
        self.save("statuses.json", &*self.statuses.borrow());
    }

    pub fn revoke_status(&self, id: &str) {
        let keep = self.settings().anti_delete_status;
        let mut statuses = self.statuses.borrow_mut();
        let expiring = whatsapp::util::now() - 23 * 60 * 60;
        let expired = statuses.iter().any(|status| status.id == id && status.timestamp <= expiring);
        if keep && !expired {
            if let Some(status) = statuses.iter_mut().find(|status| status.id == id) {
                status.deleted_by_sender = true;
            }
        } else {
            statuses.retain(|status| status.id != id);
        }
        drop(statuses);
        self.save("statuses.json", &*self.statuses.borrow());
    }

    pub fn add_status_view(&self, id: &str, viewer: &str, at: i64) -> bool {
        let mut views = self.views.borrow_mut();
        let list = views.entry(id.to_owned()).or_default();
        if list.iter().any(|(known, _)| known == viewer) {
            return false;
        }
        list.push((viewer.to_owned(), at));
        let two_days_ago = whatsapp::util::now() - 2 * 24 * 60 * 60;
        views.retain(|_, list| list.iter().any(|(_, at)| *at >= two_days_ago));
        drop(views);
        self.save("status-views.json", &*self.views.borrow());
        true
    }

    pub fn status_views(&self, id: &str) -> Vec<(String, i64)> {
        let mut list = self.views.borrow().get(id).cloned().unwrap_or_default();
        list.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        list
    }

    pub fn mark_status_viewed(&self, id: &str) {
        if let Some(status) = self.statuses.borrow_mut().iter_mut().find(|status| status.id == id) {
            status.viewed = true;
        }
        self.save("statuses.json", &*self.statuses.borrow());
    }

    pub fn keep_deleted(&self, chat: &str, id: &str) {
        self.kept.borrow_mut().insert((chat.to_owned(), id.to_owned()));
        self.save("kept.json", &*self.kept.borrow());
    }

    pub fn was_deleted(&self, chat: &str, id: &str) -> bool {
        self.kept.borrow().contains(&(chat.to_owned(), id.to_owned()))
    }

    pub fn remember_edit(&self, chat: &str, id: &str, at: i64, text: String) {
        let key = format!("{chat}\n{id}");
        let mut edits = self.edits.borrow_mut();
        let versions = edits.entry(key).or_default();
        if versions.last().is_some_and(|(_, last)| *last == text) {
            return;
        }
        versions.push((at, text));
        drop(edits);
        self.save("edits.json", &*self.edits.borrow());
    }

    pub fn edit_history(&self, chat: &str, id: &str) -> Vec<(i64, String)> {
        self.edits.borrow().get(&format!("{chat}\n{id}")).cloned().unwrap_or_default()
    }

    fn save(&self, name: &str, value: &impl serde::Serialize) {
        let result = std::fs::create_dir_all(&self.dir)
            .and_then(|_| serde_json::to_string_pretty(value).map_err(std::io::Error::other))
            .and_then(|text| {
                let path = self.dir.join(name);
                let partial = path.with_extension("json.partial");
                std::fs::write(&partial, text)?;
                std::fs::rename(partial, path)
            });
        if let Err(error) = result {
            log::warn!("could not save {name}: {error}");
        }
    }
}
