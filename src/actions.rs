use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use whatsapp::extras::{CallBlockAction, ChatPrivacyOverride, MessageReminder};

use crate::application::ConversationsApplication;
use crate::components::ChatPicker;
use crate::integrations::{WhatsApp, summary};

fn whatsapp() -> WhatsApp {
    ConversationsApplication::instance().whatsapp()
}

fn toast(message: &str) {
    if let Some(window) = ConversationsApplication::instance().window() {
        window.toast(message);
    }
}

pub fn mute(chat: &str, seconds: i64) {
    let until = match seconds {
        seconds if seconds < 0 => None,
        0 => Some(0),
        seconds => Some(whatsapp::util::now() + seconds),
    };
    whatsapp().send(whatsapp::backend::Command::SetMuted(chat.to_owned(), until));
}

pub fn mute_menu(action: &str, chat: &str, muted: bool) -> gtk::gio::Menu {
    let menu = gtk::gio::Menu::new();
    let entries: Vec<(String, i64)> = if muted {
        vec![(gettext("_Unmute"), -1)]
    } else {
        vec![
            (gettext("For 8 _Hours"), 8 * 60 * 60),
            (gettext("For a _Week"), 7 * 24 * 60 * 60),
            (gettext("_Always"), 0),
        ]
    };
    for (label, seconds) in entries {
        let item = gtk::gio::MenuItem::new(Some(&label), None);
        item.set_action_and_target_value(Some(action), Some(&(chat.to_owned(), seconds).to_variant()));
        menu.append_item(&item);
    }
    menu
}

pub fn chat_info(parent: &gtk::Widget, chat: &str) {
    if let Some(chat) = whatsapp().chat(chat) {
        crate::pages::chat_info::ChatInfoDialog::new(&chat).present(Some(parent));
    }
}

pub fn start_call(parent: &gtk::Widget, chat: &str, video: bool) {
    let client = whatsapp();
    if !client.extras().settings().confirm_before_call {
        client.start_call(chat, video);
        return;
    }
    let name = client.display_name(chat);
    let heading = if video { gettext("Start Video Call?") } else { gettext("Start Voice Call?") };
    let dialog = adw::AlertDialog::new(Some(&heading), Some(&gettext("Call {}").replace("{}", &name)));
    dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("call", &gettext("_Call"))]);
    dialog.set_response_appearance("call", adw::ResponseAppearance::Suggested);
    dialog.set_close_response("cancel");
    let chat = chat.to_owned();
    dialog.connect_response(Some("call"), move |_, _| client.start_call(&chat, video));
    dialog.present(Some(parent));
}

pub fn new_chat(parent: &gtk::Widget) {
    let dialog = adw::AlertDialog::new(
        Some(&gettext("New Chat")),
        Some(&gettext("Enter a phone number with its country code, or a username")),
    );
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    let entry = adw::EntryRow::new();
    entry.set_title(&gettext("Phone Number or Username"));
    entry.set_activates_default(true);
    list.append(&entry);
    dialog.set_extra_child(Some(&list));
    dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("open", &gettext("_Open Chat"))]);
    dialog.set_response_appearance("open", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("open"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("open"), move |_, _| {
        let text = entry.text();
        let text = text.trim();
        if let Some(username) = username_of(text) {
            whatsapp().find_username(&username, None);
            return;
        }
        match whatsapp().chat_with_number(text) {
            Some(chat) => {
                if let Some(window) = ConversationsApplication::instance().window() {
                    window.show_chat(&chat);
                }
            }
            None => toast(&gettext("That is not a phone number or a username")),
        }
    });
    dialog.present(Some(parent));
}

fn username_of(text: &str) -> Option<String> {
    let bare = text.strip_prefix('@').unwrap_or(text);
    let valid = (3..=35).contains(&bare.chars().count())
        && bare.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
        && bare.chars().any(|c| c.is_ascii_alphabetic());
    valid.then(|| bare.to_owned())
}

