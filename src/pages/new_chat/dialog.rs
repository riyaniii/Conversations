use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;

use crate::application::ConversationsApplication;
use crate::components::set_avatar_image;
use crate::integrations::WhatsApp;

fn whatsapp() -> WhatsApp {
    ConversationsApplication::instance().whatsapp()
}

fn open_chat(chat: &str) {
    if let Some(window) = ConversationsApplication::instance().window() {
        window.show_chat(chat);
    }
}

fn contact_list(check: Option<Rc<RefCell<BTreeSet<String>>>>, changed: Rc<dyn Fn()>) -> (gtk::SearchEntry, gtk::ListBox) {
    let client = whatsapp();
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some(&gettext("Search contacts")));
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    list.set_valign(gtk::Align::Start);
    let empty = gtk::Label::new(Some(&gettext("No contacts found")));
    empty.add_css_class("dimmed");
    empty.set_margin_top(12);
    empty.set_margin_bottom(12);
    list.set_placeholder(Some(&empty));
    for (id, name) in client.contacts() {
        let row = adw::ActionRow::new();
        row.set_title(&glib::markup_escape_text(&name));
        if let Some(phone) = whatsapp::model::phone_of(&id) {
            row.set_subtitle(&whatsapp::util::phone(phone));
        }
        let avatar = adw::Avatar::new(36, Some(&name), true);
        set_avatar_image(&avatar, client.avatar(&id).as_deref());
        row.add_prefix(&avatar);
        row.set_widget_name(&id);
        match &check {
            Some(chosen) => {
                let button = gtk::CheckButton::new();
                button.set_valign(gtk::Align::Center);
                let (chosen, changed, id) = (chosen.clone(), changed.clone(), id.clone());
                button.connect_toggled(move |button| {
                    if button.is_active() {
                        chosen.borrow_mut().insert(id.clone());
                    } else {
                        chosen.borrow_mut().remove(&id);
                    }
                    changed();
                });
                row.add_suffix(&button);
                row.set_activatable_widget(Some(&button));
            }
            None => row.set_activatable(true),
        }
        list.append(&row);
    }
    list.set_filter_func(glib::clone!(
        #[weak]
        search,
        #[upgrade_or]
        true,
        move |row| {
            let query = search.text().to_lowercase();
            let query = query.trim();
            query.is_empty()
                || row.downcast_ref::<adw::ActionRow>().is_some_and(|row| {
                    row.title().to_lowercase().contains(query)
                        || row.subtitle().is_some_and(|phone| phone.replace([' ', '+', '-'], "").contains(query))
                })
        }
    ));
    search.connect_search_changed(glib::clone!(
        #[weak]
        list,
        move |_| list.invalidate_filter()
    ));
    (search, list)
}

fn page(title: &str, content: &gtk::Widget) -> (adw::NavigationPage, adw::HeaderBar) {
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    toolbar.add_top_bar(&header);
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
    let clamp = adw::Clamp::new();
    clamp.set_margin_top(6);
    clamp.set_margin_bottom(18);
    clamp.set_margin_start(12);
    clamp.set_margin_end(12);
    clamp.set_child(Some(content));
    scrolled.set_child(Some(&clamp));
    toolbar.set_content(Some(&scrolled));
    (adw::NavigationPage::new(&toolbar, title), header)
}

