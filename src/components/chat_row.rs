use std::cell::RefCell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::glib;

use crate::application::ConversationsApplication;
use crate::integrations::{ChatObject, summary};

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/components/chat_row.ui")]
    pub struct ChatRow {
        #[template_child]
        pub avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub title_label: TemplateChild<gtk::Inscription>,
        #[template_child]
        pub time_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub status_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub preview_label: TemplateChild<gtk::Inscription>,
        #[template_child]
        pub muted_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub pinned_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub unread_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub online_icon: TemplateChild<gtk::Image>,
        pub chat: RefCell<Option<(ChatObject, glib::SignalHandlerId)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ChatRow {
        const NAME: &'static str = "ConversationsChatRow";
        type Type = super::ChatRow;
        type ParentType = gtk::Grid;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ChatRow {}
    impl WidgetImpl for ChatRow {}
    impl GridImpl for ChatRow {}
}

glib::wrapper! {
    pub struct ChatRow(ObjectSubclass<imp::ChatRow>)
        @extends gtk::Widget, gtk::Grid,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Default for ChatRow {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl ChatRow {
    pub fn bind(&self, chat: &ChatObject) {
        self.unbind();
        let handler = chat.connect_revision_notify(glib::clone!(
            #[weak(rename_to = row)]
            self,
            move |chat| row.update(chat)
        ));
        self.imp().chat.replace(Some((chat.clone(), handler)));
        self.update(chat);
    }

    pub fn unbind(&self) {
        if let Some((chat, handler)) = self.imp().chat.take() {
            chat.disconnect(handler);
        }
    }

    fn update(&self, object: &ChatObject) {
        let imp = self.imp();
        let name = object.name();
        imp.avatar.set_text(Some(&name));
        let client = ConversationsApplication::instance().whatsapp();
        let id = object.id();
        let avatar = object.avatar().or_else(|| client.avatar(&id));
        imp.online_icon.set_visible(!object.is_group() && client.is_online(&id));
        let locally_pinned = client.extras().settings().is_locally_pinned(&id);
        super::set_avatar_image(&imp.avatar, avatar.as_deref());
        imp.title_label.set_text(Some(&name));

        let chat = object.chat();
        imp.time_label.set_label(&summary::chat_time(chat.last_activity));
        let typing = object.typing();
        imp.preview_label
            .set_text(Some(&summary::chat_preview(&chat, typing.as_deref(), &object.draft())));
        imp.preview_label.set_css_classes(if typing.is_some() { &["accent"] } else { &["dimmed"] });
        let delivery = chat
            .last
            .as_ref()
            .map(|last| summary::shown_delivery(last.status, !object.is_group(), client.receipts_off()));
        let status = chat
            .last
            .as_ref()
            .filter(|last| last.from_me && typing.is_none() && object.draft().trim().is_empty())
            .and_then(|_| delivery.and_then(summary::delivery_icon));
        let read = matches!(delivery, Some(whatsapp::model::Delivery::Read | whatsapp::model::Delivery::Played));
        if read {
            imp.status_icon.add_css_class("accent");
        } else {
            imp.status_icon.remove_css_class("accent");
        }
        imp.status_icon.set_visible(status.is_some());
        if let Some(icon) = status {
            imp.status_icon.set_icon_name(Some(icon));
        }
        imp.pinned_icon.set_visible(chat.pinned || locally_pinned);
        let muted = chat.muted(whatsapp::util::now());
        imp.muted_icon.set_visible(muted);

        let unread = chat.unread;
        imp.unread_label.set_visible(unread > 0 || chat.marked_unread);
        imp.unread_label.set_label(&if unread > 0 { unread.to_string() } else { String::new() });
        set_class(&*imp.unread_label, "needs-attention", !muted);
        set_class(&*imp.unread_label, "long", unread >= 10);
        imp.unread_label.update_property(&[gtk::accessible::Property::Label(&gettext("Unread"))]);
    }

    pub fn show_message_hit(&self, object: &crate::integrations::MessageObject, query: &str) {
        let imp = self.imp();
        let client = ConversationsApplication::instance().whatsapp();
        let message = object.message();
        let name = client
            .chat(&message.chat)
            .map(|chat| chat.name())
            .unwrap_or_else(|| client.display_name(&message.chat));
        imp.avatar.set_text(Some(&name));
        super::set_avatar_image(&imp.avatar, client.avatar(&message.chat).as_deref());
        imp.title_label.set_text(Some(&name));
        imp.title_label.set_css_classes(&[]);
        imp.time_label.set_label(&summary::chat_time(message.timestamp));
        let text = message
            .text_matching(query.trim())
            .unwrap_or_else(|| summary::message_text(&message));
        let text = if text.trim().is_empty() {
            message.summary_in(whatsapp::i18n::Locale::default())
        } else {
            summary::one_line(&text)
        };
        let text = match object.sender_label() {
            Some(sender) => format!("{sender}: {text}"),
            None => text,
        };
        imp.preview_label.set_text(Some(&text));
        imp.preview_label.set_css_classes(&["dimmed"]);
        for hidden in [&*imp.status_icon, &*imp.muted_icon, &*imp.pinned_icon, &*imp.online_icon] {
            hidden.set_visible(false);
        }
        imp.unread_label.set_visible(false);
    }
}

fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}