pub fn username_key(parent: &gtk::Widget, username: &str) {
    let dialog = adw::AlertDialog::new(
        Some(&gettext("Username Key Needed")),
        Some(&gettext("@{} only accepts new chats from people who know their username key").replace("{}", username)),
    );
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    let entry = adw::EntryRow::new();
    entry.set_title(&gettext("Username Key"));
    entry.set_input_purpose(gtk::InputPurpose::Digits);
    entry.set_activates_default(true);
    list.append(&entry);
    dialog.set_extra_child(Some(&list));
    dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("open", &gettext("_Open Chat"))]);
    dialog.set_response_appearance("open", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("open"));
    dialog.set_close_response("cancel");
    let username = username.to_owned();
    dialog.connect_response(Some("open"), move |_, _| {
        let key = entry.text().trim().to_owned();
        if !key.is_empty() {
            whatsapp().find_username(&username, Some(key));
        }
    });
    dialog.present(Some(parent));
}

pub fn broadcast(parent: &gtk::Widget) {
    ChatPicker::broadcast(|chats, text, _| {
        whatsapp().broadcast(text.trim(), &chats);
        toast(&gettext("Sending to {} chats, a few seconds apart").replace("{}", &chats.len().min(256).to_string()));
    })
    .present(Some(parent));
}

pub fn forward(parent: &gtk::Widget, from: &str, messages: Vec<String>) {
    let from = from.to_owned();
    ChatPicker::forward(move |chats, _, strip| {
        let count = chats.len();
        whatsapp().forward(&from, messages.clone(), chats, strip);
        toast(&gettext("Forwarded to {} chats").replace("{}", &count.to_string()));
    })
    .present(Some(parent));
}

pub fn chat_privacy(parent: &gtk::Widget, chat: &str) {
    let client = whatsapp();
    let name = client.display_name(chat);
    let current = client.extras().settings().chat_privacy_for(chat);
    let blocked = client.extras().settings().blocked_callers.get(chat).copied();
    let watching = client.extras().settings().is_watching_online(chat);

    let dialog = adw::PreferencesDialog::new();
    dialog.set_title(&gettext("Privacy for {}").replace("{}", &name));
    dialog.set_content_height(560);
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    group.set_description(Some(&gettext("These override the Extras settings for this chat only.")));
    let switch = |title: String, subtitle: String, active: bool| {
        let row = adw::SwitchRow::new();
        row.set_title(&title);
        row.set_subtitle(&subtitle);
        row.set_active(active);
        group.add(&row);
        row
    };
    let ghost = switch(gettext("Ghost Mode"), gettext("Hide everything below from this chat"), current.ghost_mode);
    let blue = switch(gettext("Hide Read Receipts"), String::new(), current.hide_blue_ticks);
    let typing = switch(gettext("Hide Typing and Recording"), String::new(), current.hide_typing_recording);
    let status = switch(gettext("Hide Status Views"), String::new(), current.hide_status_view);
    let once = switch(
        gettext("Keep View Once Media"),
        String::new(),
        current.hide_view_once.unwrap_or(client.extras().settings().preserve_view_once),
    );
    page.add(&group);

    let more = adw::PreferencesGroup::new();
    let calls = adw::ComboRow::new();
    calls.set_title(&gettext("Calls"));
    calls.set_model(Some(&gtk::StringList::new(&[
        &gettext("Allow"),
        &gettext("Reject"),
        &gettext("Silence"),
    ])));
    calls.set_selected(match blocked {
        None => 0,
        Some(CallBlockAction::Reject) => 1,
        Some(CallBlockAction::Silence) => 2,
    });
    more.add(&calls);
    let online = adw::SwitchRow::new();
    online.set_title(&gettext("Notify When Online"));
    online.set_active(watching);
    more.add(&online);
    page.add(&more);
    dialog.add(&page);

    let chat = chat.to_owned();
    dialog.connect_closed(move |_| {
        let privacy = ChatPrivacyOverride {
            hide_blue_ticks: blue.is_active(),
            hide_second_tick: false,
            hide_typing_recording: typing.is_active(),
            hide_status_view: status.is_active(),
            hide_view_once: Some(once.is_active()),
            ghost_mode: ghost.is_active(),
        };
        let block = match calls.selected() {
            1 => Some(CallBlockAction::Reject),
            2 => Some(CallBlockAction::Silence),
            _ => None,
        };
        let watch = online.is_active();
        client.update_extras(|settings| {
            let inherited = ChatPrivacyOverride {
                hide_view_once: Some(settings.preserve_view_once),
                ..Default::default()
            };
            if privacy.is_default() || privacy == inherited {
                settings.chat_privacy.remove(&chat);
            } else {
                settings.chat_privacy.insert(chat.clone(), privacy);
            }
            match block {
                Some(action) => {
                    settings.blocked_callers.insert(chat.clone(), action);
                }
                None => {
                    settings.blocked_callers.remove(&chat);
                }
            }
            if settings.is_watching_online(&chat) != watch {
                settings.toggle_watch_online(&chat);
            }
        });
    });
    dialog.present(Some(parent));
}

