use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use whatsapp::backend::Command;

use super::ChatInfoDialog;
use super::shared::*;
use crate::application::ConversationsApplication;
use crate::components::qr_texture;
use crate::integrations::WhatsApp;

pub fn invite_link(dialog: &ChatInfoDialog) {
    let client = dialog.whatsapp();
    let id = dialog.id();
    let box_ = gtk::Box::new(gtk::Orientation::Vertical, 18);
    let picture = gtk::Picture::new();
    picture.set_size_request(220, 220);
    picture.set_can_shrink(false);
    picture.set_halign(gtk::Align::Center);
    picture.add_css_class("qr-code");
    let link = gtk::Label::new(Some(&gettext("Getting the link…")));
    link.set_selectable(true);
    link.set_wrap(true);
    link.set_justify(gtk::Justification::Center);
    let list = boxed_list();
    let copy = adw::ButtonRow::new();
    copy.set_title(&gettext("_Copy Link"));
    copy.set_use_underline(true);
    copy.set_start_icon_name(Some("edit-copy-symbolic"));
    copy.set_sensitive(false);
    list.append(&copy);
    let reset = adw::ButtonRow::new();
    reset.set_title(&gettext("_Reset Link…"));
    reset.set_use_underline(true);
    reset.add_css_class("destructive-action");
    reset.set_visible(client.is_admin(&id));
    list.append(&reset);
    box_.append(&picture);
    box_.append(&link);
    box_.append(&list);

    let current: Rc<RefCell<String>> = Rc::default();
    let handler = client.connect_closure(
        "invite-link",
        false,
        glib::closure_local!(
            #[weak]
            link,
            #[weak]
            picture,
            #[weak]
            copy,
            #[strong]
            current,
            #[strong]
            id,
            move |_: WhatsApp, chat: String, url: String| {
                if chat != id {
                    return;
                }
                if url.is_empty() {
                    link.set_label(&gettext("Could not get the link"));
                    return;
                }
                link.set_label(&url);
                picture.set_paintable(qr_texture(&url).as_ref());
                copy.set_sensitive(true);
                current.replace(url);
            }
        ),
    );
    copy.connect_activated(glib::clone!(
        #[strong]
        current,
        move |row| {
            row.clipboard().set_text(&current.borrow());
            if let Some(window) = ConversationsApplication::instance().window() {
                window.toast(&gettext("Link copied"));
            }
        }
    ));
    reset.connect_activated(glib::clone!(
        #[weak]
        dialog,
        #[strong]
        id,
        move |_| {
            let id = id.clone();
            dialog.confirm(
                gettext("Reset Invite Link?"),
                gettext("The current link stops working. Anyone with it can no longer join."),
                gettext("_Reset"),
                move |client| client.send(Command::GroupInviteLink { chat: id.clone(), reset: true }),
            );
        }
    ));
    client.send(Command::GroupInviteLink { chat: id.clone(), reset: false });
    push(dialog, &gettext("Invite Link"), &scrolled(&clamped(&box_)));
    disconnect_on_destroy(&box_, client, handler);
}
