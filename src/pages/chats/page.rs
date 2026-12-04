use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::glib::subclass::Signal;
use gtk::{gdk, gio, glib};
use whatsapp::backend::Command;

use crate::application::ConversationsApplication;
use crate::components::ChatRow;
use crate::integrations::{ChatObject, WhatsApp, LinkState, MessageObject, summary};

const CHAT_RESULTS: usize = 12;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ChatsView {
    #[default]
    Inbox,
    Archived,
    Locked,
    Label { id: String, name: String },
}

impl ChatsView {
    fn tag(&self) -> String {
        match self {
            Self::Inbox => "chats".to_owned(),
            Self::Archived => "archived".to_owned(),
            Self::Locked => "locked".to_owned(),
            Self::Label { id, .. } => format!("label-{id}"),
        }
    }

    fn title(&self) -> String {
        match self {
            Self::Inbox => gettext("Conversations"),
            Self::Archived => gettext("Archived"),
            Self::Locked => gettext("Locked Chats"),
            Self::Label { name, .. } => name.clone(),
        }
    }

    fn empty_title(&self) -> String {
        match self {
            Self::Inbox => gettext("No Chats"),
            Self::Archived => gettext("No Archived Chats"),
            Self::Locked => gettext("No Locked Chats"),
            Self::Label { .. } => gettext("No Chats With This Label"),
        }
    }
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/pages/chats/page.ui")]
    pub struct ChatsPage {
        #[template_child]
        pub new_chat_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub window_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub menu_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub archived_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub archived_count: TemplateChild<gtk::Label>,
        #[template_child]
        pub search_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub search_bar: TemplateChild<gtk::SearchBar>,
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub banner: TemplateChild<adw::Banner>,
        #[template_child]
        pub filter_group: TemplateChild<adw::ToggleGroup>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub empty_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub list_view: TemplateChild<gtk::ListView>,
        #[template_child]
        pub chats_heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub chat_results: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub messages_heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub search_kinds_box: TemplateChild<adw::WrapBox>,
        pub search_kind: RefCell<Option<String>>,
        #[template_child]
        pub message_results: TemplateChild<gtk::ListBox>,
        pub filter: RefCell<Option<gtk::CustomFilter>>,
        pub sorter: RefCell<Option<gtk::CustomSorter>>,
        pub selection: RefCell<Option<gtk::SingleSelection>>,
        pub selected: RefCell<Option<String>>,
        pub resort_queued: Cell<bool>,
        pub restore_queued: Cell<bool>,
        pub view: RefCell<ChatsView>,
        pub subpages: RefCell<HashMap<String, adw::NavigationPage>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ChatsPage {
        const NAME: &'static str = "ConversationsChatsPage";
        type Type = super::ChatsPage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
            klass.install_action("chats.pin", Some(glib::VariantTy::STRING), |page, _, value| {
                let client = page.whatsapp();
                if client.extras().settings().unlimited_local_pins {
                    if let Some(id) = value.and_then(|value| value.get::<String>()) {
                        client.update_extras(|settings| {
                            settings.toggle_local_pin(&id);
                        });
                        page.queue_resort();
                    }
                    return;
                }
                page.toggle(value, |chat| Command::SetPinned(chat.id(), !chat.chat().pinned));
            });
            klass.install_action("chats.privacy", Some(glib::VariantTy::STRING), |page, _, value| {
                if let Some(id) = value.and_then(|value| value.get::<String>()) {
                    crate::actions::chat_privacy(page.upcast_ref(), &id);
                }
            });
            klass.install_action("chats.new-chat", None, |page, _, _| crate::pages::new_chat::new_chat(page));
            klass.install_action("chats.locked", None, |page, _, _| page.open_locked());
            klass.install_action("chats.favorite", Some(glib::VariantTy::STRING), |page, _, value| {
                page.toggle(value, |chat| Command::SetFavorite(chat.id(), !chat.chat().favorite));
            });
            klass.install_action("chats.make-sticker", None, |page, _, _| crate::pages::sticker_maker::open(page, None));
            klass.install_action("chats.toggle-lock", Some(glib::VariantTy::STRING), |page, _, value| {
                let client = page.whatsapp();
                if let Some(chat) = value.and_then(|value| value.get::<String>()).and_then(|id| client.chat(&id)) {
                    let locked = chat.chat().locked;
                    client.send(Command::SetLocked(chat.id(), !locked));
                    chat.update(|data| data.locked = !locked);
                    page.queue_resort();
                }
            });
            klass.install_action("chats.labels", None, |page, _, _| {
                crate::pages::labels::manage(
                    page.upcast_ref(),
                    glib::clone!(
                        #[weak]
                        page,
                        move |id, name| page.open_view(ChatsView::Label { id, name })
                    ),
                );
            });
            klass.install_action("chats.assign-labels", Some(glib::VariantTy::STRING), |page, _, value| {
                if let Some(id) = value.and_then(|value| value.get::<String>()) {
                    crate::pages::labels::assign(page.upcast_ref(), &id);
                }
            });
            klass.install_action("chats.starred", None, |page, _, _| crate::pages::starred::starred(page.upcast_ref()));
            klass.install_action("chats.join-link", None, |page, _, _| {
                crate::pages::new_chat::join_by_link(page, None);
            });
            klass.install_action("chats.broadcast", None, |page, _, _| crate::actions::broadcast(page.upcast_ref()));
            klass.install_action("chats.archive", Some(glib::VariantTy::STRING), |page, _, value| {
                page.toggle(value, |chat| Command::SetArchived(chat.id(), !chat.chat().archived));
            });
            klass.install_action("chats.mute", Some(glib::VariantTy::new("(sx)").expect("a valid type")), |_, _, value| {
                if let Some((chat, seconds)) = value.and_then(|value| value.get::<(String, i64)>()) {
                    crate::actions::mute(&chat, seconds);
                }
            });
            klass.install_action("chats.delete", Some(glib::VariantTy::STRING), |page, _, value| {
                if let Some(id) = value.and_then(|value| value.get::<String>()) {
                    page.confirm_delete(id);
                }
            });
            klass.install_action("chats.info", Some(glib::VariantTy::STRING), |page, _, value| {
                if let Some(id) = value.and_then(|value| value.get::<String>()) {
                    crate::actions::chat_info(page.upcast_ref(), &id);
                }
            });
            klass.install_action("chats.mark-unread", Some(glib::VariantTy::STRING), |page, _, value| {
                let client = page.whatsapp();
                let Some(chat) = value.and_then(|value| value.get::<String>()).and_then(|id| client.chat(&id)) else {
                    return;
                };
                if chat.chat().looks_unread() {
                    client.mark_read(&chat.id());
                } else {
                    client.send(Command::MarkUnread(chat.id()));
                    chat.update(|chat| chat.marked_unread = true);
                }
            });
            klass.add_binding(gdk::Key::f, gdk::ModifierType::CONTROL_MASK, |page| {
                page.imp().search_button.set_active(true);
                page.imp().search_entry.grab_focus();
                glib::Propagation::Stop
            });
            klass.add_binding(gdk::Key::Page_Down, gdk::ModifierType::CONTROL_MASK, |page| {
                page.step(1);
                glib::Propagation::Stop
            });
            klass.add_binding(gdk::Key::Page_Up, gdk::ModifierType::CONTROL_MASK, |page| {
                page.step(-1);
                glib::Propagation::Stop
            });
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl ChatsPage {
        #[template_callback]
        fn on_archived_activated(&self) {
            self.obj().open_view(ChatsView::Archived);
        }

        #[template_callback]
        fn on_filter_changed(&self) {
            self.obj().refilter();
        }

        #[template_callback]
        fn on_search_changed(&self) {
            self.obj().search();
        }

        #[template_callback]
        fn on_search_activate(&self) {
            if let Some(row) = self.chat_results.row_at_index(0) {
                row.activate();
            }
        }

        #[template_callback]
        fn on_stop_search(&self) {
            self.search_button.set_active(false);
        }

        #[template_callback]
        fn on_chat_result_activated(&self, row: &gtk::ListBoxRow) {
            let chat = row.widget_name();
            self.obj().emit_by_name::<()>("chat-activated", &[&chat.to_string()]);
        }

        #[template_callback]
        fn on_message_result_activated(&self, row: &gtk::ListBoxRow) {
            let obj = self.obj();
            let Some(object) = self.obj().whatsapp().search_results().item(row.index() as u32).and_downcast::<MessageObject>() else {
                return;
            };
            let (chat, id) = {
                let message = object.message();
                (message.chat.clone(), message.id.clone())
            };
            obj.emit_by_name::<()>("chat-activated", &[&chat]);
            glib::idle_add_local_once(move || {
                if let Some(window) = ConversationsApplication::instance().window() {
                    window.jump_to(&id);
                }
            });
        }
    }

    impl ObjectImpl for ChatsPage {
        fn signals() -> &'static [Signal] {
            static SIGNALS: std::sync::OnceLock<Vec<Signal>> = std::sync::OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![Signal::builder("chat-activated").param_types([String::static_type()]).build()]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.setup();
            obj.build_search_kinds();
            obj.rebuild_label_filters();
            obj.whatsapp().connect_closure(
                "labels-changed",
                false,
                glib::closure_local!(
                    #[weak]
                    obj,
                    move |_: crate::integrations::WhatsApp| obj.rebuild_label_filters()
                ),
            );
            self.search_bar.connect_search_mode_enabled_notify(glib::clone!(
                #[weak]
                obj,
                move |bar| {
                    if bar.is_search_mode() {
                        obj.imp().search_entry.grab_focus();
                        return;
                    }
                    obj.imp().search_kind.replace(None);
                    let mut child = obj.imp().search_kinds_box.first_child();
                    while let Some(chip) = child {
                        if let Some(chip) = chip.downcast_ref::<gtk::ToggleButton>() {
                            chip.set_active(false);
                        }
                        child = chip.next_sibling();
                    }
                    obj.imp().search_entry.set_text("");
                    obj.update_stack();
                }
            ));
        }
    }

