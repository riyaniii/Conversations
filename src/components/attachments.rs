use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;

use super::images;

pub type Send = Rc<dyn Fn(Vec<PathBuf>, Option<String>, bool)>;

fn is_visual(path: &std::path::Path) -> bool {
    mime_kind(path).is_some_and(|mime| mime.starts_with("image/") || mime.starts_with("video/"))
}

fn mime_kind(path: &std::path::Path) -> Option<String> {
    let (mime, _) = gtk::gio::content_type_guess(Some(path), None);
    gtk::gio::content_type_get_mime_type(&mime).map(Into::into)
}

pub fn review(parent: &impl IsA<gtk::Widget>, paths: Vec<PathBuf>, caption: String, send: Send) {
    if paths.is_empty() {
        return;
    }
    let files: Rc<RefCell<Vec<PathBuf>>> = Rc::new(RefCell::new(paths));
    let dialog = adw::Dialog::new();
    dialog.set_content_width(440);
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);
    let cancel = gtk::Button::with_mnemonic(&gettext("_Cancel"));
    header.pack_start(&cancel);
    let send_button = gtk::Button::with_mnemonic(&gettext("_Send"));
    send_button.add_css_class("suggested-action");
    header.pack_end(&send_button);
    toolbar.add_top_bar(&header);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    content.append(&list);
    let options = gtk::ListBox::new();
    options.add_css_class("boxed-list");
    options.set_selection_mode(gtk::SelectionMode::None);
    let caption_row = adw::EntryRow::new();
    caption_row.set_title(&gettext("Caption"));
    caption_row.set_text(&caption);
    options.append(&caption_row);
    let once = adw::SwitchRow::new();
    once.set_title(&gettext("View Once"));
    once.set_subtitle(&gettext("The photo or video can be opened only once"));
    options.append(&once);
    content.append(&options);

    let clamp = adw::Clamp::new();
    clamp.set_margin_top(12);
    clamp.set_margin_bottom(18);
    clamp.set_margin_start(12);
    clamp.set_margin_end(12);
    clamp.set_child(Some(&content));
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
    scrolled.set_propagate_natural_height(true);
    scrolled.set_max_content_height(480);
    scrolled.set_child(Some(&clamp));
    toolbar.set_content(Some(&scrolled));
    dialog.set_child(Some(&toolbar));

    let fill: Rc<RefCell<Option<Box<dyn Fn()>>>> = Rc::default();
    let refill = {
        let (files, list, once, dialog, fill) = (files.clone(), list.clone(), once.clone(), dialog.clone(), fill.clone());
        move || {
            list.remove_all();
            let paths = files.borrow().clone();
            if paths.is_empty() {
                dialog.close();
                return;
            }
            dialog.set_title(&gettextrs::ngettext("Send {} File", "Send {} Files", paths.len() as u32).replace("{}", &paths.len().to_string()));
            once.set_visible(paths.len() == 1 && is_visual(&paths[0]));
            for (index, path) in paths.iter().enumerate() {
                let row = adw::ActionRow::new();
                let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                row.set_title(&glib::markup_escape_text(&name));
                if let Ok(meta) = std::fs::metadata(path) {
                    row.set_subtitle(&glib::format_size(meta.len()));
                }
                let picture = gtk::Picture::new();
                picture.set_size_request(48, 48);
                picture.set_content_fit(gtk::ContentFit::Cover);
                picture.add_css_class("attachment-thumbnail");
                if mime_kind(path).is_some_and(|mime| mime.starts_with("image/")) {
                    row.add_prefix(&picture);
                    let path = path.clone();
                    glib::spawn_future_local(async move {
                        if let Some(texture) = images::load(path).await {
                            picture.set_paintable(Some(&crate::components::images::smooth(&texture)));
                        }
                    });
                } else {
                    let icon = if is_visual(path) { "video-x-generic-symbolic" } else { "x-office-document-symbolic" };
                    row.add_prefix(&gtk::Image::from_icon_name(icon));
                }
                if mime_kind(path).is_some_and(|mime| mime.starts_with("image/") && mime != "image/gif") {
                    let edit = gtk::Button::from_icon_name("document-edit-symbolic");
                    edit.add_css_class("flat");
                    edit.set_valign(gtk::Align::Center);
                    edit.set_tooltip_text(Some(&gettext("Crop and Rotate")));
                    let (files, fill, path) = (files.clone(), fill.clone(), path.clone());
                    edit.connect_clicked(move |button| {
                        let (files, fill) = (files.clone(), fill.clone());
                        super::picture_editor::edit(button, path.clone(), move |edited| {
                            if let Some(slot) = files.borrow_mut().get_mut(index) {
                                *slot = edited;
                            }
                            if let Some(fill) = fill.borrow().as_ref() {
                                fill();
                            }
                        });
                    });
                    row.add_suffix(&edit);
                }
                let remove = gtk::Button::from_icon_name("user-trash-symbolic");
                remove.add_css_class("flat");
                remove.set_valign(gtk::Align::Center);
                remove.set_tooltip_text(Some(&gettext("Remove")));
                let (files, fill) = (files.clone(), fill.clone());
                remove.connect_clicked(move |_| {
                    files.borrow_mut().remove(index);
                    if let Some(fill) = fill.borrow().as_ref() {
                        fill();
                    }
                });
                row.add_suffix(&remove);
                list.append(&row);
            }
        }
    };
    fill.replace(Some(Box::new(refill)));
    if let Some(fill) = fill.borrow().as_ref() {
        fill();
    }
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    send_button.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        caption_row,
        #[weak]
        once,
        move |_| {
            let caption = caption_row.text().trim().to_owned();
            send(files.borrow().clone(), (!caption.is_empty()).then_some(caption), once.is_visible() && once.is_active());
            dialog.close();
        }
    ));
    dialog.present(Some(parent));
    caption_row.grab_focus();
}
