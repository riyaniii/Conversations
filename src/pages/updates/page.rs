use std::cell::RefCell;
use std::collections::BTreeMap;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gio, glib};
use whatsapp::extras::StatusEntry;

use super::StatusViewer;
use crate::application::ConversationsApplication;
use crate::components::set_avatar_image;
use crate::components::sidebar_row::{SidebarRow, status_avatar, with_add_badge};
use crate::integrations::{WhatsApp, summary};

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/pages/updates/page.ui")]
    pub struct UpdatesPage {
        #[template_child]
        pub my_status_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub recent_heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub recent_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub viewed_heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub viewed_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub muted_expander: TemplateChild<gtk::Expander>,
        #[template_child]
        pub muted_list: TemplateChild<gtk::ListBox>,
        pub muted_order: RefCell<Vec<String>>,
        #[template_child]
        pub channels_heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub channels_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub channels_hint: TemplateChild<gtk::Box>,
        pub recent_order: RefCell<Vec<String>>,
        pub viewed_order: RefCell<Vec<String>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for UpdatesPage {
        const NAME: &'static str = "ConversationsUpdatesPage";
        type Type = super::UpdatesPage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
            klass.install_action("updates.new-text", None, |page, _, _| page.new_text_status());
            klass.install_action("updates.privacy", None, |page, _, _| crate::pages::updates::privacy::open(page.upcast_ref()));
            klass.install_action("updates.new-media", None, |page, _, _| page.new_media_status());
            klass.install_action("updates.new-channel", None, |page, _, _| crate::pages::new_chat::new_channel(page));
            klass.install_action("updates.follow-channel", None, |page, _, _| crate::pages::new_chat::join_by_link(page, None));
            klass.install_action("updates.toggle-mute", Some(glib::VariantTy::STRING), |page, _, value| {
                if let Some(sender) = value.and_then(|value| value.get::<String>()) {
                    page.whatsapp().update_extras(|settings| {
                        settings.toggle_status_mute(&sender);
                    });
                    page.refresh();
                }
            });
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl UpdatesPage {
        #[template_callback]
        fn on_channel_activated(&self, row: &gtk::ListBoxRow) {
            if let Some(window) = ConversationsApplication::instance().window() {
                window.show_chat(&row.widget_name());
            }
        }

        #[template_callback]
        fn on_my_status_activated(&self) {
            let obj = self.obj();
            let mine = obj.my_statuses();
            if mine.is_empty() {
                let _ = obj.activate_action("updates.new-media", None);
            } else {
                obj.show_viewer(StatusViewer::new(mine));
            }
        }

        #[template_callback]
        fn on_row_activated(&self, row: &gtk::ListBoxRow) {
            let sender = row.widget_name().to_string();
            let order = if self.recent_order.borrow().contains(&sender) {
                self.recent_order.borrow().clone()
            } else if self.viewed_order.borrow().contains(&sender) {
                self.viewed_order.borrow().clone()
            } else {
                self.muted_order.borrow().clone()
            };
            let obj = self.obj();
            let statuses = obj.whatsapp().statuses();
            let groups: Vec<Vec<StatusEntry>> = order
                .iter()
                .map(|person| {
                    let mut group: Vec<StatusEntry> = statuses.iter().filter(|status| &status.sender == person).cloned().collect();
                    group.sort_by_key(|status| status.timestamp);
                    group
                })
                .filter(|group| !group.is_empty())
                .collect();
            let Some(start) = groups.iter().position(|group| group[0].sender == sender) else {
                return;
            };
            obj.show_viewer(StatusViewer::for_people(groups, start));
        }
    }

    impl ObjectImpl for UpdatesPage {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.whatsapp().connect_closure(
                "changed",
                false,
                glib::closure_local!(
                    #[weak]
                    obj,
                    move |_: WhatsApp| {
                        obj.refresh_channels();
                    }
                ),
            );
            obj.whatsapp().connect_closure(
                "statuses-changed",
                false,
                glib::closure_local!(
                    #[weak]
                    obj,
                    move |_: WhatsApp| obj.refresh()
                ),
            );
            obj.whatsapp().connect_me_name_notify(glib::clone!(
                #[weak]
                obj,
                move |_| obj.refresh()
            ));
            obj.refresh();
        }
    }

    impl WidgetImpl for UpdatesPage {}
    impl BinImpl for UpdatesPage {}
}