    impl WidgetImpl for ChatsPage {}
    impl BinImpl for ChatsPage {}
}

glib::wrapper! {
    pub struct ChatsPage(ObjectSubclass<imp::ChatsPage>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ChatsPage {
    pub fn with_view(view: ChatsView) -> Self {
        let page: Self = glib::Object::new();
        let imp = page.imp();
        imp.window_title.set_title(&view.title());
        imp.new_chat_button.set_visible(false);
        imp.menu_button.set_visible(false);
        imp.view.replace(view);
        page.apply_extras();
        page
    }

    fn open_view(&self, view: ChatsView) {
        let Some(navigation) = self.ancestor(adw::NavigationView::static_type()).and_downcast::<adw::NavigationView>() else {
            return;
        };
        let tag = view.tag();
        if navigation.find_page(&tag).is_some() {
            return;
        }
        let existing = self.imp().subpages.borrow().get(&tag).cloned();
        let page = existing.unwrap_or_else(|| {
            let chats = ChatsPage::with_view(view.clone());
            chats.connect_closure(
                "chat-activated",
                false,
                glib::closure_local!(
                    #[weak(rename_to = main)]
                    self,
                    move |_: ChatsPage, chat: String| main.emit_by_name::<()>("chat-activated", &[&chat])
                ),
            );
            let page = adw::NavigationPage::builder().title(view.title()).tag(&tag).child(&chats).build();
            self.imp().subpages.borrow_mut().insert(tag, page.clone());
            page
        });
        navigation.push(&page);
    }

    fn update_archived_row(&self) {
        let imp = self.imp();
        if *imp.view.borrow() != ChatsView::Inbox {
            imp.archived_list.set_visible(false);
            return;
        }
        let (mut archived, mut unread) = (0u32, 0u32);
        for chat in self.whatsapp().chats().iter::<ChatObject>().flatten() {
            let data = chat.chat();
            if data.archived && !data.locked {
                archived += 1;
                if data.looks_unread() {
                    unread += 1;
                }
            }
        }
        imp.archived_list.set_visible(archived > 0 && !imp.search_bar.is_search_mode());
        imp.archived_count.set_label(&if unread > 0 { unread.to_string() } else { String::new() });
    }

    fn whatsapp(&self) -> WhatsApp {
        ConversationsApplication::instance().whatsapp()
    }

    fn setup(&self) {
        let imp = self.imp();
        let client = self.whatsapp();

        let filter = gtk::CustomFilter::new(glib::clone!(
            #[weak(rename_to = page)]
            self,
            #[upgrade_or]
            false,
            move |item| page.shows(item.downcast_ref::<ChatObject>().expect("chat list holds chats"))
        ));
        let sorter = gtk::CustomSorter::new(|first, second| {
            let plus = ConversationsApplication::instance().whatsapp().extras();
            let settings = plus.settings();
            let open = ConversationsApplication::instance().whatsapp().open_chat();
            let key = |item: &glib::Object| {
                let object = item.downcast_ref::<ChatObject>().expect("chat list holds chats");
                let draft = open.as_deref() != Some(object.id().as_str()) && !object.draft().trim().is_empty();
                let chat = object.chat();
                let pinned = chat.pinned || settings.is_locally_pinned(&chat.id);
                (pinned, if pinned { chat.pinned_at } else { 0 }, draft, chat.last_activity)
            };
            key(second).cmp(&key(first)).into()
        });
        let filtered = gtk::FilterListModel::new(Some(client.chats()), Some(filter.clone()));
        let sorted = gtk::SortListModel::new(Some(filtered), Some(sorter.clone()));
        let selection = gtk::SingleSelection::new(Some(sorted));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        selection.set_selected(gtk::INVALID_LIST_POSITION);
        selection.connect_selected_item_notify(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |selection| {
                let Some(chat) = selection.selected_item().and_downcast::<ChatObject>() else {
                    return;
                };
                let id = chat.id();
                if page.imp().selected.borrow().as_deref() == Some(id.as_str()) {
                    return;
                }
                page.imp().selected.replace(Some(id.clone()));
                page.emit_by_name::<()>("chat-activated", &[&id]);
            }
        ));
        selection.connect_items_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, _, _, _| {
                page.queue_restore_selection();
                page.update_stack();
            }
        ));

        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, item| {
                let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
                let row = ChatRow::default();
                page.add_context_menu(&row, item);
                item.set_child(Some(&row));
            }
        ));
        factory.connect_bind(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            if let (Some(row), Some(chat)) = (
                item.child().and_downcast::<ChatRow>(),
                item.item().and_downcast::<ChatObject>(),
            ) {
                row.bind(&chat);
            }
        });
        factory.connect_unbind(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            if let Some(row) = item.child().and_downcast::<ChatRow>() {
                row.unbind();
            }
        });
        imp.list_view.set_factory(Some(&factory));
        imp.list_view.set_model(Some(&selection));

        imp.filter.replace(Some(filter));
        imp.sorter.replace(Some(sorter));
        imp.selection.replace(Some(selection));

        imp.message_results.bind_model(
            Some(&client.search_results()),
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                #[upgrade_or_panic]
                move |item| page.message_result_row(item.downcast_ref::<MessageObject>().expect("search holds messages"))
            ),
        );
        client.search_results().connect_items_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, _, _, _| page.update_stack()
        ));

        client.connect_closure(
            "changed",
            false,
            glib::closure_local!(
                #[weak(rename_to = page)]
                self,
                move |_: WhatsApp| page.queue_resort()
            ),
        );
        client.connect_closure(
            "extras-changed",
            false,
            glib::closure_local!(
                #[weak(rename_to = page)]
                self,
                move |_: WhatsApp| page.apply_extras()
            ),
        );
        self.apply_extras();
        client.connect_ready_notify(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.update_stack()
        ));
        let banner = glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_: &WhatsApp| page.update_banner()
        );
        client.connect_link_state_notify(banner.clone());
        client.connect_syncing_notify(banner.clone());
        client.connect_sync_progress_notify(banner);
        self.update_banner();
        self.update_stack();
    }

    fn shows(&self, chat: &ChatObject) -> bool {
        let data = chat.chat();
        match &*self.imp().view.borrow() {
            ChatsView::Locked => return data.locked,
            _ if data.locked => return false,
            ChatsView::Label { id, .. } => return data.labels.contains(id),
            ChatsView::Archived => return data.archived,
            ChatsView::Inbox if data.archived => return false,
            ChatsView::Inbox => {}
        }
        if data.is_channel() || data.kind == whatsapp::model::ChatKind::Broadcast {
            return false;
        }
        let open = self.imp().selected.borrow().as_deref() == Some(data.id.as_str());
        let stranger = data.kind == whatsapp::model::ChatKind::Direct
            && data.never_messaged()
            && !data.pinned
            && !data.favorite
            && !data.looks_unread()
            && data.labels.is_empty()
            && chat.draft().trim().is_empty()
            && !self.whatsapp().extras().settings().is_locally_pinned(&data.id);
        let nameless = data.kind == whatsapp::model::ChatKind::Group
            && data.name.trim().is_empty()
            && data.last.is_none()
            && !data.pinned
            && !data.favorite
            && !data.looks_unread()
            && chat.draft().trim().is_empty();
        if (stranger || nameless) && !open {
            return false;
        }
        if !self.imp().filter_group.is_visible() {
            return true;
        }
        match self.imp().filter_group.active_name().as_deref() {
            Some(name) if name.starts_with("label:") => data.labels.iter().any(|label| name[6..] == *label),
            Some("unread") => data.looks_unread(),
            Some("groups") => chat.is_group(),
            Some("favorites") => data.favorite,
            _ => true,
        }
    }

    fn rebuild_label_filters(&self) {
        let group = &self.imp().filter_group;
        let stale: Vec<adw::Toggle> = (0..group.n_toggles())
            .filter_map(|index| group.toggle(index))
            .filter(|toggle| toggle.name().starts_with("label:"))
            .collect();
        let active = group.active_name();
        for toggle in stale {
            group.remove(&toggle);
        }
        for label in self.whatsapp().labels() {
            let toggle = adw::Toggle::new();
            toggle.set_name(Some(&format!("label:{}", label.id)));
            toggle.set_label(Some(&label.name));
            group.add(toggle);
        }
        if let Some(active) = active.filter(|name| name.starts_with("label:")) {
            let still = (0..group.n_toggles())
                .filter_map(|index| group.toggle(index))
                .any(|toggle| toggle.name() == active.as_str());
            group.set_active_name(Some(if still { active.as_str() } else { "all" }));
        }
    }

    fn apply_extras(&self) {
        let plus = self.whatsapp().extras();
        let settings = plus.settings();
        self.imp().filter_group.set_visible(settings.classic_chat_tabs && *self.imp().view.borrow() == ChatsView::Inbox);
        drop(settings);
        self.refilter();
        self.queue_resort();
    }

    fn open_locked(&self) {
        let stored = ConversationsApplication::instance().settings().string("app-lock");
        if stored.is_empty() {
            self.open_view(ChatsView::Locked);
            return;
        }
        let dialog = adw::AlertDialog::new(Some(&gettext("Locked Chats")), Some(&gettext("Enter your app lock code.")));
        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        let entry = adw::PasswordEntryRow::new();
        entry.set_title(&gettext("Code"));
        entry.set_activates_default(true);
        list.append(&entry);
        dialog.set_extra_child(Some(&list));
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("open", &gettext("_Open"))]);
        dialog.set_response_appearance("open", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("open"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            Some("open"),
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_, _| {
                    if crate::app_lock::verify(&stored, &entry.text()) {
                        page.open_view(ChatsView::Locked);
                    } else if let Some(window) = ConversationsApplication::instance().window() {
                        window.toast(&gettext("Wrong code"));
                    }
                }
            ),
        );
        dialog.present(Some(self));
    }

    fn refilter(&self) {
        if let Some(filter) = self.imp().filter.borrow().as_ref() {
            filter.changed(gtk::FilterChange::Different);
        }
        let view = self.imp().view.borrow().clone();
        let empty_title = match self.imp().filter_group.active_name().as_deref() {
            _ if view != ChatsView::Inbox => view.empty_title(),
            Some("favorites") => gettext("No Favorites"),
            Some("unread") => gettext("No Unread Chats"),
            Some("groups") => gettext("No Groups"),
            _ => gettext("No Chats"),
        };
        self.imp().empty_page.set_title(&empty_title);
        self.update_stack();
    }

    fn queue_resort(&self) {
        if self.imp().resort_queued.replace(true) {
            return;
        }
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move || {
                page.imp().resort_queued.set(false);
                page.update_stack();
                if let Some(filter) = page.imp().filter.borrow().as_ref() {
                    filter.changed(gtk::FilterChange::Different);
                }
                if let Some(sorter) = page.imp().sorter.borrow().as_ref() {
                    sorter.changed(gtk::SorterChange::Different);
                }
                if page.imp().search_bar.is_search_mode() {
                    page.update_chat_results();
                }
            }
        ));
    }

    fn update_stack(&self) {
        let imp = self.imp();
        let client = self.whatsapp();
        let searching = !imp.search_entry.text().trim().is_empty() || imp.search_kind.borrow().is_some();
        self.update_archived_row();
        let name = if searching {
            let chats = imp.chat_results.first_child().is_some();
            let messages = client.search_results().n_items() > 0;
            imp.chats_heading.set_visible(chats);
            imp.messages_heading.set_visible(messages);
            if chats || messages { "search" } else { "no-results" }
        } else if !client.ready() {
            "loading"
        } else if imp.selection.borrow().as_ref().is_some_and(|s| s.n_items() > 0) || imp.archived_list.is_visible() {
            "list"
        } else {
            "empty"
        };
        imp.stack.set_visible_child_name(name);
    }

    fn update_banner(&self) {
        let client = self.whatsapp();
        let imp = self.imp();
        let title = match client.link_state() {
            LinkState::Connecting | LinkState::Starting if client.ready() => Some(gettext("Connecting…")),
            LinkState::Disconnected => Some(gettext("Offline. Trying to reconnect…")),
            _ if client.syncing() => {
                let percent = client.sync_progress();
                Some(if percent > 0 {
                    gettext("Syncing messages… {}%").replace("{}", &percent.to_string())
                } else {
                    gettext("Syncing messages…")
                })
            }
            _ => None,
        };
        imp.banner.set_revealed(title.is_some());
        if let Some(title) = title {
            imp.banner.set_title(&title);
        }
    }

    fn search(&self) {
        let text = self.imp().search_entry.text().to_string();
        let kind = self.imp().search_kind.borrow().clone();
        self.whatsapp().search_kind(&text, kind.as_deref());
        self.update_chat_results();
    }

    fn build_search_kinds(&self) {
        let imp = self.imp();
        let mut first: Option<gtk::ToggleButton> = None;
        for (kind, label) in [
            ("image", gettext("Photos")),
            ("video", gettext("Videos")),
            ("link", gettext("Links")),
            ("gif", gettext("GIFs")),
            ("audio", gettext("Audio")),
            ("document", gettext("Documents")),
            ("poll", gettext("Polls")),
        ] {
            let chip = gtk::ToggleButton::with_label(&label);
            if let Some(first) = &first {
                chip.set_group(Some(first));
            } else {
                first = Some(chip.clone());
            }
            chip.connect_clicked(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |chip| {
                    let imp = page.imp();
                    let current = imp.search_kind.borrow().clone();
                    if current.as_deref() == Some(kind) {
                        imp.search_kind.replace(None);
                        chip.set_active(false);
                    } else if chip.is_active() {
                        imp.search_kind.replace(Some(kind.to_owned()));
                    }
                    page.search();
                }
            ));
            imp.search_kinds_box.append(&chip);
        }
    }

    fn update_chat_results(&self) {
        let imp = self.imp();
        let query = summary::fold(imp.search_entry.text().trim());
        imp.chat_results.remove_all();
        if !query.is_empty() {
            let mut hits: Vec<ChatObject> = self
                .whatsapp()
                .chats()
                .iter::<ChatObject>()
                .flatten()
                .filter(|chat| !chat.chat().locked && summary::fold(&chat.name()).contains(&query))
                .collect();
            hits.sort_by_key(|chat| std::cmp::Reverse(chat.chat().last_activity));
            for chat in hits.into_iter().take(CHAT_RESULTS) {
                let row = ChatRow::default();
                row.bind(&chat);
                let list_row = gtk::ListBoxRow::new();
                list_row.set_child(Some(&row));
                list_row.set_widget_name(&chat.id());
                imp.chat_results.append(&list_row);
            }
        }
        self.update_stack();
    }

    fn message_result_row(&self, object: &MessageObject) -> gtk::Widget {
        let row = ChatRow::default();
        row.show_message_hit(object, &self.imp().search_entry.text());
        let list_row = gtk::ListBoxRow::new();
        list_row.set_child(Some(&row));
        list_row.upcast()
    }

    fn add_context_menu(&self, row: &ChatRow, item: &gtk::ListItem) {
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_SECONDARY);
        let show = glib::clone!(
            #[weak]
            row,
            #[weak]
            item,
            move |x: f64, y: f64| {
                let Some(chat) = item.item().and_downcast::<ChatObject>() else {
                    return;
                };
                let menu = chat_menu(&chat);
                let popover = gtk::PopoverMenu::from_model(Some(&menu));
                popover.set_has_arrow(false);
                popover.set_halign(gtk::Align::Start);
                popover.set_parent(&row);
                popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                popover.connect_closed(|popover| {
                    let popover = popover.clone();
                    glib::idle_add_local_once(move || popover.unparent());
                });
                popover.popup();
            }
        );
        let show_click = show.clone();
        click.connect_pressed(move |gesture, _, x, y| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            show_click(x, y);
        });
        row.add_controller(click);
        let press = gtk::GestureLongPress::new();
        press.set_touch_only(true);
        press.connect_pressed(move |gesture, x, y| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            show(x, y);
        });
        row.add_controller(press);
    }

    fn toggle(&self, value: Option<&glib::Variant>, command: impl FnOnce(&ChatObject) -> Command) {
        let client = self.whatsapp();
        if let Some(chat) = value.and_then(|value| value.get::<String>()).and_then(|id| client.chat(&id)) {
            client.send(command(&chat));
        }
    }

    pub fn search_for(&self, text: &str) {
        let imp = self.imp();
        imp.search_button.set_active(true);
        imp.search_entry.set_text(text);
        imp.search_entry.set_position(-1);
        imp.search_entry.grab_focus();
    }

    pub fn select(&self, chat: &str) {
        self.imp().selected.replace(Some(chat.to_owned()));
        self.restore_selection();
    }

    pub fn unselect(&self) {
        self.imp().selected.replace(None);
        if let Some(selection) = self.imp().selection.borrow().as_ref() {
            selection.set_selected(gtk::INVALID_LIST_POSITION);
        }
    }

    fn queue_restore_selection(&self) {
        if self.imp().restore_queued.replace(true) {
            return;
        }
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move || {
                page.imp().restore_queued.set(false);
                page.restore_selection();
            }
        ));
    }

    fn restore_selection(&self) {
        let Some(selection) = self.imp().selection.borrow().clone() else {
            return;
        };
        let wanted = self.imp().selected.borrow().clone();
        let position = wanted.and_then(|wanted| {
            (0..selection.n_items()).find(|&index| {
                selection
                    .item(index)
                    .and_downcast::<ChatObject>()
                    .is_some_and(|chat| chat.id() == wanted)
            })
        });
        let position = position.unwrap_or(gtk::INVALID_LIST_POSITION);
        if selection.selected() != position {
            selection.set_selected(position);
        }
    }

    fn step(&self, by: i32) {
        let Some(selection) = self.imp().selection.borrow().clone() else {
            return;
        };
        let count = selection.n_items() as i32;
        if count == 0 {
            return;
        }
        let current = selection.selected();
        let next = if current == gtk::INVALID_LIST_POSITION {
            0
        } else {
            (current as i32 + by).rem_euclid(count)
        };
        if let Some(chat) = selection.item(next as u32).and_downcast::<ChatObject>() {
            self.emit_by_name::<()>("chat-activated", &[&chat.id()]);
        }
    }
}

