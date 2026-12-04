use super::*;
use crate::archive::cleanup::SelectiveCleanFilter;

impl Worker {
    fn normalize_cleanup_filter(&self, mut filter: SelectiveCleanFilter) -> SelectiveCleanFilter {
        if let Some(chat) = filter.chat.take() {
            let trimmed = chat.trim();
            if !trimmed.is_empty() {
                filter.chat = Some(self.canonical_str(trimmed));
            }
        }
        if let Some(sender) = filter.sender.take() {
            let trimmed = sender.trim();
            if !trimmed.is_empty() {
                filter.sender = Some(self.canonical_str(trimmed));
            }
        }
        filter
    }

    pub(super) fn preview_selective_cleanup(&self, filter: SelectiveCleanFilter) {
        let filter = self.normalize_cleanup_filter(filter);
        let result = self
            .archive
            .preview_selective_cleanup(&filter, crate::util::now())
            .map_err(|error| error.to_string());
        self.emit(Event::SelectiveCleanupPreview(result));
    }

    pub(super) fn execute_selective_cleanup(&mut self, filter: SelectiveCleanFilter) {
        let filter = self.normalize_cleanup_filter(filter);
        let result = self
            .archive
            .execute_selective_cleanup(&filter, crate::util::now(), self.me_pn.as_deref())
            .map_err(|error| error.to_string());
        match result {
            Ok(summary) => {
                if filter.delete_media_files && !summary.media_paths.is_empty() {
                    self.drop_cached_media(&summary.media_paths);
                }
                for chat in &summary.affected_chats {
                    self.emit(Event::ChatSharedChanged(chat.clone()));
                }
                self.emit_chats();
                self.emit(Event::SelectiveCleanupDone(Ok(summary)));
            }
            Err(error) => {
                self.emit(Event::SelectiveCleanupDone(Err(error)));
            }
        }
    }
}
