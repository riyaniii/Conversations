use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::{gettext, ngettext};
use gtk::glib;
use gtk::glib::subclass::Signal;
use whatsapp::model::{Community, CommunityGroup};

use crate::application::ConversationsApplication;
use crate::components::set_avatar_image;
use crate::components::sidebar_row::SidebarRow;
use crate::integrations::{LinkState, WhatsApp, summary};

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/pages/communities/page.ui")]
    pub struct CommunitiesPage {
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub empty_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub list: TemplateChild<gtk::ListView>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CommunitiesPage {
        const NAME: &'static str = "ConversationsCommunitiesPage";
        type Type = super::CommunitiesPage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
            klass.install_action("communities.new", None, |page, _, _| page.new_community());
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl CommunitiesPage {
        #[template_callback]
        fn on_activate(&self, position: u32) {
            let obj = self.obj();
            let Some(row) = self.list.model().and_then(|model| model.item(position)).and_downcast::<gtk::TreeListRow>() else {
                return;
            };
            let Some(node) = row.item().and_downcast::<glib::BoxedAnyObject>() else {
                return;
            };
            let node = node.borrow::<super::Node>().clone();
            match node {
                super::Node::Community(community) => obj.open_community(&community.id),
                super::Node::Group(_, group) if group.joined => {
                    obj.emit_by_name::<()>("chat-activated", &[&group.id]);
                }
                super::Node::Group(..) => {}
            }
        }
    }

    impl ObjectImpl for CommunitiesPage {
        fn signals() -> &'static [Signal] {
            static SIGNALS: std::sync::OnceLock<Vec<Signal>> = std::sync::OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("chat-activated").param_types([String::static_type()]).build()])
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.whatsapp().connect_closure(
                "communities-changed",
                false,
                glib::closure_local!(
                    #[weak]
                    obj,
                    move |_: WhatsApp| obj.refresh()
                ),
            );
            obj.whatsapp().connect_link_state_notify(glib::clone!(
                #[weak]
                obj,
                move |client| {
                    if client.link_state() == LinkState::Connected
                        && obj.is_mapped()
                        && matches!(client.communities(), Some(Err(_)))
                    {
                        client.load_communities();
                    }
                }
            ));
            obj.connect_map(|page| {
                if page.whatsapp().communities().is_none() {
                    page.imp().stack.set_visible_child_name("loading");
                }
                page.whatsapp().load_communities();
            });
        }
    }

    impl WidgetImpl for CommunitiesPage {}
    impl BinImpl for CommunitiesPage {}
}

