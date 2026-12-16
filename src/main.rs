mod actions;
mod app_lock;
mod application;
mod background;
mod components;
mod config;
mod constants;
mod inline_reply;
mod integrations;
mod launcher;
mod pages;
mod portal;
mod search_provider;
mod theme;

use gettextrs::{bind_textdomain_codeset, bindtextdomain, setlocale, textdomain, LocaleCategory};
use gtk::{gio, glib};
use gtk::prelude::*;

use self::application::ConversationsApplication;
use self::config::{GETTEXT_PACKAGE, LOCALEDIR, PKGDATADIR};

fn main() -> glib::ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("conversations=info,whatsapp=info"))
        .init();

    setlocale(LocaleCategory::LcAll, "");
    bindtextdomain(GETTEXT_PACKAGE, LOCALEDIR).expect("Unable to bind the text domain");
    bind_textdomain_codeset(GETTEXT_PACKAGE, "UTF-8").expect("Unable to set the text domain encoding");
    textdomain(GETTEXT_PACKAGE).expect("Unable to switch to the text domain");

    let resources = gio::Resource::load(format!("{PKGDATADIR}/conversations.gresource"))
        .expect("Could not load resources");
    gio::resources_register(&resources);
    glib::set_application_name(constants::NAME);

    ConversationsApplication::new().run()
}