glib::wrapper! {
    pub struct UpdatesPage(ObjectSubclass<imp::UpdatesPage>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl UpdatesPage {
    fn whatsapp(&self) -> WhatsApp {
        ConversationsApplication::instance().whatsapp()
    }

    fn add_mute_menu(&self, row: &gtk::ListBoxRow, sender: &str) {
        let muted = self.whatsapp().extras().settings().is_status_muted(sender);
        let menu = gio::Menu::new();
        let item = gio::MenuItem::new(Some(&if muted { gettext("_Unmute") } else { gettext("_Mute") }), None);
        item.set_action_and_target_value(Some("updates.toggle-mute"), Some(&sender.to_variant()));
        menu.append_item(&item);
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popover.set_has_arrow(false);
        popover.set_parent(row);
        let click = gtk::GestureClick::new();
        click.set_button(gtk::gdk::BUTTON_SECONDARY);
        click.connect_pressed(glib::clone!(
            #[weak]
            popover,
            move |_, _, x, y| {
                popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                popover.popup();
            }
        ));
        row.add_controller(click);
        row.connect_destroy(move |_| popover.unparent());
    }

    pub fn unseen(&self) -> u32 {
        let client = self.whatsapp();
        let mut senders: Vec<String> = client
            .statuses()
            .into_iter()
            .filter(|status| !status.viewed && !self.is_me(&status.sender) && !client.extras().settings().is_status_muted(&status.sender))
            .map(|status| status.sender)
            .collect();
        senders.sort();
        senders.dedup();
        senders.len() as u32
    }

    fn is_me(&self, id: &str) -> bool {
        let me = self.whatsapp().me_id();
        let user = |id: &str| id.split(['@', ':']).next().unwrap_or_default().to_owned();
        !me.is_empty() && user(id) == user(&me)
    }

    fn my_statuses(&self) -> Vec<StatusEntry> {
        let mut mine: Vec<StatusEntry> = self.whatsapp().statuses().into_iter().filter(|status| self.is_me(&status.sender)).collect();
        mine.sort_by_key(|status| status.timestamp);
        mine
    }

    fn refresh(&self) {
        let imp = self.imp();
        imp.my_status_list.remove_all();
        imp.my_status_list.append(&self.my_status_row());
        imp.recent_list.remove_all();
        imp.viewed_list.remove_all();
        imp.muted_list.remove_all();
        let mut by_sender: BTreeMap<String, Vec<StatusEntry>> = BTreeMap::new();
        for status in self.whatsapp().statuses() {
            if !self.is_me(&status.sender) {
                by_sender.entry(status.sender.clone()).or_default().push(status);
            }
        }
        let mut people: Vec<(String, Vec<StatusEntry>)> = by_sender.into_iter().collect();
        for (_, statuses) in &mut people {
            statuses.sort_by_key(|status| status.timestamp);
        }
        people.sort_by_key(|(_, statuses)| std::cmp::Reverse(statuses.last().map_or(0, |status| status.timestamp)));
        let (mut recent, mut viewed, mut muted) = (Vec::new(), Vec::new(), Vec::new());
        for (sender, statuses) in people {
            let unseen = statuses.iter().any(|status| !status.viewed);
            let row = self.row(&sender, &statuses);
            self.add_mute_menu(&row, &sender);
            if self.whatsapp().extras().settings().is_status_muted(&sender) {
                imp.muted_list.append(&row);
                muted.push(sender);
            } else if unseen {
                imp.recent_list.append(&row);
                recent.push(sender);
            } else {
                imp.viewed_list.append(&row);
                viewed.push(sender);
            }
        }
        let (recent_count, viewed_count) = (recent.len(), viewed.len());
        imp.recent_order.replace(recent);
        imp.viewed_order.replace(viewed);
        imp.muted_expander.set_visible(!muted.is_empty());
        imp.muted_order.replace(muted);
        let (recent, viewed) = (recent_count, viewed_count);
        imp.recent_heading.set_visible(recent > 0);
        imp.recent_list.set_visible(recent > 0);
        imp.viewed_heading.set_visible(viewed > 0);
        imp.viewed_list.set_visible(viewed > 0);
        self.refresh_channels();
        self.update_badge();
    }

    fn my_status_row(&self) -> gtk::ListBoxRow {
        let client = self.whatsapp();
        let me = client.me_id();
        let name = client.me_name();
        let mine = self.my_statuses();
        let avatar = adw::Avatar::new(48, Some(&name), true);
        set_avatar_image(&avatar, client.avatar(&me).as_deref());
        let (front, subtitle): (gtk::Widget, String) = if mine.is_empty() {
            (with_add_badge(&avatar).upcast(), gettext("Add a status update"))
        } else {
            let latest = mine.last().map_or(0, |status| status.timestamp);
            (status_avatar(&avatar, mine.len(), 0).upcast(), summary::day_and_time(latest))
        };
        let row = SidebarRow::new(&front, &gettext("My Status"), &subtitle, None);
        row.into_list_row("me")
    }

    fn refresh_channels(&self) -> usize {
        let imp = self.imp();
        imp.channels_list.remove_all();
        let mut channels: Vec<crate::integrations::ChatObject> = self
            .whatsapp()
            .chats()
            .iter::<crate::integrations::ChatObject>()
            .flatten()
            .filter(|chat| chat.chat().is_channel())
            .collect();
        channels.sort_by_key(|chat| std::cmp::Reverse(chat.chat().last_activity));
        for channel in &channels {
            let row = crate::components::ChatRow::default();
            row.bind(channel);
            let list_row = gtk::ListBoxRow::new();
            list_row.set_child(Some(&row));
            list_row.set_widget_name(&channel.id());
            imp.channels_list.append(&list_row);
        }
        imp.channels_hint.set_visible(channels.is_empty());
        imp.channels_list.set_visible(!channels.is_empty());
        channels.len()
    }

    fn show_viewer(&self, viewer: StatusViewer) {
        if let Some(window) = ConversationsApplication::instance().window() {
            window.show_detail(viewer.upcast_ref());
        }
    }

    fn update_badge(&self) {
        if let Some(window) = ConversationsApplication::instance().window() {
            window.update_badges();
        }
    }

    fn row(&self, sender: &str, statuses: &[StatusEntry]) -> gtk::ListBoxRow {
        let client = self.whatsapp();
        let name = statuses
            .iter()
            .rev()
            .find_map(|status| status.sender_name.clone().filter(|name| !name.is_empty()))
            .unwrap_or_else(|| client.display_name(sender));
        let latest = statuses.last().map_or(0, |status| status.timestamp);
        let unseen = statuses.iter().filter(|status| !status.viewed).count();
        let avatar = adw::Avatar::new(48, Some(&name), true);
        set_avatar_image(&avatar, client.avatar(sender).as_deref());
        let front = status_avatar(&avatar, statuses.len(), unseen);
        let mut subtitle = summary::day_and_time(latest);
        if !statuses.is_empty() && statuses.iter().all(|status| status.deleted_by_sender) {
            subtitle = format!("{subtitle} · {}", gettext("Deleted by sender"));
        }
        SidebarRow::new(&front, &name, &subtitle, None).into_list_row(sender)
    }

    fn new_text_status(&self) {
        crate::pages::updates::composer::text(self);
    }

    fn new_media_status(&self) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("Photos and Videos")));
        filter.add_mime_type("image/*");
        filter.add_mime_type("video/*");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::new();
        dialog.set_title(&gettext("Photo or Video Status"));
        dialog.set_filters(Some(&filters));
        dialog.open_multiple(
            self.root().and_downcast_ref::<gtk::Window>(),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |result| {
                    let Ok(files) = result else {
                        return;
                    };
                    let paths: Vec<std::path::PathBuf> = (0..files.n_items())
                        .filter_map(|index| files.item(index).and_downcast::<gio::File>())
                        .filter_map(|file| file.path())
                        .collect();
                    crate::pages::updates::composer::media(&page, paths);
                }
            ),
        );
    }
}
