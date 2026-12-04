use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use whatsapp::backend::Command;

use crate::application::ConversationsApplication;

fn time_row(title: &str, hour: i32, minute: i32) -> (adw::ActionRow, gtk::SpinButton, gtk::SpinButton) {
    let row = adw::ActionRow::new();
    row.set_title(title);
    let hours = gtk::SpinButton::with_range(0.0, 23.0, 1.0);
    hours.set_value(f64::from(hour));
    hours.set_valign(gtk::Align::Center);
    hours.set_wrap(true);
    let minutes = gtk::SpinButton::with_range(0.0, 59.0, 5.0);
    minutes.set_value(f64::from(minute));
    minutes.set_valign(gtk::Align::Center);
    minutes.set_wrap(true);
    let separator = gtk::Label::new(Some(":"));
    row.add_suffix(&hours);
    row.add_suffix(&separator);
    row.add_suffix(&minutes);
    (row, hours, minutes)
}

fn unix(date: &glib::DateTime, hour: i32, minute: i32) -> Option<i64> {
    glib::DateTime::from_local(date.year(), date.month(), date.day_of_month(), hour, minute, 0.0)
        .ok()
        .map(|time| time.to_unix())
}

pub fn new_event(parent: &impl IsA<gtk::Widget>, chat: String) {
    let dialog = adw::Dialog::new();
    dialog.set_title(&gettext("New Event"));
    dialog.set_content_width(440);
    dialog.set_content_height(620);

    let page = adw::PreferencesPage::new();
    let about = adw::PreferencesGroup::new();
    let name = adw::EntryRow::new();
    name.set_title(&gettext("Event Name"));
    let description = adw::EntryRow::new();
    description.set_title(&gettext("Description"));
    let place = adw::EntryRow::new();
    place.set_title(&gettext("Location"));
    about.add(&name);
    about.add(&description);
    about.add(&place);
    page.add(&about);

    let when = adw::PreferencesGroup::new();
    when.set_title(&gettext("When"));
    let calendar = gtk::Calendar::new();
    calendar.add_css_class("card");
    let calendar_row = gtk::ListBoxRow::new();
    calendar_row.set_activatable(false);
    calendar_row.set_child(Some(&calendar));
    when.add(&calendar_row);
    let now = glib::DateTime::now_local().ok();
    let next_hour = now.as_ref().map_or(18, |now| (now.hour() + 1).min(23));
    let (start_row, start_hours, start_minutes) = time_row(&gettext("Starts"), next_hour, 0);
    when.add(&start_row);
    let has_end = adw::SwitchRow::new();
    has_end.set_title(&gettext("End Time"));
    when.add(&has_end);
    let (end_row, end_hours, end_minutes) = time_row(&gettext("Ends"), (next_hour + 1).min(23), 0);
    has_end.bind_property("active", &end_row, "visible").sync_create().build();
    when.add(&end_row);
    let call = adw::SwitchRow::new();
    call.set_title(&gettext("Call"));
    call.set_subtitle(&gettext("A voice or video call instead of a meeting"));
    when.add(&call);
    page.add(&when);

    let create = gtk::Button::with_mnemonic(&gettext("_Create"));
    create.add_css_class("suggested-action");
    create.set_sensitive(false);
    name.connect_changed(glib::clone!(
        #[weak]
        create,
        move |entry| create.set_sensitive(!entry.text().trim().is_empty())
    ));
    create.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            let date = calendar.date();
            let Some(start) = unix(&date, start_hours.value_as_int(), start_minutes.value_as_int()) else {
                return;
            };
            let end = has_end
                .is_active()
                .then(|| unix(&date, end_hours.value_as_int(), end_minutes.value_as_int()))
                .flatten()
                .filter(|end| *end > start);
            let text = |entry: &adw::EntryRow| Some(entry.text().trim().to_owned()).filter(|text| !text.is_empty());
            ConversationsApplication::instance().whatsapp().send(Command::CreateEvent {
                chat: chat.clone(),
                name: name.text().trim().to_owned(),
                description: text(&description),
                start,
                end,
                place: text(&place),
                call: call.is_active(),
            });
            dialog.close();
        }
    ));

    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.pack_end(&create);
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&page));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(parent));
}

pub fn share_contacts(parent: &impl IsA<gtk::Widget>, chat: String) {
    crate::pages::new_chat::pick_contacts(parent, &gettext("Share Contacts"), &gettext("_Send"), move |people| {
        let whatsapp = ConversationsApplication::instance().whatsapp();
        for person in people {
            let Some(phone) = whatsapp::model::phone_of(&person) else {
                continue;
            };
            whatsapp.send(Command::SendContact {
                chat: chat.clone(),
                name: whatsapp.display_name(&person),
                phone: phone.to_owned(),
            });
        }
    });
}
