use super::*;

pub(super) const FIRST_NAMES_RECOVERED: &str = "contact_first_names_recovered_v1";

impl Worker {
    pub(super) fn recover_first_names(&mut self) {
        if self.first_names_recovered
            || self.first_names_recovering
            || !matches!(self.status, LinkStatus::Connected)
        {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.first_names_recovering = true;
        log::info!("reading contact first names from the phone");
        let commands = self.commands.clone();
        tokio::spawn(async move {
            use whatsapp_rust::WAPatchName;
            let complete = match client
                .resync_app_state(
                    [WAPatchName::CriticalUnblockLow],
                    whatsapp_rust::AppStateResyncMode::Snapshot,
                )
                .await
            {
                Ok(report) => report.synced.contains(&WAPatchName::CriticalUnblockLow),
                Err(error) => {
                    log::warn!("could not read contact first names from the phone: {error}");
                    false
                }
            };
            let _ = commands.send(Command::FirstNamesRecovered { complete });
        });
    }

    pub(super) fn first_names_recovered(&mut self, complete: bool) {
        self.first_names_recovering = false;
        if !complete {
            log::warn!(
                "contact first names from the phone not read yet; retrying on the next connection"
            );
            return;
        }
        self.first_names_recovered = true;
        if let Err(error) = self.archive.set_meta(FIRST_NAMES_RECOVERED, "complete") {
            log::warn!("could not record the contact first-name sync: {error}");
        }
    }
}
