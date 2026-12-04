use std::path::PathBuf;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;

use super::images;
use crate::application::ConversationsApplication;
use crate::integrations::WhatsApp;

#[derive(Clone)]
pub enum Pick {
    Sticker(PathBuf),
    Gif(whatsapp::model::Gif),
}

fn whatsapp() -> WhatsApp {
    ConversationsApplication::instance().whatsapp()
}

fn grid() -> gtk::FlowBox {
    let grid = gtk::FlowBox::new();
    grid.set_selection_mode(gtk::SelectionMode::None);
    grid.set_homogeneous(true);
    grid.set_min_children_per_line(4);
    grid.set_max_children_per_line(4);
    grid.set_valign(gtk::Align::Start);
    grid.set_row_spacing(6);
    grid.set_column_spacing(6);
    grid
}

fn tile(path: Option<PathBuf>, size: i32, picked: impl Fn() + 'static) -> gtk::Button {
    let picture = gtk::Picture::new();
    picture.set_size_request(size, size);
    picture.set_content_fit(gtk::ContentFit::Contain);
    if let Some(path) = path {
        let picture = picture.clone();
        glib::spawn_future_local(async move {
            if let Some(texture) = images::load(path).await {
                picture.set_paintable(Some(&crate::components::images::smooth(&texture)));
            }
        });
    }
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.set_child(Some(&picture));
    button.connect_clicked(move |_| picked());
    button
}

fn heading(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class("heading");
    label.add_css_class("dimmed");
    label.set_xalign(0.0);
    label.set_margin_top(6);
    label
}

