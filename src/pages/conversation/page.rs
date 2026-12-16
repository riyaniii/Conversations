use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};
use whatsapp::backend::Command;
use whatsapp::model::Content;

use crate::application::ConversationsApplication;
use crate::components::MessageRow;
use crate::integrations::{ChatObject, WhatsApp, MessageObject, summary};

const TYPING_EVERY: Duration = Duration::from_secs(5);
const BOTTOM_SLACK: f64 = 80.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Context {
    Reply(String),
    PrivateReply { source: String, id: String },
    Edit(String),
}

const JUMP_TRIES: u8 = 3;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate, glib::Properties)]
    #[properties(wrapper_type = super::ConversationPage)]
    #[template(resource = "/io/github/riyaniii/Conversations/pages/conversation/page.ui")]
    pub struct ConversationPage {
        #[template_child]
        pub main_header: TemplateChild<adw::HeaderBar>,
        #[template_child]
        pub selection_header: TemplateChild<adw::HeaderBar>,
        #[template_child]
        pub selection_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub selection_bar: TemplateChild<gtk::ActionBar>,
        #[template_child]
        pub selection_copy_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub selection_star_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub selection_forward_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub selection_delete_button: TemplateChild<gtk::Button>,
        pub selecting: Cell<bool>,
        pub picked_queued: Cell<bool>,
        pub selected: RefCell<Vec<String>>,
        pub can_send: Cell<bool>,
        #[template_child]
        pub window_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub menu_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub voice_call_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub search_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub search_bar: TemplateChild<gtk::SearchBar>,
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub search_results: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub pin_banner: TemplateChild<adw::Banner>,
        pub pin_index: Cell<usize>,
        #[template_child]
        pub video_call_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub scrolled: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub list_view: TemplateChild<gtk::ListView>,
        #[template_child]
        pub down_revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub composer_area: TemplateChild<gtk::Box>,
        #[template_child]
        pub context_revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub link_preview_bar: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub uploads_list: TemplateChild<gtk::Box>,
        #[template_child]
        pub link_preview_picture: TemplateChild<gtk::Picture>,
        #[template_child]
        pub link_preview_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub link_preview_text: TemplateChild<gtk::Label>,
        pub link_preview: RefCell<Option<(String, whatsapp::model::ComposedPreview)>>,
        pub preview_wanted: RefCell<Option<String>>,
        pub previews_dismissed: RefCell<std::collections::HashSet<String>>,
        pub preview_timer: RefCell<Option<glib::SourceId>>,
        #[template_child]
        pub context_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub context_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub context_bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub context_text: TemplateChild<gtk::Label>,
        #[template_child]
        pub text_view: TemplateChild<gtk::TextView>,
        #[template_child]
        pub placeholder: TemplateChild<gtk::Label>,
        #[template_child]
        pub send_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub record_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub picker_slot: TemplateChild<gtk::Box>,
        #[template_child]
        pub composer_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub recording_time_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub recording_levels: TemplateChild<gtk::DrawingArea>,

        #[template_child]
        pub read_only_label: TemplateChild<gtk::Label>,

        #[property(get)]
        pub title: RefCell<String>,
        pub chat: RefCell<Option<ChatObject>>,
        pub chat_handler: RefCell<Option<glib::SignalHandlerId>>,
        pub model: RefCell<Option<gtk::SortListModel>>,
        pub album_filter: RefCell<Option<gtk::CustomFilter>>,
        pub albums_queued: Cell<bool>,
        pub context: RefCell<Option<Context>>,
        pub at_bottom: Cell<bool>,
        pub scroll_pending: Cell<bool>,
        pub jump_pending: RefCell<Option<String>>,
        pub jump_tries: Cell<u8>,
        pub flashed: RefCell<Option<String>>,
        pub typing_sent: Cell<Option<Instant>>,
        pub filling: Cell<bool>,
        pub mentions: RefCell<Vec<(String, String)>>,
        pub mention_popover: RefCell<Option<gtk::Popover>>,
        pub watching_window: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ConversationPage {
        const NAME: &'static str = "ConversationsConversationPage";
        type Type = super::ConversationPage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            MessageRow::ensure_type();
            crate::components::custom_entry::CustomEntry::ensure_type();
            klass.bind_template();
            klass.bind_template_callbacks();
            super::install_actions(klass);
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl ConversationPage {
        #[template_callback]
        fn on_edge_reached(&self, position: gtk::PositionType) {
            if position == gtk::PositionType::Top {
                if let Some(chat) = self.obj().chat() {
                    self.obj().whatsapp().load_older(&chat);
                }
            }
        }

        #[template_callback]
        fn on_scroll_down_clicked(&self) {
            self.obj().scroll_to_bottom();
        }

        #[template_callback]
        fn on_cancel_context_clicked(&self) {
            self.obj().set_context(None);
        }

        #[template_callback]
        fn on_emoji_picked(&self, emoji: &str) {
            let buffer = self.text_view.buffer();
            buffer.insert_at_cursor(emoji);
            self.text_view.grab_focus();
        }



        #[template_callback]
        fn on_send_clicked(&self) {
            self.obj().send();
        }

        #[template_callback]
        fn on_search_changed(&self) {
            let obj = self.obj();
            let Some(chat) = obj.chat() else {
                return;
            };
            let query = self.search_entry.text();
            obj.whatsapp().search_chat(&chat, &query);
            self.search_results.remove_all();
            self.stack.set_visible_child_name(if query.trim().is_empty() { "chat" } else { "search" });
        }

        #[template_callback]
        fn on_stop_search(&self) {
            self.search_button.set_active(false);
            self.stack.set_visible_child_name("chat");
        }

        #[template_callback]
        fn on_search_result_activated(&self, row: &gtk::ListBoxRow) {
            let id = row.widget_name().to_string();
            self.search_button.set_active(false);
            self.stack.set_visible_child_name("chat");
            self.obj().jump_to(&id);
        }

        #[template_callback]
        fn on_selection_cancel(&self) {
            self.obj().set_selecting(false);
        }

        #[template_callback]
        fn on_selection_copy(&self) {
            self.obj().copy_selected();
        }

        #[template_callback]
        fn on_selection_star(&self) {
            self.obj().star_selected();
        }

        #[template_callback]
        fn on_selection_forward(&self) {
            self.obj().forward_selected();
        }

        #[template_callback]
        fn on_selection_delete(&self) {
            self.obj().delete_selected();
        }

        #[template_callback]
        fn on_pin_clicked(&self) {
            let obj = self.obj();
            let Some(chat) = obj.chat() else {
                return;
            };
            let pins = obj.whatsapp().pins(&chat);
            if let Some(pin) = pins.get(self.pin_index.get() % pins.len().max(1)) {
                obj.jump_to(&pin.id.clone());
            }
            self.pin_index.set(self.pin_index.get() + 1);
            obj.update_pins();
        }

        #[template_callback]
        fn on_dismiss_preview_clicked(&self) {
            if let Some((url, _)) = self.link_preview.take() {
                self.previews_dismissed.borrow_mut().insert(url);
            }
            self.link_preview_bar.set_reveal_child(false);
        }

        #[template_callback]
        fn on_record_clicked(&self) {
            self.obj().start_recording();
        }

        #[template_callback]
        fn on_discard_recording_clicked(&self) {
            let obj = self.obj();
            obj.whatsapp().voice().cancel_recording();
            self.composer_stack.set_visible_child_name("text");
        }

        #[template_callback]
        fn on_send_recording_clicked(&self) {
            self.obj().send_recording();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for ConversationPage {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup();
        }
    }

    impl WidgetImpl for ConversationPage {
        fn map(&self) {
            self.parent_map();
            let obj = self.obj();
            if self.watching_window.get() {
                obj.mark_read();
                return;
            }
            if let Some(window) = obj.root().and_downcast::<gtk::Window>() {
                self.watching_window.set(true);
                window.connect_is_active_notify(glib::clone!(
                    #[weak]
                    obj,
                    move |window| {
                        if window.is_active() {
                            obj.mark_read();
                        }
                    }
                ));
            }
        }
    }

    impl BinImpl for ConversationPage {}
}

glib::wrapper! {
    pub struct ConversationPage(ObjectSubclass<imp::ConversationPage>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

fn install_actions(klass: &mut <imp::ConversationPage as ObjectSubclass>::Class) {
    let string = Some(glib::VariantTy::STRING);
    klass.install_action("conversation.reply", string, |page, _, value| {
        if let Some(id) = value.and_then(|value| value.get::<String>()) {
            page.set_context(Some(Context::Reply(id)));
            page.imp().text_view.grab_focus();
        }
    });
    klass.install_action("conversation.report", string, |page, _, value| {
        if let (Some(chat), Some(id)) = (page.chat(), value.and_then(|value| value.get::<String>())) {
            crate::actions::report(page.upcast_ref(), &chat, Some(id));
        }
    });
    klass.install_action("conversation.reply-privately", string, |page, _, value| {
        let (Some(source), Some(id)) = (page.chat(), value.and_then(|value| value.get::<String>())) else {
            return;
        };
        let client = page.whatsapp();
        let Some(sender) = client.message(&source, &id).map(|message| message.message().sender.clone()) else {
            return;
        };
        let chat = if client.chat(&sender).is_some() {
            Some(sender.clone())
        } else {
            whatsapp::model::phone_of(&sender).and_then(|phone| client.chat_with_number(phone))
        };
        let (Some(chat), Some(window)) = (chat, ConversationsApplication::instance().window()) else {
            page.toast(&gettext("This person can’t be messaged privately from here"));
            return;
        };
        window.show_chat(&chat);
        page.set_context(Some(Context::PrivateReply { source, id }));
        page.imp().text_view.grab_focus();
    });
    klass.install_action("conversation.edit", string, |page, _, value| {
        if let Some(id) = value.and_then(|value| value.get::<String>()) {
            page.start_edit(&id);
        }
    });
    klass.install_action("conversation.copy", string, |page, _, value| {
        if let Some(message) = value.and_then(|value| value.get::<String>()).and_then(|id| page.message(&id)) {
            let text = summary::copy_text(&message.message());
            let text = if ConversationsApplication::instance().settings().boolean("stamp-copies") {
                let data = message.message();
                let name = if data.from_me {
                    gettext("You")
                } else {
                    message.sender_label().unwrap_or_else(|| page.whatsapp().display_name(&data.sender))
                };
                format!("[{} {}] {name}: {text}", summary::chat_time(data.timestamp), summary::clock_time(data.timestamp))
            } else {
                text
            };
            page.clipboard().set_text(&text);
            page.toast(&gettext("Copied"));
        }
    });
    klass.install_action("conversation.edit-history", string, |page, _, value| {
        let (Some(chat), Some(id)) = (page.chat(), value.and_then(|value| value.get::<String>())) else {
            return;
        };
        let history = page.whatsapp().extras().edit_history(&chat, &id);
        let current = page.message(&id).map(|message| summary::message_text(&message.message())).unwrap_or_default();
        let dialog = adw::PreferencesDialog::new();
        dialog.set_title(&gettext("Edit History"));
        dialog.set_content_height(420);
        let preferences = adw::PreferencesPage::new();
        let group = adw::PreferencesGroup::new();
        let row = |title: String, text: &str| {
            let row = adw::ActionRow::new();
            row.set_title(&title);
            row.set_subtitle(&glib::markup_escape_text(text));
            row.set_subtitle_selectable(true);
            row.add_css_class("property");
            row
        };
        group.add(&row(gettext("Now"), &current));
        for (at, text) in history.iter().rev() {
            group.add(&row(format!("{} {}", summary::chat_time(*at), summary::clock_time(*at)), text));
        }
        preferences.add(&group);
        dialog.add(&preferences);
        dialog.present(Some(page));
    });
    klass.install_action("conversation.save", string, |page, _, value| {
        if let Some(message) = value.and_then(|value| value.get::<String>()).and_then(|id| page.message(&id)) {
            page.save_attachment(&message);
        }
    });
    klass.install_action("conversation.delete-for-everyone", string, |page, _, value| {
        if let Some(id) = value.and_then(|value| value.get::<String>()) {
            page.confirm_delete(id);
        }
    });
    klass.install_action("conversation.delete-for-me", string, |page, _, value| {
        if let (Some(chat), Some(id)) = (page.chat(), value.and_then(|value| value.get::<String>())) {
            page.whatsapp().delete_for_me(&chat, &id);
        }
    });
    klass.install_action("conversation.react", Some(glib::VariantTy::new("(ss)").expect("a valid type")), |page, _, value| {
        if let (Some(chat), Some((id, emoji))) = (page.chat(), value.and_then(|value| value.get::<(String, String)>())) {
            page.whatsapp().react(&chat, &id, &emoji);
        }
    });
    klass.install_action("conversation.jump-to", string, |page, _, value| {
        if let Some(id) = value.and_then(|value| value.get::<String>()) {
            page.jump_to(&id);
        }
    });
    klass.install_action("conversation.attach", None, |page, _, _| page.attach());
    klass.install_action("conversation.video-note", None, |page, _, _| page.record_video_note());
    klass.install_action("conversation.view-media", string, |page, _, value| {
        let Some(id) = value.and_then(|value| value.get::<String>()) else {
            return;
        };
        let Some(model) = page.imp().model.borrow().clone() else {
            return;
        };
        let all: Vec<whatsapp::model::Message> = (0..model.n_items())
            .filter_map(|index| model.item(index).and_downcast::<MessageObject>())
            .map(|object| object.message().clone())
            .filter(crate::components::media_viewer::viewable)
            .collect();
        let once = |message: &whatsapp::model::Message| crate::integrations::media(message).is_some_and(|media| media.view_once);
        let items: Vec<whatsapp::model::Message> = match all.iter().find(|item| item.id == id) {
            Some(clicked) if once(clicked) => vec![clicked.clone()],
            _ => all.into_iter().filter(|item| !once(item)).collect(),
        };
        let index = items.iter().position(|item| item.id == id).unwrap_or(0);
        crate::components::MediaViewer::new(items, index).present(Some(page));
    });
    klass.install_action("conversation.select", string, |page, _, value| {
        if let Some(id) = value.and_then(|value| value.get::<String>()) {
            page.set_selecting(true);
            page.toggle_selected(&id);
        }
    });
    klass.add_binding(gdk::Key::Escape, gdk::ModifierType::empty(), |page| {
        if page.imp().selecting.get() {
            page.set_selecting(false);
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    klass.install_action("conversation.forward", string, |page, _, value| {
        if let (Some(chat), Some(id)) = (page.chat(), value.and_then(|value| value.get::<String>())) {
            crate::actions::forward(page.upcast_ref(), &chat, vec![id]);
        }
    });
    klass.install_action("conversation.remind", Some(glib::VariantTy::new("(si)").expect("a valid type")), |page, _, value| {
        if let (Some(chat), Some((id, minutes))) = (page.chat(), value.and_then(|value| value.get::<(String, i32)>())) {
            crate::actions::remind(&chat, &id, minutes);
        }
    });
    klass.install_action("conversation.voice-call", None, |page, _, _| {
        if let Some(chat) = page.chat() {
            crate::actions::start_call(page.upcast_ref(), &chat, false);
        }
    });
    klass.install_action("conversation.video-call", None, |page, _, _| {
        if let Some(chat) = page.chat() {
            crate::actions::start_call(page.upcast_ref(), &chat, true);
        }
    });
    klass.install_action("conversation.poll-votes", string, |page, _, value| {
        let (Some(chat), Some(id)) = (page.chat(), value.and_then(|value| value.get::<String>())) else {
            return;
        };
        let Some(object) = page.message(&id) else {
            return;
        };
        page.whatsapp().send(Command::RefreshPoll { chat, message: id });
        let dialog = adw::PreferencesDialog::new();
        dialog.set_title(&gettext("Poll Votes"));
        dialog.set_content_height(520);
        let preferences = adw::PreferencesPage::new();
        dialog.add(&preferences);
        let fill = glib::clone!(
            #[weak]
            preferences,
            #[weak]
            page,
            move |object: &MessageObject| {
                while let Some(group) = preferences.group(0) {
                    preferences.remove(&group);
                }
                let message = object.message();
                let Content::Poll { question, options, state } = &message.content else {
                    return;
                };
                let header = adw::PreferencesGroup::new();
                header.set_title(&glib::markup_escape_text(question));
                preferences.add(&header);
                for (index, option) in options.iter().enumerate() {
                    let group = adw::PreferencesGroup::new();
                    let count = state.counts.get(index).copied().unwrap_or(0);
                    group.set_title(&glib::markup_escape_text(option));
                    group.set_description(Some(&gettextrs::ngettext("{} vote", "{} votes", count as u32).replace("{}", &count.to_string())));
                    for voter in state.votes.iter().filter(|voter| voter.choices.contains(&index)) {
                        let row = adw::ActionRow::new();
                        let name = if voter.from_me { gettext("You") } else if voter.name.is_empty() { page.whatsapp().display_name(&voter.id) } else { voter.name.clone() };
                        row.set_title(&glib::markup_escape_text(&name));
                        row.set_subtitle(&summary::chat_time(voter.timestamp));
                        group.add(&row);
                    }
                    preferences.add(&group);
                }
            }
        );
        fill(&object);
        let handler = object.connect_revision_notify(move |object| fill(object));
        let handler = std::cell::RefCell::new(Some(handler));
        dialog.connect_closed(move |_| {
            if let Some(handler) = handler.borrow_mut().take() {
                object.disconnect(handler);
            }
        });
        dialog.present(Some(page));
    });
    klass.install_action("conversation.save-sticker", string, |page, _, value| {
        if let Some(path) = value.and_then(|value| value.get::<String>()).and_then(|id| page.message(&id)).and_then(|message| message.media_path()) {
            page.whatsapp().send(Command::SaveSticker { path });
            page.toast(&gettext("Added to your favorite stickers"));
        }
    });
    klass.install_action("conversation.send-pack", string, |page, _, value| {
        if let (Some(chat), Some(dir)) = (page.chat(), value.and_then(|value| value.get::<String>())) {
            page.whatsapp().send(Command::SendStickerPack { chat, dir: dir.into() });
        }
    });
    klass.install_action("conversation.view-pack", string, |page, _, value| {
        let (Some(chat), Some(id)) = (page.chat(), value.and_then(|value| value.get::<String>())) else {
            return;
        };
        crate::pages::sticker_packs::view_shared(page.upcast_ref(), &chat, &id);
    });
    klass.install_action("conversation.reload-history", None, |page, _, _| {
        let Some(chat) = page.chat() else {
            return;
        };
        let oldest = page
            .whatsapp()
            .messages(&chat)
            .iter::<MessageObject>()
            .flatten()
            .min_by_key(|message| message.timestamp())
            .map(|message| message.id());
        if let Some(message) = oldest {
            page.whatsapp().send(Command::ReloadHistory { chat, message });
            page.toast(&gettext("Asking your phone for this chat’s history"));
        }
    });
    klass.install_action("conversation.labels", None, |page, _, _| {
        if let Some(chat) = page.chat() {
            crate::pages::labels::assign(page.upcast_ref(), &chat);
        }
    });
    klass.install_action("conversation.privacy", None, |page, _, _| {
        if let Some(chat) = page.chat() {
            crate::actions::chat_privacy(page.upcast_ref(), &chat);
        }
    });
    klass.install_action("conversation.toggle-pin", None, |page, _, _| {
        if let Some(chat) = page.chat_object() {
            page.whatsapp().send(Command::SetPinned(chat.id(), !chat.chat().pinned));
        }
    });
    klass.install_action("conversation.mute", Some(glib::VariantTy::new("(sx)").expect("a valid type")), |_, _, value| {
        if let Some((chat, seconds)) = value.and_then(|value| value.get::<(String, i64)>()) {
            crate::actions::mute(&chat, seconds);
        }
    });
    klass.install_action("conversation.info", None, |page, _, _| {
        if let Some(chat) = page.chat() {
            crate::actions::chat_info(page.upcast_ref(), &chat);
        }
    });
    klass.install_action("conversation.toggle-archive", None, |page, _, _| {
        if let Some(chat) = page.chat_object() {
            page.whatsapp().send(Command::SetArchived(chat.id(), !chat.chat().archived));
        }
    });
    klass.add_binding_action(gdk::Key::o, gdk::ModifierType::CONTROL_MASK, "conversation.attach");
    klass.install_action("conversation.attach-media", None, |page, _, _| page.attach_media());
    klass.install_action("conversation.make-sticker", None, |page, _, _| {
        crate::pages::sticker_maker::open(page, page.chat());
    });
    klass.install_action("conversation.star", string, |page, _, value| {
        if let (Some(chat), Some(id)) = (page.chat(), value.and_then(|value| value.get::<String>())) {
            let client = page.whatsapp();
            let starred = client.is_starred(&chat, &id);
            client.set_starred(&chat, &id, !starred);
        }
    });
    klass.install_action("conversation.keep", string, |page, _, value| {
        if let (Some(chat), Some(id)) = (page.chat(), value.and_then(|value| value.get::<String>())) {
            let client = page.whatsapp();
            let kept = client.is_kept(&chat, &id);
            client.keep(&chat, &id, !kept);
        }
    });
    klass.install_action("conversation.pin", string, |page, _, value| {
        if let (Some(chat), Some(id)) = (page.chat(), value.and_then(|value| value.get::<String>())) {
            let client = page.whatsapp();
            let pinned = client.pins(&chat).iter().any(|pin| pin.id == id);
            client.send(Command::SetMessagePinned { chat, message: id, pinned: !pinned });
        }
    });
    klass.install_action("conversation.message-info", string, |page, _, value| {
        if let (Some(chat), Some(id)) = (page.chat(), value.and_then(|value| value.get::<String>())) {
            crate::components::message_info(page.upcast_ref(), &chat, &id);
        }
    });
    klass.add_binding(gdk::Key::f, gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK, |page| {
        page.imp().search_button.set_active(true);
        page.imp().search_entry.grab_focus();
        glib::Propagation::Stop
    });
    klass.install_action("conversation.poll", None, |page, _, _| page.new_poll());
    klass.install_action("format.bold", None, |page, _, _| page.wrap_selection("*", "*"));
    klass.install_action("format.italic", None, |page, _, _| page.wrap_selection("_", "_"));
    klass.install_action("format.strike", None, |page, _, _| page.wrap_selection("~", "~"));
    klass.install_action("format.mono", None, |page, _, _| page.wrap_selection("```", "```"));
    klass.install_action("format.spoiler", None, |page, _, _| page.wrap_selection("||", "||"));
    klass.install_action("conversation.location", None, |page, _, _| page.send_location());
    klass.install_action("conversation.event", None, |page, _, _| {
        if let Some(chat) = page.chat() {
            super::sharing::new_event(page, chat);
        }
    });
    klass.install_action("conversation.contact", None, |page, _, _| {
        if let Some(chat) = page.chat() {
            super::sharing::share_contacts(page, chat);
        }
    });
}

impl ConversationPage {
    fn whatsapp(&self) -> WhatsApp {
        ConversationsApplication::instance().whatsapp()
    }

    fn toast(&self, message: &str) {
        if let Some(window) = ConversationsApplication::instance().window() {
            window.toast(message);
        }
    }

    pub fn chat(&self) -> Option<String> {
        self.chat_object().map(|chat| chat.id())
    }

    fn chat_object(&self) -> Option<ChatObject> {
        self.imp().chat.borrow().clone()
    }

    fn message(&self, id: &str) -> Option<MessageObject> {
        self.whatsapp().message(&self.chat()?, id)
    }

    fn queue_albums(&self) {
        if self.imp().albums_queued.replace(true) {
            return;
        }
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move || {
                page.imp().albums_queued.set(false);
                page.group_albums();
            }
        ));
    }

    fn group_albums(&self) {
        let imp = self.imp();
        let Some(model) = imp.model.borrow().clone() else {
            return;
        };
        let objects: Vec<MessageObject> = (0..model.n_items())
            .filter_map(|index| model.item(index).and_downcast::<MessageObject>())
            .collect();
        let albumable = |object: &MessageObject| {
            let message = object.message();
            match &message.content {
                Content::Image { caption, media, .. } | Content::Video { caption, media, .. } => {
                    caption.as_deref().is_none_or(str::is_empty) && !media.view_once
                }
                _ => false,
            }
        };
        let together = |first: &MessageObject, next: &MessageObject| {
            let (a, b) = (first.message(), next.message());
            let album = |message: &whatsapp::model::Message| crate::integrations::media(message).and_then(|media| media.album.clone());
            match (album(&a), album(&b)) {
                (Some(x), Some(y)) => return x == y,
                (None, None) => {}
                _ => return false,
            }
            a.sender == b.sender && a.from_me == b.from_me && (b.timestamp - a.timestamp).abs() <= 60
        };
        let mut changed = false;
        let mut index = 0;
        while index < objects.len() {
            let mut end = index + 1;
            if albumable(&objects[index]) {
                while end < objects.len() && albumable(&objects[end]) && together(&objects[end - 1], &objects[end]) {
                    end += 1;
                }
            }
            let run = &objects[index..end];
            let marked = {
                let first = run[0].message();
                crate::integrations::media(&first).is_some_and(|media| media.album.is_some())
            };
            let album = run.len() >= if marked { 2 } else { 4 };
            for (position, object) in run.iter().enumerate() {
                let follower = album && position > 0;
                changed |= object.in_album() != follower;
                object.set_in_album(follower);
                object.set_album(if album && position == 0 { run.to_vec() } else { Vec::new() });
            }
            index = end;
        }
        if changed && let Some(filter) = imp.album_filter.borrow().as_ref() {
            filter.changed(gtk::FilterChange::Different);
        }

        let mut previous: Option<&MessageObject> = None;
        for object in objects.iter().filter(|object| !object.in_album()) {
            let starts = match previous {
                None => true,
                Some(before) => {
                    let (a, b) = (before.message(), object.message());
                    before.is_notice()
                        || object.is_notice()
                        || a.from_me != b.from_me
                        || a.sender != b.sender
                        || summary::local_day(a.timestamp) != summary::local_day(b.timestamp)
                }
            };
            object.set_starts_run(starts);
            previous = Some(object);
        }
    }

    fn setup(&self) {
        let imp = self.imp();
        imp.at_bottom.set(true);
        imp.search_bar.connect_search_mode_enabled_notify(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |bar| {
                if bar.is_search_mode() {
                    page.imp().search_entry.grab_focus();
                }
            }
        ));

        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            item.set_activatable(false);
            item.set_focusable(false);
            item.set_child(Some(&MessageRow::default()));
        });
        factory.connect_bind(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, item| {
                let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
                if let (Some(row), Some(message)) = (
                    item.child().and_downcast::<MessageRow>(),
                    item.item().and_downcast::<MessageObject>(),
                ) {
                    row.bind(&message);
                    page.queue_mark_picked();
                }
            }
        ));
        let pick = gtk::GestureClick::new();
        pick.set_button(0);
        pick.set_propagation_phase(gtk::PropagationPhase::Capture);
        pick.connect_pressed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |gesture, _, x, y| {
                if !page.imp().selecting.get() {
                    return;
                }
                gesture.set_state(gtk::EventSequenceState::Claimed);
                let list = &page.imp().list_view;
                let mut widget = list.pick(x, y, gtk::PickFlags::DEFAULT);
                while let Some(current) = widget {
                    if let Some(row) = current.downcast_ref::<MessageRow>() {
                        if let Some(id) = row.object().map(|object| object.message().id.clone()) {
                            page.toggle_selected(&id);
                        }
                        return;
                    }
                    widget = current.parent();
                }
            }
        ));
        imp.list_view.add_controller(pick);
        factory.connect_unbind(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            if let Some(row) = item.child().and_downcast::<MessageRow>() {
                row.unbind();
            }
        });
        imp.list_view.set_factory(Some(&factory));

        let headers = gtk::SignalListItemFactory::new();
        headers.connect_setup(|_, header| {
            let header = header.downcast_ref::<gtk::ListHeader>().expect("a list header");
            let label = gtk::Label::new(None);
            label.add_css_class("day-heading");
            label.set_halign(gtk::Align::Center);
            header.set_child(Some(&label));
        });
        headers.connect_bind(|_, header| {
            let header = header.downcast_ref::<gtk::ListHeader>().expect("a list header");
            if let (Some(label), Some(message)) = (
                header.child().and_downcast::<gtk::Label>(),
                header.item().and_downcast::<MessageObject>(),
            ) {
                label.set_label(&summary::day_heading(message.timestamp()));
            }
        });
        imp.list_view.set_header_factory(Some(&headers));

        let adjustment = imp.scrolled.vadjustment();
        adjustment.connect_value_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |adjustment| page.update_at_bottom(adjustment)
        ));
        adjustment.connect_upper_notify(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |adjustment| {
                if page.imp().at_bottom.get() {
                    adjustment.set_value(adjustment.upper() - adjustment.page_size());
                }
            }
        ));

        imp.picker_slot.append(&crate::components::picker::button(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |pick| page.send_pick(pick)
        )));

        imp.recording_levels.set_draw_func(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |area, cairo, width, height| page.draw_levels(area, cairo, width, height)
        ));

        let buffer = imp.text_view.buffer();
        buffer.connect_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |buffer| page.on_text_changed(buffer)
        ));
        imp.text_view.connect_paste_clipboard(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |view| {
                if page.paste_image() {
                    view.stop_signal_emission_by_name("paste-clipboard");
                }
            }
        ));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, modifiers| page.on_key(key, modifiers)
        ));
        imp.text_view.add_controller(keys);

        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        drop.connect_drop(glib::clone!(
            #[weak(rename_to = page)]
            self,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                let Ok(files) = value.get::<gdk::FileList>() else {
                    return false;
                };
                let paths: Vec<PathBuf> = files.files().iter().filter_map(|file| file.path()).collect();
                page.send_files(paths);
                true
            }
        ));
        self.add_controller(drop);

        let client = self.whatsapp();
        client.connect_closure(
            "link-preview",
            false,
            glib::closure_local!(
                #[weak(rename_to = page)]
                self,
                move |client: WhatsApp, url: String| {
                    if page.imp().preview_wanted.borrow().as_deref() == Some(url.as_str()) {
                        if let Some(preview) = client.link_preview(&url) {
                            page.show_link_preview(url, preview);
                        }
                    }
                }
            ),
        );
        client.connect_closure(
            "uploads-changed",
            false,
            glib::closure_local!(
                #[weak(rename_to = page)]
                self,
                move |_: WhatsApp| page.update_uploads()
            ),
        );
        client.connect_closure(
            "pins-changed",
            false,
            glib::closure_local!(
                #[weak(rename_to = page)]
                self,
                move |_: WhatsApp, chat: String| {
                    if page.chat().as_deref() == Some(chat.as_str()) {
                        page.update_pins();
                    }
                }
            ),
        );
        client.connect_closure(
            "chat-hits",
            false,
            glib::closure_local!(
                #[weak(rename_to = page)]
                self,
                move |_: WhatsApp, chat: String| {
                    if page.chat().as_deref() == Some(chat.as_str()) {
                        page.show_hits(&chat);
                    }
                }
            ),
        );
        client.connect_closure(
            "messages-loaded",
            false,
            glib::closure_local!(
                #[weak(rename_to = page)]
                self,
                move |_: WhatsApp, chat: String, older: bool| page.on_messages_loaded(&chat, older)
            ),
        );
        client.connect_closure(
            "incoming",
            false,
            glib::closure_local!(
                #[weak(rename_to = page)]
                self,
                move |_: WhatsApp, chat: ChatObject, _: MessageObject| {
                    if page.chat().as_deref() == Some(chat.id().as_str()) {
                        page.mark_read();
                    }
                }
            ),
        );
    }

    fn set_selecting(&self, selecting: bool) {
        let imp = self.imp();
        if !selecting {
            imp.selected.borrow_mut().clear();
            self.queue_mark_picked();
        }
        if imp.selecting.replace(selecting) == selecting {
            self.update_selection();
            return;
        }
        imp.main_header.set_visible(!selecting);
        imp.selection_header.set_visible(selecting);
        imp.selection_bar.set_revealed(selecting);
        let can_send = imp.can_send.get() && self.chat().is_some();
        imp.composer_area.set_visible(can_send && !selecting);
        imp.read_only_label.set_visible(self.chat().is_some() && !can_send && !selecting);
        if selecting {
            imp.search_button.set_active(false);
        }
        self.update_selection();
    }

    fn queue_mark_picked(&self) {
        if self.imp().picked_queued.replace(true) {
            return;
        }
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move || {
                page.imp().picked_queued.set(false);
                page.mark_picked();
            }
        ));
    }

    fn mark_picked(&self) {
        let imp = self.imp();
        let selected = imp.selected.borrow();
        let selecting = imp.selecting.get();
        let mut child = imp.list_view.first_child();
        while let Some(widget) = child {
            if let Some(row) = widget.first_child().and_downcast::<MessageRow>() {
                let flashed = imp.flashed.borrow().clone();
                let picked = row.object().is_some_and(|object| {
                    let id = &object.message().id;
                    (selecting && selected.contains(id)) || flashed.as_ref() == Some(id)
                });
                if picked {
                    widget.add_css_class("picked");
                } else {
                    widget.remove_css_class("picked");
                }
            }
            child = widget.next_sibling();
        }
    }

    fn toggle_selected(&self, id: &str) {
        let imp = self.imp();
        {
            let mut selected = imp.selected.borrow_mut();
            match selected.iter().position(|known| known == id) {
                Some(position) => {
                    selected.remove(position);
                }
                None => selected.push(id.to_owned()),
            }
        }
        self.queue_mark_picked();
        if imp.selected.borrow().is_empty() {
            self.set_selecting(false);
        } else {
            self.update_selection();
        }
    }

    fn selected_messages(&self) -> Vec<whatsapp::model::Message> {
        let mut messages: Vec<whatsapp::model::Message> = self
            .imp()
            .selected
            .borrow()
            .iter()
            .filter_map(|id| self.message(id))
            .map(|object| object.message().clone())
            .collect();
        messages.sort_by_key(|message| message.timestamp);
        messages
    }

    fn update_selection(&self) {
        let imp = self.imp();
        let messages = self.selected_messages();
        let count = messages.len();
        imp.selection_title.set_title(&if count == 1 {
            gettext("1 Selected")
        } else {
            gettext("{} Selected").replace("{}", &count.to_string())
        });
        let live = |message: &whatsapp::model::Message| !matches!(message.content, Content::Revoked);
        let all_live = count > 0 && messages.iter().all(live);
        imp.selection_copy_button.set_sensitive(messages.iter().any(|message| !summary::copy_text(message).is_empty()));
        imp.selection_forward_button.set_sensitive(all_live);
        imp.selection_star_button.set_sensitive(all_live);
        imp.selection_delete_button.set_sensitive(count > 0);
        let chat = self.chat().unwrap_or_default();
        let client = self.whatsapp();
        let all_starred = count > 0 && messages.iter().all(|message| client.is_starred(&chat, &message.id));
        imp.selection_star_button.set_icon_name(if all_starred { "non-starred-symbolic" } else { "starred-symbolic" });
        imp.selection_star_button.set_tooltip_text(Some(&if all_starred { gettext("Unstar") } else { gettext("Star") }));
    }

    fn copy_selected(&self) {
        let messages = self.selected_messages();
        let client = self.whatsapp();
        let single = messages.len() == 1;
        let lines: Vec<String> = messages
            .iter()
            .filter_map(|message| {
                let text = summary::copy_text(message);
                if text.is_empty() {
                    return None;
                }
                if single {
                    return Some(text);
                }
                let name = if message.from_me {
                    gettext("You")
                } else {
                    message.sender_name.clone().filter(|name| !name.is_empty()).unwrap_or_else(|| client.display_name(&message.sender))
                };
                Some(format!("[{} {}] {name}: {text}", summary::chat_time(message.timestamp), summary::clock_time(message.timestamp)))
            })
            .collect();
        if !lines.is_empty() {
            self.clipboard().set_text(&lines.join("\n"));
            if let Some(window) = ConversationsApplication::instance().window() {
                window.toast(&gettext("Copied"));
            }
        }
        self.set_selecting(false);
    }

    fn star_selected(&self) {
        let Some(chat) = self.chat() else {
            return;
        };
        let client = self.whatsapp();
        let messages = self.selected_messages();
        let star = !messages.iter().all(|message| client.is_starred(&chat, &message.id));
        for message in &messages {
            if client.is_starred(&chat, &message.id) != star {
                client.set_starred(&chat, &message.id, star);
            }
        }
        self.set_selecting(false);
    }

    fn forward_selected(&self) {
        let Some(chat) = self.chat() else {
            return;
        };
        let ids: Vec<String> = self.selected_messages().into_iter().map(|message| message.id).collect();
        if ids.is_empty() {
            return;
        }
        crate::actions::forward(self.upcast_ref(), &chat, ids);
        self.set_selecting(false);
    }

    fn delete_selected(&self) {
        let messages = self.selected_messages();
        if messages.is_empty() {
            return;
        }
        let now = whatsapp::util::now();
        let everyone = messages.iter().all(|message| whatsapp::model::can_delete_for_everyone(message, now));
        let count = messages.len();
        let heading = if count == 1 {
            gettext("Delete Message?")
        } else {
            gettext("Delete {} Messages?").replace("{}", &count.to_string())
        };
        let dialog = adw::AlertDialog::new(Some(&heading), None);
        dialog.add_response("cancel", &gettext("_Cancel"));
        if everyone {
            dialog.add_response("everyone", &gettext("Delete for _Everyone"));
            dialog.set_response_appearance("everyone", adw::ResponseAppearance::Destructive);
        }
        dialog.add_response("me", &gettext("Delete for _Me"));
        dialog.set_response_appearance("me", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let ids: Vec<String> = messages.into_iter().map(|message| message.id).collect();
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_, response| {
                    let Some(chat) = page.chat() else {
                        return;
                    };
                    let client = page.whatsapp();
                    match response {
                        "everyone" => ids.iter().for_each(|id| client.delete_for_everyone(&chat, id)),
                        "me" => ids.iter().for_each(|id| client.delete_for_me(&chat, id)),
                        _ => return,
                    }
                    page.set_selecting(false);
                }
            ),
        );
        dialog.present(Some(self));
    }

    fn update_uploads(&self) {
        self.update_uploads_for(self.chat().as_deref());
    }

    fn update_uploads_for(&self, chat: Option<&str>) {
        let list = &self.imp().uploads_list;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        let uploads = chat.map(|chat| self.whatsapp().uploads(chat)).unwrap_or_default();
        for upload in &uploads {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            row.set_margin_top(6);
            row.set_margin_start(6);
            row.set_margin_end(6);
            let icon = gtk::Image::from_icon_name("document-send-symbolic");
            icon.add_css_class("dimmed");
            icon.set_valign(gtk::Align::Center);
            row.append(&icon);
            let text = gtk::Box::new(gtk::Orientation::Vertical, 3);
            text.set_hexpand(true);
            text.set_valign(gtk::Align::Center);
            let name = gtk::Label::new(Some(&upload.name));
            name.set_xalign(0.0);
            name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            let mut subtitle = gettext("Sending… {}%").replace("{}", &upload.percent.to_string());
            if let Some(seconds) = upload.seconds_left.filter(|seconds| *seconds > 0) {
                let left = if seconds >= 60 {
                    gettext("{} min left").replace("{}", &seconds.div_ceil(60).to_string())
                } else {
                    gettext("{} s left").replace("{}", &seconds.to_string())
                };
                subtitle = format!("{subtitle} · {left}");
            }
            let progress = gtk::ProgressBar::new();
            progress.set_fraction(f64::from(upload.percent) / 100.0);
            let status = gtk::Label::new(Some(&subtitle));
            status.add_css_class("dimmed");
            status.add_css_class("numeric");
            status.set_xalign(0.0);
            text.append(&name);
            text.append(&progress);
            text.append(&status);
            row.append(&text);
            let cancel = gtk::Button::from_icon_name("window-close-symbolic");
            cancel.add_css_class("flat");
            cancel.add_css_class("circular");
            cancel.set_valign(gtk::Align::Center);
            cancel.set_tooltip_text(Some(&gettext("Cancel Sending")));
            let id = upload.id;
            cancel.connect_clicked(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_| page.whatsapp().cancel_upload(id)
            ));
            row.append(&cancel);
            list.append(&row);
        }
        list.set_visible(!uploads.is_empty());
    }

    pub fn set_chat(&self, chat: Option<&str>) {
        let imp = self.imp();
        if self.chat().as_deref() == chat {
            return;
        }
        self.save_draft();
        if let Some(old) = self.chat() {
            self.whatsapp().set_composing(&old, false);
        }
        if let (Some(old), Some(handler)) = (imp.chat.take(), imp.chat_handler.take()) {
            old.disconnect(handler);
        }
        self.set_context(None);
        imp.link_preview.replace(None);
        imp.preview_wanted.replace(None);
        imp.link_preview_bar.set_reveal_child(false);
        imp.mentions.borrow_mut().clear();
        imp.typing_sent.set(None);
        imp.jump_pending.replace(None);
        imp.flashed.replace(None);
        self.set_selecting(false);
        self.update_uploads_for(chat);

        let client = self.whatsapp();
        let Some(object) = chat.and_then(|chat| client.chat(chat)) else {
            client.close();
            imp.stack.set_visible_child_name("empty");
            imp.composer_area.set_visible(false);
            imp.read_only_label.set_visible(false);
            imp.menu_button.set_visible(false);
            imp.search_button.set_visible(false);
            imp.pin_banner.set_revealed(false);
            imp.window_title.set_title("");
            imp.window_title.set_subtitle("");
            imp.list_view.set_model(gtk::SelectionModel::NONE);
            imp.model.replace(None);
            imp.album_filter.replace(None);
            self.set_title(&gettext("Chat"));
            return;
        };

        let handler = object.connect_revision_notify(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |chat| page.update_header(chat)
        ));
        imp.chat.replace(Some(object.clone()));
        imp.chat_handler.replace(Some(handler));

        let store = client.messages(&object.id());
        let sorter = gtk::CustomSorter::new(|first, second| {
            let key = |item: &glib::Object| {
                let message = item.downcast_ref::<MessageObject>().expect("messages").message();
                (message.timestamp, message.history_order.unwrap_or(i64::MAX), message.id.clone())
            };
            key(first).cmp(&key(second)).into()
        });
        let sections = gtk::CustomSorter::new(|first, second| {
            let day = |item: &glib::Object| {
                summary::local_day(item.downcast_ref::<MessageObject>().expect("messages").timestamp())
            };
            day(first).cmp(&day(second)).into()
        });
        let model = gtk::SortListModel::new(Some(store), Some(sorter));
        model.set_section_sorter(Some(&sections));
        model.connect_items_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, _, _, added| {
                if added > 0 {
                    page.follow_new_messages();
                }
                page.queue_albums();
            }
        ));
        let album_filter = gtk::CustomFilter::new(|item| {
            !item.downcast_ref::<MessageObject>().is_some_and(MessageObject::in_album)
        });
        let shown = gtk::FilterListModel::new(Some(model.clone()), Some(album_filter.clone()));
        imp.list_view.set_model(Some(&gtk::NoSelection::new(Some(shown))));
        imp.album_filter.replace(Some(album_filter));
        imp.model.replace(Some(model));
        self.queue_albums();

        imp.stack.set_visible_child_name("chat");
        imp.menu_button.set_visible(true);
        imp.search_button.set_visible(true);
        imp.search_button.set_active(false);
        imp.pin_index.set(0);
        self.update_pins();
        imp.at_bottom.set(true);
        imp.scroll_pending.set(true);
        self.update_header(&object);
        self.load_draft(&object);
        client.open(&object.id());
        self.scroll_to_bottom();
        if !self.is_narrow_hidden() {
            imp.text_view.grab_focus();
        }
    }

    fn is_narrow_hidden(&self) -> bool {
        !self.is_mapped()
    }

    fn update_pins(&self) {
        let imp = self.imp();
        let Some(chat) = self.chat() else {
            imp.pin_banner.set_revealed(false);
            return;
        };
        let mut pins = self.whatsapp().pins(&chat);
        pins.sort_by_key(|pin| std::cmp::Reverse(pin.pinned_at));
        let Some(pin) = pins.get(imp.pin_index.get() % pins.len().max(1)) else {
            imp.pin_banner.set_revealed(false);
            return;
        };
        let text = summary::one_line(&pin.text);
        let title = if pins.len() > 1 {
            format!("{} / {} · {text}", imp.pin_index.get() % pins.len() + 1, pins.len())
        } else {
            text
        };
        imp.pin_banner.set_title(&glib::markup_escape_text(&title));
        imp.pin_banner.set_revealed(true);
    }

    fn show_hits(&self, chat: &str) {
        let imp = self.imp();
        imp.search_results.remove_all();
        let query = imp.search_entry.text();
        for message in self.whatsapp().chat_hits(chat) {
            let id = message.id.clone();
            let object = MessageObject::new(message, None);
            let row = crate::components::ChatRow::default();
            row.show_message_hit(&object, &query);
            let list_row = gtk::ListBoxRow::new();
            list_row.set_child(Some(&row));
            list_row.set_widget_name(&id);
            imp.search_results.append(&list_row);
        }
        if imp.search_results.first_child().is_none() && !query.trim().is_empty() {
            let empty = adw::StatusPage::new();
            empty.set_icon_name(Some("edit-find-symbolic"));
            empty.set_title(&gettext("No Results Found"));
            empty.add_css_class("compact");
            let row = gtk::ListBoxRow::new();
            row.set_activatable(false);
            row.set_child(Some(&empty));
            imp.search_results.append(&row);
        }
    }

    fn update_header(&self, chat: &ChatObject) {
        let imp = self.imp();
        let name = chat.name();
        imp.window_title.set_title(&name);
        let subtitle = chat.typing().unwrap_or_else(|| {
            let data = chat.chat();
            if chat.is_group() && !data.participants.is_empty() {
                gettext("{} members").replace("{}", &data.participants.len().to_string())
            } else if self.whatsapp().is_online(&data.id) {
                gettext("online")
            } else if let Some(at) = self.whatsapp().last_seen(&data.id) {
                gettext("last seen {}").replace("{}", &summary::day_and_time(at))
            } else {
                String::new()
            }
        });
        imp.window_title.set_subtitle(&subtitle);
        self.set_title(&name);

        let data = chat.chat();
        let can_send = !data.read_only && !data.left;
        let calls = !self.whatsapp().extras().settings().hide_call_buttons && can_send && !self.whatsapp().is_me(&data.id);
        imp.voice_call_button.set_visible(calls);
        imp.video_call_button.set_visible(calls);
        imp.can_send.set(can_send);
        imp.composer_area.set_visible(can_send && !imp.selecting.get());
        imp.read_only_label.set_visible(!can_send && !imp.selecting.get());
        imp.read_only_label.set_label(&if data.left {
            gettext("You are no longer in this group")
        } else {
            gettext("Only admins can send messages")
        });

        let menu = gio::Menu::new();
        let info = gio::Menu::new();
        info.append(Some(&gettext("Chat _Info")), Some("conversation.info"));
        if calls {
            info.append(Some(&gettext("_Voice Call")), Some("conversation.voice-call"));
            info.append(Some(&gettext("Vi_deo Call")), Some("conversation.video-call"));
        }
        menu.append_section(None, &info);
        menu.append(
            Some(&if data.pinned { gettext("_Unpin Chat") } else { gettext("_Pin Chat") }),
            Some("conversation.toggle-pin"),
        );
        menu.append_submenu(
            Some(&if chat.muted() { gettext("Un_mute") } else { gettext("_Mute") }),
            &crate::actions::mute_menu("conversation.mute", &data.id, chat.muted()),
        );
        menu.append(
            Some(&if data.archived { gettext("Un_archive Chat") } else { gettext("_Archive Chat") }),
            Some("conversation.toggle-archive"),
        );
        let extras = gio::Menu::new();
        extras.append(Some(&gettext("_Labels…")), Some("conversation.labels"));
        extras.append(Some(&gettext("_Reload History")), Some("conversation.reload-history"));
        extras.append(Some(&gettext("_Privacy…")), Some("conversation.privacy"));
        menu.append_section(None, &extras);
        imp.menu_button.set_menu_model(Some(&menu));
    }

    fn set_title(&self, title: &str) {
        if *self.imp().title.borrow() != title {
            self.imp().title.replace(title.to_owned());
            self.notify_title();
        }
    }

    fn mark_read(&self) {
        let Some(chat) = self.chat() else {
            return;
        };
        let visible = self.is_mapped()
            && self
                .root()
                .and_downcast::<gtk::Window>()
                .is_some_and(|window| window.is_active());
        if visible {
            self.whatsapp().mark_read(&chat);
            ConversationsApplication::instance().withdraw_notification(&chat);
            ConversationsApplication::instance().withdraw_notification(&format!("{chat}:reaction"));
        }
    }

    fn update_at_bottom(&self, adjustment: &gtk::Adjustment) {
        let at_bottom = adjustment.value() + adjustment.page_size() >= adjustment.upper() - BOTTOM_SLACK;
        self.imp().at_bottom.set(at_bottom);
        self.imp().down_revealer.set_reveal_child(!at_bottom);
    }

    fn scroll_to_bottom(&self) {
        let imp = self.imp();
        imp.at_bottom.set(true);
        let count = imp.list_view.model().map(|model| model.n_items()).unwrap_or(0);
        if count > 0 {
            imp.list_view.scroll_to(count - 1, gtk::ListScrollFlags::NONE, None);
        }
        let adjustment = imp.scrolled.vadjustment();
        adjustment.set_value(adjustment.upper() - adjustment.page_size());
    }

    fn follow_new_messages(&self) {
        if self.imp().at_bottom.get() || self.imp().scroll_pending.get() {
            glib::idle_add_local_once(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move || page.scroll_to_bottom()
            ));
        }
    }

    fn on_messages_loaded(&self, chat: &str, older: bool) {
        if self.chat().as_deref() != Some(chat) {
            return;
        }
        self.queue_fill(older);
        if self.imp().scroll_pending.replace(false) {
            self.scroll_to_bottom();
        }
        let pending = self.imp().jump_pending.borrow().clone();
        if let Some(id) = pending {
            if self.position_of(&id).is_some() || self.imp().jump_tries.get() < JUMP_TRIES {
                self.jump_to(&id);
            } else {
                self.imp().jump_pending.replace(None);
            }
        }
    }

    fn queue_fill(&self, older: bool) {
        let chat = self.chat();
        glib::timeout_add_local_once(
            std::time::Duration::from_millis(150),
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move || {
                    let Some(chat) = chat.filter(|chat| page.chat().as_deref() == Some(chat.as_str())) else {
                        return;
                    };
                    if page.whatsapp().archive_exhausted(&chat) {
                        return;
                    }
                    let adjustment = page.imp().scrolled.vadjustment();
                    let unscrollable = adjustment.upper() <= adjustment.page_size() + 1.0;
                    let still_at_top = older && adjustment.value() <= 1.0;
                    if unscrollable || still_at_top {
                        page.whatsapp().load_older(&chat);
                    }
                }
            ),
        );
    }

    fn position_of(&self, id: &str) -> Option<u32> {
        let model = self.imp().list_view.model()?;
        (0..model.n_items()).rev().find(|&index| {
            model
                .item(index)
                .and_downcast::<MessageObject>()
                .is_some_and(|message| message.id() == id)
        })
    }

    fn jump_to(&self, id: &str) {
        let imp = self.imp();
        match self.position_of(id) {
            Some(position) => {
                imp.jump_pending.replace(None);
                imp.jump_tries.set(0);
                imp.at_bottom.set(false);
                imp.scroll_pending.set(false);
                imp.list_view.scroll_to(position, gtk::ListScrollFlags::FOCUS, None);
                self.flash(id);
                let id = id.to_owned();
                glib::timeout_add_local_once(
                    std::time::Duration::from_millis(250),
                    glib::clone!(
                        #[weak(rename_to = page)]
                        self,
                        move || {
                            if let Some(position) = page.position_of(&id) {
                                page.imp().at_bottom.set(false);
                                page.imp().list_view.scroll_to(position, gtk::ListScrollFlags::NONE, None);
                            }
                        }
                    ),
                );
            }
            None => {
                let Some(chat) = self.chat() else {
                    return;
                };
                if imp.jump_pending.borrow().as_deref() != Some(id) {
                    imp.jump_tries.set(0);
                }
                imp.jump_tries.set(imp.jump_tries.get() + 1);
                imp.jump_pending.replace(Some(id.to_owned()));
                let client = self.whatsapp();
                let oldest = client
                    .messages(&chat)
                    .iter::<MessageObject>()
                    .flatten()
                    .map(|message| (message.timestamp(), message.id()))
                    .min();
                match oldest {
                    Some(before) => client.send(Command::LoadUntil {
                        chat,
                        id: id.to_owned(),
                        before,
                    }),
                    None => {
                    }
                }
            }
        }
    }

    fn flash(&self, id: &str) {
        self.imp().flashed.replace(Some(id.to_owned()));
        self.queue_mark_picked();
        let id = id.to_owned();
        glib::timeout_add_local_once(
            std::time::Duration::from_millis(900),
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move || {
                    if page.imp().flashed.borrow().as_deref() == Some(id.as_str()) {
                        page.imp().flashed.replace(None);
                        page.queue_mark_picked();
                    }
                }
            ),
        );
    }

    pub fn wrap_selection(&self, before: &str, after: &str) {
        let buffer = self.imp().text_view.buffer();
        if let Some((mut start, mut end)) = buffer.selection_bounds() {
            let text = buffer.text(&start, &end, false).to_string();
            if text.starts_with(before) && text.ends_with(after) && text.chars().count() >= before.chars().count() + after.chars().count() {
                let inner: String = text.chars().skip(before.chars().count()).take(text.chars().count() - before.chars().count() - after.chars().count()).collect();
                buffer.delete(&mut start, &mut end);
                buffer.insert(&mut start, &inner);
            } else {
                buffer.insert(&mut end, after);
                buffer.insert(&mut start, before);
            }
        } else {
            buffer.insert_at_cursor(&format!("{before}{after}"));
            let cursor = buffer.iter_at_mark(&buffer.get_insert());
            let offset = cursor.offset() - after.chars().count() as i32;
            buffer.place_cursor(&buffer.iter_at_offset(offset));
        }
        self.imp().text_view.grab_focus();
    }

    fn text(&self) -> String {
        let buffer = self.imp().text_view.buffer();
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string()
    }

    fn set_text(&self, text: &str) {
        self.imp().filling.set(true);
        self.imp().text_view.buffer().set_text(text);
        self.imp().filling.set(false);
        self.update_composer();
    }

    fn update_composer(&self) {
        let empty = self.text().trim().is_empty();
        let editing = matches!(*self.imp().context.borrow(), Some(Context::Edit(_)));
        self.imp().placeholder.set_visible(self.text().is_empty());
        self.imp().send_button.set_visible(!empty || editing);
        self.imp().record_button.set_visible(empty && !editing);
    }

    fn on_text_changed(&self, _buffer: &gtk::TextBuffer) {
        self.update_composer();
        if self.imp().filling.get() {
            return;
        }
        self.update_mentions();
        self.queue_link_preview();
        let text = self.text();
        if text.ends_with(' ') && text.contains('/') {
            let expanded = {
                let plus = self.whatsapp().extras();
                let settings = plus.settings();
                whatsapp::extras::expand_quick_reply(&text, &settings.quick_replies, false)
            };
            if let Some(expanded) = expanded {
                glib::idle_add_local_once(glib::clone!(
                    #[weak(rename_to = page)]
                    self,
                    move || {
                        page.set_text(&expanded);
                        let buffer = page.imp().text_view.buffer();
                        buffer.place_cursor(&buffer.end_iter());
                    }
                ));
            }
        }
        let Some(chat) = self.chat() else {
            return;
        };
        let empty = self.text().is_empty();
        let due = self
            .imp()
            .typing_sent
            .get()
            .is_none_or(|sent| sent.elapsed() >= TYPING_EVERY);
        if empty {
            if self.imp().typing_sent.take().is_some() {
                self.whatsapp().set_composing(&chat, false);
            }
        } else if due {
            self.imp().typing_sent.set(Some(Instant::now()));
            self.whatsapp().set_composing(&chat, true);
        }
    }

    fn on_key(&self, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        let enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter);
        if key == gdk::Key::Escape && self.imp().context.borrow().is_some() {
            self.set_context(None);
            return glib::Propagation::Stop;
        }
        if key == gdk::Key::Up && self.text().is_empty() {
            if let Some(id) = self.last_editable() {
                self.start_edit(&id);
                return glib::Propagation::Stop;
            }
        }
        if !enter {
            return glib::Propagation::Proceed;
        }
        let enter_sends = ConversationsApplication::instance().settings().boolean("enter-sends");
        let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
        let control = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
        if (enter_sends && !shift && !control) || (!enter_sends && control) {
            self.send();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    }

    fn send(&self) {
        let Some(chat) = self.chat() else {
            return;
        };
        let mut text = self.text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let client = self.whatsapp();
        if let Some(expanded) = whatsapp::extras::expand_quick_reply(&text, &client.extras().settings().quick_replies, true) {
            text = expanded;
        }
        let (text, mentions) = self.resolve_mentions(text);
        let preview = self.imp().link_preview.take().map(|(_, preview)| preview);
        self.imp().link_preview_bar.set_reveal_child(false);
        match self.imp().context.take() {
            Some(Context::Edit(id)) => client.edit(&chat, &id, text),
            Some(Context::Reply(id)) => client.send_text_with(&chat, text, Some(id), mentions, preview),
            Some(Context::PrivateReply { source, id }) => client.send(Command::SendText {
                chat: chat.clone(),
                text,
                quoting: Some(whatsapp::model::ReplyTarget { id, chat: Some(source) }),
                mentions,
                preview,
            }),
            None => client.send_text_with(&chat, text, None, mentions, preview),
        }
        self.imp().typing_sent.set(None);
        self.set_context(None);
        self.set_text("");
        client.save_draft(&chat, String::new());
        self.scroll_to_bottom();
    }

    fn set_context(&self, context: Option<Context>) {
        let imp = self.imp();
        let was_edit = matches!(*imp.context.borrow(), Some(Context::Edit(_)));
        imp.context.replace(context.clone());
        let Some(context) = context else {
            imp.context_revealer.set_reveal_child(false);
            if was_edit {
                self.set_text("");
            }
            return;
        };
        let (id, icon, title) = match &context {
            Context::PrivateReply { source, id } => {
                let client = self.whatsapp();
                let message = client.message(source, id);
                let name = message
                    .as_ref()
                    .and_then(|message| message.sender_label())
                    .unwrap_or_else(|| message.as_ref().map(|message| client.display_name(&message.message().sender)).unwrap_or_default());
                let group = client.chat(source).map(|chat| chat.name()).unwrap_or_default();
                let text = message
                    .map(|message| summary::one_line(&summary::message_text(&message.message())))
                    .unwrap_or_default();
                self.set_context_colour("accent");
                imp.context_icon.set_visible(true);
                imp.context_icon.set_icon_name(Some("mail-reply-sender-symbolic"));
                imp.context_title.set_label(&gettext("Replying privately to {} in {}").replacen("{}", &name, 1).replacen("{}", &group, 1));
                imp.context_text.set_label(&text);
                imp.context_revealer.set_reveal_child(true);
                return;
            }
            Context::Reply(id) => {
                let message = self.message(id);
                let name = match &message {
                    Some(message) if message.message().from_me => gettext("You"),
                    Some(message) => message
                        .sender_label()
                        .or_else(|| self.chat_object().map(|chat| chat.name()))
                        .unwrap_or_default(),
                    None => String::new(),
                };
                let colour = match &message {
                    Some(message) if !message.message().from_me => {
                        format!("sender-color-{}", (whatsapp::util::hue(&message.message().sender) as u32) % 7)
                    }
                    _ => "accent".to_owned(),
                };
                self.set_context_colour(&colour);
                imp.context_icon.set_visible(false);
                (id, "mail-reply-sender-symbolic", name)
            }
            Context::Edit(id) => {
                self.set_context_colour("accent");
                imp.context_icon.set_visible(true);
                (id, "document-edit-symbolic", gettext("Edit Message"))
            }
        };
        let text = self
            .message(id)
            .map(|message| summary::one_line(&summary::message_text(&message.message())))
            .unwrap_or_default();
        imp.context_icon.set_icon_name(Some(icon));
        imp.context_title.set_label(&title);
        imp.context_text.set_label(&text);
        imp.context_revealer.set_reveal_child(true);
    }

    fn set_context_colour(&self, colour: &str) {
        let imp = self.imp();
        for widget in [imp.context_bar.upcast_ref::<gtk::Widget>(), imp.context_title.upcast_ref()] {
            for class in widget.css_classes() {
                if class.starts_with("sender-color-") || class == "accent" {
                    widget.remove_css_class(&class);
                }
            }
            widget.add_css_class(colour);
        }
    }

    fn start_edit(&self, id: &str) {
        let Some(message) = self.message(id) else {
            return;
        };
        let text = match &message.message().content {
            Content::Text { text, .. } => text.clone(),
            _ => return,
        };
        self.set_context(Some(Context::Edit(id.to_owned())));
        self.set_text(&text);
        let buffer = self.imp().text_view.buffer();
        buffer.place_cursor(&buffer.end_iter());
        self.imp().text_view.grab_focus();
    }

    fn last_editable(&self) -> Option<String> {
        let model = self.imp().model.borrow().clone()?;
        let now = whatsapp::util::now();
        (0..model.n_items()).rev().find_map(|index| {
            let object = model.item(index).and_downcast::<MessageObject>()?;
            let message = object.message();
            (message.from_me && matches!(message.content, Content::Text { .. }) && now - message.timestamp < 15 * 60)
                .then(|| message.id.clone())
        })
    }

    fn load_draft(&self, chat: &ChatObject) {
        self.set_text(&chat.draft());
    }

    pub fn save_draft(&self) {
        let Some(chat) = self.chat() else {
            return;
        };
        if matches!(*self.imp().context.borrow(), Some(Context::Edit(_))) {
            return;
        }
        self.whatsapp().save_draft(&chat, self.text());
    }

    fn queue_link_preview(&self) {
        let imp = self.imp();
        if let Some(timer) = imp.preview_timer.take() {
            timer.remove();
        }
        let timer = glib::timeout_add_local_once(
            std::time::Duration::from_millis(700),
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move || {
                    page.imp().preview_timer.take();
                    let link = whatsapp::markup::links(&page.text()).into_iter().next();
                    let imp = page.imp();
                    match link {
                        Some(url) if !imp.previews_dismissed.borrow().contains(&url) => {
                            if imp.link_preview.borrow().as_ref().is_some_and(|(shown, _)| *shown == url) {
                                return;
                            }
                            imp.preview_wanted.replace(Some(url.clone()));
                            match page.whatsapp().link_preview(&url) {
                                Some(preview) => page.show_link_preview(url, preview),
                                None => page.whatsapp().fetch_link_preview(&url),
                            }
                        }
                        _ => {
                            imp.preview_wanted.replace(None);
                            imp.link_preview.replace(None);
                            imp.link_preview_bar.set_reveal_child(false);
                        }
                    }
                }
            ),
        );
        imp.preview_timer.replace(Some(timer));
    }

    fn show_link_preview(&self, url: String, preview: whatsapp::model::ComposedPreview) {
        let imp = self.imp();
        imp.link_preview_title.set_label(preview.preview.title.as_deref().unwrap_or(&url));
        imp.link_preview_text.set_label(preview.preview.description.as_deref().unwrap_or(&url));
        let thumbnail = preview.thumbnail.as_deref().and_then(crate::components::images::thumbnail);
        imp.link_preview_picture.set_visible(thumbnail.is_some());
        imp.link_preview_picture.set_paintable(thumbnail.as_ref());
        imp.link_preview.replace(Some((url, preview)));
        imp.link_preview_bar.set_reveal_child(true);
    }

    fn mention_query(&self) -> Option<(gtk::TextIter, String)> {
        let buffer = self.imp().text_view.buffer();
        let cursor = buffer.iter_at_mark(&buffer.get_insert());
        let mut start = cursor;
        loop {
            if !start.backward_char() {
                return None;
            }
            let c = start.char();
            if c == '@' {
                let before = { let mut b = start; if b.backward_char() { Some(b.char()) } else { None } };
                if before.is_some_and(|c| !c.is_whitespace()) {
                    return None;
                }
                let query = buffer.text(&start, &cursor, false).trim_start_matches('@').to_string();
                return Some((start, query));
            }
            if c.is_whitespace() {
                return None;
            }
        }
    }

    fn update_mentions(&self) {
        let imp = self.imp();
        let hide = || {
            if let Some(popover) = imp.mention_popover.borrow().as_ref() {
                popover.popdown();
            }
        };
        let Some(chat) = self.chat_object().filter(ChatObject::is_group) else {
            return hide();
        };
        let Some((_, query)) = self.mention_query() else {
            return hide();
        };
        let client = self.whatsapp();
        let query = query.to_lowercase();
        let members: Vec<(String, String)> = chat
            .chat()
            .participants
            .iter()
            .map(|id| (id.clone(), client.display_name(id)))
            .filter(|(_, name)| query.is_empty() || name.to_lowercase().contains(&query))
            .take(8)
            .collect();
        if members.is_empty() {
            return hide();
        }
        // Copy the popover out first so the RefCell is no longer borrowed when
        // the closure below stores a new one (storing while borrowed panics).
        let existing = imp.mention_popover.borrow().clone();
        let popover = existing.unwrap_or_else(|| {
            let popover = gtk::Popover::new();
            popover.set_parent(&*imp.text_view);
            popover.set_autohide(false);
            popover.set_has_arrow(false);
            popover.set_position(gtk::PositionType::Top);
            popover.add_css_class("menu");
            imp.mention_popover.replace(Some(popover.clone()));
            popover
        });
        let list = gtk::ListBox::new();
        list.add_css_class("navigation-sidebar");
        for (id, name) in members {
            let row = adw::ActionRow::new();
            row.set_title(&glib::markup_escape_text(&name));
            let avatar = adw::Avatar::new(24, Some(&name), true);
            crate::components::set_avatar_image(&avatar, client.avatar(&id).as_deref());
            row.add_prefix(&avatar);
            row.set_activatable(true);
            row.connect_activated(glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_| page.insert_mention(&id, &name)
            ));
            list.append(&row);
        }
        popover.set_child(Some(&list));
        let buffer = imp.text_view.buffer();
        let (strong, _) = imp.text_view.cursor_locations(Some(&buffer.iter_at_mark(&buffer.get_insert())));
        let (x, y) = imp.text_view.buffer_to_window_coords(gtk::TextWindowType::Widget, strong.x(), strong.y());
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, strong.height())));
        popover.popup();
    }

    fn insert_mention(&self, id: &str, name: &str) {
        let imp = self.imp();
        if let Some((start, _)) = self.mention_query() {
            let buffer = imp.text_view.buffer();
            let mut start = start;
            let mut cursor = buffer.iter_at_mark(&buffer.get_insert());
            buffer.delete(&mut start, &mut cursor);
            buffer.insert(&mut start, &format!("@{name} "));
            imp.mentions.borrow_mut().push((name.to_owned(), id.to_owned()));
        }
        if let Some(popover) = imp.mention_popover.borrow().as_ref() {
            popover.popdown();
        }
        imp.text_view.grab_focus();
    }

    fn resolve_mentions(&self, mut text: String) -> (String, Vec<String>) {
        let mut ids = Vec::new();
        for (name, id) in self.imp().mentions.take() {
            let written = format!("@{name}");
            if let Some(at) = text.find(&written) {
                let user = id.split(['@', ':']).next().unwrap_or_default();
                text.replace_range(at..at + written.len(), &format!("@{user}"));
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        (text, ids)
    }

    fn start_recording(&self) {
        let imp = self.imp();
        let voice = self.whatsapp().voice();
        voice.start_recording();
        imp.composer_stack.set_visible_child_name("recording");
        imp.recording_time_label.set_label("0:00");
        let handler: std::rc::Rc<RefCell<Option<glib::SignalHandlerId>>> = Default::default();
        let id = voice.connect_closure(
            "changed",
            false,
            glib::closure_local!(
                #[weak(rename_to = page)]
                self,
                #[strong]
                handler,
                move |voice: crate::integrations::Voice| {
                    let Some((_, elapsed, failure)) = voice.recording() else {
                        if let Some(id) = handler.borrow_mut().take() {
                            voice.disconnect(id);
                        }
                        return;
                    };
                    if let Some(failure) = failure {
                        voice.cancel_recording();
                        page.imp().composer_stack.set_visible_child_name("text");
                        page.toast(&format!("{}: {failure}", gettext("Could not record")));
                        return;
                    }
                    page.imp().recording_time_label.set_label(&summary::duration(elapsed.as_secs() as u32));
                    page.imp().recording_levels.queue_draw();
                }
            ),
        );
        handler.replace(Some(id));
    }

    fn draw_levels(&self, area: &gtk::DrawingArea, cairo: &gtk::cairo::Context, width: i32, height: i32) {
        let Some((levels, _, _)) = self.whatsapp().voice().recording() else {
            return;
        };
        let bar = 3.0;
        let gap = 2.0;
        let fits = (f64::from(width) / (bar + gap)) as usize;
        let shown = &levels[levels.len().saturating_sub(fits)..];
        let color = adw::StyleManager::default().accent_color_rgba();
        cairo.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            1.0,
        );
        let _ = area;
        for (index, level) in shown.iter().enumerate() {
            let h = (f64::from(*level).clamp(0.0, 1.0) * f64::from(height) * 2.5).clamp(3.0, f64::from(height));
            let x = f64::from(width) - (shown.len() - index) as f64 * (bar + gap);
            cairo.rectangle(x, (f64::from(height) - h) / 2.0, bar, h);
        }
        let _ = cairo.fill();
    }

    fn send_recording(&self) {
        let Some(chat) = self.chat() else {
            return;
        };
        let voice = self.whatsapp().voice();
        let result = voice.finish_recording();
        self.imp().composer_stack.set_visible_child_name("text");
        let samples = match result {
            Some(Ok(samples)) if samples.len() > 48_000 / 2 => samples,
            Some(Ok(_)) => {
                self.toast(&gettext("Hold on a little longer to record a voice message"));
                return;
            }
            Some(Err(error)) => {
                self.toast(&format!("{}: {error}", gettext("Could not record")));
                return;
            }
            None => return,
        };
        let quoting = match self.imp().context.take() {
            Some(Context::Reply(id)) => Some(id),
            other => {
                self.imp().context.replace(other);
                None
            }
        };
        self.set_context(None);
        let client = self.whatsapp();
        let send = |client: &WhatsApp, chat: &str, samples: Vec<f32>, quoting: Option<String>| {
            client.send_voice(chat, samples, quoting);
        };
        if !client.extras().settings().confirm_before_send_voice {
            send(&client, &chat, samples, quoting);
            self.scroll_to_bottom();
            return;
        }
        let dialog = adw::AlertDialog::new(
            Some(&gettext("Send Voice Message?")),
            Some(&summary::duration((samples.len() / 48_000) as u32)),
        );
        dialog.add_responses(&[("cancel", &gettext("_Discard")), ("send", &gettext("_Send"))]);
        dialog.set_response_appearance("send", adw::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        dialog.connect_response(Some("send"), move |_, _| send(&client, &chat, samples.clone(), quoting.clone()));
        dialog.present(Some(self));
    }

    fn send_pick(&self, pick: crate::components::picker::Pick) {
        use crate::components::picker::Pick;
        let Some(chat) = self.chat() else {
            return;
        };
        let quoting = match self.imp().context.take() {
            Some(Context::Reply(id)) => Some(id),
            other => {
                self.imp().context.replace(other);
                None
            }
        };
        self.set_context(None);
        let client = self.whatsapp();
        let send = move |client: &WhatsApp| match &pick {
            Pick::Sticker(path) => client.send_sticker(&chat, path.clone(), quoting.clone()),
            Pick::Gif(gif) => client.send_gif(&chat, gif.clone(), quoting.clone()),
        };
        if !client.extras().settings().confirm_before_send_sticker {
            send(&client);
            self.scroll_to_bottom();
            return;
        }
        let dialog = adw::AlertDialog::new(Some(&gettext("Send Sticker?")), None);
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("send", &gettext("_Send"))]);
        dialog.set_response_appearance("send", adw::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        dialog.connect_response(Some("send"), move |_, _| send(&client));
        dialog.present(Some(self));
    }

    fn new_poll(&self) {
        let Some(chat) = self.chat() else {
            return;
        };
        let dialog = adw::AlertDialog::new(Some(&gettext("New Poll")), None);
        let box_ = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        let question = adw::EntryRow::new();
        question.set_title(&gettext("Question"));
        list.append(&question);
        box_.append(&list);
        let options = gtk::ListBox::new();
        options.add_css_class("boxed-list");
        options.set_selection_mode(gtk::SelectionMode::None);
        let rows: std::rc::Rc<RefCell<Vec<adw::EntryRow>>> = Default::default();
        let add_option = std::rc::Rc::new(glib::clone!(
            #[weak]
            options,
            #[strong]
            rows,
            move || {
                if rows.borrow().len() >= 12 {
                    return;
                }
                let row = adw::EntryRow::new();
                row.set_title(&gettext("Option {}").replace("{}", &(rows.borrow().len() + 1).to_string()));
                options.append(&row);
                rows.borrow_mut().push(row);
            }
        ));
        add_option();
        add_option();
        box_.append(&options);
        let more = gtk::Button::with_mnemonic(&gettext("_Add Option"));
        more.add_css_class("flat");
        more.set_halign(gtk::Align::Start);
        let adder = add_option.clone();
        more.connect_clicked(move |_| adder());
        box_.append(&more);
        let multiple_list = gtk::ListBox::new();
        multiple_list.add_css_class("boxed-list");
        multiple_list.set_selection_mode(gtk::SelectionMode::None);
        let multiple = adw::SwitchRow::new();
        multiple.set_title(&gettext("Allow Multiple Answers"));
        multiple_list.append(&multiple);
        let quiz = adw::SwitchRow::new();
        quiz.set_title(&gettext("Make This a Quiz"));
        quiz.set_subtitle(&gettext("Mark one answer as correct and reveal it after voting"));
        multiple_list.append(&quiz);
        let correct = adw::ComboRow::new();
        correct.set_title(&gettext("Correct Answer"));
        correct.set_visible(false);
        multiple_list.append(&correct);
        let refresh_correct = std::rc::Rc::new(glib::clone!(
            #[weak]
            correct,
            #[strong]
            rows,
            move || {
                let labels: Vec<String> = rows
                    .borrow()
                    .iter()
                    .map(|row| row.text().trim().to_owned())
                    .filter(|text| !text.is_empty())
                    .collect();
                let selected = correct.selected().min(labels.len().saturating_sub(1) as u32);
                correct.set_model(Some(&gtk::StringList::new(&labels.iter().map(String::as_str).collect::<Vec<_>>())));
                correct.set_selected(selected);
            }
        ));
        quiz.connect_active_notify(glib::clone!(
            #[weak]
            multiple,
            #[weak]
            correct,
            #[strong]
            refresh_correct,
            move |quiz| {
                let on = quiz.is_active();
                multiple.set_sensitive(!on);
                correct.set_visible(on);
                if on {
                    refresh_correct();
                }
            }
        ));
        box_.append(&multiple_list);
        dialog.set_extra_child(Some(&box_));
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("send", &gettext("_Send"))]);
        dialog.set_response_appearance("send", adw::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        dialog.connect_response(
            Some("send"),
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_, _| {
                    let options: Vec<String> = rows
                        .borrow()
                        .iter()
                        .map(|row| row.text().to_string())
                        .filter(|text| !text.trim().is_empty())
                        .collect();
                    let quiz_on = quiz.is_active();
                    let chosen = quiz_on.then_some(correct.selected() as usize);
                    let draft = whatsapp::model::PollDraft {
                        question: question.text().to_string(),
                        options,
                        multiple: multiple.is_active() && !quiz_on,
                        quiz: quiz_on,
                        correct: chosen,
                    };
                    match draft.validated() {
                        Ok(draft) => page.whatsapp().send(Command::CreatePoll { chat: chat.clone(), draft }),
                        Err(error) => page.toast(&gettext(error)),
                    }
                }
            ),
        );
        dialog.present(Some(self));
    }

    fn send_location(&self) {
        let Some(chat) = self.chat() else {
            return;
        };
        let dialog = adw::AlertDialog::new(
            Some(&gettext("Send Location")),
            Some(&gettext("Paste coordinates or a link to a place on a map")),
        );
        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        let entry = adw::EntryRow::new();
        entry.set_title(&gettext("Place"));
        list.append(&entry);
        dialog.set_extra_child(Some(&list));
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("send", &gettext("_Send"))]);
        dialog.set_response_appearance("send", adw::ResponseAppearance::Suggested);
        dialog.set_response_enabled("send", false);
        dialog.set_close_response("cancel");
        entry.connect_changed(glib::clone!(
            #[weak]
            dialog,
            move |entry| {
                let spot = whatsapp::geo::spot(&entry.text());
                dialog.set_response_enabled("send", spot.is_some());
                entry.set_title(&match spot {
                    Some(spot) => spot.text(),
                    None if whatsapp::geo::is_short_link(&entry.text()) => gettext("Paste the full link, not a short one"),
                    None => gettext("Place"),
                });
            }
        ));
        dialog.connect_response(
            Some("send"),
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_, _| {
                    if let Some(spot) = whatsapp::geo::spot(&entry.text()) {
                        page.whatsapp().send(Command::SendLocation {
                            chat: chat.clone(),
                            latitude: spot.latitude,
                            longitude: spot.longitude,
                            quoting: None,
                        });
                    }
                }
            ),
        );
        dialog.present(Some(self));
    }

    fn attach_media(&self) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("Photos and Videos")));
        filter.add_mime_type("image/*");
        filter.add_mime_type("video/*");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::new();
        dialog.set_title(&gettext("Photos and Videos"));
        dialog.set_filters(Some(&filters));
        dialog.open_multiple(
            self.root().and_downcast_ref::<gtk::Window>(),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |result| {
                    if let Ok(files) = result {
                        let paths: Vec<PathBuf> = files.iter::<gio::File>().flatten().filter_map(|file| file.path()).collect();
                        page.send_files(paths);
                    }
                }
            ),
        );
    }

    fn record_video_note(&self) {
        let Some(chat) = self.chat() else {
            return;
        };
        crate::components::video_note_recorder::record(
            self,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |path| {
                    let quoting = match page.imp().context.take() {
                        Some(Context::Reply(id)) => Some(id),
                        other => {
                            page.imp().context.replace(other);
                            None
                        }
                    };
                    page.set_context(None);
                    page.whatsapp().send_video_note(&chat, path, quoting);
                    page.scroll_to_bottom();
                }
            ),
        );
    }

    fn attach(&self) {
        if self.chat().is_none() {
            return;
        }
        let dialog = gtk::FileDialog::new();
        dialog.set_title(&gettext("Attach Files"));
        dialog.set_modal(true);
        let window = self.root().and_downcast::<gtk::Window>();
        dialog.open_multiple(
            window.as_ref(),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |result| {
                    let Ok(files) = result else {
                        return;
                    };
                    let paths: Vec<PathBuf> = files
                        .iter::<gio::File>()
                        .flatten()
                        .filter_map(|file| file.path())
                        .collect();
                    page.send_files(paths);
                }
            ),
        );
    }

    fn send_files(&self, paths: Vec<PathBuf>) {
        let Some(chat) = self.chat() else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        let editing = matches!(*self.imp().context.borrow(), Some(Context::Edit(_)));
        let caption = if editing { String::new() } else { self.text().trim().to_owned() };
        let send = std::rc::Rc::new(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |paths: Vec<PathBuf>, caption: Option<String>, view_once: bool| {
                let quoting = match page.imp().context.take() {
                    Some(Context::Reply(id)) => Some(id),
                    other => {
                        page.imp().context.replace(other);
                        None
                    }
                };
                if caption.is_some() {
                    page.set_text("");
                }
                page.set_context(None);
                page.whatsapp().send_files_with(&chat, paths, caption, quoting, view_once);
                page.scroll_to_bottom();
            }
        ));
        crate::components::attachments::review(self, paths, caption, send);
    }

    fn paste_image(&self) -> bool {
        let clipboard = self.clipboard();
        if !clipboard.formats().contains_type(gdk::Texture::static_type()) {
            return false;
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = page)]
            self,
            async move {
                let Ok(Some(texture)) = page.clipboard().read_texture_future().await else {
                    return;
                };
                let dir = glib::user_cache_dir().join("conversations").join("pasted");
                let _ = std::fs::create_dir_all(&dir);
                let path = dir.join(format!("Pasted picture {}.png", whatsapp::util::now()));
                match texture.save_to_png(&path) {
                    Ok(()) => page.send_files(vec![path]),
                    Err(error) => page.toast(&format!("{}: {error}", gettext("Could not paste the picture"))),
                }
            }
        ));
        true
    }

    fn save_attachment(&self, message: &MessageObject) {
        let Some(source) = message.media_path() else {
            return;
        };
        let name = match &message.message().content {
            Content::Document { file_name, .. } => file_name.clone(),
            _ => source
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        let dialog = gtk::FileDialog::new();
        dialog.set_initial_name(Some(&name));
        let window = self.root().and_downcast::<gtk::Window>();
        dialog.save(
            window.as_ref(),
            gio::Cancellable::NONE,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |result| {
                    let Ok(target) = result else {
                        return;
                    };
                    let source = gio::File::for_path(&source);
                    glib::spawn_future_local(async move {
                        let copied = source
                            .copy_future(&target, gio::FileCopyFlags::OVERWRITE, glib::Priority::DEFAULT)
                            .0
                            .await;
                        match copied {
                            Ok(()) => page.toast(&gettext("Saved")),
                            Err(error) => page.toast(&format!("{}: {error}", gettext("Could not save the file"))),
                        }
                    });
                }
            ),
        );
    }

    fn confirm_delete(&self, id: String) {
        let dialog = adw::AlertDialog::new(
            Some(&gettext("Delete for Everyone?")),
            Some(&gettext("The message will be replaced with “This message was deleted” for everyone in the chat.")),
        );
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("delete", &gettext("_Delete"))]);
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            Some("delete"),
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_, _| {
                    if let Some(chat) = page.chat() {
                        page.whatsapp().delete_for_everyone(&chat, &id);
                    }
                }
            ),
        );
        dialog.present(Some(self));
    }
}
