use std::cell::RefCell;

use gettextrs::gettext;
use gtk::glib;
use gtk::prelude::*;

use crate::portal;

const INTERFACE: &str = "org.freedesktop.portal.Background";

#[derive(Default)]
pub struct Background {
    status: RefCell<String>,
}

impl Background {
    pub fn request(&self, autostart: bool) {
        let options = portal::vardict(&[
            ("reason", gettext("Receive messages and calls while the window is closed").to_variant()),
            ("autostart", autostart.to_variant()),
            ("commandline", vec!["conversations", "--background"].to_variant()),
            ("dbus-activatable", false.to_variant()),
        ]);
        let parameters = glib::Variant::tuple_from_iter(["".to_variant(), options]);
        portal::call(INTERFACE, "RequestBackground", parameters, |_| {});
    }

    pub fn set_status(&self, message: &str) {
        let message: String = message.chars().take(96).collect();
        if *self.status.borrow() == message {
            return;
        }
        self.status.replace(message.clone());
        let parameters = glib::Variant::tuple_from_iter([portal::vardict(&[("message", message.to_variant())])]);
        portal::call(INTERFACE, "SetStatus", parameters, |_| {});
    }
}
