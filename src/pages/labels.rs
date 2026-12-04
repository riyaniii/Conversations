use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use whatsapp::backend::Command;

use crate::application::ConversationsApplication;
use crate::integrations::WhatsApp;

const COLORS: [&str; 8] = ["#3b82f6", "#22c55e", "#eab308", "#f97316", "#ef4444", "#a855f7", "#ec4899", "#14b8a6"];

fn whatsapp() -> WhatsApp {
    ConversationsApplication::instance().whatsapp()
}

fn dot(color: &str) -> gtk::Widget {
    let dot = gtk::Label::new(Some("●"));
    let provider_class = format!("label-{}", color.trim_start_matches('#'));
    dot.add_css_class(&provider_class);
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&format!(".{provider_class} {{ color: {color}; }}"));
    gtk::style_context_add_provider_for_display(&dot.display(), &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    dot.upcast()
}

fn new_label_row(group: &adw::PreferencesGroup) {
    let row = adw::EntryRow::new();
    row.set_title(&gettext("New Label"));
    row.set_show_apply_button(true);
    row.set_max_length(whatsapp::archive::NAME_LIMIT as i32);
    row.connect_apply(|row| {
        let name = row.text().trim().to_owned();
        if name.is_empty() {
            return;
        }
        let color = COLORS[whatsapp().labels().len() % COLORS.len()];
        whatsapp().send(Command::CreateLabel { name, color_hex: color.to_owned() });
        row.set_text("");
    });
    group.add(&row);
}

pub fn assign(parent: &gtk::Widget, chat: &str) {
    let dialog = adw::PreferencesDialog::new();
    dialog.set_title(&gettext("Labels"));
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    page.add(&group);
    let new_group = adw::PreferencesGroup::new();
    new_label_row(&new_group);
    page.add(&new_group);
    dialog.add(&page);
    let chat = chat.to_owned();
    let fill: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[weak]
        group,
        move || {
            while let Some(row) = group.row(0) {
                group.remove(&row);
            }
            let wearing = whatsapp().chat(&chat).map(|object| object.chat().labels.clone()).unwrap_or_default();
            let labels = whatsapp().labels();
            group.set_description(labels.is_empty().then(|| gettext("Labels stay on this computer. Make one below.")).as_deref());
            for label in labels {
                let row = adw::SwitchRow::new();
                row.set_title(&glib::markup_escape_text(&label.name));
                row.add_prefix(&dot(&label.color_hex));
                row.set_active(wearing.contains(&label.id));
                let (chat, id) = (chat.clone(), label.id.clone());
                row.connect_active_notify(move |row| {
                    let client = whatsapp();
                    let mut labels = client.chat(&chat).map(|object| object.chat().labels.clone()).unwrap_or_default();
                    labels.retain(|other| other != &id);
                    if row.is_active() {
                        labels.push(id.clone());
                    }
                    client.send(Command::SetChatLabels { chat: chat.clone(), labels });
                });
                group.add(&row);
            }
        }
    ));
    fill();
    let handler = whatsapp().connect_closure("labels-changed", false, glib::closure_local!(move |_: WhatsApp| fill()));
    let handler = std::cell::RefCell::new(Some(handler));
    dialog.connect_closed(move |_| {
        if let Some(handler) = handler.borrow_mut().take() {
            whatsapp().disconnect(handler);
        }
    });
    dialog.present(Some(parent));
}

pub fn manage(parent: &gtk::Widget, filter: impl Fn(String, String) + Clone + 'static) {
    let dialog = adw::PreferencesDialog::new();
    dialog.set_title(&gettext("Labels"));
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    page.add(&group);
    let new_group = adw::PreferencesGroup::new();
    new_label_row(&new_group);
    page.add(&new_group);
    dialog.add(&page);
    let fill: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[weak]
        group,
        #[weak]
        dialog,
        move || {
            while let Some(row) = group.row(0) {
                group.remove(&row);
            }
            let labels = whatsapp().labels();
            group.set_description(labels.is_empty().then(|| gettext("No labels yet. Labels stay on this computer.")).as_deref());
            for label in labels {
                let row = adw::ActionRow::new();
                row.set_title(&glib::markup_escape_text(&label.name));
                row.add_prefix(&dot(&label.color_hex));
                row.set_activatable(true);
                let (filter, id, name) = (filter.clone(), label.id.clone(), label.name.clone());
                row.connect_activated(glib::clone!(
                    #[weak]
                    dialog,
                    move |_| {
                        filter(id.clone(), name.clone());
                        dialog.close();
                    }
                ));
                let rename = gtk::Button::from_icon_name("document-edit-symbolic");
                rename.add_css_class("flat");
                rename.set_valign(gtk::Align::Center);
                rename.set_tooltip_text(Some(&gettext("Rename")));
                let label_for_rename = label.clone();
                rename.connect_clicked(move |button| {
                    let alert = adw::AlertDialog::new(Some(&gettext("Rename Label")), None);
                    let entry = gtk::Entry::new();
                    entry.set_text(&label_for_rename.name);
                    entry.set_activates_default(true);
                    alert.set_extra_child(Some(&entry));
                    alert.add_responses(&[("cancel", &gettext("_Cancel")), ("rename", &gettext("_Rename"))]);
                    alert.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
                    alert.set_default_response(Some("rename"));
                    let label = label_for_rename.clone();
                    alert.connect_response(Some("rename"), move |_, _| {
                        let name = entry.text().trim().to_owned();
                        if !name.is_empty() {
                            whatsapp().send(Command::UpdateLabel { id: label.id.clone(), name, color_hex: label.color_hex.clone() });
                        }
                    });
                    alert.present(Some(button));
                });
                row.add_suffix(&rename);
                let delete = gtk::Button::from_icon_name("user-trash-symbolic");
                delete.add_css_class("flat");
                delete.set_valign(gtk::Align::Center);
                delete.set_tooltip_text(Some(&gettext("Delete")));
                let id = label.id.clone();
                delete.connect_clicked(move |_| whatsapp().send(Command::DeleteLabel(id.clone())));
                row.add_suffix(&delete);
                group.add(&row);
            }
        }
    ));
    fill();
    let handler = whatsapp().connect_closure("labels-changed", false, glib::closure_local!(move |_: WhatsApp| fill()));
    let handler = std::cell::RefCell::new(Some(handler));
    dialog.connect_closed(move |_| {
        if let Some(handler) = handler.borrow_mut().take() {
            whatsapp().disconnect(handler);
        }
    });
    dialog.present(Some(parent));
}