glib::wrapper! {
    pub struct CommunitiesPage(ObjectSubclass<imp::CommunitiesPage>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

#[derive(Clone)]
enum Node {
    Community(Community),
    Group(Community, CommunityGroup),
}

fn community_picture(name: &str, path: Option<&std::path::Path>, size: i32) -> adw::Bin {
    let frame = adw::Bin::new();
    frame.add_css_class("community-avatar");
    frame.set_size_request(size, size);
    frame.set_overflow(gtk::Overflow::Hidden);
    frame.set_valign(gtk::Align::Center);
    match path.filter(|path| path.is_file()) {
        Some(path) => {
            let picture = gtk::Picture::for_filename(path);
            picture.set_content_fit(gtk::ContentFit::Cover);
            frame.set_child(Some(&picture));
        }
        None => {
            let initials: String = name
                .split_whitespace()
                .filter_map(|word| word.chars().next())
                .take(2)
                .flat_map(char::to_uppercase)
                .collect();
            let hash = name.bytes().fold(0u32, |hash, byte| hash.wrapping_mul(31).wrapping_add(u32::from(byte)));
            frame.add_css_class(&format!("tint{}", hash % 14 + 1));
            let label = gtk::Label::new(Some(&initials));
            label.add_css_class(if size >= 64 { "title-1" } else { "title-4" });
            frame.set_child(Some(&label));
        }
    }
    frame
}

impl CommunitiesPage {
    fn whatsapp(&self) -> WhatsApp {
        ConversationsApplication::instance().whatsapp()
    }

    fn refresh(&self) {
        let imp = self.imp();
        match self.whatsapp().communities() {
            None => imp.stack.set_visible_child_name("loading"),
            Some(Err(_)) if self.whatsapp().link_state() != LinkState::Connected => {
                imp.empty_page.set_title(&gettext("Not Connected"));
                imp.empty_page.set_description(Some(&gettext("Communities show up once Conversations connects to WhatsApp")));
                imp.stack.set_visible_child_name("empty");
            }
            Some(Err(error)) => {
                let mut letters = error.chars();
                let error: String = letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default();
                imp.empty_page.set_title(&gettext("Could Not List Communities"));
                imp.empty_page.set_description(Some(&error));
                imp.stack.set_visible_child_name("empty");
            }
            Some(Ok(communities)) if communities.is_empty() => {
                imp.empty_page.set_title(&gettext("No Communities"));
                imp.empty_page.set_description(Some(&gettext("Communities bring related groups together. Ones you join show up here")));
                imp.stack.set_visible_child_name("empty");
            }
            Some(Ok(communities)) => {
                let roots = gtk::gio::ListStore::new::<glib::BoxedAnyObject>();
                for community in communities {
                    roots.append(&glib::BoxedAnyObject::new(Node::Community(community)));
                }
                let page = self.downgrade();
                let tree = gtk::TreeListModel::new(roots, false, true, move |item| {
                    let page = page.upgrade()?;
                    let node = item.downcast_ref::<glib::BoxedAnyObject>()?;
                    let Node::Community(community) = &*node.borrow::<Node>() else {
                        return None;
                    };
                    let children = gtk::gio::ListStore::new::<glib::BoxedAnyObject>();
                    for group in page.ordered(community) {
                        children.append(&glib::BoxedAnyObject::new(Node::Group(community.clone(), group)));
                    }
                    Some(children.upcast())
                });
                imp.list.set_model(Some(&gtk::NoSelection::new(Some(tree))));
                if imp.list.factory().is_none() {
                    imp.list.set_factory(Some(&self.factory()));
                }
                imp.stack.set_visible_child_name("list");
            }
        }
    }

    fn factory(&self) -> gtk::SignalListItemFactory {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            let expander = gtk::TreeExpander::new();
            expander.set_indent_for_icon(true);
            item.set_child(Some(&expander));
        });
        let page = self.downgrade();
        factory.connect_bind(move |_, item| {
            let Some(page) = page.upgrade() else {
                return;
            };
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            let Some(row) = item.item().and_downcast::<gtk::TreeListRow>() else {
                return;
            };
            let Some(expander) = item.child().and_downcast::<gtk::TreeExpander>() else {
                return;
            };
            expander.set_list_row(Some(&row));
            let Some(node) = row.item().and_downcast::<glib::BoxedAnyObject>() else {
                return;
            };
            let widget = match &*node.borrow::<Node>() {
                Node::Community(community) => page.header(community),
                Node::Group(community, group) => page.group_row(community, group, true),
            };
            expander.set_child(Some(&widget));
            item.set_activatable(match &*node.borrow::<Node>() {
                Node::Community(_) => true,
                Node::Group(_, group) => group.joined,
            });
        });
        factory
    }

    fn new_community(&self) {
        let dialog = adw::AlertDialog::new(
            Some(&gettext("New Community")),
            Some(&gettext("Bring related groups together and send announcements to everyone")),
        );
        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        let name = adw::EntryRow::new();
        name.set_title(&gettext("Community Name"));
        let description = adw::EntryRow::new();
        description.set_title(&gettext("Description"));
        list.append(&name);
        list.append(&description);
        dialog.set_extra_child(Some(&list));
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("create", &gettext("_Create"))]);
        dialog.set_response_appearance("create", adw::ResponseAppearance::Suggested);
        dialog.set_response_enabled("create", false);
        dialog.set_close_response("cancel");
        name.connect_changed(glib::clone!(
            #[weak]
            dialog,
            move |entry| dialog.set_response_enabled("create", !entry.text().trim().is_empty())
        ));
        dialog.connect_response(Some("create"), move |_, _| {
            ConversationsApplication::instance()
                .whatsapp()
                .create_community(name.text().trim().to_owned(), description.text().to_string());
        });
        dialog.present(Some(self));
    }

    fn name(&self, community: &Community) -> String {
        if community.name.is_empty() {
            self.whatsapp().display_name(&community.id)
        } else {
            community.name.clone()
        }
    }

    fn ordered(&self, community: &Community) -> Vec<CommunityGroup> {
        let client = self.whatsapp();
        let mut groups = community.groups.clone();
        groups.sort_by_key(|group| {
            let activity = client.chat(&group.id).map_or(0, |chat| chat.chat().last_activity);
            (!group.announcements, !group.joined, std::cmp::Reverse(activity))
        });
        groups
    }

    fn header(&self, community: &Community) -> gtk::Widget {
        let client = self.whatsapp();
        let name = self.name(community);
        let framed = community_picture(&name, client.avatar(&community.id).as_deref(), 48);
        let count = community.groups.iter().filter(|group| !group.announcements).count() as u32;
        let subtitle = ngettext("{} group", "{} groups", count).replace("{}", &count.to_string());
        let row = SidebarRow::new(&framed, &name, &subtitle, None);
        row.row.upcast()
    }

    fn group_row(&self, community: &Community, group: &CommunityGroup, joinable: bool) -> gtk::Widget {
        let client = self.whatsapp();
        let name = if group.announcements {
            gettext("Announcements")
        } else if group.name.is_empty() {
            client.display_name(&group.id)
        } else {
            group.name.clone()
        };
        let front: gtk::Widget = if group.announcements {
            let icon = gtk::Image::from_icon_name("megaphone-symbolic");
            let tile = adw::Bin::new();
            tile.add_css_class("community-tile");
            tile.set_size_request(40, 40);
            tile.set_child(Some(&icon));
            tile.upcast()
        } else {
            let avatar = adw::Avatar::new(40, Some(&name), true);
            set_avatar_image(&avatar, client.avatar(&group.id).as_deref());
            avatar.upcast()
        };
        let chat = client.chat(&group.id).filter(|_| group.joined);
        let (subtitle, time) = match &chat {
            Some(chat) => {
                let data = chat.chat();
                (summary::chat_preview(&data, None, ""), Some(summary::chat_time(data.last_activity)).filter(|time| !time.is_empty()))
            }
            None => (
                group
                    .members
                    .map(|members| ngettext("{} member", "{} members", members).replace("{}", &members.to_string()))
                    .unwrap_or_default(),
                None,
            ),
        };
        let row = SidebarRow::new(&front, &name, &subtitle, time.as_deref());
        if joinable && !group.joined {
            let join = gtk::Button::with_mnemonic(&gettext("_Join"));
            let (parent, id) = (community.id.clone(), group.id.clone());
            join.connect_clicked(move |join| {
                join.set_sensitive(false);
                ConversationsApplication::instance().whatsapp().join_community_group(&parent, &id);
            });
            row.add_suffix(&join);
        }
        row.row.set_widget_name(&if group.joined { format!("chat:{}", group.id) } else { String::new() });
        row.row.upcast()
    }

    fn open_community(&self, id: &str) {
        let Some(Ok(communities)) = self.whatsapp().communities() else {
            return;
        };
        let Some(community) = communities.iter().find(|community| community.id == id) else {
            return;
        };
        let client = self.whatsapp();
        let name = self.name(community);

        let header = adw::HeaderBar::new();
        header.set_title_widget(Some(&adw::WindowTitle::new(&name, "")));
        let info = gtk::Button::from_icon_name("dialog-information-symbolic");
        info.set_tooltip_text(Some(&gettext("Community Info")));
        let info_id = community.id.clone();
        info.set_sensitive(client.chat(&community.id).is_some());
        info.connect_clicked(move |button| crate::actions::chat_info(button.upcast_ref(), &info_id));
        header.pack_end(&info);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
        content.set_margin_top(24);
        content.set_margin_bottom(24);
        content.set_margin_start(12);
        content.set_margin_end(12);
        let avatar = community_picture(&name, client.avatar(&community.id).as_deref(), 96);
        avatar.add_css_class("large");
        avatar.set_halign(gtk::Align::Center);
        let title = gtk::Label::new(Some(&name));
        title.add_css_class("title-2");
        title.set_wrap(true);
        title.set_justify(gtk::Justification::Center);
        let count = community.groups.iter().filter(|group| !group.announcements).count() as u32;
        let subtitle = gtk::Label::new(Some(&format!(
            "{} · {}",
            gettext("Community"),
            ngettext("{} group", "{} groups", count).replace("{}", &count.to_string())
        )));
        subtitle.add_css_class("dimmed");
        let top = gtk::Box::new(gtk::Orientation::Vertical, 6);
        top.append(&avatar);
        top.append(&title);
        top.append(&subtitle);
        content.append(&top);

        let groups = self.ordered(community);
        for (heading, joined) in [(gettext("Groups You’re In"), true), (gettext("Groups You Can Join"), false)] {
            let members: Vec<&CommunityGroup> = groups.iter().filter(|group| group.joined == joined).collect();
            if members.is_empty() {
                continue;
            }
            let label = gtk::Label::new(Some(&heading));
            label.add_css_class("heading");
            label.set_xalign(0.0);
            let list = gtk::ListBox::new();
            list.add_css_class("boxed-list");
            list.set_selection_mode(gtk::SelectionMode::None);
            for group in members {
                let row = self.group_row(community, group, true);
                row.set_margin_start(12);
                row.set_margin_end(12);
                list.append(&row);
            }
            list.connect_row_activated(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_, row| {
                    if let Some(chat) = row.child().map(|child| child.widget_name()).as_deref().and_then(|name| name.strip_prefix("chat:")) {
                        page.emit_by_name::<()>("chat-activated", &[&chat]);
                    }
                }
            ));
            let section = gtk::Box::new(gtk::Orientation::Vertical, 6);
            section.append(&label);
            section.append(&list);
            content.append(&section);
        }

        let clamp = adw::Clamp::new();
        clamp.set_maximum_size(560);
        clamp.set_child(Some(&content));
        let scrolled = gtk::ScrolledWindow::new();
        scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
        scrolled.set_vexpand(true);
        scrolled.set_child(Some(&clamp));
        view.set_content(Some(&scrolled));
        if let Some(window) = ConversationsApplication::instance().window() {
            window.show_detail(view.upcast_ref());
        }
    }
}
