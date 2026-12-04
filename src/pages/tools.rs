use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use whatsapp::archive::cleanup::SelectiveCleanFilter;
use whatsapp::backend::Command;

use crate::application::ConversationsApplication;
use crate::integrations::{ChatObject, WhatsApp};

fn whatsapp() -> WhatsApp {
    ConversationsApplication::instance().whatsapp()
}

pub fn cleanup(parent: &gtk::Widget) {
    let engine = whatsapp();
    engine.clear_cleanup_preview();
    let dialog = adw::PreferencesDialog::new();
    dialog.set_title(&gettext("Clean Up Messages"));
    let page = adw::PreferencesPage::new();
    let which = adw::PreferencesGroup::new();
    which.set_description(Some(&gettext("Removes messages from this computer only. Your phone keeps them.")));

    let mut chats: Vec<ChatObject> = engine.chats().iter::<ChatObject>().flatten().collect();
    chats.sort_by_key(|chat| chat.name().to_lowercase());
    let ids: Vec<Option<String>> = std::iter::once(None).chain(chats.iter().map(|chat| Some(chat.id()))).collect();
    let names: Vec<String> = std::iter::once(gettext("All Chats")).chain(chats.iter().map(ChatObject::name)).collect();
    let chat_row = adw::ComboRow::new();
    chat_row.set_title(&gettext("Chat"));
    chat_row.set_model(Some(&gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>())));
    chat_row.set_enable_search(true);
    which.add(&chat_row);
    let age = adw::SpinRow::with_range(0.0, 3650.0, 30.0);
    age.set_title(&gettext("Older Than (Days)"));
    age.set_value(365.0);
    which.add(&age);
    page.add(&which);

    let kinds = adw::PreferencesGroup::new();
    kinds.set_title(&gettext("What"));
    let kind_rows: Vec<(String, adw::SwitchRow)> = [
        ("image", gettext("Photos")),
        ("video", gettext("Videos")),
        ("audio", gettext("Voice Messages and Audio")),
        ("document", gettext("Files")),
        ("sticker", gettext("Stickers")),
        ("text", gettext("Text Messages")),
    ]
    .into_iter()
    .map(|(kind, title)| {
        let row = adw::SwitchRow::new();
        row.set_title(&title);
        row.set_active(kind != "text");
        kinds.add(&row);
        (kind.to_owned(), row)
    })
    .collect();
    page.add(&kinds);

    let keep = adw::PreferencesGroup::new();
    keep.set_title(&gettext("Keep"));
    let starred = adw::SwitchRow::new();
    starred.set_title(&gettext("Starred Messages"));
    starred.set_active(true);
    let pinned = adw::SwitchRow::new();
    pinned.set_title(&gettext("Pinned Messages"));
    pinned.set_active(true);
    let files = adw::SwitchRow::new();
    files.set_title(&gettext("Also Delete Downloaded Files"));
    files.set_active(true);
    keep.add(&starred);
    keep.add(&pinned);
    keep.add(&files);
    page.add(&keep);

    let result = adw::PreferencesGroup::new();
    let summary = adw::ActionRow::new();
    summary.set_title(&gettext("Nothing checked yet"));
    result.add(&summary);
    let check = adw::ButtonRow::new();
    check.set_title(&gettext("_Check What Would Go"));
    check.set_use_underline(true);
    result.add(&check);
    let clean = adw::ButtonRow::new();
    clean.set_title(&gettext("_Clean Up…"));
    clean.set_use_underline(true);
    clean.add_css_class("destructive-action");
    clean.set_sensitive(false);
    result.add(&clean);
    page.add(&result);
    dialog.add(&page);

    let build = std::rc::Rc::new(move || SelectiveCleanFilter {
        chat: ids.get(chat_row.selected() as usize).cloned().flatten(),
        kinds: kind_rows.iter().filter(|(_, row)| row.is_active()).map(|(kind, _)| kind.clone()).collect(),
        older_than_days: Some(age.value() as u32).filter(|days| *days > 0),
        sender: None,
        from_me_only: false,
        exclude_starred: starred.is_active(),
        exclude_pinned: pinned.is_active(),
        delete_media_files: files.is_active(),
        prevent_replay: true,
    });
    let builder = build.clone();
    check.connect_activated(move |_| whatsapp().send(Command::PreviewSelectiveCleanup { filter: builder() }));
    clean.connect_activated(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            let alert = adw::AlertDialog::new(Some(&gettext("Clean Up Messages?")), Some(&gettext("The messages are removed from this computer and cannot be brought back.")));
            alert.add_responses(&[("cancel", &gettext("_Cancel")), ("clean", &gettext("_Clean Up"))]);
            alert.set_response_appearance("clean", adw::ResponseAppearance::Destructive);
            alert.set_close_response("cancel");
            let build = build.clone();
            alert.connect_response(Some("clean"), glib::clone!(
                #[weak]
                dialog,
                move |_, _| {
                    whatsapp().send(Command::ExecuteSelectiveCleanup { filter: build() });
                    dialog.close();
                }
            ));
            alert.present(Some(&dialog));
        }
    ));
    let handler = engine.connect_closure(
        "cleanup-changed",
        false,
        glib::closure_local!(
            #[weak]
            summary,
            #[weak]
            clean,
            move |client: WhatsApp| match client.cleanup_preview() {
                Some(Ok(preview)) => {
                    summary.set_title(&gettext("{} messages, {} files").replacen("{}", &preview.message_count.to_string(), 1).replacen("{}", &preview.media_count.to_string(), 1));
                    summary.set_subtitle(&gettext("About {} freed").replace("{}", &glib::format_size(preview.estimated_bytes)));
                    clean.set_sensitive(preview.message_count > 0);
                }
                Some(Err(error)) => {
                    summary.set_title(&error);
                    clean.set_sensitive(false);
                }
                None => {}
            }
        ),
    );
    let handler = std::cell::RefCell::new(Some(handler));
    dialog.connect_closed(move |_| {
        if let Some(handler) = handler.borrow_mut().take() {
            whatsapp().disconnect(handler);
        }
    });
    dialog.present(Some(parent));
}

