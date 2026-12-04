use gtk::prelude::*;
use gtk::{gio, glib};

pub const DESTINATION: &str = "org.freedesktop.portal.Desktop";
pub const PATH: &str = "/org/freedesktop/portal/desktop";

pub fn connection() -> Option<gio::DBusConnection> {
    gio::Application::default().and_then(|app| app.dbus_connection())
}

pub fn call(interface: &str, method: &str, parameters: glib::Variant, done: impl FnOnce(Option<glib::Variant>) + 'static) {
    let Some(connection) = connection() else {
        done(None);
        return;
    };
    let label = format!("{interface}.{method}");
    connection.call(
        Some(DESTINATION),
        PATH,
        interface,
        method,
        Some(&parameters),
        None,
        gio::DBusCallFlags::NONE,
        -1,
        gio::Cancellable::NONE,
        move |result| match result {
            Ok(value) => done(Some(value)),
            Err(error) => {
                log::debug!("{label} failed: {error}");
                done(None);
            }
        },
    );
}

pub fn property(interface: &str, name: &str, done: impl FnOnce(Option<glib::Variant>) + 'static) {
    call(
        "org.freedesktop.DBus.Properties",
        "Get",
        (interface, name).to_variant(),
        move |value| done(value.and_then(|value| value.child_value(0).as_variant())),
    );
}

pub fn vardict(entries: &[(&str, glib::Variant)]) -> glib::Variant {
    let dict = glib::VariantDict::new(None);
    for (key, value) in entries {
        dict.insert_value(key, value);
    }
    dict.end()
}
