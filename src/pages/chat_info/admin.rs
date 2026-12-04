use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use whatsapp::backend::Command;
use whatsapp::group_admin::Permission;
use whatsapp::i18n::Locale;

use super::ChatInfoDialog;
use super::shared::*;
use crate::application::ConversationsApplication;
use crate::integrations::{WhatsApp, summary};

pub fn permissions(dialog: &ChatInfoDialog) {
    let chat = dialog.chat().chat().clone();
    let group = adw::PreferencesGroup::new();
    group.set_description(Some(&gettext("Members may:")));
    for permission in Permission::ALL {
        let row = adw::SwitchRow::new();
        row.set_title(&permission.label(Locale::default()));
        row.set_subtitle(&permission.description(Locale::default()));
        row.set_active(permission.value(&chat).unwrap_or(false));
        let id = chat.id.clone();
        row.connect_active_notify(move |row| {
            ConversationsApplication::instance().whatsapp().send(Command::SetGroupPermission {
                chat: id.clone(),
                permission,
                members: row.is_active(),
            });
        });
        group.add(&row);
    }
    let page = adw::PreferencesPage::new();
    page.add(&group);
    push(dialog, &gettext("Group Permissions"), &page);
}

pub fn join_requests(dialog: &ChatInfoDialog) {
    let id = dialog.id();
    let client = dialog.whatsapp();
    client.send(Command::FetchGroupJoinRequests(id.clone()));
    let stack = gtk::Stack::new();
    let list = boxed_list();
    stack.add_named(&empty("contact-new-symbolic", &gettext("No Join Requests")), Some("empty"));
    stack.add_named(&scrolled(&clamped(&list)), Some("list"));
    let fill = Rc::new(glib::clone!(
        #[weak]
        list,
        #[weak]
        stack,
        #[strong]
        id,
        move || {
            list.remove_all();
            let client = ConversationsApplication::instance().whatsapp();
            let requests = client.join_requests(&id);
            stack.set_visible_child_name(if requests.is_empty() { "empty" } else { "list" });
            for request in requests {
                let name = client.display_name(&request.jid);
                let row = adw::ActionRow::new();
                row.set_title(&glib::markup_escape_text(&name));
                if let Some(at) = request.requested_at {
                    row.set_subtitle(&summary::chat_time(at));
                }
                let avatar = adw::Avatar::new(32, Some(&name), true);
                row.add_prefix(&avatar);
                for (icon, tooltip, approve) in [
                    ("window-close-symbolic", gettext("Reject"), false),
                    ("object-select-symbolic", gettext("Approve"), true),
                ] {
                    let button = gtk::Button::from_icon_name(icon);
                    button.add_css_class("flat");
                    button.set_valign(gtk::Align::Center);
                    button.set_tooltip_text(Some(&tooltip));
                    let (chat, participant) = (id.clone(), request.jid.clone());
                    button.connect_clicked(move |button| {
                        button.set_sensitive(false);
                        ConversationsApplication::instance().whatsapp().send(Command::HandleGroupJoinRequest {
                            chat: chat.clone(),
                            participant: participant.clone(),
                            approve,
                        });
                    });
                    row.add_suffix(&button);
                }
                list.append(&row);
            }
        }
    ));
    fill();
    let handler = client.connect_closure(
        "group-changed",
        false,
        glib::closure_local!(
            #[strong]
            fill,
            move |_: WhatsApp, _chat: String| fill()
        ),
    );
    push(dialog, &gettext("Join Requests"), &stack);
    disconnect_on_destroy(&stack, client, handler);
}
