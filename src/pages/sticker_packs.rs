use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use whatsapp::backend::Command;

use crate::application::ConversationsApplication;
use crate::components::images;
use crate::integrations::WhatsApp;

fn whatsapp() -> WhatsApp {
    ConversationsApplication::instance().whatsapp()
}

fn grid() -> gtk::FlowBox {
    let grid = gtk::FlowBox::new();
    grid.set_selection_mode(gtk::SelectionMode::None);
    grid.set_homogeneous(true);
    grid.set_min_children_per_line(4);
    grid.set_max_children_per_line(5);
    grid.set_valign(gtk::Align::Start);
    grid
}

fn tile(path: std::path::PathBuf) -> gtk::Picture {
    let picture = gtk::Picture::new();
    picture.set_size_request(72, 72);
    picture.set_content_fit(gtk::ContentFit::Contain);
    let shown = picture.clone();
    glib::spawn_future_local(async move {
        if let Some(texture) = images::load(path).await {
            shown.set_paintable(Some(&crate::components::images::smooth(&texture)));
        }
    });
    picture
}

pub fn view_shared(parent: &gtk::Widget, chat: &str, message: &str) {
    let engine = whatsapp();
    engine.view_sticker_pack(chat, message);
    let dialog = adw::Dialog::new();
    dialog.set_title(&gettext("Sticker Pack"));
    dialog.set_content_width(440);
    dialog.set_content_height(560);
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    let add = gtk::Button::with_mnemonic(&gettext("_Add Pack"));
    add.add_css_class("suggested-action");
    add.set_sensitive(false);
    header.pack_end(&add);
    toolbar.add_top_bar(&header);
    let stack = gtk::Stack::new();
    let spinner = adw::Spinner::new();
    spinner.set_size_request(48, 48);
    stack.add_named(&spinner, Some("loading"));
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_top(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.set_margin_bottom(12);
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
    scrolled.set_child(Some(&content));
    stack.add_named(&scrolled, Some("pack"));
    let failed = adw::StatusPage::new();
    failed.set_icon_name(Some("dialog-warning-symbolic"));
    failed.set_title(&gettext("Could Not Open the Pack"));
    failed.add_css_class("compact");
    stack.add_named(&failed, Some("failed"));
    toolbar.set_content(Some(&stack));
    dialog.set_child(Some(&toolbar));

    let chat = chat.to_owned();
    let handler = engine.connect_closure(
        "sticker-pack",
        false,
        glib::closure_local!(
            #[weak]
            stack,
            #[weak]
            content,
            #[weak]
            add,
            #[weak]
            failed,
            #[weak]
            dialog,
            #[strong]
            chat,
            move |client: WhatsApp| match client.sticker_pack() {
                Some(Ok((pack, _))) => {
                    dialog.set_title(&pack.name);
                    while let Some(child) = content.first_child() {
                        content.remove(&child);
                    }
                    let hint = gtk::Label::new(Some(&gettext("Click a sticker to send it")));
                    hint.add_css_class("dimmed");
                    content.append(&hint);
                    let flow = grid();
                    for sticker in pack.stickers.clone() {
                        let button = gtk::Button::new();
                        button.add_css_class("flat");
                        button.set_child(Some(&tile(sticker.clone())));
                        let (chat, dialog) = (chat.clone(), dialog.clone());
                        button.connect_clicked(move |_| {
                            client_send(&chat, sticker.clone());
                            dialog.close();
                        });
                        crate::components::append_tile(&flow, &button);
                    }
                    content.append(&flow);
                    let (dir, name) = (pack.dir.clone(), pack.name.clone());
                    add.set_sensitive(true);
                    add.connect_clicked(glib::clone!(
                        #[weak]
                        dialog,
                        move |_| {
                            ConversationsApplication::instance()
                                .whatsapp()
                                .send(Command::AddStickerPack { dir: dir.clone(), name: name.clone() });
                            dialog.close();
                        }
                    ));
                    stack.set_visible_child_name("pack");
                }
                Some(Err(error)) => {
                    failed.set_description(Some(&error));
                    stack.set_visible_child_name("failed");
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

fn client_send(chat: &str, path: std::path::PathBuf) {
    whatsapp().send_sticker(chat, path, None);
}

pub fn import_signal(parent: &gtk::Widget) {
    let dialog = adw::AlertDialog::new(
        Some(&gettext("Import Signal Stickers")),
        Some(&gettext("Paste a signal.art sticker pack link")),
    );
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    let entry = adw::EntryRow::new();
    entry.set_title(&gettext("Link"));
    entry.set_activates_default(true);
    list.append(&entry);
    dialog.set_extra_child(Some(&list));
    dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("import", &gettext("_Import"))]);
    dialog.set_response_appearance("import", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("import"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("import"), move |_, _| {
        let url = entry.text().trim().to_owned();
        if !url.is_empty() {
            whatsapp().send(Command::ImportStickerUrl { url });
        }
    });
    dialog.present(Some(parent));
}

pub fn new_pack(parent: &gtk::Widget) {
    let dialog = adw::AlertDialog::new(Some(&gettext("New Sticker Pack")), None);
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    let entry = adw::EntryRow::new();
    entry.set_title(&gettext("Name"));
    entry.set_activates_default(true);
    list.append(&entry);
    dialog.set_extra_child(Some(&list));
    dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("create", &gettext("_Create"))]);
    dialog.set_response_appearance("create", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("create"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("create"), move |_, _| {
        let name = entry.text().trim().to_owned();
        if !name.is_empty() {
            whatsapp().send(Command::CreateStickerPack { name });
        }
    });
    dialog.present(Some(parent));
}
