use adw::prelude::*;
use gettextrs::gettext;
use whatsapp::model::{CallStatus, Content, Message};

use crate::application::ConversationsApplication;
use crate::components::set_avatar_image;
use crate::integrations::summary;

fn action(icon: &str, label: &str) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let image = gtk::Image::from_icon_name(icon);
    image.set_pixel_size(20);
    let text = gtk::Label::new(Some(label));
    text.add_css_class("caption");
    content.append(&image);
    content.append(&text);
    let button = gtk::Button::new();
    button.set_child(Some(&content));
    content.set_margin_top(6);
    content.set_margin_bottom(6);
    button.set_hexpand(true);
    button
}

fn describe(entry: &Message) -> Option<(String, String, &'static str, bool)> {
    let Content::Call { video, status, duration, .. } = &entry.content else {
        return None;
    };
    let missed = matches!(status, CallStatus::Missed) && !entry.from_me;
    let title = match (entry.from_me, missed, video) {
        (_, true, true) => gettext("Missed video call"),
        (_, true, false) => gettext("Missed voice call"),
        (true, _, true) => gettext("Outgoing video call"),
        (true, _, false) => gettext("Outgoing voice call"),
        (false, _, true) => gettext("Incoming video call"),
        (false, _, false) => gettext("Incoming voice call"),
    };
    let detail = if *duration > 0 {
        summary::duration(*duration as u32)
    } else {
        match status {
            CallStatus::Declined | CallStatus::DeclinedElsewhere => gettext("Declined"),
            CallStatus::Busy => gettext("Busy"),
            CallStatus::Failed | CallStatus::ConnectionLost => gettext("Failed"),
            CallStatus::AnsweredElsewhere => gettext("Answered on another device"),
            _ if entry.from_me => gettext("Not answered"),
            _ => String::new(),
        }
    };
    let icon = if missed {
        "call-missed-symbolic"
    } else if entry.from_me {
        "call-outgoing-symbolic"
    } else {
        "call-incoming-symbolic"
    };
    Some((title, detail, icon, missed))
}

fn joined(entry: &Message) -> &[String] {
    match &entry.content {
        Content::Call { joined, .. } => joined,
        _ => &[],
    }
}

fn person_row(id: &str) -> adw::ActionRow {
    let client = ConversationsApplication::instance().whatsapp();
    let name = client.display_name(id);
    let row = adw::ActionRow::new();
    row.set_title(&name);
    let avatar = adw::Avatar::new(32, Some(&name), true);
    set_avatar_image(&avatar, client.avatar(id).as_deref());
    row.add_prefix(&avatar);
    row.set_activatable(true);
    let id = id.to_owned();
    row.connect_activated(move |row| crate::actions::chat_info(row.upcast_ref(), &id));
    row
}

fn call_row(entry: &Message) -> Option<adw::ActionRow> {
    let (title, detail, icon, missed) = describe(entry)?;
    let row = adw::ActionRow::new();
    row.set_title(&title);
    let people = joined(entry).len();
    let subtitle = if people > 0 {
        format!("{} · {}", summary::clock_time(entry.timestamp), gettext("{count} joined").replace("{count}", &people.to_string()))
    } else {
        summary::clock_time(entry.timestamp)
    };
    row.set_subtitle(&subtitle);
    let direction = gtk::Image::from_icon_name(icon);
    direction.add_css_class(if missed { "error" } else { "dimmed" });
    row.add_prefix(&direction);
    if !detail.is_empty() {
        let label = gtk::Label::new(Some(&detail));
        label.add_css_class("dimmed");
        label.add_css_class("numeric");
        row.add_suffix(&label);
    }
    Some(row)
}

pub fn call_info(entries: &[Message]) -> Option<gtk::Widget> {
    let first = entries.first()?;
    let chat = first.chat.clone();
    let client = ConversationsApplication::instance().whatsapp();
    let name = client.display_name(&chat);

    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new(&gettext("Call Info"), "")));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
    content.set_margin_top(24);
    content.set_margin_bottom(24);
    content.set_margin_start(12);
    content.set_margin_end(12);

    let avatar = adw::Avatar::new(96, Some(&name), true);
    set_avatar_image(&avatar, client.avatar(&chat).as_deref());
    let avatar_button = gtk::Button::new();
    avatar_button.set_child(Some(&avatar));
    avatar_button.add_css_class("flat");
    avatar_button.add_css_class("circular");
    avatar_button.set_halign(gtk::Align::Center);
    avatar_button.set_tooltip_text(Some(&gettext("Chat Info")));
    let peek_chat = chat.clone();
    avatar_button.connect_clicked(move |button| crate::actions::chat_info(button.upcast_ref(), &peek_chat));
    let title = gtk::Label::new(Some(&name));
    title.add_css_class("title-2");
    title.set_wrap(true);
    title.set_justify(gtk::Justification::Center);
    let person = gtk::Box::new(gtk::Orientation::Vertical, 12);
    person.append(&avatar_button);
    person.append(&title);
    content.append(&person);

    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    actions.set_homogeneous(true);
    let message = action("chat-bubble-symbolic", &gettext("Message"));
    let message_chat = chat.clone();
    message.connect_clicked(move |_| {
        if let Some(window) = ConversationsApplication::instance().window() {
            window.show_chat(&message_chat);
        }
    });
    actions.append(&message);
    if !client.extras().settings().hide_call_buttons {
        for (icon, label, with_video) in [("call-start-symbolic", gettext("Voice"), false), ("camera-video-symbolic", gettext("Video"), true)] {
            let button = action(icon, &label);
            let call_chat = chat.clone();
            button.connect_clicked(move |button| crate::actions::start_call(button.upcast_ref(), &call_chat, with_video));
            actions.append(&button);
        }
    }
    content.append(&actions);

    let mut people: Vec<String> = Vec::new();
    for entry in entries {
        for id in joined(entry) {
            if !people.contains(id) {
                people.push(id.clone());
            }
        }
    }
    if !people.is_empty() {
        let group = adw::PreferencesGroup::new();
        group.set_title(&gettext("Joined"));
        for id in &people {
            group.add(&person_row(id));
        }
        content.append(&group);
    }

    let mut history: Vec<Message> = client
        .call_log()
        .into_iter()
        .filter(|entry| entry.chat == chat && matches!(entry.content, Content::Call { .. }))
        .collect();
    history.sort_by_key(|entry| std::cmp::Reverse(entry.timestamp));
    let mut day: Option<(String, adw::PreferencesGroup)> = None;
    for entry in &history {
        let heading = summary::day_heading(entry.timestamp);
        let group = match &day {
            Some((known, group)) if *known == heading => group.clone(),
            _ => {
                let group = adw::PreferencesGroup::new();
                group.set_title(&heading);
                content.append(&group);
                day = Some((heading, group.clone()));
                group
            }
        };
        if let Some(row) = call_row(entry) {
            group.add(&row);
        }
    }

    let clamp = adw::Clamp::new();
    clamp.set_maximum_size(480);
    clamp.set_child(Some(&content));
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
    scrolled.set_vexpand(true);
    scrolled.set_child(Some(&clamp));
    view.set_content(Some(&scrolled));
    Some(view.upcast())
}