pub fn remind(chat: &str, message: &str, minutes: i32) {
    let client = whatsapp();
    let Some(object) = client.message(chat, message) else {
        return;
    };
    let remind_at = if minutes < 0 {
        glib::DateTime::now_local()
            .ok()
            .and_then(|now| glib::DateTime::from_local(now.year(), now.month(), now.day_of_month(), 9, 0, 0.0).ok())
            .and_then(|nine| nine.add_days(1).ok())
            .map(|time| time.to_unix())
            .unwrap_or_else(|| whatsapp::util::now() + 24 * 60 * 60)
    } else {
        whatsapp::util::now() + i64::from(minutes) * 60
    };
    let preview = summary::one_line(&summary::message_text(&object.message()));
    let chat_label = client.display_name(chat);
    client.update_extras(|settings| {
        let id = settings.next_id();
        settings.reminders.push(MessageReminder {
            id,
            chat: chat.to_owned(),
            chat_label,
            message_id: message.to_owned(),
            preview,
            remind_at,
        });
    });
    toast(&gettext("Reminder set for {}").replace("{}", &summary::chat_time(remind_at)));
}

pub fn report(parent: &gtk::Widget, chat: &str, message: Option<String>) {
    use whatsapp::backend::Command;
    let client = whatsapp();
    let group = chat.ends_with("@g.us");
    let body = if message.is_some() {
        gettext("This message will be sent to WhatsApp. The sender is not notified.")
    } else if group {
        gettext("The most recent message in this group will be sent to WhatsApp. No one in the group is notified.")
    } else {
        gettext("The most recent message from this contact will be sent to WhatsApp. They are not notified.")
    };
    let dialog = adw::AlertDialog::new(Some(&gettext("Report to WhatsApp?")), Some(&body));
    dialog.add_response("cancel", &gettext("_Cancel"));
    let left = client.chat(chat).is_some_and(|object| object.chat().left);
    if group && !left {
        dialog.add_response("also", &gettext("Report and _Leave"));
    } else if !group && !client.is_blocked(chat).unwrap_or(false) {
        dialog.add_response("also", &gettext("Report and _Block"));
    }
    dialog.add_response("report", &gettext("_Report"));
    dialog.set_response_appearance("report", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let chat = chat.to_owned();
    dialog.connect_response(None, move |_, response| {
        if response == "cancel" {
            return;
        }
        let client = whatsapp();
        client.send(Command::Report { chat: chat.clone(), message: message.clone() });
        if response == "also" {
            if group {
                client.send(Command::LeaveGroup { chat: chat.clone(), archive: false });
            } else {
                client.send(Command::SetBlocked { chat: chat.clone(), blocked: true });
            }
        }
    });
    dialog.present(Some(parent));
}