pub fn button(picked: impl Fn(Pick) + Clone + 'static) -> gtk::MenuButton {
    let stack = adw::ViewStack::new();
    let popover = gtk::Popover::new();

    let stickers = gtk::Box::new(gtk::Orientation::Vertical, 6);
    stickers.set_margin_start(6);
    stickers.set_margin_end(6);
    stickers.set_margin_bottom(6);
    let fill_stickers = glib::clone!(
        #[weak]
        stickers,
        #[weak]
        popover,
        #[strong]
        picked,
        move || {
            while let Some(child) = stickers.first_child() {
                stickers.remove(&child);
            }
            let Some(all) = whatsapp().stickers() else {
                stickers.append(&adw::Spinner::new());
                return;
            };
            #[derive(Clone, Copy, PartialEq)]
            enum Kind {
                Favorite,
                Recent,
                Pack,
            }
            let mut sections: Vec<(String, Kind, Option<PathBuf>, Vec<PathBuf>)> = vec![
                (gettext("Favorites"), Kind::Favorite, None, all.favorites.clone()),
                (gettext("Recent"), Kind::Recent, None, all.recent.clone()),
            ];
            sections.extend(all.packs.iter().map(|pack| (pack.name.clone(), Kind::Pack, Some(pack.dir.clone()), pack.stickers.clone())));
            let mut any = false;
            for (title, kind, dir, paths) in sections.into_iter().filter(|(_, _, _, paths)| !paths.is_empty()) {
                any = true;
                let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                let label = heading(&title);
                label.set_hexpand(true);
                header.append(&label);
                if let Some(dir) = dir {
                    let send = gtk::Button::from_icon_name("mail-send-symbolic");
                    send.add_css_class("flat");
                    send.set_tooltip_text(Some(&gettext("Send Pack")));
                    let send_dir = dir.display().to_string();
                    send.connect_clicked(glib::clone!(
                        #[weak]
                        popover,
                        move |button| {
                            popover.popdown();
                            let _ = button.activate_action("conversation.send-pack", Some(&send_dir.to_variant()));
                        }
                    ));
                    header.append(&send);
                    let delete = gtk::Button::from_icon_name("user-trash-symbolic");
                    delete.add_css_class("flat");
                    delete.set_tooltip_text(Some(&gettext("Delete Pack")));
                    delete.connect_clicked(move |_| whatsapp().send(whatsapp::backend::Command::DeleteStickerPack { dir: dir.clone() }));
                    header.append(&delete);
                }
                stickers.append(&header);
                let grid = grid();
                for path in paths {
                    let (picked, popover, chosen) = (picked.clone(), popover.clone(), path.clone());
                    let button = tile(Some(path.clone()), 64, move || {
                        popover.popdown();
                        picked(Pick::Sticker(chosen.clone()));
                    });
                    let menu = gtk::gio::Menu::new();
                    let target = path.display().to_string().to_variant();
                    let item = |label: &str, action: &str| {
                        let item = gtk::gio::MenuItem::new(Some(label), None);
                        item.set_action_and_target_value(Some(action), Some(&target));
                        menu.append_item(&item);
                    };
                    if kind != Kind::Favorite {
                        item(&gettext("Add to _Favorites"), "stickers.save");
                    }
                    if kind == Kind::Favorite {
                        item(&gettext("Remove From _Favorites"), "stickers.forget");
                    }
                    if kind == Kind::Recent {
                        item(&gettext("Remove From _Recent"), "stickers.remove-recent");
                    }
                    let context = gtk::PopoverMenu::from_model(Some(&menu));
                    context.set_parent(&button);
                    context.set_has_arrow(false);
                    let click = gtk::GestureClick::new();
                    click.set_button(gtk::gdk::BUTTON_SECONDARY);
                    click.connect_pressed(move |_, _, _, _| context.popup());
                    button.add_controller(click);
                    crate::components::append_tile(&grid, &button);
                }
                stickers.append(&grid);
            }
            if !any {
                let empty = adw::StatusPage::new();
                empty.set_icon_name(Some("face-smile-symbolic"));
                empty.set_title(&gettext("No Stickers"));
                empty.set_description(Some(&gettext("Stickers you send, receive or save show up here")));
                empty.add_css_class("compact");
                stickers.append(&empty);
            }
        }
    );
    let make = gtk::Button::with_mnemonic(&gettext("_Make a Sticker…"));
    make.add_css_class("flat");
    make.set_action_name(Some("conversation.make-sticker"));
    make.connect_clicked(glib::clone!(
        #[weak]
        popover,
        move |_| popover.popdown()
    ));
    let more = gtk::gio::Menu::new();
    more.append(Some(&gettext("_New Pack…")), Some("stickers.new-pack"));
    more.append(Some(&gettext("Import _Signal Stickers…")), Some("stickers.import-signal"));
    more.append(Some(&gettext("Import ._wastickers File…")), Some("stickers.import-file"));
    more.append(Some(&gettext("S_ync Favorite Stickers")), Some("stickers.sync"));
    let more_button = gtk::MenuButton::new();
    more_button.set_icon_name("view-more-symbolic");
    more_button.add_css_class("flat");
    more_button.set_tooltip_text(Some(&gettext("Sticker Packs")));
    more_button.set_menu_model(Some(&more));
    let actions = gtk::gio::SimpleActionGroup::new();
    let path_action = |name: &str, command: fn(PathBuf) -> whatsapp::backend::Command| {
        let action = gtk::gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
        action.connect_activate(move |_, value| {
            if let Some(path) = value.and_then(|value| value.get::<String>()) {
                whatsapp().send(command(path.into()));
            }
        });
        actions.add_action(&action);
    };
    path_action("save", |path| whatsapp::backend::Command::SaveSticker { path });
    path_action("forget", |path| whatsapp::backend::Command::ForgetSticker { path });
    path_action("remove-recent", |path| whatsapp::backend::Command::RemoveRecentSticker { path });
    let simple = |name: &str, run: fn(&gtk::Widget)| {
        let action = gtk::gio::SimpleAction::new(name, None);
        let anchor = more_button.clone();
        action.connect_activate(move |_, _| {
            if let Some(root) = anchor.root() {
                run(root.upcast_ref());
            }
        });
        actions.add_action(&action);
    };
    simple("new-pack", crate::pages::sticker_packs::new_pack);
    simple("import-signal", crate::pages::sticker_packs::import_signal);
    simple("import-file", |_| whatsapp().send(whatsapp::backend::Command::PickStickerArchive));
    simple("sync", |_| whatsapp().send(whatsapp::backend::Command::SyncStickers));
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    make.set_hexpand(true);
    top.append(&make);
    top.append(&more_button);
    let sticker_page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sticker_page.insert_action_group("stickers", Some(&actions));
    sticker_page.append(&top);
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
    scrolled.set_vexpand(true);
    scrolled.set_child(Some(&stickers));
    sticker_page.append(&scrolled);
    let page = stack.add_titled(&sticker_page, Some("stickers"), &gettext("Stickers"));
    page.set_icon_name(Some("face-smile-symbolic"));

    let gifs = gtk::Box::new(gtk::Orientation::Vertical, 6);
    gifs.set_margin_start(6);
    gifs.set_margin_end(6);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some(&gettext("Search GIPHY")));
    gifs.append(&search);
    let results = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let gif_scrolled = gtk::ScrolledWindow::new();
    gif_scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
    gif_scrolled.set_vexpand(true);
    gif_scrolled.set_child(Some(&results));
    gifs.append(&gif_scrolled);
    let fill_gifs = glib::clone!(
        #[weak]
        results,
        #[weak]
        popover,
        #[strong]
        picked,
        move || {
            while let Some(child) = results.first_child() {
                results.remove(&child);
            }
            let (found, error) = whatsapp().gifs();
            if !error.is_empty() {
                let label = gtk::Label::new(Some(&error));
                label.set_wrap(true);
                label.add_css_class("dimmed");
                results.append(&label);
                return;
            }
            let grid = grid();
            grid.set_max_children_per_line(3);
            grid.set_min_children_per_line(3);
            for gif in found {
                let (picked, popover, chosen) = (picked.clone(), popover.clone(), gif.clone());
                crate::components::append_tile(&grid, &tile(gif.still.clone(), 96, move || {
                    popover.popdown();
                    picked(Pick::Gif(chosen.clone()));
                }));
            }
            results.append(&grid);
        }
    );
    search.connect_search_changed(glib::clone!(
        #[weak]
        results,
        move |search| {
            if !whatsapp().search_gifs(&search.text()) {
                while let Some(child) = results.first_child() {
                    results.remove(&child);
                }
                let label = gtk::Label::new(Some(&gettext("Add a GIPHY API key in Preferences to search GIFs")));
                label.set_wrap(true);
                label.add_css_class("dimmed");
                results.append(&label);
            }
        }
    ));
    let page = stack.add_titled(&gifs, Some("gifs"), &gettext("GIFs"));
    page.set_icon_name(Some("image-x-generic-symbolic"));

    let switcher = adw::InlineViewSwitcher::new();
    switcher.set_stack(Some(&stack));
    switcher.set_margin_start(6);
    switcher.set_margin_end(6);
    switcher.set_margin_top(6);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.append(&switcher);
    content.append(&stack);
    content.set_size_request(340, 400);
    popover.set_child(Some(&content));

    let watched = whatsapp();
    for signal in ["stickers-changed", "gifs-changed"] {
        let (fill_stickers, fill_gifs) = (fill_stickers.clone(), fill_gifs.clone());
        watched.connect_closure(
            signal,
            false,
            glib::closure_local!(move |_: WhatsApp| {
                fill_stickers();
                fill_gifs();
            }),
        );
    }
    popover.connect_show(glib::clone!(
        #[weak]
        search,
        move |_| {
            whatsapp().load_stickers();
            fill_stickers();
            if whatsapp().gifs().0.is_empty() {
                search.emit_by_name::<()>("search-changed", &[]);
            }
        }
    ));

    let button = gtk::MenuButton::new();
    button.set_icon_name("image-x-generic-symbolic");
    button.set_tooltip_text(Some(&gettext("Stickers and GIFs")));
    button.set_valign(gtk::Align::End);
    button.set_direction(gtk::ArrowType::Up);
    button.set_popover(Some(&popover));
    button
}
