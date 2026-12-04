use gettextrs::gettext;
use gtk::glib;
use gtk::prelude::*;
use whatsapp::i18n::Locale;
use whatsapp::markup::{self, Mention};
use whatsapp::model::{Chat, Content, Delivery, Message};

pub fn chat_time(timestamp: i64) -> String {
    if timestamp <= 0 {
        return String::new();
    }
    let Ok(then) = glib::DateTime::from_unix_local(timestamp) else {
        return String::new();
    };
    let Ok(now) = glib::DateTime::now_local() else {
        return String::new();
    };
    let days = days_between(&then, &now);
    let format = match days {
        0 => return clock(&then),
        1 => return gettext("Yesterday"),
        2..=6 => "%A",
        _ if then.year() == now.year() => "%e %b",
        _ => "%x",
    };
    then.format(format).map(|text| text.trim().to_owned()).unwrap_or_default()
}

pub fn day_and_time(timestamp: i64) -> String {
    let (Ok(then), Ok(now)) = (glib::DateTime::from_unix_local(timestamp), glib::DateTime::now_local()) else {
        return String::new();
    };
    let day = match days_between(&then, &now) {
        0 => gettext("Today"),
        1 => gettext("Yesterday"),
        2..=6 => then.format("%A").map(|day| day.to_string()).unwrap_or_default(),
        _ if then.year() == now.year() => then.format("%e %b").map(|day| day.trim().to_owned()).unwrap_or_default(),
        _ => then.format("%x").map(|day| day.to_string()).unwrap_or_default(),
    };
    gettext("{day}, {time}").replace("{day}", &day).replace("{time}", &clock(&then))
}

pub fn same_day(first: i64, second: i64) -> bool {
    match (glib::DateTime::from_unix_local(first), glib::DateTime::from_unix_local(second)) {
        (Ok(first), Ok(second)) => days_between(&first, &second) == 0 && days_between(&second, &first) == 0,
        _ => false,
    }
}

pub fn clock_time(timestamp: i64) -> String {
    glib::DateTime::from_unix_local(timestamp)
        .map(|time| clock(&time))
        .unwrap_or_default()
}

pub fn day_heading(timestamp: i64) -> String {
    let (Ok(then), Ok(now)) = (glib::DateTime::from_unix_local(timestamp), glib::DateTime::now_local()) else {
        return String::new();
    };
    match days_between(&then, &now) {
        0 => gettext("Today"),
        1 => gettext("Yesterday"),
        2..=6 => then.format("%A").map(Into::into).unwrap_or_default(),
        _ if then.year() == now.year() => then.format("%A, %e %B").map(Into::into).unwrap_or_default(),
        _ => then.format("%e %B %Y").map(Into::into).unwrap_or_default(),
    }
}

pub fn local_day(timestamp: i64) -> i64 {
    glib::DateTime::from_unix_local(timestamp)
        .map(|time| (time.to_unix() + i64::from(time.utc_offset().as_seconds())).div_euclid(86_400))
        .unwrap_or(timestamp.div_euclid(86_400))
}

fn days_between(then: &glib::DateTime, now: &glib::DateTime) -> i64 {
    local_day(now.to_unix()) - local_day(then.to_unix())
}

fn clock(time: &glib::DateTime) -> String {
    let twelve_hour = gtk::gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup("org.gnome.desktop.interface", true))
        .filter(|schema| schema.has_key("clock-format"))
        .map(|_| gtk::gio::Settings::new("org.gnome.desktop.interface").string("clock-format") == "12h")
        .unwrap_or(false);
    let format = if twelve_hour { "%l:%M %p" } else { "%H:%M" };
    time.format(format).map(|text| text.trim().to_owned()).unwrap_or_default()
}

pub fn chat_preview(chat: &Chat, typing: Option<&str>, draft: &str) -> String {
    if let Some(typing) = typing {
        return typing.to_owned();
    }
    if !draft.trim().is_empty() {
        return format!("{} {}", gettext("Draft:"), one_line(draft));
    }
    let Some(last) = &chat.last else {
        return String::new();
    };
    let summary = one_line(&last.summary_in(Locale::default()));
    if last.from_me || !chat.is_group() {
        summary
    } else if let Some(sender) = last.sender_name.as_deref().filter(|name| !name.is_empty()) {
        format!("{sender}: {summary}")
    } else {
        summary
    }
}

pub fn message_text(message: &Message) -> String {
    match &message.content {
        Content::Text { text, .. } | Content::Interactive { text, .. } => text.clone(),
        Content::Image { caption: Some(caption), .. }
        | Content::Video { caption: Some(caption), .. }
        | Content::Document { caption: Some(caption), .. } => caption.clone(),
        _ => message.summary_in(Locale::default()),
    }
}

