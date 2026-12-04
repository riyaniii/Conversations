use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use whatsapp::extras::QuickReply;

use super::PreferencesDialog;
use crate::application::ConversationsApplication;
use crate::integrations::{WhatsApp, summary};

fn whatsapp() -> WhatsApp {
    ConversationsApplication::instance().whatsapp()
}

fn subpage(dialog: &PreferencesDialog, title: &str, page: &adw::PreferencesPage) -> adw::NavigationPage {
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(page));
    let navigation = adw::NavigationPage::new(&toolbar, title);
    dialog.push_subpage(&navigation);
    navigation
}

fn delete_button(tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name("user-trash-symbolic");
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some(tooltip));
    button
}

fn clear(group: &adw::PreferencesGroup) {
    let rows: Vec<gtk::Widget> = group_rows(group);
    for row in rows {
        group.remove(&row);
    }
}

fn group_rows(group: &adw::PreferencesGroup) -> Vec<gtk::Widget> {
    let mut rows = Vec::new();
    let mut index = 0;
    while let Some(row) = group.row(index) {
        rows.push(row.upcast());
        index += 1;
    }
    rows
}

pub fn quick_replies(dialog: &PreferencesDialog) {
    let page = adw::PreferencesPage::new();
    let add_group = adw::PreferencesGroup::new();
    add_group.set_description(Some(&gettext("Type a shortcut such as /hello and a space in a chat to insert its text.")));
    let shortcut = adw::EntryRow::new();
    shortcut.set_title(&gettext("Shortcut"));
    let text = adw::EntryRow::new();
    text.set_title(&gettext("Text"));
    add_group.add(&shortcut);
    add_group.add(&text);
    let add = adw::ButtonRow::new();
    add.set_title(&gettext("_Add Quick Reply"));
    add.set_use_underline(true);
    add_group.add(&add);
    page.add(&add_group);

    let list = adw::PreferencesGroup::new();
    list.set_title(&gettext("Saved"));
    page.add(&list);
    refill_quick_replies(&list);

    add.connect_activated(glib::clone!(
        #[weak]
        list,
        #[weak]
        shortcut,
        #[weak]
        text,
        move |_| {
            let key = shortcut.text().trim().trim_start_matches('/').to_owned();
            let value = text.text().trim().to_owned();
            if key.is_empty() || value.is_empty() {
                return;
            }
            whatsapp().update_extras(|settings| {
                settings.quick_replies.retain(|reply| reply.shortcut != key);
                settings.quick_replies.push(QuickReply { shortcut: key, text: value });
            });
            shortcut.set_text("");
            text.set_text("");
            refill_quick_replies(&list);
        }
    ));
    subpage(dialog, &gettext("Quick Replies"), &page);
}

fn refill_quick_replies(group: &adw::PreferencesGroup) {
    clear(group);
    let replies = whatsapp().extras().settings().quick_replies.clone();
    group.set_visible(!replies.is_empty());
    for reply in replies {
        let row = adw::ActionRow::new();
        row.set_title(&glib::markup_escape_text(&format!("/{}", reply.shortcut)));
        row.set_subtitle(&glib::markup_escape_text(&reply.text));
        let delete = delete_button(&gettext("Delete Quick Reply"));
        let key = reply.shortcut.clone();
        delete.connect_clicked(glib::clone!(
            #[weak]
            group,
            move |_| {
                whatsapp().update_extras(|settings| settings.quick_replies.retain(|reply| reply.shortcut != key));
                refill_quick_replies(&group);
            }
        ));
        row.add_suffix(&delete);
        group.add(&row);
    }
}

pub fn scheduled(dialog: &PreferencesDialog) {
    let page = adw::PreferencesPage::new();
    let reminders = adw::PreferencesGroup::new();
    reminders.set_description(Some(&gettext("Set a reminder from a message’s menu.")));
    page.add(&reminders);
    refill_reminders(&reminders);
    subpage(dialog, &gettext("Reminders"), &page);
}

fn refill_reminders(reminders: &adw::PreferencesGroup) {
    clear(reminders);
    let reminded = whatsapp().extras().settings().reminders.clone();
    for reminder in reminded {
        let row = adw::ActionRow::new();
        row.set_title(&glib::markup_escape_text(&format!(
            "{} · {}",
            reminder.chat_label,
            summary::chat_time(reminder.remind_at)
        )));
        row.set_subtitle(&glib::markup_escape_text(&reminder.preview));
        let delete = delete_button(&gettext("Cancel Reminder"));
        let id = reminder.id;
        delete.connect_clicked(glib::clone!(
            #[weak]
            reminders,
            move |_| {
                whatsapp().update_extras(|settings| settings.reminders.retain(|reminder| reminder.id != id));
                refill_reminders(&reminders);
            }
        ));
        row.add_suffix(&delete);
        reminders.add(&row);
    }
}

pub fn blocked(dialog: &PreferencesDialog) {
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    group.set_description(Some(&gettext("Blocked contacts cannot call you or send you messages.")));
    page.add(&group);
    refill_blocked(&group);
    let client = whatsapp();
    client.send(whatsapp::backend::Command::FetchBlocklist);
    let handler = client.connect_closure(
        "blocklist-changed",
        false,
        glib::closure_local!(
            #[weak]
            group,
            move |_: WhatsApp| refill_blocked(&group)
        ),
    );
    let handler = std::cell::RefCell::new(Some(handler));
    page.connect_destroy(move |_| {
        if let Some(handler) = handler.borrow_mut().take() {
            client.disconnect(handler);
        }
    });
    subpage(dialog, &gettext("Blocked Contacts"), &page);
}

fn refill_blocked(group: &adw::PreferencesGroup) {
    clear(group);
    let client = whatsapp();
    let Some(mut blocked) = client.blocked() else {
        let row = adw::ActionRow::new();
        row.set_title(&gettext("Loading…"));
        group.add(&row);
        return;
    };
    if blocked.is_empty() {
        let row = adw::ActionRow::new();
        row.set_title(&gettext("No blocked contacts"));
        row.add_css_class("dimmed");
        group.add(&row);
        return;
    }
    blocked.sort_by_key(|id| client.display_name(id).to_lowercase());
    for id in blocked {
        let name = client.display_name(&id);
        let row = adw::ActionRow::new();
        row.set_title(&glib::markup_escape_text(&name));
        if let Some(phone) = whatsapp::model::phone_of(&id) {
            row.set_subtitle(&whatsapp::util::phone(phone));
        }
        let unblock = gtk::Button::with_mnemonic(&gettext("_Unblock"));
        unblock.set_valign(gtk::Align::Center);
        unblock.connect_clicked(move |button| {
            button.set_sensitive(false);
            ConversationsApplication::instance().whatsapp().send(whatsapp::backend::Command::SetBlocked { chat: id.clone(), blocked: false });
        });
        row.add_suffix(&unblock);
        group.add(&row);
    }
}