pub fn new_chat(parent: &impl IsA<gtk::Widget>) {
    let dialog = adw::Dialog::new();
    dialog.set_content_width(440);
    dialog.set_content_height(640);
    let navigation = adw::NavigationView::new();
    dialog.set_child(Some(&navigation));

    let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
    let actions = gtk::ListBox::new();
    actions.add_css_class("boxed-list");
    actions.set_selection_mode(gtk::SelectionMode::None);
    for (icon, title, name) in [
        ("system-users-symbolic", gettext("New Group"), "group"),
        ("link-symbolic", gettext("Join Group by Link"), "link"),
        ("network-wireless-symbolic", gettext("New Channel"), "channel"),
        ("phone-symbolic", gettext("Phone Number or Username"), "number"),
        ("avatar-default-symbolic", gettext("Message Yourself"), "self"),
    ] {
        let row = adw::ActionRow::new();
        row.set_title(&title);
        row.add_prefix(&gtk::Image::from_icon_name(icon));
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        row.set_activatable(true);
        row.set_widget_name(name);
        actions.append(&row);
    }
    content.append(&actions);

    let (search, contacts) = contact_list(None, Rc::new(|| {}));
    content.append(&search);
    content.append(&contacts);
    contacts.connect_row_activated(glib::clone!(
        #[weak]
        dialog,
        move |_, row| {
            let id = row.widget_name().to_string();
            let client = whatsapp();
            let chat = if client.chat(&id).is_some() {
                Some(id)
            } else {
                whatsapp::model::phone_of(&id).and_then(|phone| client.chat_with_number(phone))
            };
            if let Some(chat) = chat {
                open_chat(&chat);
                dialog.close();
            }
        }
    ));
    actions.connect_row_activated(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        navigation,
        move |_, row| match row.widget_name().as_str() {
            "group" => new_group(&dialog, &navigation),
            "link" => {
                dialog.close();
                if let Some(window) = ConversationsApplication::instance().window() {
                    join_by_link(&window, None);
                }
            }
            "channel" => {
                dialog.close();
                if let Some(window) = ConversationsApplication::instance().window() {
                    new_channel(&window);
                }
            }
            "self" => {
                let client = whatsapp();
                let me = client.me_id();
                let phone = me
                    .split(['@', ':'])
                    .next()
                    .filter(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
                    .map(str::to_owned);
                if let Some(chat) = phone.and_then(|phone| client.chat_with_number(&phone)) {
                    open_chat(&chat);
                    dialog.close();
                }
            }
            _ => {
                dialog.close();
                if let Some(window) = ConversationsApplication::instance().window() {
                    crate::actions::new_chat(window.upcast_ref());
                }
            }
        }
    ));

    let (first, _) = page(&gettext("New Chat"), content.upcast_ref());
    navigation.add(&first);
    dialog.present(Some(parent));
    search.grab_focus();
}

pub fn new_call(parent: &impl IsA<gtk::Widget>) {
    let dialog = adw::Dialog::new();
    dialog.set_content_width(440);
    dialog.set_content_height(640);
    let chosen: Rc<RefCell<BTreeSet<String>>> = Rc::default();
    let window_title = adw::WindowTitle::new(&gettext("New Call"), "");
    let voice = gtk::Button::with_mnemonic(&gettext("_Voice Call"));
    let video = gtk::Button::with_mnemonic(&gettext("Vi_deo Call"));
    for (button, icon) in [(&voice, "call-start-symbolic"), (&video, "camera-video-symbolic")] {
        let content = adw::ButtonContent::new();
        content.set_icon_name(icon);
        content.set_label(&button.label().unwrap_or_default());
        content.set_use_underline(true);
        button.set_child(Some(&content));
        button.add_css_class("pill");
        button.set_sensitive(false);
    }
    voice.add_css_class("suggested-action");
    let changed: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        chosen,
        #[weak]
        window_title,
        #[weak]
        voice,
        #[weak]
        video,
        move || {
            let count = chosen.borrow().len();
            window_title.set_subtitle(&if count == 0 {
                String::new()
            } else {
                gettextrs::ngettext("{} selected", "{} selected", count as u32).replace("{}", &count.to_string())
            });
            voice.set_sensitive(count > 0);
            video.set_sensitive(count > 0);
        }
    ));
    let (search, contacts) = contact_list(Some(chosen.clone()), changed);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
    content.append(&search);
    content.append(&contacts);
    for (button, is_video) in [(&voice, false), (&video, true)] {
        button.connect_clicked(glib::clone!(
            #[strong]
            chosen,
            #[weak]
            dialog,
            move |_| {
                let people: Vec<String> = chosen.borrow().iter().cloned().collect();
                if people.len() == 1 {
                    crate::actions::start_call(dialog.upcast_ref(), &people[0], is_video);
                } else {
                    whatsapp().start_people_call(people, is_video);
                }
                dialog.close();
            }
        ));
    }
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    actions.set_halign(gtk::Align::Center);
    actions.set_margin_top(12);
    actions.set_margin_bottom(12);
    actions.append(&voice);
    actions.append(&video);
    let (first, header) = page(&gettext("New Call"), content.upcast_ref());
    header.set_title_widget(Some(&window_title));
    if let Some(toolbar) = first.child().and_downcast::<adw::ToolbarView>() {
        toolbar.add_bottom_bar(&actions);
    }
    let navigation = adw::NavigationView::new();
    navigation.add(&first);
    dialog.set_child(Some(&navigation));
    dialog.present(Some(parent));
    search.grab_focus();
}