pub fn copy_text(message: &Message) -> String {
    let filled = |text: &Option<String>| text.clone().filter(|text| !text.trim().is_empty());
    match &message.content {
        Content::Text { text, .. } | Content::Interactive { text, .. } => text.clone(),
        Content::Image { caption, .. } | Content::Video { caption, .. } => filled(caption).unwrap_or_default(),
        Content::Document { caption, file_name, .. } => filled(caption).unwrap_or_else(|| file_name.clone()),
        Content::StickerPack { caption, name, .. } => filled(caption).unwrap_or_else(|| name.clone()),
        Content::GroupInvite { caption, name, .. } => filled(caption).unwrap_or_else(|| name.clone()),
        Content::Location { latitude, longitude, name, address } => {
            let place: Vec<String> = [filled(name), filled(address)].into_iter().flatten().collect();
            if place.is_empty() { format!("{latitude}, {longitude}") } else { place.join("\n") }
        }
        Content::LiveLocation { latitude, longitude, .. } => format!("{latitude}, {longitude}"),
        Content::Contact { display_name, vcard } => match vcard_number(vcard) {
            Some(number) => format!("{display_name}\n{number}"),
            None => display_name.clone(),
        },
        Content::Poll { question, options, .. } => std::iter::once(question.clone()).chain(options.iter().cloned()).collect::<Vec<_>>().join("\n"),
        Content::Event { name, place, .. } => [Some(name.clone()), filled(place)].into_iter().flatten().collect::<Vec<_>>().join("\n"),
        Content::Audio { .. } | Content::Sticker { .. } | Content::Revoked | Content::Call { .. } => String::new(),
        _ => message_text(message),
    }
}

pub fn group_notice(message: &Message) -> Option<String> {
    use whatsapp::model::GroupEvent;
    let Content::GroupNotice { event, targets } = &message.content else {
        return None;
    };
    let client = crate::application::ConversationsApplication::instance().whatsapp();
    let me = client.me_id();
    let user = |id: &str| id.split(['@', ':']).next().unwrap_or_default().to_owned();
    let is_me = |id: &str| !me.is_empty() && user(id) == user(&me);
    let named = |id: &str| {
        let name = client.display_name(id);
        if name == gettext("Unknown") {
            client.seen_name(&message.chat, id).unwrap_or(name)
        } else {
            name
        }
    };
    let actor = if message.from_me {
        Some(gettext("You"))
    } else if message.sender.is_empty() {
        None
    } else if let Some(name) = message.sender_name.clone().filter(|name| !name.is_empty()) {
        Some(name)
    } else {
        Some(named(&message.sender))
    };
    let names: Vec<String> = targets
        .iter()
        .map(|id| if is_me(id) { gettext("you") } else { named(id) })
        .collect();
    let people = match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => gettext("{list} and {last}").replace("{list}", &rest.join(", ")).replace("{last}", last),
    };
    let fill = |template: String| {
        template
            .replace("{actor}", actor.as_deref().unwrap_or_default())
            .replace("{people}", &people)
    };
    let with_actor = |known: String, unknown: String| fill(if actor.is_some() { known } else { unknown });
    Some(match event {
        GroupEvent::Created { subject } => with_actor(
            gettext("{actor} created group “{subject}”"),
            gettext("Group “{subject}” was created"),
        )
        .replace("{subject}", subject),
        GroupEvent::Added => with_actor(gettext("{actor} added {people}"), gettext("{people} was added")),
        GroupEvent::Removed => with_actor(gettext("{actor} removed {people}"), gettext("{people} was removed")),
        GroupEvent::Left => {
            let who = if people.is_empty() { actor.clone().unwrap_or_default() } else { people.clone() };
            gettext("{people} left").replace("{people}", &who)
        }
        GroupEvent::Joined => fill(if people.is_empty() {
            gettext("{actor} joined using this group’s invite link")
        } else {
            gettext("{people} joined using this group’s invite link")
        }),
        GroupEvent::Promoted => fill(if names.len() == 1 && targets.first().is_some_and(|id| is_me(id)) {
            gettext("You’re now an admin")
        } else {
            gettext("{people} is now an admin")
        }),
        GroupEvent::Demoted => fill(gettext("{people} is no longer an admin")),
        GroupEvent::Renamed { subject } => with_actor(
            gettext("{actor} changed the group name to “{subject}”"),
            gettext("The group name changed to “{subject}”"),
        )
        .replace("{subject}", subject),
        GroupEvent::DescriptionChanged => with_actor(gettext("{actor} changed the group description"), gettext("The group description changed")),
        GroupEvent::PictureChanged => with_actor(gettext("{actor} changed this group’s icon"), gettext("The group icon changed")),
        GroupEvent::InfoLocked => with_actor(
            gettext("{actor} changed this group’s settings to allow only admins to edit this group’s info"),
            gettext("Only admins can edit this group’s info"),
        ),
        GroupEvent::InfoUnlocked => with_actor(
            gettext("{actor} changed this group’s settings to allow all members to edit this group’s info"),
            gettext("All members can edit this group’s info"),
        ),
        GroupEvent::AdminsOnly => with_actor(
            gettext("{actor} changed this group’s settings to allow only admins to send messages to this group"),
            gettext("Only admins can send messages to this group"),
        ),
        GroupEvent::EveryoneSends => with_actor(
            gettext("{actor} changed this group’s settings to allow all members to send messages to this group"),
            gettext("All members can send messages to this group"),
        ),
        GroupEvent::ApprovalOn => with_actor(gettext("{actor} turned on admin approval to join this group"), gettext("Admin approval to join this group is on")),
        GroupEvent::ApprovalOff => with_actor(gettext("{actor} turned off admin approval to join this group"), gettext("Admin approval to join this group is off")),
        GroupEvent::InviteLinkReset => with_actor(gettext("{actor} reset this group’s invite link"), gettext("This group’s invite link was reset")),
        GroupEvent::NumberChanged => fill(gettext("{people} changed their phone number")),
        GroupEvent::SecurityCodeChanged => fill(gettext("Your security code with {people} changed")),
    })
}