pub fn download_queue(parent: &gtk::Widget) {
    let dialog = adw::PreferencesDialog::new();
    dialog.set_title(&gettext("Downloads"));
    let page = adw::PreferencesPage::new();
    let controls = adw::PreferencesGroup::new();
    let pause = adw::SwitchRow::new();
    pause.set_title(&gettext("Pause Automatic Downloads"));
    pause.set_subtitle(&gettext("Downloads you click still start"));
    pause.set_active(whatsapp().extras().settings().download_rules.paused);
    pause.connect_active_notify(|row| {
        let paused = row.is_active();
        whatsapp().update_extras(|settings| settings.download_rules.paused = paused);
        whatsapp().send(Command::PauseDownloads(paused));
    });
    controls.add(&pause);
    page.add(&controls);
    let group = adw::PreferencesGroup::new();
    page.add(&group);
    dialog.add(&page);

    let fill = glib::clone!(
        #[weak]
        group,
        move |client: &WhatsApp| {
            while let Some(row) = group.row(0) {
                group.remove(&row);
            }
            let items = client.downloads();
            group.set_description((items.is_empty()).then(|| gettext("Nothing is downloading")).as_deref());
            for item in items {
                let row = adw::ActionRow::new();
                row.set_title(&glib::markup_escape_text(&item.name));
                let state = if item.queued { gettext("Waiting") } else { format!("{}%", item.percent) };
                row.set_subtitle(&format!("{} · {state} · {}", glib::format_size(item.size), client.display_name(&item.chat)));
                let cancel = gtk::Button::from_icon_name("window-close-symbolic");
                cancel.add_css_class("flat");
                cancel.set_valign(gtk::Align::Center);
                cancel.set_tooltip_text(Some(&gettext("Cancel")));
                let (chat, message, card) = (item.chat.clone(), item.message.clone(), item.card);
                cancel.connect_clicked(move |_| client_cancel(&chat, &message, card));
                row.add_suffix(&cancel);
                group.add(&row);
            }
        }
    );
    fill(&whatsapp());
    let handler = whatsapp().connect_closure("downloads-changed", false, glib::closure_local!(move |client: WhatsApp| fill(&client)));
    let handler = std::cell::RefCell::new(Some(handler));
    dialog.connect_closed(move |_| {
        if let Some(handler) = handler.borrow_mut().take() {
            whatsapp().disconnect(handler);
        }
    });
    dialog.present(Some(parent));
}

fn client_cancel(chat: &str, message: &str, card: Option<usize>) {
    whatsapp().send(Command::CancelDownload { chat: chat.to_owned(), message: message.to_owned(), card });
}