fn new_group(dialog: &adw::Dialog, navigation: &adw::NavigationView) {
    let chosen: Rc<RefCell<BTreeSet<String>>> = Rc::default();
    let next = gtk::Button::with_mnemonic(&gettext("_Next"));
    next.add_css_class("suggested-action");
    next.set_sensitive(false);
    let changed: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[weak]
        next,
        #[strong]
        chosen,
        move || next.set_sensitive(!chosen.borrow().is_empty())
    ));
    let (search, list) = contact_list(Some(chosen.clone()), changed);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.append(&search);
    content.append(&list);
    let (members_page, header) = page(&gettext("Add Members"), content.upcast_ref());
    header.pack_end(&next);
    navigation.push(&members_page);

    next.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        navigation,
        move |_| {
            let group = adw::PreferencesGroup::new();
            group.set_description(Some(
                &gettext("{} members").replace("{}", &chosen.borrow().len().to_string()),
            ));
            let name = adw::EntryRow::new();
            name.set_title(&gettext("Group Name"));
            name.set_max_length(whatsapp::model::GROUP_NAME_LIMIT as i32);
            group.add(&name);
            let picture: Rc<RefCell<Option<std::path::PathBuf>>> = Rc::default();
            let picture_row = adw::ActionRow::new();
            picture_row.set_title(&gettext("Group Picture"));
            picture_row.set_subtitle(&gettext("None"));
            picture_row.set_activatable(true);
            picture_row.add_suffix(&gtk::Image::from_icon_name("image-x-generic-symbolic"));
            picture_row.connect_activated(glib::clone!(
                #[strong]
                picture,
                move |row| {
                    let filter = gtk::FileFilter::new();
                    filter.set_name(Some(&gettext("Pictures")));
                    filter.add_mime_type("image/*");
                    let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
                    filters.append(&filter);
                    let dialog = gtk::FileDialog::new();
                    dialog.set_filters(Some(&filters));
                    let (row, picture) = (row.clone(), picture.clone());
                    dialog.open(row.root().and_downcast_ref::<gtk::Window>(), gtk::gio::Cancellable::NONE, move |result| {
                        if let Some(path) = result.ok().and_then(|file| file.path()) {
                            row.set_subtitle(&glib::markup_escape_text(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
                            picture.replace(Some(path));
                        }
                    });
                }
            ));
            group.add(&picture_row);
            let create = gtk::Button::with_mnemonic(&gettext("_Create"));
            create.add_css_class("suggested-action");
            create.set_sensitive(false);
            name.connect_changed(glib::clone!(
                #[weak]
                create,
                move |name| create.set_sensitive(!name.text().trim().is_empty())
            ));
            let (name_page, header) = page(&gettext("New Group"), group.upcast_ref());
            header.pack_end(&create);
            navigation.push(&name_page);
            name.grab_focus();
            let chosen = chosen.clone();
            create.connect_clicked(glib::clone!(
                #[weak]
                dialog,
                #[weak]
                name,
                move |_| {
                    let members: Vec<String> = chosen.borrow().iter().cloned().collect();
                    whatsapp().create_group(name.text().trim().to_owned(), members, picture.borrow().clone());
                    dialog.close();
                }
            ));
        }
    ));
}

pub fn new_channel(parent: &impl IsA<gtk::Widget>) {
    let dialog = adw::AlertDialog::new(
        Some(&gettext("New Channel")),
        Some(&gettext("Anyone can find and follow a channel. Followers don’t see your phone number.")),
    );
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    let name = adw::EntryRow::new();
    name.set_title(&gettext("Channel Name"));
    name.set_activates_default(true);
    let description = adw::EntryRow::new();
    description.set_title(&gettext("Description (Optional)"));
    description.set_activates_default(true);
    list.append(&name);
    list.append(&description);
    dialog.set_extra_child(Some(&list));
    dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("create", &gettext("C_reate"))]);
    dialog.set_response_appearance("create", adw::ResponseAppearance::Suggested);
    dialog.set_response_enabled("create", false);
    dialog.set_default_response(Some("create"));
    dialog.set_close_response("cancel");
    name.connect_changed(glib::clone!(
        #[weak]
        dialog,
        move |name| dialog.set_response_enabled("create", !name.text().trim().is_empty())
    ));
    dialog.connect_response(Some("create"), move |_, _| {
        whatsapp().send(whatsapp::backend::Command::CreateChannel {
            name: name.text().trim().to_owned(),
            description: description.text().trim().to_owned(),
        });
    });
    dialog.present(Some(parent));
}