pub fn vcard_number(vcard: &str) -> Option<String> {
    let digits = |text: &str| text.chars().filter(char::is_ascii_digit).collect::<String>();
    vcard
        .lines()
        .find_map(|line| line.split("waid=").nth(1).map(|rest| digits(rest.split([':', ';']).next().unwrap_or_default())))
        .or_else(|| {
            vcard
                .lines()
                .find(|line| line.to_ascii_uppercase().starts_with("TEL"))
                .and_then(|line| line.rsplit(':').next())
                .map(digits)
        })
        .filter(|number| !number.is_empty())
}

pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn shown_delivery(status: Delivery, direct: bool, receipts_off: bool) -> Delivery {
    if receipts_off && direct && status == Delivery::Read {
        Delivery::Delivered
    } else {
        status
    }
}

pub fn delivery_icon(status: Delivery) -> Option<&'static str> {
    match status {
        Delivery::None => None,
        Delivery::Pending => Some("message-pending-symbolic"),
        Delivery::Sent => Some("check-plain-symbolic"),
        Delivery::Delivered => Some("check-double-symbolic"),
        Delivery::Read | Delivery::Played => Some("check-double-symbolic"),
        Delivery::Failed => Some("message-failed-symbolic"),
    }
}

pub fn delivery_label(status: Delivery) -> String {
    match status {
        Delivery::None => String::new(),
        Delivery::Pending => gettext("Sending"),
        Delivery::Sent => gettext("Sent"),
        Delivery::Delivered => gettext("Delivered"),
        Delivery::Read => gettext("Read"),
        Delivery::Played => gettext("Played"),
        Delivery::Failed => gettext("Not sent"),
    }
}

pub fn pango_markup(text: &str, mentions: &[Mention]) -> String {
    let mut markup = String::new();
    for span in markup::spans(text, mentions) {
        let mut piece = glib::markup_escape_text(&span.text).to_string();
        if span.mono {
            piece = format!("<tt>{piece}</tt>");
        }
        if span.bold || span.mention {
            piece = format!("<b>{piece}</b>");
        }
        if span.italic {
            piece = format!("<i>{piece}</i>");
        }
        if span.strike {
            piece = format!("<s>{piece}</s>");
        }
        if span.quote {
            piece = format!("<span alpha=\"70%\">{piece}</span>");
        }
        if let Some(link) = &span.link {
            let href = glib::markup_escape_text(link);
            piece = format!("<a href=\"{href}\">{piece}</a>");
        }
        markup.push_str(&piece);
    }
    markup
}

pub fn is_big_emoji(text: &str) -> bool {
    use unicode_segmentation::UnicodeSegmentation;
    let text = text.trim();
    if text.is_empty() {
        return false;
    }
    let graphemes: Vec<&str> = text.graphemes(true).filter(|g| !g.trim().is_empty()).collect();
    graphemes.len() <= 3
        && graphemes.iter().all(|grapheme| {
            grapheme.chars().any(|c| {
                let c = c as u32;
                (0x1F000..=0x1FAFF).contains(&c) || (0x2600..=0x27BF).contains(&c)
            }) && !grapheme.chars().any(char::is_alphanumeric)
        })
}

pub fn file_size(bytes: u64) -> String {
    glib::format_size(bytes).to_string()
}

pub fn duration(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub fn fold(text: &str) -> String {
    glib::normalize(&text.to_lowercase(), glib::NormalizeMode::DefaultCompose)
        .chars()
        .map(|c| {
            let decomposed = glib::normalize(&c.to_string(), glib::NormalizeMode::Default);
            decomposed.chars().next().unwrap_or(c)
        })
        .collect()
}
