use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;

use super::set_avatar_image;
use crate::application::ConversationsApplication;
use crate::integrations::{WhatsApp, summary};

pub fn message_info(parent: &gtk::Widget, chat: &str, id: &str) {
    let client = ConversationsApplication::instance().whatsapp();
    let dialog = adw::PreferencesDialog::new();
    dialog.set_title(&gettext("Message Info"));
    dialog.set_content_height(360);
    let page = adw::PreferencesPage::new();
    dialog.add(&page);

    let (chat_id, message_id) = (chat.to_owned(), id.to_owned());
    let fill = glib::clone!(
        #[weak]
        page,
        move |client: &WhatsApp| {
            while let Some(group) = page_group(&page) {
                page.remove(&group);
            }
            let stamps = client.message(&chat_id, &message_id).map(|object| {
                let message = object.message();
                (message.timestamp, message.delivered_at, message.read_at)
            });
            let group_chat = chat_id.ends_with("@g.us");
            if !group_chat {
                let group = adw::PreferencesGroup::new();
                let (sent, delivered, read) = stamps.unwrap_or_default();
                for (title, at) in [
                    (gettext("Read"), read),
                    (gettext("Delivered"), delivered),
                    (gettext("Sent"), Some(sent).filter(|sent| *sent > 0)),
                ] {
                    let row = adw::ActionRow::new();
                    row.set_title(&title);
                    row.set_subtitle(&at.map_or_else(|| "—".to_owned(), summary::day_and_time));
                    row.add_css_class("property");
                    group.add(&row);
                }
                page.add(&group);
                return;
            }
            let Some(receipts) = client.receipts() else {
                let group = adw::PreferencesGroup::new();
                let row = adw::ActionRow::new();
                row.set_title(&gettext("Loading…"));
                group.add(&row);
                page.add(&group);
                return;
            };
            let sections = [
                (gettext("Played"), receipts.recipients.iter().filter(|r| r.played_at.is_some()).map(|r| (r.id.clone(), r.played_at)).collect::<Vec<_>>()),
                (gettext("Read"), receipts.recipients.iter().filter(|r| r.played_at.is_none() && r.read_at.is_some()).map(|r| (r.id.clone(), r.read_at)).collect()),
                (gettext("Delivered"), receipts.recipients.iter().filter(|r| r.read_at.is_none() && r.played_at.is_none() && r.delivered_at.is_some()).map(|r| (r.id.clone(), r.delivered_at)).collect()),
                (gettext("Waiting"), receipts.recipients.iter().filter(|r| r.delivered_at.is_none() && r.read_at.is_none() && r.played_at.is_none()).map(|r| (r.id.clone(), None)).collect()),
            ];
            for (title, people) in sections {
                if people.is_empty() {
                    continue;
                }
                let group = adw::PreferencesGroup::new();
                group.set_title(&title);
                for (person, at) in people {
                    let name = client.display_name(&person);
                    let row = adw::ActionRow::new();
                    row.set_title(&glib::markup_escape_text(&name));
                    if let Some(at) = at {
                        row.set_subtitle(&format!("{} {}", summary::chat_time(at), summary::clock_time(at)));
                    }
                    let avatar = adw::Avatar::new(32, Some(&name), true);
                    set_avatar_image(&avatar, client.avatar(&person).as_deref());
                    row.add_prefix(&avatar);
                    group.add(&row);
                }
                page.add(&group);
            }
        }
    );
    fill(&client);
    let handler = client.connect_closure(
        "receipts-changed",
        false,
        glib::closure_local!(move |client: WhatsApp| fill(&client)),
    );
    let handler = std::cell::RefCell::new(Some(handler));
    let watcher = client.clone();
    dialog.connect_closed(move |_| {
        if let Some(handler) = handler.borrow_mut().take() {
            watcher.disconnect(handler);
        }
        watcher.watch_receipts(None);
    });
    client.watch_receipts(Some((chat.to_owned(), id.to_owned())));
    dialog.present(Some(parent));
}

fn page_group(page: &adw::PreferencesPage) -> Option<adw::PreferencesGroup> {
    page.group(0)
}