pub fn join_by_link(parent: &impl IsA<gtk::Widget>, link: Option<&str>) {
    let Some(link) = link else {
        let dialog = adw::AlertDialog::new(
            Some(&gettext("Join by Link")),
            Some(&gettext("Paste a group invite link or a channel link")),
        );
        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        let entry = adw::EntryRow::new();
        entry.set_title(&gettext("Invite Link"));
        entry.set_activates_default(true);
        list.append(&entry);
        dialog.set_extra_child(Some(&list));
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("next", &gettext("_Continue"))]);
        dialog.set_response_appearance("next", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("next"));
        dialog.set_close_response("cancel");
        let target = parent.clone().upcast::<gtk::Widget>();
        dialog.connect_response(Some("next"), move |_, _| join_by_link(&target, Some(entry.text().trim())));
        dialog.present(Some(parent));
        return;
    };
    if link.contains("/channel/") {
        let code = link.trim().trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_owned();
        if code.is_empty() || !code.chars().all(|c| c.is_ascii_alphanumeric()) {
            if let Some(window) = ConversationsApplication::instance().window() {
                window.toast(&gettext("That is not a channel link"));
            }
            return;
        }
        whatsapp().send(whatsapp::backend::Command::FollowChannel { code });
        return;
    }
    let Some(code) = link
        .trim()
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|code| !code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(str::to_owned)
    else {
        if let Some(window) = ConversationsApplication::instance().window() {
            window.toast(&gettext("That is not a group invite link"));
        }
        return;
    };
    let client = whatsapp();
    let parent = parent.clone().upcast::<gtk::Widget>();
    let handler: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
    let id = client.connect_closure(
        "invite-preview",
        false,
        glib::closure_local!(
            #[strong]
            handler,
            #[strong]
            code,
            move |client: WhatsApp, answered: String, subject: String, description: String, members: u32, error: String| {
                if answered != code {
                    return;
                }
                if let Some(id) = handler.borrow_mut().take() {
                    client.disconnect(id);
                }
                if !error.is_empty() {
                    if let Some(window) = ConversationsApplication::instance().window() {
                        window.toast(&error);
                    }
                    return;
                }
                let body = if description.trim().is_empty() {
                    gettext("{} members").replace("{}", &members.to_string())
                } else {
                    format!("{}\n\n{}", gettext("{} members").replace("{}", &members.to_string()), description)
                };
                let dialog = adw::AlertDialog::new(Some(&subject), Some(&body));
                dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("join", &gettext("_Join Group"))]);
                dialog.set_response_appearance("join", adw::ResponseAppearance::Suggested);
                dialog.set_close_response("cancel");
                let code = code.clone();
                dialog.connect_response(Some("join"), move |_, _| {
                    ConversationsApplication::instance()
                        .whatsapp()
                        .send(whatsapp::backend::Command::JoinInvite(code.clone()));
                });
                dialog.present(Some(&parent));
            }
        ),
    );
    handler.replace(Some(id));
    client.send(whatsapp::backend::Command::PreviewInvite(code));
}

pub fn pick_contacts(parent: &impl IsA<gtk::Widget>, title: &str, action: &str, picked: impl Fn(Vec<String>) + 'static) {
    let dialog = adw::Dialog::new();
    dialog.set_content_width(440);
    dialog.set_content_height(640);
    let chosen: Rc<RefCell<BTreeSet<String>>> = Rc::default();
    let confirm = gtk::Button::with_mnemonic(action);
    confirm.add_css_class("suggested-action");
    confirm.set_sensitive(false);
    let changed: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        chosen,
        #[weak]
        confirm,
        move || confirm.set_sensitive(!chosen.borrow().is_empty())
    ));
    let (search, contacts) = contact_list(Some(chosen.clone()), changed);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
    content.append(&search);
    content.append(&contacts);
    confirm.connect_clicked(glib::clone!(
        #[strong]
        chosen,
        #[weak]
        dialog,
        move |_| {
            picked(chosen.borrow().iter().cloned().collect());
            dialog.close();
        }
    ));
    let (first, header) = page(title, content.upcast_ref());
    header.pack_end(&confirm);
    let navigation = adw::NavigationView::new();
    navigation.add(&first);
    dialog.set_child(Some(&navigation));
    dialog.present(Some(parent));
    search.grab_focus();
}
