use std::cell::Cell;

use gtk::glib;
use gtk::prelude::*;

use crate::constants::APPLICATION_ID;
use crate::portal;

#[derive(Default)]
pub struct Launcher {
    count: Cell<Option<usize>>,
}

impl Launcher {
    pub fn set_unread(&self, count: usize) {
        if self.count.get() == Some(count) {
            return;
        }
        self.count.set(Some(count));
        let Some(connection) = portal::connection() else {
            return;
        };
        let properties = portal::vardict(&[
            ("count", (count as i64).to_variant()),
            ("count-visible", (count > 0).to_variant()),
        ]);
        let uri = format!("application://{APPLICATION_ID}.desktop");
        let parameters = glib::Variant::tuple_from_iter([uri.to_variant(), properties]);
        let path = format!("/{}/LauncherEntry", APPLICATION_ID.replace('.', "/"));
        if let Err(error) = connection.emit_signal(None, &path, "com.canonical.Unity.LauncherEntry", "Update", Some(&parameters)) {
            log::debug!("could not update the launcher badge: {error}");
        }
    }
}
