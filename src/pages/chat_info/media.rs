use adw::prelude::*;
use gettextrs::gettext;
use gtk::{gio, glib};
use whatsapp::model::Content;

use super::ChatInfoDialog;
use super::shared::*;
use crate::application::ConversationsApplication;
use crate::components::{MediaViewer, images};
use crate::integrations::summary;

pub fn media(dialog: &ChatInfoDialog) {
    use crate::integrations::media;
    let client = dialog.whatsapp();
    let shared = client.shared(&dialog.id()).map(|shared| shared.media).unwrap_or_default();
    if shared.is_empty() {
        push(dialog, &gettext("Media"), &empty("image-x-generic-symbolic", &gettext("No Media")));
        return;
    }
    let items: Vec<_> = shared.into_iter().rev().collect();
    let grid = gtk::FlowBox::new();
    grid.set_selection_mode(gtk::SelectionMode::None);
    grid.set_homogeneous(true);
    grid.set_min_children_per_line(3);
    grid.set_max_children_per_line(6);
    grid.set_column_spacing(3);
    grid.set_row_spacing(3);
    grid.set_valign(gtk::Align::Start);
    grid.add_css_class("media-grid");
    for (index, item) in items.iter().enumerate().rev() {
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Cover);
        picture.set_size_request(104, 104);
        picture.set_can_shrink(true);
        let thumbnail = item.thumbnail.as_deref().and_then(images::thumbnail);
        picture.set_paintable(thumbnail.as_ref());
        if let Some(path) = media(item).and_then(|media| media.path.clone()).filter(|_| matches!(item.content, Content::Image { .. })) {
            let picture = picture.clone();
            glib::spawn_future_local(async move {
                if let Some(texture) = images::load(path).await {
                    picture.set_paintable(Some(&crate::components::images::smooth(&texture)));
                }
            });
        }
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&picture));
        if matches!(item.content, Content::Video { .. }) {
            let play = gtk::Image::from_icon_name("media-playback-start-symbolic");
            play.add_css_class("osd");
            play.add_css_class("circular");
            play.set_halign(gtk::Align::Center);
            play.set_valign(gtk::Align::Center);
            overlay.add_overlay(&play);
        }
        let button = gtk::Button::new();
        button.add_css_class("flat");
        button.add_css_class("media-tile");
        button.set_child(Some(&overlay));
        let items = items.clone();
        button.connect_clicked(move |button| {
            MediaViewer::new(items.clone(), index).present(Some(button));
        });
        crate::components::append_tile(&grid, &button);
    }
    push(dialog, &gettext("Media"), &scrolled(&clamped(&grid)));
}

pub fn files(dialog: &ChatInfoDialog) {
    let client = dialog.whatsapp();
    let docs = client.shared(&dialog.id()).map(|shared| shared.docs).unwrap_or_default();
    if docs.is_empty() {
        push(dialog, &gettext("Files"), &empty("x-office-document-symbolic", &gettext("No Files")));
        return;
    }
    let list = boxed_list();
    for doc in docs {
        let Content::Document { media: file, file_name, .. } = &doc.content else {
            continue;
        };
        let row = adw::ActionRow::new();
        row.set_title(&glib::markup_escape_text(file_name));
        row.set_subtitle(&format!("{} · {}", summary::file_size(file.size), summary::chat_time(doc.timestamp)));
        row.add_prefix(&gtk::Image::from_icon_name("x-office-document-symbolic"));
        let path = file.path.clone();
        let icon = if path.is_some() { "document-open-symbolic" } else { "folder-download-symbolic" };
        row.add_suffix(&gtk::Image::from_icon_name(icon));
        row.set_activatable(true);
        let (chat, id) = (doc.chat.clone(), doc.id.clone());
        row.connect_activated(move |row| match &path {
            Some(path) => {
                gtk::FileLauncher::new(Some(&gio::File::for_path(path))).launch(
                    row.root().and_downcast_ref::<gtk::Window>(),
                    gio::Cancellable::NONE,
                    |_| {},
                );
            }
            None => {
                ConversationsApplication::instance().whatsapp().retry_download(&chat, &id);
                row.set_subtitle(&gettext("Downloading…"));
            }
        });
        list.append(&row);
    }
    push(dialog, &gettext("Files"), &scrolled(&clamped(&list)));
}

pub fn links(dialog: &ChatInfoDialog) {
    let client = dialog.whatsapp();
    let links = client.shared(&dialog.id()).map(|shared| shared.links).unwrap_or_default();
    if links.is_empty() {
        push(dialog, &gettext("Links"), &empty("link-symbolic", &gettext("No Links")));
        return;
    }
    let list = boxed_list();
    for link in links {
        let row = adw::ActionRow::new();
        row.set_title(&glib::markup_escape_text(link.title.as_deref().unwrap_or(&link.url)));
        row.set_subtitle(&glib::markup_escape_text(&format!("{} · {}", link.url, summary::chat_time(link.timestamp))));
        row.set_subtitle_lines(1);
        row.add_suffix(&gtk::Image::from_icon_name("adw-external-link-symbolic"));
        row.set_activatable(true);
        let url = link.url.clone();
        row.connect_activated(move |row| {
            gtk::UriLauncher::new(&url).launch(row.root().and_downcast_ref::<gtk::Window>(), gio::Cancellable::NONE, |_| {});
        });
        list.append(&row);
    }
    push(dialog, &gettext("Links"), &scrolled(&clamped(&list)));
}
