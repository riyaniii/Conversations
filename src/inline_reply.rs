use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;
use gtk::{gio, glib};

use crate::portal;

const INTERFACE: &str = "org.freedesktop.portal.Notification";
const PURPOSE: &str = "im.reply-with-text";
const ACTION: &str = "reply";

fn unbox(value: &glib::Variant) -> glib::Variant {
    value.as_variant().unwrap_or_else(|| value.clone())
}

pub struct Message {
    pub chat: String,
    pub id: String,
    pub title: String,
    pub body: Option<String>,
}

#[derive(Default)]
pub struct InlineReply {
    supported: Rc<Cell<bool>>,
    subscription: RefCell<Option<gio::SignalSubscription>>,
}

impl InlineReply {
    pub fn start(&self, on_reply: impl Fn(String, String, String) + 'static) {
        let supported = self.supported.clone();
        portal::property(INTERFACE, "SupportedOptions", move |options| {
            let purposes = options
                .and_then(|options| glib::VariantDict::new(Some(&options)).lookup::<Vec<String>>("button-purpose").ok().flatten())
                .unwrap_or_default();
            supported.set(purposes.iter().any(|purpose| purpose == PURPOSE));
        });
        let Some(connection) = portal::connection() else {
            return;
        };
        let subscription = connection.subscribe_to_signal(
            Some(portal::DESTINATION),
            Some(INTERFACE),
            Some("ActionInvoked"),
            Some(portal::PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let Some((_, action, parameter)) = signal.parameters.get::<(String, String, Vec<glib::Variant>)>() else {
                    return;
                };
                if action != ACTION {
                    return;
                }
                let target = parameter.first().map(unbox).and_then(|value| value.get::<(String, String)>());
                let text = parameter.get(2).map(unbox).and_then(|value| value.get::<String>());
                if let (Some((chat, id)), Some(text)) = (target, text) {
                    if !text.trim().is_empty() {
                        on_reply(chat, id, text);
                    }
                }
            },
        );
        self.subscription.replace(Some(subscription));
    }

    pub fn send(&self, app: &gio::Application, message: Message, notification: &gio::Notification) {
        if !self.supported.get() {
            notification.add_button_with_target_value(
                &gettext("Reply"),
                "app.reply-to",
                Some(&(message.chat.as_str(), message.id.as_str()).to_variant()),
            );
            app.send_notification(Some(&message.chat), notification);
            return;
        }
        let target = (message.chat.as_str(), message.id.as_str()).to_variant();
        let reply = portal::vardict(&[
            ("label", gettext("Reply").to_variant()),
            ("action", ACTION.to_variant()),
            ("target", target),
            ("purpose", PURPOSE.to_variant()),
        ]);
        let read = portal::vardict(&[
            ("label", gettext("Mark as Read").to_variant()),
            ("action", "app.mark-read".to_variant()),
            ("target", message.chat.to_variant()),
        ]);
        let mut entries = vec![
            ("title", message.title.to_variant()),
            ("category", "im.received".to_variant()),
            ("default-action", "app.open-chat".to_variant()),
            ("default-action-target", message.chat.to_variant()),
            ("buttons", glib::Variant::array_from_iter_with_type(glib::VariantTy::VARDICT, [reply, read])),
        ];
        if let Some(body) = &message.body {
            entries.push(("body", body.to_variant()));
        }
        let parameters = glib::Variant::tuple_from_iter([message.chat.to_variant(), portal::vardict(&entries)]);
        portal::call(INTERFACE, "AddNotification", parameters, |_| {});
    }
}