impl ChatsPage {
    fn confirm_delete(&self, id: String) {
        let dialog = adw::AlertDialog::new(
            Some(&gettext("Delete Chat?")),
            Some(&gettext("The chat and its messages are removed from this computer and your phone.")),
        );
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("delete", &gettext("_Delete"))]);
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let client = self.whatsapp();
        dialog.connect_response(Some("delete"), move |_, _| client.send(Command::DeleteChat(id.clone())));
        dialog.present(Some(self));
    }
}

fn chat_menu(chat: &ChatObject) -> gio::Menu {
    let id = chat.id().to_variant();
    let data = chat.chat();
    let menu = gio::Menu::new();
    let item = |label: String, action: &str| {
        let item = gio::MenuItem::new(Some(&label), None);
        item.set_action_and_target_value(Some(action), Some(&id));
        item
    };
    menu.append_item(&item(
        if data.looks_unread() { gettext("Mark as _Read") } else { gettext("Mark as _Unread") },
        "chats.mark-unread",
    ));
    let plus = ConversationsApplication::instance().whatsapp().extras();
    let pinned = if plus.settings().unlimited_local_pins {
        plus.settings().is_locally_pinned(&data.id)
    } else {
        data.pinned
    };
    menu.append_item(&item(if pinned { gettext("_Unpin") } else { gettext("_Pin") }, "chats.pin"));
    menu.append_submenu(
        Some(&if chat.muted() { gettext("Un_mute") } else { gettext("_Mute") }),
        &crate::actions::mute_menu("chats.mute", &data.id, chat.muted()),
    );
    menu.append_item(&item(
        if data.archived { gettext("Un_archive") } else { gettext("_Archive") },
        "chats.archive",
    ));
    let privacy = gio::Menu::new();
    privacy.append_item(&item(
        if data.favorite { gettext("Remove From _Favorites") } else { gettext("Add to _Favorites") },
        "chats.favorite",
    ));
    privacy.append_item(&item(gettext("Chat _Info"), "chats.info"));
    privacy.append_item(&item(gettext("_Labels…"), "chats.assign-labels"));
    privacy.append_item(&item(
        if data.locked { gettext("Un_lock Chat") } else { gettext("Loc_k Chat") },
        "chats.toggle-lock",
    ));
    privacy.append_item(&item(gettext("_Privacy…"), "chats.privacy"));
    menu.append_section(None, &privacy);
    let removal = gio::Menu::new();
    removal.append_item(&item(gettext("_Delete Chat…"), "chats.delete"));
    menu.append_section(None, &removal);
    menu
}
