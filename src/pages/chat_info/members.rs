use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::{gio, glib};
use whatsapp::backend::Command;
use whatsapp::group_admin::MemberChange;
use whatsapp::model::Chat;

use super::ChatInfoDialog;
use super::shared::*;
use crate::application::ConversationsApplication;
use crate::components::set_avatar_image;
use crate::integrations::WhatsApp;

fn is_me(client: &WhatsApp, id: &str) -> bool {
    let user = |id: &str| id.split(['@', ':']).next().unwrap_or_default().to_owned();
    let me = client.me_id();
    !me.is_empty() && user(&me) == user(id)
}

pub fn sorted_members(client: &WhatsApp, chat: &Chat) -> Vec<String> {
    let settings = chat.group_settings.clone().unwrap_or_default();
    let mut members = chat.participants.clone();
    members.sort_by_key(|id| {
        let rank = if is_me(client, id) {
            0
        } else if settings.super_admins.contains(id) {
            1
        } else if settings.admins.contains(id) {
            2
        } else {
            3
        };
        (rank, client.display_name(id).to_lowercase())
    });
    members
}

pub fn member_row(dialog: &ChatInfoDialog, chat: &Chat, member: &str) -> adw::ActionRow {
    let client = dialog.whatsapp();
    let settings = chat.group_settings.clone().unwrap_or_default();
    let me = is_me(&client, member);
    let name = if me { gettext("You") } else { client.display_name(member) };
    let row = adw::ActionRow::new();
    row.set_title(&glib::markup_escape_text(&name));
    let creator = settings.super_admins.iter().any(|id| id == member);
    let admin = creator || settings.admins.iter().any(|id| id == member);
    let role = if creator {
        gettext("Group Creator")
    } else if admin {
        gettext("Admin")
    } else {
        whatsapp::model::phone_of(member).map(whatsapp::util::phone).unwrap_or_default()
    };
    let role = match client.member_label(&chat.id, member) {
        Some(tag) if role.is_empty() => tag,
        Some(tag) => format!("{tag} · {role}"),
        None => role,
    };
    row.set_subtitle(&glib::markup_escape_text(&role));
    let avatar = adw::Avatar::new(36, Some(&name), true);
    set_avatar_image(&avatar, client.avatar(member).as_deref());
    row.add_prefix(&avatar);

    if chat.admin && !me && !creator {
        let menu = gio::Menu::new();
        let target = member.to_variant();
        let item = |label: String, action: &str| {
            let item = gio::MenuItem::new(Some(&label), None);
            item.set_action_and_target_value(Some(action), Some(&target));
            item
        };
        if admin {
            menu.append_item(&item(gettext("_Dismiss as Admin"), "member.demote"));
        } else {
            menu.append_item(&item(gettext("_Make Admin"), "member.promote"));
        }
        menu.append_item(&item(gettext("_Remove From Group"), "member.remove"));
        let button = gtk::MenuButton::new();
        button.set_icon_name("view-more-symbolic");
        button.add_css_class("flat");
        button.set_valign(gtk::Align::Center);
        button.set_menu_model(Some(&menu));
        button.set_tooltip_text(Some(&gettext("Member Menu")));
        row.add_suffix(&button);
        let actions = gio::SimpleActionGroup::new();
        let chat_id = chat.id.clone();
        for (name, change) in [("promote", MemberChange::Promote), ("demote", MemberChange::Demote), ("remove", MemberChange::Remove)] {
            let action = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
            let chat_id = chat_id.clone();
            action.connect_activate(move |_, value| {
                if let Some(member) = value.and_then(|value| value.get::<String>()) {
                    ConversationsApplication::instance().whatsapp().send(Command::ChangeGroupMember {
                        chat: chat_id.clone(),
                        member,
                        change,
                    });
                }
            });
            actions.add_action(&action);
        }
        row.insert_action_group("member", Some(&actions));
    }

    if !me {
        row.set_activatable(true);
        let member = member.to_owned();
        row.connect_activated(glib::clone!(
            #[weak]
            dialog,
            move |_| {
                let client = dialog.whatsapp();
                let chat = if client.chat(&member).is_some() {
                    Some(member.clone())
                } else {
                    whatsapp::model::phone_of(&member).and_then(|phone| client.chat_with_number(phone))
                };
                if let (Some(chat), Some(window)) = (chat, ConversationsApplication::instance().window()) {
                    window.show_chat(&chat);
                    dialog.close();
                }
            }
        ));
    }
    row
}

pub fn all_members(dialog: &ChatInfoDialog) {
    let chat = dialog.chat().chat().clone();
    let client = dialog.whatsapp();
    let box_ = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some(&gettext("Search members")));
    box_.append(&search);
    let list = boxed_list();
    for member in sorted_members(&client, &chat) {
        let row = member_row(dialog, &chat, &member);
        list.append(&row);
    }
    list.set_filter_func(glib::clone!(
        #[weak]
        search,
        #[upgrade_or]
        true,
        move |row| {
            let query = search.text().to_lowercase();
            query.trim().is_empty()
                || row.downcast_ref::<adw::ActionRow>().is_some_and(|row| {
                    row.title().to_lowercase().contains(query.trim()) || row.subtitle().is_some_and(|s| s.contains(query.trim()))
                })
        }
    ));
    search.connect_search_changed(glib::clone!(
        #[weak]
        list,
        move |_| list.invalidate_filter()
    ));
    box_.append(&list);
    push(
        dialog,
        &gettext("{} Members").replace("{}", &chat.participants.len().to_string()),
        &scrolled(&clamped(&box_)),
    );
}

pub fn add_members(dialog: &ChatInfoDialog) {
    let chat = dialog.chat().chat().clone();
    let client = dialog.whatsapp();
    let chosen: Rc<RefCell<BTreeSet<String>>> = Rc::default();
    let box_ = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some(&gettext("Search contacts")));
    box_.append(&search);
    let list = boxed_list();
    let add = gtk::Button::with_mnemonic(&gettext("_Add"));
    add.add_css_class("suggested-action");
    add.set_sensitive(false);
    let people: Vec<(String, String)> = client
        .contacts()
        .into_iter()
        .filter(|(id, _)| !chat.participants.contains(id))
        .collect();
    for (id, name) in people {
        let row = adw::ActionRow::new();
        row.set_title(&glib::markup_escape_text(&name));
        let avatar = adw::Avatar::new(32, Some(&name), true);
        set_avatar_image(&avatar, client.avatar(&id).as_deref());
        row.add_prefix(&avatar);
        let check = gtk::CheckButton::new();
        check.set_valign(gtk::Align::Center);
        let chosen = chosen.clone();
        check.connect_toggled(glib::clone!(
            #[weak]
            add,
            move |check| {
                if check.is_active() {
                    chosen.borrow_mut().insert(id.clone());
                } else {
                    chosen.borrow_mut().remove(&id);
                }
                add.set_sensitive(!chosen.borrow().is_empty());
            }
        ));
        row.add_suffix(&check);
        row.set_activatable_widget(Some(&check));
        list.append(&row);
    }
    list.set_filter_func(glib::clone!(
        #[weak]
        search,
        #[upgrade_or]
        true,
        move |row| {
            let query = search.text().to_lowercase();
            row.downcast_ref::<adw::ActionRow>().is_some_and(|row| row.title().to_lowercase().contains(query.trim()))
        }
    ));
    search.connect_search_changed(glib::clone!(
        #[weak]
        list,
        move |_| list.invalidate_filter()
    ));
    box_.append(&list);
    let header = push(dialog, &gettext("Add Members"), &scrolled(&clamped(&box_)));
    header.pack_end(&add);
    let id = chat.id.clone();
    add.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            let members: Vec<String> = chosen.borrow().iter().cloned().collect();
            dialog.whatsapp().send(Command::AddGroupMembers { chat: id.clone(), members });
            dialog.pop();
        }
    ));
}
