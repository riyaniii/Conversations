use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};
use whatsapp::i18n::Locale;
use whatsapp::markup::Mention;
use whatsapp::model::{Content, Message};

use super::images;
use crate::application::ConversationsApplication;
use crate::integrations::{MessageObject, media, summary};

fn quick_reactions() -> Vec<String> {
    use unicode_segmentation::UnicodeSegmentation;
    let chosen = ConversationsApplication::instance().settings().string("quick-reactions");
    let picked: Vec<String> = chosen.graphemes(true).filter(|g| !g.trim().is_empty()).take(8).map(str::to_owned).collect();
    if picked.is_empty() {
        ["👍", "❤️", "😂", "😮", "😢", "🙏"].map(str::to_owned).to_vec()
    } else {
        picked
    }
}
const EDIT_WINDOW: i64 = 15 * 60;

thread_local! {
    static EXPANDED: RefCell<std::collections::HashSet<String>> = RefCell::default();
}

const BUBBLE_SPACING: i32 = 4;
const BUBBLE_PADDING_X: i32 = 8;
const BUBBLE_PADDING_Y: i32 = 4;
const FOOTER_GAP: i32 = 8;
const FOOTER_ROOM: char = '\u{FFFC}';
const RUN_GAP: i32 = 9;
const BUBBLE_GUTTER: i32 = 38;
const UNCLAMPED: i32 = 100_000;

fn italic() -> gtk::pango::AttrList {
    let list = gtk::pango::AttrList::new();
    list.insert(gtk::pango::AttrInt::new_style(gtk::pango::Style::Italic));
    list
}

const ACTION_GAP: i32 = 4;

fn action_separator() -> gtk::Separator {
    let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
    separator.set_margin_top(ACTION_GAP);
    separator.set_margin_bottom(ACTION_GAP);
    separator
}

fn centre(widget: &impl IsA<gtk::Widget>) {
    widget.set_halign(gtk::Align::Center);
    widget.set_valign(gtk::Align::Center);
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/components/message_row.ui")]
    pub struct MessageRow {
        #[template_child]
        pub content: TemplateChild<gtk::Box>,
        #[template_child]
        pub notice_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub bubble: TemplateChild<gtk::Box>,
        #[template_child]
        pub sender_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub forwarded_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub quote_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub quote_sender: TemplateChild<gtk::Label>,
        #[template_child]
        pub quote_text: TemplateChild<gtk::Label>,
        #[template_child]
        pub quote_bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub quote_picture: TemplateChild<gtk::Picture>,
        #[template_child]
        pub media_overlay: TemplateChild<gtk::Overlay>,
        #[template_child]
        pub picture: TemplateChild<gtk::Picture>,
        #[template_child]
        pub media_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub media_spinner: TemplateChild<adw::Spinner>,
        #[template_child]
        pub media_indicators: TemplateChild<gtk::Box>,
        #[template_child]
        pub media_time_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub media_status_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub footer: TemplateChild<gtk::Box>,
        #[template_child]
        pub file_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub file_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub file_name: TemplateChild<gtk::Label>,
        #[template_child]
        pub file_details: TemplateChild<gtk::Label>,
        #[template_child]
        pub file_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub audio_controls: TemplateChild<gtk::MediaControls>,
        #[template_child]
        pub voice_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub voice_play_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub waveform: TemplateChild<gtk::DrawingArea>,
        #[template_child]
        pub voice_time_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub voice_speed_button: TemplateChild<gtk::Button>,
        pub voice_handler: RefCell<Option<glib::SignalHandlerId>>,
        pub album_handlers: RefCell<Vec<(MessageObject, glib::SignalHandlerId)>>,
        pub bars: RefCell<(Vec<u8>, f32)>,
        #[template_child]
        pub poll_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub buttons_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub read_more_button: TemplateChild<gtk::Label>,
        #[template_child]
        pub forwarded_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub forwarded_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub album_grid: TemplateChild<gtk::Grid>,
        #[template_child]
        pub media_clamp: TemplateChild<adw::Clamp>,
        #[template_child]
        pub document_preview: TemplateChild<gtk::Picture>,
        #[template_child]
        pub body_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub star_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub deleted_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub view_once_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub edited_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub kept_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub time_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub status_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub reactions_box: TemplateChild<gtk::FlowBox>,
        #[template_child]
        pub link_card: TemplateChild<gtk::Box>,
        pub link_url: RefCell<String>,
        pub frame: gtk::Overlay,
        pub bubble_clamp: adw::Clamp,
        pub footer_room: gtk::Box,
        #[template_child]
        pub media_duration: TemplateChild<gtk::Label>,
        #[template_child]
        pub link_picture: TemplateChild<gtk::Picture>,
        #[template_child]
        pub link_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub link_description: TemplateChild<gtk::Label>,
        #[template_child]
        pub link_site: TemplateChild<gtk::Label>,
        pub message: RefCell<Option<(MessageObject, glib::SignalHandlerId)>>,
        pub revealed: Cell<bool>,
        pub spoiler_revealer: RefCell<Option<gtk::Button>>,
        pub shown: RefCell<Option<std::path::PathBuf>>,
        pub menu: RefCell<Option<gtk::PopoverMenu>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MessageRow {
        const NAME: &'static str = "ConversationsMessageRow";
        type Type = super::MessageRow;
        type ParentType = gtk::Box;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl MessageRow {
        #[template_callback]
        fn on_read_more_activated(&self, _uri: &str) -> bool {
            let obj = self.obj();
            if let Some(object) = obj.object() {
                EXPANDED.with(|expanded| expanded.borrow_mut().insert(object.id()));
                obj.update(&object);
            }
            true
        }

        #[template_callback]
        fn on_media_clicked(&self) {
            let obj = self.obj();
            let missing = obj.object().map(|object| {
                let message = object.message();
                let file = media(&message).map(|media| media.path.clone().filter(|path| path.is_file()));
                (message.chat.clone(), message.id.clone(), matches!(file, Some(None)))
            });
            match missing {
                Some((chat, id, true)) => {
                    ConversationsApplication::instance().whatsapp().retry_download(&chat, &id);
                }
                _ => obj.open_media(),
            }
        }

        #[template_callback]
        fn on_voice_play_clicked(&self) {
            self.obj().toggle_voice(None);
        }

        #[template_callback]
        fn on_voice_speed_clicked(&self) {
            let client = ConversationsApplication::instance().whatsapp();
            let all = client.extras().settings().cycle_all_voice_speeds;
            let speed = client.voice().next_speed(all);
            if let Some(object) = self.obj().object() {
                let chat = object.message().chat.clone();
                client.send(whatsapp::backend::Command::SetChatVoiceSpeed { chat, speed: Some(speed) });
            }
        }
    }

    impl ObjectImpl for MessageRow {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();

            self.content.remove(&*self.bubble);
            self.content.insert_child_after(&self.frame, Some(&*self.notice_label));
            self.bubble_clamp.set_maximum_size(super::UNCLAMPED);
            self.bubble_clamp.set_tightening_threshold(super::UNCLAMPED);
            self.bubble.set_overflow(gtk::Overflow::Hidden);
            self.bubble_clamp.set_child(Some(&*self.bubble));
            self.frame.set_child(Some(&self.bubble_clamp));
            self.bubble.bind_property("visible", &self.frame, "visible").sync_create().build();
            self.bubble.remove(&*self.footer);
            self.bubble.append(&self.footer_room);
            self.frame.add_overlay(&*self.footer);
            self.footer.set_halign(gtk::Align::End);
            self.footer.set_valign(gtk::Align::End);
            self.footer.set_margin_end(super::BUBBLE_PADDING_X);
            self.footer.set_margin_bottom(super::BUBBLE_PADDING_Y);

            let open_link = gtk::GestureClick::new();
            open_link.connect_released(glib::clone!(
                #[weak]
                obj,
                move |gesture, _, _, _| {
                    let url = obj.imp().link_url.borrow().clone();
                    if url.is_empty() {
                        return;
                    }
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    let url = if url.contains("://") { url } else { format!("https://{url}") };
                    gtk::UriLauncher::new(&url).launch(obj.root().and_downcast_ref::<gtk::Window>(), gtk::gio::Cancellable::NONE, |_| {});
                }
            ));
            self.link_card.add_controller(open_link);
            self.link_card.set_cursor_from_name(Some("pointer"));

            let click = gtk::GestureClick::new();
            click.set_button(gdk::BUTTON_SECONDARY);
            click.connect_pressed(glib::clone!(
                #[weak]
                obj,
                move |gesture, _, x, y| {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    obj.show_menu(x, y);
                }
            ));
            self.bubble.add_controller(click);

            let press = gtk::GestureLongPress::new();
            press.set_touch_only(true);
            press.connect_pressed(glib::clone!(
                #[weak]
                obj,
                move |gesture, x, y| {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    obj.show_menu(x, y);
                }
            ));
            self.bubble.add_controller(press);

            let picture_click = gtk::GestureClick::new();
            picture_click.connect_released(glib::clone!(
                #[weak]
                obj,
                move |_, presses, _, _| {
                    if presses > 1 {
                        return;
                    }
                    let imp = obj.imp();
                    if imp.picture.has_css_class("masked") {
                        imp.revealed.set(true);
                        imp.picture.remove_css_class("masked");
                    } else {
                        obj.open_media();
                    }
                }
            ));
            self.picture.add_controller(picture_click);

            self.waveform.set_draw_func(glib::clone!(
                #[weak]
                obj,
                move |area, cairo, width, height| obj.draw_waveform(area, cairo, width, height)
            ));
            let seek = gtk::GestureClick::new();
            seek.connect_released(glib::clone!(
                #[weak]
                obj,
                move |_, _, x, _| {
                    let width = f64::from(obj.imp().waveform.width().max(1));
                    obj.toggle_voice(Some((x / width).clamp(0.0, 1.0) as f32));
                }
            ));
            self.waveform.add_controller(seek);

            let quote_click = gtk::GestureClick::new();
            quote_click.connect_released(glib::clone!(
                #[weak]
                obj,
                move |_, _, _, _| {
                    let quoted = obj.object().and_then(|object| object.message().quoted.as_ref().map(|q| q.id.clone()));
                    if let Some(id) = quoted {
                        let _ = obj.activate_action("conversation.jump-to", Some(&id.to_variant()));
                    }
                }
            ));
            self.quote_box.add_controller(quote_click);

            self.body_label.connect_activate_link(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, uri| {
                    if uri.starts_with("https://chat.whatsapp.com/") {
                        crate::pages::new_chat::join_by_link(&obj, Some(uri));
                        return glib::Propagation::Stop;
                    }
                    if let Some(rest) = uri.strip_prefix("https://call.whatsapp.com/") {
                        let (kind, token) = rest.split_once('/').unwrap_or(("voice", rest));
                        let token = token.trim_end_matches('/');
                        if !token.is_empty() {
                            ConversationsApplication::instance().whatsapp().join_call_link(token, kind == "video");
                            return glib::Propagation::Stop;
                        }
                    }
                    glib::Propagation::Proceed
                }
            ));
        }

        fn dispose(&self) {
            if let Some(menu) = self.menu.take() {
                menu.unparent();
            }
        }
    }

    impl WidgetImpl for MessageRow {}
    impl BoxImpl for MessageRow {}
}

glib::wrapper! {
    pub struct MessageRow(ObjectSubclass<imp::MessageRow>)
        @extends gtk::Widget, gtk::Box,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Default for MessageRow {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl MessageRow {
    pub fn bind(&self, message: &MessageObject) {
        self.unbind();
        let handler = message.connect_revision_notify(glib::clone!(
            #[weak(rename_to = row)]
            self,
            move |message| row.update(message)
        ));
        self.imp().message.replace(Some((message.clone(), handler)));
        self.update(message);
    }

    pub fn unbind(&self) {
        if let Some((message, handler)) = self.imp().message.take() {
            message.disconnect(handler);
        }
        self.forget_album();
        self.imp().shown.replace(None);
        self.imp().revealed.set(false);
        self.imp().picture.set_paintable(gdk::Paintable::NONE);
        self.imp().audio_controls.set_media_stream(gtk::MediaStream::NONE);
        if let Some(handler) = self.imp().voice_handler.take() {
            ConversationsApplication::instance().whatsapp().voice().disconnect(handler);
        }
    }

    pub fn object(&self) -> Option<MessageObject> {
        self.imp().message.borrow().as_ref().map(|(object, _)| object.clone())
    }

    fn update(&self, object: &MessageObject) {
        let imp = self.imp();
        let message = object.message();

        if object.is_notice() {
            imp.bubble.set_visible(false);
            imp.reactions_box.set_visible(false);
            imp.notice_label.set_visible(true);
            imp.notice_label.set_label(&summary::group_notice(&message).unwrap_or_else(|| message.summary_in(Locale::default())));
            imp.content.set_halign(gtk::Align::Center);
            self.set_margin_top(RUN_GAP);
            return;
        }
        imp.notice_label.set_visible(false);
        imp.bubble.set_visible(true);

        let from_me = message.from_me;
        imp.content.set_halign(if from_me { gtk::Align::End } else { gtk::Align::Start });
        set_class(self, "outgoing", from_me);
        set_class(self, "incoming", !from_me);
        imp.reactions_box.set_halign(if from_me { gtk::Align::End } else { gtk::Align::Start });
        imp.frame.set_margin_start(if from_me { BUBBLE_GUTTER } else { 0 });
        imp.frame.set_margin_end(if from_me { 0 } else { BUBBLE_GUTTER });
        if from_me {
            imp.bubble.add_css_class("outgoing");
        } else {
            imp.bubble.remove_css_class("outgoing");
        }

        let starts_run = object.starts_run();
        set_class(self, "starts-run", starts_run);
        self.set_margin_top(if starts_run { RUN_GAP } else { 1 });
        let sender = object.sender_label().filter(|_| starts_run);
        imp.sender_label.set_visible(sender.is_some());
        if let Some(sender) = &sender {
            let tag = ConversationsApplication::instance().whatsapp().member_label(&message.chat, &message.sender);
            match tag {
                Some(tag) => {
                    imp.sender_label.set_use_markup(true);
                    imp.sender_label.set_label(&format!(
                        "{} <span weight=\"normal\" alpha=\"65%\">· {}</span>",
                        glib::markup_escape_text(sender),
                        glib::markup_escape_text(&tag)
                    ));
                }
                None => {
                    imp.sender_label.set_use_markup(false);
                    imp.sender_label.set_label(sender);
                }
            }
            for class in imp.sender_label.css_classes() {
                if class.starts_with("sender-color-") {
                    imp.sender_label.remove_css_class(&class);
                }
            }
            imp.sender_label
                .add_css_class(&format!("sender-color-{}", (whatsapp::util::hue(&message.sender) as u32) % 7));
        }
        imp.forwarded_box.set_visible(message.forwarded);
        imp.forwarded_icon.set_visible(true);
        imp.forwarded_label.set_label(&if message.forwarded_many { gettext("Forwarded many times") } else { gettext("Forwarded") });

        match &message.quoted {
            Some(quoted) => {
                imp.quote_box.set_visible(true);
                let client = ConversationsApplication::instance().whatsapp();
                let me = client.me_id();
                let name = if !me.is_empty() && quoted.sender.split('@').next() == me.split(['@', ':']).next() {
                    gettext("You")
                } else {
                    client.person_name(&quoted.sender, quoted.sender_name.as_deref())
                };
                imp.quote_sender.set_label(&name);
                imp.quote_text.set_label(&summary::one_line(&quoted.summary_in(Locale::default())));
                let colour = if name == gettext("You") {
                    "accent".to_owned()
                } else {
                    format!("sender-color-{}", (whatsapp::util::hue(&quoted.sender) as u32) % 7)
                };
                for widget in [imp.quote_bar.upcast_ref::<gtk::Widget>(), imp.quote_sender.upcast_ref()] {
                    for class in widget.css_classes() {
                        if class.starts_with("sender-color-") || class == "accent" {
                            widget.remove_css_class(&class);
                        }
                    }
                    widget.add_css_class(&colour);
                }
                let picture = client.message(quoted.chat.as_deref().unwrap_or(&message.chat), &quoted.id).and_then(|original| {
                    let original = original.message();
                    match &original.content {
                        Content::Image { media, .. } | Content::Video { media, .. } | Content::Sticker { media, .. } => media
                            .path
                            .as_ref()
                            .filter(|_| matches!(original.content, Content::Image { .. } | Content::Sticker { .. }))
                            .and_then(|path| gtk::gdk::Texture::from_filename(path).ok())
                            .map(|texture| texture.upcast::<gtk::gdk::Paintable>())
                            .or_else(|| original.thumbnail.as_deref().and_then(images::thumbnail).map(|texture| texture.upcast())),
                        _ => None,
                    }
                });
                imp.quote_picture.set_visible(picture.is_some());
                imp.quote_picture.set_paintable(picture.as_ref());
            }
            None => imp.quote_box.set_visible(false),
        }

        self.show_content(object, &message);
        let picture = imp.media_overlay.is_visible();
        imp.body_label.set_max_width_chars(if picture { 1 } else { 60 });
        imp.quote_text.set_max_width_chars(if picture { 1 } else { 40 });
        imp.quote_sender.set_max_width_chars(if picture { 1 } else { -1 });
        imp.sender_label.set_max_width_chars(if picture { 1 } else { -1 });
        set_class(&*imp.bubble, "media", picture);
        set_class(&*imp.bubble, "with-label", picture && imp.body_label.is_visible());
        set_class(&*imp.bubble, "with-reply", picture && (imp.quote_box.is_visible() || imp.sender_label.is_visible() || imp.forwarded_box.is_visible()));
        if picture {
            let bleed = if imp.bubble.has_css_class("with-label") || imp.bubble.has_css_class("with-reply") { 16 } else { 0 };
            let width = (imp.picture.width_request() - bleed).max(1);
            imp.media_clamp.set_maximum_size(width);
            imp.media_clamp.set_tightening_threshold(width);
            let bubble = imp.picture.width_request() + if bleed == 0 { 2 } else { 0 };
            imp.bubble_clamp.set_maximum_size(bubble);
            imp.bubble_clamp.set_tightening_threshold(bubble);
        } else {
            imp.bubble_clamp.set_maximum_size(UNCLAMPED);
            imp.bubble_clamp.set_tightening_threshold(UNCLAMPED);
        }
        let on_picture = picture && !imp.body_label.is_visible();
        imp.media_indicators.set_visible(on_picture);
        imp.footer.set_visible(!on_picture && !imp.album_grid.is_visible());

        let client = ConversationsApplication::instance().whatsapp();
        let plus = client.extras();
        imp.deleted_label.set_visible(plus.was_deleted(&message.chat, &message.id));
        imp.star_icon.set_visible(client.is_starred(&message.chat, &message.id));
        let view_once = media(&message).is_some_and(|media| media.view_once);
        let carded = matches!(message.content, Content::Image { .. } | Content::Video { .. });
        imp.view_once_label.set_visible(view_once && !carded);
        let mask = view_once && plus.settings().view_once_reveal_on_click && !imp.revealed.get();
        if mask {
            imp.picture.add_css_class("masked");
        } else {
            imp.picture.remove_css_class("masked");
        }

        imp.time_label.set_label(&summary::clock_time(message.timestamp));
        imp.media_time_label.set_label(&summary::clock_time(message.timestamp));
        imp.edited_label.set_visible(message.edited);
        imp.kept_label.set_visible(ConversationsApplication::instance().whatsapp().is_kept(&message.chat, &message.id));
        let delivery = summary::shown_delivery(
            message.status,
            whatsapp::model::ChatKind::from_id(&message.chat) == whatsapp::model::ChatKind::Direct,
            ConversationsApplication::instance().whatsapp().receipts_off(),
        );
        let status = from_me.then(|| summary::delivery_icon(delivery)).flatten();
        imp.status_icon.set_visible(status.is_some());
        imp.media_status_icon.set_visible(status.is_some());
        if let Some(icon) = status {
            imp.media_status_icon.set_icon_name(Some(icon));
            imp.status_icon.set_icon_name(Some(icon));
            imp.status_icon.set_tooltip_text(Some(&summary::delivery_label(delivery)));
            let failed = delivery == whatsapp::model::Delivery::Failed;
            set_class(&*imp.status_icon, "error", failed);
            set_class(&*imp.media_status_icon, "error", failed);
            if matches!(delivery, whatsapp::model::Delivery::Read | whatsapp::model::Delivery::Played) {
                imp.status_icon.add_css_class("accent");
            } else {
                imp.status_icon.remove_css_class("accent");
            }
        }

        self.place_time(&message);
        self.show_reactions(&message);
    }

    fn show_content(&self, object: &MessageObject, message: &Message) {
        let imp = self.imp();
        let obj = self.clone();
        imp.media_overlay.set_visible(false);
        imp.album_grid.set_visible(false);
        imp.document_preview.set_visible(false);
        imp.document_preview.set_tooltip_text(None);
        imp.file_box.remove_css_class("joined");
        imp.link_card.set_visible(false);
        imp.bubble.remove_css_class("album");
        imp.file_box.set_visible(false);
        imp.file_icon.remove_css_class("accent");
        imp.audio_controls.set_visible(false);
        imp.voice_box.set_visible(false);
        imp.poll_box.set_visible(false);
        imp.buttons_box.set_visible(false);
        imp.bubble.remove_css_class("sticker");
        imp.bubble.remove_css_class("video-note");
        imp.body_label.remove_css_class("title-1");
        imp.body_label.remove_css_class("dimmed");
        imp.body_label.set_attributes(None);

        let album = object.album();
        if album.len() >= 2 {
            self.show_album(&album);
            return;
        }
        self.forget_album();

        let mentions: Vec<Mention> = message
            .mentions
            .iter()
            .map(|mention| Mention {
                user: mention.user.clone(),
                name: ConversationsApplication::instance().whatsapp().display_name(&mention.id),
            })
            .collect();
        imp.read_more_button.set_visible(false);
        imp.body_label.set_use_markup(true);
        let expanded = EXPANDED.with(|expanded| expanded.borrow().contains(&message.id));
        imp.body_label.set_label("");
        imp.body_label.set_use_markup(false);
        if let Some(revealer) = imp.spoiler_revealer.borrow_mut().take() {
            revealer.unparent();
        }
        let spoiler_text = Rc::new(RefCell::new(String::new()));
        let body = |text: &str| {
            const READ_MORE_AFTER: usize = 700;
            let shortened;
            let text = if !expanded && text.chars().count() > READ_MORE_AFTER {
                let cut: String = text.chars().take(READ_MORE_AFTER).collect();
                let end = cut.rfind(char::is_whitespace).filter(|end| *end > READ_MORE_AFTER / 2).unwrap_or(cut.len());
                shortened = format!("{}…", cut[..end].trim_end());
                imp.read_more_button.set_visible(true);
                shortened.as_str()
            } else {
                text
            };
            imp.body_label.set_visible(!text.is_empty());
            *spoiler_text.borrow_mut() = text.to_owned();
            super::body_label::set(&imp.body_label, text, &mentions, imp.revealed.get());
            if super::body_label::has_markers(text) && !imp.revealed.get() {
                let revealer = gtk::Button::new();
                revealer.add_css_class("flat");
                revealer.add_css_class("spoiler-reveal");
                revealer.set_label(&gettext("Reveal"));
                revealer.set_halign(gtk::Align::Start);
                let text = spoiler_text.clone();
                revealer.connect_clicked(glib::clone!(
                    #[weak]
                    obj,
                    move |_| {
                        obj.imp().revealed.set(true);
                        let text = text.borrow().clone();
                        if !text.is_empty() {
                            super::body_label::reveal(&obj.imp().body_label, &text, &[]);
                        }
                    }
                ));
                imp.bubble.append(&revealer);
                imp.spoiler_revealer.borrow_mut().replace(revealer);
            }
        };
        let plain = |text: String| {
            imp.body_label.set_visible(true);
            imp.body_label.set_use_markup(false);
            imp.body_label.set_label(&text);
            imp.body_label.add_css_class("dimmed");
        };

        match &message.content {
            Content::Text { text, preview } => {
                if let Some(preview) = preview {
                    self.show_link_card(preview, message.thumbnail.as_deref());
                }
                body(text)
            }
            Content::Interactive { text, card } => match card {
                Some(card) => {
                    body(if card.body.is_empty() { text } else { &card.body });
                    self.show_buttons(message, card);
                }
                None => body(text),
            },
            Content::Image { caption, media, .. } if media.view_once => {
                self.show_view_once(object, message, &gettext("Photo"), media);
                body(caption.as_deref().unwrap_or_default());
            }
            Content::Video { caption, media, .. } if media.view_once => {
                self.show_view_once(object, message, &gettext("Video"), media);
                body(caption.as_deref().unwrap_or_default());
            }
            Content::Image { caption, media, .. } => {
                self.show_picture(object, message, media, false);
                body(caption.as_deref().unwrap_or_default());
            }
            Content::Sticker { media, .. } => {
                imp.bubble.add_css_class("sticker");
                self.show_picture(object, message, media, true);
                imp.body_label.set_visible(false);
            }
            Content::Video { caption, media, seconds, note, .. } => {
                self.show_picture(object, message, media, false);
                if *note {
                    imp.bubble.add_css_class("video-note");
                    imp.picture.set_size_request(200, 200);
                    imp.picture.set_content_fit(gtk::ContentFit::Cover);
                    imp.media_overlay.set_overflow(gtk::Overflow::Hidden);
                    if media.path.is_none() {
                        imp.media_button.set_icon_name("folder-download-symbolic");
                        imp.media_button.remove_css_class("pill");
                        imp.media_button.add_css_class("circular");
                        imp.media_button.set_width_request(48);
                    }
                } else {
                    imp.media_overlay.set_overflow(gtk::Overflow::Visible);
                }
                if media.path.is_some() && object.progress().is_none() {
                    imp.media_button.set_icon_name("media-playback-start-symbolic");
                    imp.media_button.set_tooltip_text(Some(&gettext("Play")));
                    imp.media_button.set_visible(true);
                }
                if let Some(seconds) = seconds {
                    imp.media_overlay.set_tooltip_text(Some(&summary::duration(*seconds)));
                }
                body(caption.as_deref().unwrap_or_default());
            }
            Content::Audio { seconds, waveform, .. } => {
                imp.voice_box.set_visible(true);
                imp.bars.borrow_mut().0 = waveform.clone();
                self.watch_voice();
                self.update_voice(&message.id, seconds.unwrap_or(0));
                imp.body_label.set_visible(false);
            }
            Content::Document { media, file_name, caption, pages } => {
                let mut details = Vec::new();
                if let Some(pages) = pages {
                    details.push(gettextrs::ngettext("{} page", "{} pages", *pages).replace("{}", &pages.to_string()));
                }
                details.push(summary::file_size(media.size));
                if let Some(kind) = std::path::Path::new(file_name).extension().and_then(|kind| kind.to_str()) {
                    details.push(kind.to_uppercase());
                }
                let icon = gtk::gio::content_type_get_generic_icon_name(&media.mime)
                    .map(|icon| format!("{}-symbolic", icon.trim_end_matches("-symbolic")))
                    .unwrap_or_else(|| "x-office-document-symbolic".to_owned());
                self.show_file(object, &icon, file_name, &details.join(" · "), media.path.is_some());
                if let Some(preview) = message.thumbnail.as_deref().and_then(images::thumbnail) {
                    imp.document_preview.set_paintable(Some(&preview));
                    imp.document_preview.set_visible(true);
                    self.join_preview();
                } else if let Some(path) = media.path.clone().filter(|path| path.is_file() && whatsapp::pdf_preview::is_pdf(&media.mime, file_name)) {
                    self.load_pdf_preview(&message.id, path);
                }
                body(caption.as_deref().unwrap_or_default());
            }
            Content::Location { name, address, .. } => {
                let title = name.clone().filter(|name| !name.is_empty()).unwrap_or_else(|| gettext("Location"));
                self.show_map(object, message, &title, address.as_deref().unwrap_or_default());
            }
            Content::LiveLocation { ended, updated, accuracy_m, .. } => {
                let mut details = if *ended {
                    gettext("Sharing ended")
                } else if *updated > 0 {
                    gettext("Updated {}").replace("{}", &summary::day_and_time(*updated))
                } else {
                    gettext("Sharing live")
                };
                if let Some(accuracy) = accuracy_m.filter(|_| !*ended) {
                    details = format!("{details} · ±{accuracy} m");
                }
                self.show_map(object, message, &gettext("Live Location"), &details);
                if !*ended {
                    imp.file_icon.add_css_class("accent");
                }
            }
            Content::Contact { display_name, vcard } => {
                let number = summary::vcard_number(vcard);
                let details = number.clone().map_or_else(|| gettext("Contact"), |number| whatsapp::util::phone(&number));
                self.show_file(object, "avatar-default-symbolic", display_name, &details, false);
                imp.file_button.set_visible(number.is_some());
                imp.file_button.set_icon_name("chat-bubble-symbolic");
                imp.file_button.set_tooltip_text(Some(&gettext("Message")));
                imp.body_label.set_visible(false);
            }
            Content::Unsupported { what } => plain(if what.starts_with("Waiting for this message") {
                gettext("Waiting for this message. This may take a while.")
            } else {
                gettext("This message can’t be shown yet")
            }),
            Content::Poll { question, options, state } => {
                imp.body_label.set_visible(false);
                self.show_poll(message, question, options, state);
            }
            Content::Event { .. } => {
                if let Content::Event { name, description, start, end, place, join_link, canceled, call, responses } = &message.content {
                    imp.body_label.set_visible(false);
                    self.show_event(
                        message,
                        name,
                        description.as_deref(),
                        *start,
                        *end,
                        place.as_deref(),
                        join_link.as_deref(),
                        *canceled,
                        *call,
                        responses,
                    );
                }
            }
            Content::GroupInvite { name, code, caption, .. } => {
                imp.body_label.set_visible(false);
                self.show_invite(name, code, caption.as_deref());
            }
            Content::Product { title, description, price, url, body: text, items } => {
                self.show_product(&message, title, description.as_deref(), price.as_deref(), url.as_deref(), *items);
                match text {
                    Some(text) => body(text),
                    None => imp.body_label.set_visible(false),
                }
            }
            Content::StickerPack { name, publisher, count, caption } => {
                let details = if publisher.is_empty() {
                    gettextrs::ngettext("{} sticker", "{} stickers", *count).replace("{}", &count.to_string())
                } else {
                    format!("{} · {publisher}", gettextrs::ngettext("{} sticker", "{} stickers", *count).replace("{}", &count.to_string()))
                };
                self.show_file(object, "face-smile-symbolic", name, &details, false);
                imp.file_button.set_visible(true);
                imp.file_button.set_icon_name("view-reveal-symbolic");
                imp.file_button.set_tooltip_text(Some(&gettext("View Sticker Pack")));
                body(caption.as_deref().unwrap_or_default());
            }
            Content::Revoked => {
                plain(if message.from_me {
                    gettext("You deleted this message")
                } else {
                    gettext("This message was deleted")
                });
                imp.body_label.set_attributes(Some(&italic()));
            }
            Content::PhoneOnly { view_once, live_location, .. } => plain(if *view_once {
                gettext("View once message. WhatsApp didn’t send it to this device.")
            } else if *live_location {
                gettext("Sharing live location")
            } else {
                gettext("WhatsApp doesn’t send this kind of message to linked devices")
            }),
            _ => plain(message.summary_in(Locale::default())),
        }
    }

    fn show_picture(&self, object: &MessageObject, message: &Message, media: &whatsapp::model::Media, sticker: bool) {
        let imp = self.imp();
        imp.media_overlay.set_visible(true);
        let (width, height) = if sticker {
            (160, 160)
        } else {
            fitted(media.width.unwrap_or(4), media.height.unwrap_or(3))
        };
        imp.picture.set_size_request(width, height);
        imp.picture.set_content_fit(if sticker { gtk::ContentFit::Contain } else { gtk::ContentFit::Cover });

        let downloading = object.progress().is_some();
        imp.media_spinner.set_visible(downloading);
        imp.media_button.set_visible(media.path.is_none() && !downloading);
        if media.path.is_none() && !downloading && !media.view_once && media.is_within_download_limit() && !object.phone_only() {
            fetch_when_seen(&message.chat, &message.id);
        }
        let size = summary::file_size(media.size);
        if media.path.is_none() && !sticker {
            let content = adw::ButtonContent::new();
            content.set_icon_name("folder-download-symbolic");
            content.set_label(&size);
            imp.media_button.set_child(Some(&content));
            imp.media_button.remove_css_class("circular");
            imp.media_button.add_css_class("pill");
            imp.media_button.set_width_request(-1);
        } else {
            imp.media_button.set_icon_name("folder-download-symbolic");
            imp.media_button.remove_css_class("pill");
            imp.media_button.add_css_class("circular");
            imp.media_button.set_width_request(48);
        }
        imp.media_button.set_tooltip_text(Some(&format!("{} ({size})", gettext("Download"))));
        let duration = match &message.content {
            Content::Video { seconds: Some(seconds), gif: false, note: false, .. } => Some(summary::duration(*seconds)),
            _ => None,
        };
        let duration = if object.phone_only() && media.path.is_none() {
            Some(gettext("Only on your phone"))
        } else {
            duration
        };
        imp.media_duration.set_label(duration.as_deref().unwrap_or_default());
        imp.media_duration.set_visible(duration.is_some());

        let Some(path) = media.path.clone() else {
            imp.shown.replace(None);
            let thumbnail = message.thumbnail.as_deref().and_then(images::thumbnail);
            set_class(&*imp.picture, "media-blurred", thumbnail.is_some());
            imp.picture.set_paintable(thumbnail.as_ref());
            return;
        };
        imp.picture.remove_css_class("media-blurred");
        if imp.shown.borrow().as_ref() == Some(&path) {
            return;
        }
        imp.shown.replace(Some(path.clone()));
        if matches!(message.content, Content::Video { .. }) {
            imp.media_button.set_visible(!downloading);
            imp.media_button.remove_css_class("pill");
            imp.media_button.add_css_class("circular");
            imp.media_button.set_width_request(48);
            imp.media_button.set_icon_name("media-playback-start-symbolic");
            imp.media_button.set_tooltip_text(Some(&gettext("Play")));
            let thumbnail = message.thumbnail.as_deref().and_then(images::thumbnail);
            set_class(&*imp.picture, "video-placeholder", thumbnail.is_none());
            imp.picture.set_paintable(thumbnail.as_ref());
            return;
        }
        imp.picture.remove_css_class("video-placeholder");
        if imp.picture.paintable().is_none() {
            let thumbnail = message.thumbnail.as_deref().and_then(images::thumbnail);
            imp.picture.set_paintable(thumbnail.as_ref());
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = row)]
            self,
            async move {
                let texture = images::load(path.clone()).await;
                if row.imp().shown.borrow().as_ref() == Some(&path) {
                    if let Some(texture) = texture {
                        row.imp().picture.set_paintable(Some(&images::smooth(&texture)));
                    }
                }
            }
        ));
    }

    fn place_time(&self, _message: &Message) {
        let imp = self.imp();
        imp.bubble.set_orientation(gtk::Orientation::Vertical);
        imp.bubble.set_spacing(BUBBLE_SPACING);
        if !imp.footer.is_visible() {
            imp.footer_room.set_visible(false);
            return;
        }
        let (_, width, _, _) = imp.footer.measure(gtk::Orientation::Horizontal, -1);
        let (_, height, _, _) = imp.footer.measure(gtk::Orientation::Vertical, -1);
        let trailing = imp.body_label.is_visible()
            && !imp.read_more_button.is_visible()
            && !imp.buttons_box.is_visible()
            && !imp.body_label.has_css_class("title-1");
        imp.footer_room.set_visible(!trailing);
        imp.footer_room.set_size_request(width, height);
        if !trailing {
            imp.footer.set_margin_bottom(BUBBLE_PADDING_Y);
            return;
        }
        let line = imp.body_label.create_pango_layout(Some("Ag")).pixel_size().1;
        imp.footer.set_margin_bottom(BUBBLE_PADDING_Y + ((line - height) / 2).max(0));
        let label = imp.body_label.label();
        if !label.ends_with(FOOTER_ROOM) {
            imp.body_label.set_label(&format!("{label}{FOOTER_ROOM}"));
        }
        let text = imp.body_label.text();
        let end = text.len() as u32;
        let start = end - FOOTER_ROOM.len_utf8() as u32;
        let room = gtk::pango::Rectangle::new(0, 0, (width + FOOTER_GAP) * gtk::pango::SCALE, 0);
        let mut shape = gtk::pango::AttrShape::new(&room, &room);
        shape.set_start_index(start);
        shape.set_end_index(end);
        let attributes = imp.body_label.attributes().and_then(|list| list.copy()).unwrap_or_else(gtk::pango::AttrList::new);
        attributes.insert(shape);
        imp.body_label.set_attributes(Some(&attributes));
    }

    fn show_view_once(&self, object: &MessageObject, message: &Message, kind: &str, media: &whatsapp::model::Media) {
        let imp = self.imp();
        let details = if message.from_me {
            gettext("View once")
        } else if media.path.is_some() {
            gettext("View once · Click to open")
        } else {
            format!("{} · {}", gettext("View once"), summary::file_size(media.size))
        };
        self.show_file(object, "view-reveal-symbolic", kind, &details, media.path.is_some());
        imp.file_icon.add_css_class("accent");
        if media.path.is_some() {
            imp.file_button.set_icon_name("view-reveal-symbolic");
            imp.file_button.set_tooltip_text(Some(&gettext("Open")));
        }
        imp.view_once_label.set_visible(false);
    }

    fn show_map(&self, object: &MessageObject, message: &Message, title: &str, details: &str) {
        let imp = self.imp();
        if let Some(map) = message.thumbnail.as_deref().and_then(images::thumbnail) {
            imp.document_preview.set_paintable(Some(&map));
            imp.document_preview.set_visible(true);
                    self.join_preview();
        } else if let Some((latitude, longitude)) = match &message.content {
            Content::Location { latitude, longitude, .. } | Content::LiveLocation { latitude, longitude, .. } => Some((*latitude, *longitude)),
            _ => None,
        }
        .filter(|_| ConversationsApplication::instance().settings().boolean("map-previews"))
        {
            self.load_map(&message.id, latitude, longitude);
        }
        self.show_file(object, "mark-location-symbolic", title, details, false);
        imp.file_button.set_visible(true);
        imp.file_button.set_icon_name("find-location-symbolic");
        imp.file_button.set_tooltip_text(Some(&gettext("Open in Maps")));
        imp.body_label.set_visible(false);
    }

    fn show_link_card(&self, preview: &whatsapp::model::LinkPreview, thumbnail: Option<&[u8]>) {
        let imp = self.imp();
        let title = preview.title.clone().filter(|title| !title.trim().is_empty());
        let description = preview.description.clone().filter(|text| !text.trim().is_empty());
        let picture = thumbnail.and_then(images::thumbnail);
        if title.is_none() && description.is_none() && picture.is_none() {
            return;
        }
        let site = preview
            .url
            .split("://")
            .nth(1)
            .unwrap_or(&preview.url)
            .split('/')
            .next()
            .unwrap_or_default()
            .trim_start_matches("www.")
            .to_owned();
        imp.link_title.set_label(title.as_deref().unwrap_or(&site));
        imp.link_description.set_label(description.as_deref().unwrap_or_default());
        imp.link_description.set_visible(description.is_some());
        imp.link_site.set_label(&site);
        imp.link_site.set_visible(title.is_some());
        imp.link_picture.set_paintable(picture.as_ref());
        imp.link_picture.set_visible(picture.is_some());
        imp.link_url.replace(preview.url.clone());
        imp.link_card.set_visible(true);
    }

    fn join_preview(&self) {
        let imp = self.imp();
        set_class(&*imp.file_box, "joined", imp.document_preview.is_visible());
    }

    fn load_pdf_preview(&self, id: &str, pdf: std::path::PathBuf) {
        let cache = glib::user_cache_dir();
        let id = id.to_owned();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = row)]
            self,
            async move {
                let rendered = gtk::gio::spawn_blocking(move || whatsapp::pdf_preview::cached_preview(&cache, &pdf)).await;
                let Ok(Ok(path)) = rendered else {
                    return;
                };
                if row.object().is_none_or(|object| object.id() != id) {
                    return;
                }
                if let Some(texture) = images::load(path).await {
                    let imp = row.imp();
                    imp.document_preview.set_paintable(Some(&images::smooth(&texture)));
                    imp.document_preview.set_visible(true);
                    row.join_preview();
                }
            }
        ));
    }

    fn load_map(&self, id: &str, latitude: f64, longitude: f64) {
        let cache = glib::user_cache_dir();
        let id = id.to_owned();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = row)]
            self,
            async move {
                let rendered = gtk::gio::spawn_blocking(move || whatsapp::map_preview::render(&cache, latitude, longitude)).await;
                let path = match rendered {
                    Ok(Ok(path)) => path,
                    Ok(Err(error)) => {
                        log::debug!("map preview failed: {error}");
                        return;
                    }
                    Err(_) => return,
                };
                if row.object().is_none_or(|object| object.id() != id) {
                    return;
                }
                if let Some(texture) = images::load(path).await {
                    let imp = row.imp();
                    imp.document_preview.set_paintable(Some(&images::smooth(&texture)));
                    imp.document_preview.set_tooltip_text(Some(&gettext("Map data © OpenStreetMap contributors")));
                    imp.document_preview.set_visible(true);
                    row.join_preview();
                }
            }
        ));
    }

    fn forget_album(&self) {
        for (member, handler) in self.imp().album_handlers.take() {
            member.disconnect(handler);
        }
    }

    fn watch_album(&self, album: &[MessageObject]) {
        let lead = self.object();
        let watched: Vec<MessageObject> = self.imp().album_handlers.borrow().iter().map(|(member, _)| member.clone()).collect();
        let others: Vec<&MessageObject> = album.iter().filter(|member| Some(*member) != lead.as_ref()).collect();
        if watched.len() == others.len() && watched.iter().zip(&others).all(|(a, b)| a == *b) {
            return;
        }
        self.forget_album();
        let handlers = others
            .into_iter()
            .map(|member| {
                let handler = member.connect_revision_notify(glib::clone!(
                    #[weak(rename_to = row)]
                    self,
                    move |_| {
                        if let Some(lead) = row.object() {
                            row.update(&lead);
                        }
                    }
                ));
                (member.clone(), handler)
            })
            .collect();
        self.imp().album_handlers.replace(handlers);
    }

    fn show_album(&self, album: &[MessageObject]) {
        self.watch_album(album);
        let imp = self.imp();
        imp.bubble.add_css_class("album");
        imp.body_label.set_visible(false);
        while let Some(child) = imp.album_grid.first_child() {
            imp.album_grid.remove(&child);
        }
        let count = album.len();
        let ratios: Vec<f64> = album
            .iter()
            .take(2)
            .map(|object| {
                let message = object.message();
                let (width, height) = media(&message).map_or((None, None), |media| (media.width, media.height));
                match (width, height) {
                    (Some(width), Some(height)) if width > 0 && height > 0 => (f64::from(width) / f64::from(height)).clamp(0.4, 2.5),
                    _ => 1.0,
                }
            })
            .collect();
        let pair_height = if count == 2 {
            (260.0 / ratios.iter().sum::<f64>()).clamp(130.0, 320.0).round() as i32
        } else {
            130
        };
        let first_width = if count == 2 {
            (260.0 * ratios[0] / ratios.iter().sum::<f64>()).round().clamp(80.0, 180.0) as i32
        } else {
            130
        };
        for (position, object) in album.iter().take(4).enumerate() {
            let wide = count == 3 && position == 0;
            let (column, row) = match (count, position) {
                (3, 0) => (0, 0),
                (3, n) => ((n - 1) as i32, 1),
                (_, n) => ((n % 2) as i32, (n / 2) as i32),
            };
            let (side, height) = match (count, position) {
                (2, 0) => (first_width, pair_height),
                (2, _) => (260 - first_width, pair_height),
                _ if wide => (262, 130),
                _ => (130, 130),
            };
            let picture = gtk::Picture::new();
            picture.set_content_fit(gtk::ContentFit::Cover);
            picture.set_can_shrink(true);
            picture.set_size_request(side, height);
            picture.add_css_class("media");
            let (path, thumbnail, video) = {
                let message = object.message();
                (
                    media(&message).and_then(|media| media.path.clone()),
                    message.thumbnail.clone(),
                    matches!(message.content, Content::Video { .. }),
                )
            };
            let has_thumbnail = thumbnail.as_deref().and_then(images::thumbnail).inspect(|thumbnail| picture.set_paintable(Some(thumbnail))).is_some();
            let missing = path.as_deref().is_none_or(|path| !path.is_file());
            if missing && object.progress().is_none() && !object.phone_only() {
                let message = object.message();
                if media(&message).is_some_and(|media| !media.view_once && media.is_within_download_limit()) {
                    fetch_when_seen(&message.chat, &message.id);
                }
            }
            if !has_thumbnail && (missing || video) {
                picture.add_css_class("video-placeholder");
            }
            if has_thumbnail && missing {
                picture.add_css_class("media-blurred");
            }
            if let Some(path) = path.filter(|path| !video && path.is_file()) {
                let shown = picture.clone();
                glib::spawn_future_local(async move {
                    if let Some(texture) = images::load(path).await {
                        shown.set_paintable(Some(&images::smooth(&texture)));
                    }
                });
            }
            let tall = adw::Clamp::builder()
                .orientation(gtk::Orientation::Vertical)
                .maximum_size(height)
                .tightening_threshold(height)
                .child(&picture)
                .build();
            let across = adw::Clamp::builder().maximum_size(side).tightening_threshold(side).child(&tall).build();
            let tile = gtk::Overlay::new();
            tile.set_child(Some(&across));
            if video {
                let play = gtk::Image::from_icon_name("media-playback-start-symbolic");
                play.add_css_class("osd");
                play.add_css_class("album-play");
                play.set_halign(gtk::Align::Center);
                play.set_valign(gtk::Align::Center);
                tile.add_overlay(&play);
            }
            if missing && !(position == 3 && album.len() > 4) {
                let download = gtk::Image::from_icon_name("folder-download-symbolic");
                download.add_css_class("osd");
                download.add_css_class("album-play");
                download.set_halign(gtk::Align::Center);
                download.set_valign(gtk::Align::Center);
                tile.add_overlay(&download);
            }
            if position == 3 && album.len() > 4 {
                let more = gtk::Label::new(Some(&format!("+{}", album.len() - 3)));
                more.add_css_class("osd");
                more.add_css_class("title-1");
                more.set_hexpand(true);
                more.set_vexpand(true);
                tile.add_overlay(&more);
            }
            let shown = album.len().min(4);
            if position + 1 == shown {
                let last = album.last().map(|object| object.message().clone());
                if let Some(last) = last {
                    let stamp = gtk::Box::new(gtk::Orientation::Horizontal, 4);
                    stamp.add_css_class("osd-indicators");
                    stamp.add_css_class("caption");
                    stamp.add_css_class("numeric");
                    stamp.set_halign(gtk::Align::End);
                    stamp.set_valign(gtk::Align::End);
                    stamp.set_margin_end(6);
                    stamp.set_margin_bottom(6);
                    stamp.append(&gtk::Label::new(Some(&summary::clock_time(last.timestamp))));
                    let delivery = summary::shown_delivery(
                        last.status,
                        whatsapp::model::ChatKind::from_id(&last.chat) == whatsapp::model::ChatKind::Direct,
                        ConversationsApplication::instance().whatsapp().receipts_off(),
                    );
                    if let Some(icon) = last.from_me.then(|| summary::delivery_icon(delivery)).flatten() {
                        let tick = gtk::Image::from_icon_name(icon);
                        tick.set_pixel_size(16);
                        tick.add_css_class("status");
                        stamp.append(&tick);
                    }
                    tile.add_overlay(&stamp);
                }
            }
            tile.add_css_class("album-tile");
            tile.set_overflow(gtk::Overflow::Hidden);
            tile.set_cursor_from_name(Some("pointer"));
            let click = gtk::GestureClick::new();
            let id = object.id();
            let chat = object.message().chat.clone();
            let last = position == 3 && album.len() > 4;
            click.connect_released(move |gesture, _, _, _| {
                let Some(tile) = gesture.widget() else {
                    return;
                };
                if missing && !last {
                    ConversationsApplication::instance().whatsapp().retry_download(&chat, &id);
                } else {
                    let _ = tile.activate_action("conversation.view-media", Some(&id.to_variant()));
                }
            });
            tile.add_controller(click);
            imp.album_grid.attach(&tile, column, row, if wide { 2 } else { 1 }, 1);
        }
        imp.album_grid.set_visible(true);
    }

    fn clear_card(&self) -> gtk::Box {
        let imp = self.imp();
        while let Some(child) = imp.poll_box.first_child() {
            imp.poll_box.remove(&child);
        }
        imp.poll_box.set_visible(true);
        imp.poll_box.clone()
    }

    fn show_poll(&self, message: &Message, question: &str, options: &[String], state: &whatsapp::model::PollState) {
        let card = self.clear_card();
        let title = gtk::Label::new(Some(question));
        title.add_css_class("heading");
        title.set_xalign(0.0);
        title.set_wrap(true);
        title.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        card.append(&title);
        let multiple = state.selectable != 1;
        let hint = gtk::Label::new(Some(&if multiple { gettext("Select one or more") } else { gettext("Select one") }));
        hint.add_css_class("caption");
        hint.add_css_class("dimmed");
        hint.set_xalign(0.0);
        card.append(&hint);
        let most = state.counts.iter().copied().max().unwrap_or(0).max(1);
        let mut group: Option<gtk::CheckButton> = None;
        let buttons: std::rc::Rc<RefCell<Vec<gtk::CheckButton>>> = Default::default();
        for (index, option) in options.iter().enumerate() {
            let count = state.counts.get(index).copied().unwrap_or(0);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let button = gtk::CheckButton::with_label(option);
            button.set_hexpand(true);
            button.set_active(state.selected.contains(&index));
            button.set_sensitive(state.can_vote);
            if !multiple {
                match &group {
                    Some(first) => button.set_group(Some(first)),
                    None => group = Some(button.clone()),
                }
            }
            let votes = gtk::Label::new(Some(&count.to_string()));
            votes.add_css_class("dimmed");
            votes.add_css_class("numeric");
            line.append(&button);
            line.append(&votes);
            let bar = gtk::ProgressBar::new();
            bar.set_fraction(count as f64 / most as f64);
            bar.add_css_class("poll-bar");
            bar.set_margin_start(28);
            let option_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
            option_box.append(&line);
            option_box.append(&bar);
            card.append(&option_box);
            buttons.borrow_mut().push(button.clone());
        }
        let (chat, id) = (message.chat.clone(), message.id.clone());
        for button in buttons.borrow().iter() {
            let (chat, id, buttons) = (chat.clone(), id.clone(), buttons.clone());
            button.connect_toggled(move |button| {
                if !button.is_active() && !multiple {
                    return;
                }
                let choices: Vec<usize> = buttons
                    .borrow()
                    .iter()
                    .enumerate()
                    .filter(|(_, button)| button.is_active())
                    .map(|(index, _)| index)
                    .collect();
                ConversationsApplication::instance().whatsapp().send(whatsapp::backend::Command::VotePoll {
                    chat: chat.clone(),
                    message: id.clone(),
                    choices,
                });
            });
        }
        card.append(&action_separator());
        let view = gtk::Button::with_label(&if state.voters > 0 {
            gettextrs::ngettext("View Votes ({})", "View Votes ({})", state.voters as u32).replace("{}", &state.voters.to_string())
        } else {
            gettext("View Votes")
        });
        view.add_css_class("flat");
        view.add_css_class("card-action");
        centre(&view);
        view.set_margin_bottom(ACTION_GAP);
        view.set_sensitive(state.voters > 0);
        let id = message.id.clone();
        view.connect_clicked(move |button| {
            let _ = button.activate_action("conversation.poll-votes", Some(&id.to_variant()));
        });
        card.append(&view);
    }

    fn card_line(icon: &str, text: &str) -> gtk::Box {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let image = gtk::Image::from_icon_name(icon);
        image.add_css_class("dimmed");
        let label = gtk::Label::new(Some(text));
        label.set_xalign(0.0);
        label.set_wrap(true);
        label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        line.append(&image);
        line.append(&label);
        line
    }

    #[allow(clippy::too_many_arguments)]
    fn show_event(
        &self,
        message: &Message,
        name: &str,
        description: Option<&str>,
        start: Option<i64>,
        end: Option<i64>,
        place: Option<&str>,
        join_link: Option<&str>,
        canceled: bool,
        call: bool,
        responses: &[whatsapp::model::EventResponse],
    ) {
        use whatsapp::model::EventAnswer;
        let card = self.clear_card();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let icon = gtk::Image::from_icon_name(if call { "call-start-symbolic" } else { "x-office-calendar-symbolic" });
        icon.set_pixel_size(24);
        icon.add_css_class("accent");
        let title = gtk::Label::new(Some(if name.is_empty() { if call { "Call" } else { "Event" } } else { name }));
        title.add_css_class("heading");
        title.set_xalign(0.0);
        title.set_wrap(true);
        title.set_hexpand(true);
        if canceled {
            let struck = gtk::pango::AttrList::new();
            struck.insert(gtk::pango::AttrInt::new_strikethrough(true));
            title.set_attributes(Some(&struck));
        }
        header.append(&icon);
        header.append(&title);
        card.append(&header);
        if canceled {
            let note = gtk::Label::new(Some(&gettext("Canceled")));
            note.add_css_class("error");
            note.set_xalign(0.0);
            card.append(&note);
        } else if message.from_me {
            let cancel = gtk::Button::with_label(&gettext("Cancel Event"));
            cancel.add_css_class("flat");
            cancel.add_css_class("card-action");
            cancel.set_halign(gtk::Align::Start);
            let (chat, id) = (message.chat.clone(), message.id.clone());
            cancel.connect_clicked(move |_| {
                ConversationsApplication::instance().whatsapp().cancel_event(&chat, &id);
            });
            card.append(&cancel);
        }
        if let Some(start) = start.filter(|start| *start > 0) {
            let mut when = summary::day_and_time(start);
            if let Some(end) = end {
                when = format!("{when} – {}", summary::day_and_time(end));
            }
            card.append(&Self::card_line("x-office-calendar-symbolic", &when));
        }
        if let Some(place) = place {
            card.append(&Self::card_line("mark-location-symbolic", place));
        }
        if let Some(description) = description {
            let text = gtk::Label::new(Some(description));
            text.set_xalign(0.0);
            text.set_wrap(true);
            text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            text.add_css_class("dimmed");
            card.append(&text);
        }
        if let Some(link) = join_link {
            let join = gtk::LinkButton::with_label(link, &gettext("Join Call"));
            join.set_halign(gtk::Align::Start);
            card.append(&join);
        }
        if let Some(start) = start.filter(|start| *start > 0).filter(|_| !canceled) {
            if let Some(path) = write_event_file(name, description, start, end, place) {
                card.append(&action_separator());
                let add = gtk::Button::with_label(&gettext("Add to Calendar"));
                add.add_css_class("flat");
                add.add_css_class("card-action");
                centre(&add);
                add.set_margin_bottom(ACTION_GAP);
                add.connect_clicked(move |button| {
                    let file = gio::File::for_path(&path);
                    gtk::FileLauncher::new(Some(&file)).launch(
                        button.root().and_downcast_ref::<gtk::Window>(),
                        gio::Cancellable::NONE,
                        |result| {
                            if let Err(error) = result {
                                log::warn!("could not open the calendar file: {error}");
                            }
                        },
                    );
                });
                card.append(&add);
            }
        }
        let going: u32 = responses
            .iter()
            .filter(|response| response.answer == EventAnswer::Going)
            .map(|response| 1 + response.guests)
            .sum();
        if going > 0 {
            let count = gtk::Label::new(Some(&gettextrs::ngettext("{} going", "{} going", going).replace("{}", &going.to_string())));
            count.add_css_class("caption");
            count.add_css_class("dimmed");
            count.set_xalign(0.0);
            card.append(&count);
        }
        if canceled {
            return;
        }
        let me = ConversationsApplication::instance().whatsapp().me_id();
        let user = |id: &str| id.split(['@', ':']).next().unwrap_or_default().to_owned();
        let mine = responses.iter().find(|response| !me.is_empty() && user(&response.who) == user(&me)).map(|response| response.answer);
        card.append(&action_separator());
        let answers = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        answers.set_homogeneous(true);
        centre(&answers);
        answers.set_margin_bottom(ACTION_GAP);
        for (answer, label) in [
            (EventAnswer::Going, gettext("Going")),
            (EventAnswer::Maybe, gettext("Maybe")),
            (EventAnswer::NotGoing, gettext("Can’t Go")),
        ] {
            let button = gtk::ToggleButton::with_label(&label);
            button.add_css_class("flat");
            button.add_css_class("card-action");
            button.set_valign(gtk::Align::Center);
            button.set_active(mine == Some(answer));
            let (chat, id) = (message.chat.clone(), message.id.clone());
            button.connect_clicked(move |button| {
                if !button.is_active() {
                    button.set_active(true);
                    return;
                }
                ConversationsApplication::instance().whatsapp().send(whatsapp::backend::Command::RespondEvent {
                    chat: chat.clone(),
                    message: id.clone(),
                    answer,
                });
            });
            answers.append(&button);
        }
        card.append(&answers);
    }

    fn show_product(&self, message: &Message, title: &str, description: Option<&str>, price: Option<&str>, url: Option<&str>, items: Option<u32>) {
        let card = self.clear_card();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        if let Some(picture) = message.thumbnail.as_deref().and_then(images::thumbnail) {
            let image = gtk::Picture::for_paintable(&picture);
            image.set_content_fit(gtk::ContentFit::Cover);
            image.set_size_request(64, 64);
            image.set_valign(gtk::Align::Center);
            image.set_overflow(gtk::Overflow::Hidden);
            image.add_css_class("media");
            header.append(&image);
        } else {
            let icon = gtk::Image::from_icon_name("package-x-generic-symbolic");
            icon.set_pixel_size(32);
            icon.add_css_class("accent");
            icon.set_valign(gtk::Align::Center);
            header.append(&icon);
        }
        let texts = gtk::Box::new(gtk::Orientation::Vertical, 2);
        texts.set_valign(gtk::Align::Center);
        texts.set_hexpand(true);
        let heading = gtk::Label::new(Some(title));
        heading.add_css_class("heading");
        heading.set_xalign(0.0);
        heading.set_wrap(true);
        texts.append(&heading);
        if let Some(items) = items {
            let count = gtk::Label::new(Some(&gettextrs::ngettext("{} item", "{} items", items).replace("{}", &items.to_string())));
            count.add_css_class("caption");
            count.add_css_class("dimmed");
            count.set_xalign(0.0);
            texts.append(&count);
        }
        if let Some(price) = price {
            let amount = gtk::Label::new(Some(price));
            amount.add_css_class("numeric");
            amount.set_xalign(0.0);
            texts.append(&amount);
        }
        header.append(&texts);
        card.append(&header);
        if let Some(description) = description {
            let text = gtk::Label::new(Some(description));
            text.add_css_class("dimmed");
            text.set_xalign(0.0);
            text.set_wrap(true);
            text.set_lines(3);
            text.set_ellipsize(gtk::pango::EllipsizeMode::End);
            card.append(&text);
        }
        if let Some(url) = url {
            card.append(&action_separator());
            let view = gtk::Button::with_label(&gettext("View Product"));
            view.add_css_class("flat");
            view.add_css_class("card-action");
            centre(&view);
            view.set_margin_bottom(ACTION_GAP);
            let url = if url.contains("://") { url.to_owned() } else { format!("https://{url}") };
            view.connect_clicked(move |button| {
                gtk::UriLauncher::new(&url).launch(button.root().and_downcast_ref::<gtk::Window>(), gio::Cancellable::NONE, |_| {});
            });
            card.append(&view);
        }
    }

    fn show_invite(&self, name: &str, code: &str, caption: Option<&str>) {
        let card = self.clear_card();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let avatar = adw::Avatar::new(44, Some(name), true);
        let texts = gtk::Box::new(gtk::Orientation::Vertical, 2);
        texts.set_valign(gtk::Align::Center);
        let title = gtk::Label::new(Some(if name.is_empty() { "WhatsApp Group" } else { name }));
        title.add_css_class("heading");
        title.set_xalign(0.0);
        title.set_wrap(true);
        let kind = gtk::Label::new(Some(&gettext("WhatsApp group invite")));
        kind.add_css_class("caption");
        kind.add_css_class("dimmed");
        kind.set_xalign(0.0);
        texts.append(&title);
        texts.append(&kind);
        header.append(&avatar);
        header.append(&texts);
        card.append(&header);
        if let Some(caption) = caption {
            let text = gtk::Label::new(Some(caption));
            text.set_xalign(0.0);
            text.set_wrap(true);
            card.append(&text);
        }
        card.append(&action_separator());
        let view = gtk::Button::with_label(&gettext("View Group"));
        view.add_css_class("flat");
        view.add_css_class("card-action");
        centre(&view);
        view.set_margin_bottom(ACTION_GAP);
        let link = format!("https://chat.whatsapp.com/{code}");
        view.connect_clicked(move |button| {
            crate::pages::new_chat::join_by_link(button, Some(&link));
        });
        card.append(&view);
    }

    fn show_buttons(&self, message: &Message, card: &whatsapp::model::InteractiveCard) {
        use whatsapp::model::InteractiveAction as Action;
        let imp = self.imp();
        while let Some(child) = imp.buttons_box.first_child() {
            imp.buttons_box.remove(&child);
        }
        let cards: Vec<&whatsapp::model::InteractiveCard> = std::iter::once(card).chain(card.carousel.iter()).collect();
        let mut index = 0usize;
        for (number, card) in cards.iter().enumerate() {
            if number > 0 && !card.body.is_empty() {
                let label = gtk::Label::new(Some(&card.body));
                label.set_wrap(true);
                label.set_xalign(0.0);
                label.add_css_class("dimmed");
                imp.buttons_box.append(&label);
            }
            for button in &card.buttons {
                let widget: gtk::Widget = match (&button.url, &button.action) {
                    (Some(url), _) => {
                        let link = gtk::LinkButton::with_label(url, &button.label);
                        link.upcast()
                    }
                    (None, Action::Reply) => {
                        let reply = gtk::Button::with_label(&button.label);
                        let (chat, id, at) = (message.chat.clone(), message.id.clone(), index);
                        reply.connect_clicked(move |reply| {
                            reply.set_sensitive(false);
                            ConversationsApplication::instance().whatsapp().send(whatsapp::backend::Command::ReplyInteractive {
                                chat: chat.clone(),
                                message: id.clone(),
                                button: at,
                                choice: None,
                            });
                        });
                        reply.upcast()
                    }
                    (None, Action::Copy(code)) => {
                        let copy = gtk::Button::with_label(&button.label);
                        copy.set_tooltip_text(Some(&gettext("Copy")));
                        let code = code.clone();
                        copy.connect_clicked(move |copy| {
                            copy.clipboard().set_text(&code);
                            if let Some(window) = ConversationsApplication::instance().window() {
                                window.toast(&gettext("Copied"));
                            }
                        });
                        copy.upcast()
                    }
                    (None, Action::Select(options)) => {
                        let menu = gio::Menu::new();
                        let actions = gio::SimpleActionGroup::new();
                        let choose = gio::SimpleAction::new("choose", Some(glib::VariantTy::UINT32));
                        let (chat, id, at) = (message.chat.clone(), message.id.clone(), index);
                        choose.connect_activate(move |_, value| {
                            if let Some(choice) = value.and_then(|value| value.get::<u32>()) {
                                ConversationsApplication::instance().whatsapp().send(whatsapp::backend::Command::ReplyInteractive {
                                    chat: chat.clone(),
                                    message: id.clone(),
                                    button: at,
                                    choice: Some(choice as usize),
                                });
                            }
                        });
                        actions.add_action(&choose);
                        let mut section = gio::Menu::new();
                        let mut current = None::<String>;
                        for (choice, option) in options.iter().enumerate() {
                            if current.as_deref() != Some(option.section.as_str()) {
                                if current.is_some() {
                                    menu.append_section(None, &section);
                                    section = gio::Menu::new();
                                }
                                current = Some(option.section.clone());
                            }
                            let label = if option.description.is_empty() {
                                option.title.clone()
                            } else {
                                format!("{} — {}", option.title, option.description)
                            };
                            let item = gio::MenuItem::new(Some(&label), None);
                            item.set_action_and_target_value(Some("interactive.choose"), Some(&(choice as u32).to_variant()));
                            section.append_item(&item);
                        }
                        menu.append_section(None, &section);
                        let pick = gtk::MenuButton::new();
                        pick.set_label(&button.label);
                        pick.set_menu_model(Some(&menu));
                        pick.insert_action_group("interactive", Some(&actions));
                        pick.upcast()
                    }
                    (None, Action::Unavailable) => {
                        let unavailable = gtk::Button::with_label(&button.label);
                        unavailable.set_sensitive(false);
                        unavailable.set_tooltip_text(Some(&gettext("Not available on linked devices")));
                        unavailable.upcast()
                    }
                };
                centre(&widget);
                imp.buttons_box.append(&widget);
                index += 1;
            }
        }
        if card.needs_phone {
            let note = gtk::Label::new(Some(&gettext("Part of this message isn’t available on linked devices")));
            note.set_wrap(true);
            note.set_xalign(0.0);
            note.add_css_class("caption");
            note.add_css_class("dimmed");
            imp.buttons_box.append(&note);
        }
        imp.buttons_box.set_visible(imp.buttons_box.first_child().is_some());
    }

    fn watch_voice(&self) {
        let imp = self.imp();
        if imp.voice_handler.borrow().is_some() {
            return;
        }
        let voice = ConversationsApplication::instance().whatsapp().voice();
        let handler = voice.connect_closure(
            "changed",
            false,
            glib::closure_local!(
                #[weak(rename_to = row)]
                self,
                move |_: crate::integrations::Voice| {
                    if let Some(object) = row.object() {
                        let (id, seconds) = {
                            let message = object.message();
                            let seconds = match &message.content {
                                Content::Audio { seconds, .. } => seconds.unwrap_or(0),
                                _ => return,
                            };
                            (message.id.clone(), seconds)
                        };
                        row.update_voice(&id, seconds);
                    }
                }
            ),
        );
        imp.voice_handler.replace(Some(handler));
    }

    fn update_voice(&self, id: &str, seconds: u32) {
        let imp = self.imp();
        let voice = ConversationsApplication::instance().whatsapp().voice();
        let status = voice.status(id);
        let started = crate::integrations::voice_started(&status);
        let playing = crate::integrations::voice_playing(&status);
        let (missing, downloading) = self
            .object()
            .map(|object| {
                let missing = media(&object.message()).and_then(|media| media.path.clone()).is_none_or(|path| !path.is_file());
                (missing, missing && object.progress().is_some())
            })
            .unwrap_or_default();
        if downloading {
            if imp.voice_play_button.child().and_downcast::<adw::Spinner>().is_none() {
                imp.voice_play_button.set_child(Some(&adw::Spinner::new()));
            }
            imp.voice_play_button.set_tooltip_text(Some(&gettext("Downloading…")));
        } else if missing {
            imp.voice_play_button.set_icon_name("folder-download-symbolic");
            imp.voice_play_button.set_tooltip_text(Some(&gettext("Download")));
        } else {
            imp.voice_play_button.set_icon_name(if playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
            imp.voice_play_button.set_tooltip_text(Some(&if playing { gettext("Pause") } else { gettext("Play") }));
        }
        let total = if status.total.is_zero() { seconds } else { status.total.as_secs() as u32 };
        let label = if started {
            summary::duration(status.position.as_secs() as u32)
        } else {
            summary::duration(total)
        };
        imp.voice_time_label.set_label(&label);
        let speed = voice.speed();
        imp.voice_speed_button.set_label(&whatsapp::audio::speed_label(speed));
        imp.voice_speed_button.set_visible(started);
        let fraction = if started && !status.total.is_zero() {
            status.position.as_secs_f32() / status.total.as_secs_f32()
        } else {
            0.0
        };
        imp.bars.borrow_mut().1 = fraction;
        imp.waveform.queue_draw();
    }

    fn toggle_voice(&self, seek: Option<f32>) {
        let Some(object) = self.object() else {
            return;
        };
        let (chat, id, path) = {
            let message = object.message();
            (message.chat.clone(), message.id.clone(), media(&message).and_then(|media| media.path.clone()))
        };
        let client = ConversationsApplication::instance().whatsapp();
        let Some(path) = path else {
            client.retry_download(&chat, &id);
            return;
        };
        let voice = client.voice();
        match seek {
            Some(fraction) => voice.seek(&id, &path, fraction),
            None => {
                if let Some(speed) = client.chat(&chat).and_then(|chat| chat.chat().voice_speed) {
                    voice.set_speed(speed);
                }
                voice.toggle(&id, &path);
                let (from_me, sender) = {
                    let message = object.message();
                    (message.from_me, message.sender.clone())
                };
                if !from_me {
                    client.send(whatsapp::backend::Command::MarkPlayed {
                        chat,
                        message: id,
                        sender,
                        receipts: client.settings().boolean("send-read-receipts"),
                    });
                }
            }
        }
    }

    fn draw_waveform(&self, area: &gtk::DrawingArea, cairo: &gtk::cairo::Context, width: i32, height: i32) {
        let (bars, played) = self.imp().bars.borrow().clone();
        let count = 40usize;
        let level = |index: usize| -> f64 {
            if bars.is_empty() {
                return 0.25;
            }
            let at = index * bars.len() / count;
            (f64::from(bars[at.min(bars.len() - 1)]) / 100.0).clamp(0.12, 1.0)
        };
        let fg = area.color();
        let accent = crate::theme::accent_rgba();
        let step = f64::from(width) / count as f64;
        let bar = (step * 0.6).max(1.5);
        for index in 0..count {
            let h = (level(index) * f64::from(height)).max(3.0);
            let x = index as f64 * step + (step - bar) / 2.0;
            let y = (f64::from(height) - h) / 2.0;
            let color = if (index as f32 + 0.5) / count as f32 <= played { accent } else { fg };
            let alpha = if (index as f32 + 0.5) / count as f32 <= played { 1.0 } else { 0.45 };
            cairo.set_source_rgba(
                f64::from(color.red()),
                f64::from(color.green()),
                f64::from(color.blue()),
                f64::from(color.alpha()) * alpha,
            );
            let r = bar / 2.0;
            cairo.new_sub_path();
            cairo.arc(x + r, y + r, r, std::f64::consts::PI, 0.0);
            cairo.arc(x + r, y + h - r, r, 0.0, std::f64::consts::PI);
            cairo.close_path();
            let _ = cairo.fill();
        }
    }

    fn show_file(&self, object: &MessageObject, icon: &str, name: &str, details: &str, downloaded: bool) {
        let imp = self.imp();
        imp.file_box.set_visible(true);
        imp.file_icon.set_icon_name(Some(icon));
        imp.file_name.set_label(name);
        let details = if object.phone_only() { format!("{details} · {}", gettext("Only on your phone")) } else { details.to_owned() };
        let details = details.as_str();
        let details = match object.progress() {
            Some(percent) if percent > 0 => format!("{details} · {percent}%"),
            Some(_) => format!("{details} · {}", gettext("Downloading…")),
            None => details.to_owned(),
        };
        imp.file_details.set_label(&details);
        imp.file_button.set_visible(object.progress().is_none());
        if downloaded {
            imp.file_button.set_icon_name("document-open-symbolic");
            imp.file_button.set_tooltip_text(Some(&gettext("Open")));
        } else {
            imp.file_button.set_icon_name("folder-download-symbolic");
            imp.file_button.set_tooltip_text(Some(&gettext("Download")));
        }
    }

    fn show_reactions(&self, message: &Message) {
        let imp = self.imp();
        imp.reactions_box.remove_all();
        let client = ConversationsApplication::instance().whatsapp();
        let mut groups: Vec<(String, Vec<&whatsapp::model::Reaction>)> = Vec::new();
        for reaction in message.reactions.iter().filter(|reaction| !reaction.emoji.is_empty()) {
            match groups.iter_mut().find(|(emoji, _)| *emoji == reaction.emoji) {
                Some((_, senders)) => senders.push(reaction),
                None => groups.push((reaction.emoji.clone(), vec![reaction])),
            }
        }
        let pills = (groups.len() as u32).max(1);
        imp.reactions_box.set_min_children_per_line(pills);
        imp.reactions_box.set_max_children_per_line(pills);
        imp.reactions_box.set_visible(!groups.is_empty());
        for (emoji, senders) in groups {
            let mine = senders.iter().any(|reaction| reaction.from_me);
            let names: Vec<String> = senders
                .iter()
                .map(|reaction| if reaction.from_me { gettext("You") } else { client.display_name(&reaction.sender) })
                .collect();
            let key = gtk::Label::new(Some(&emoji));
            let count = gtk::Label::new(Some(&senders.len().to_string()));
            count.add_css_class("caption");
            count.add_css_class("numeric");
            let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            content.set_margin_start(6);
            content.append(&key);
            if senders.len() > 1 {
                content.set_margin_end(8);
                content.append(&count);
            } else {
                content.set_margin_end(6);
            }
            let button = gtk::ToggleButton::new();
            button.add_css_class("circular");
            button.set_child(Some(&content));
            button.set_active(mine);
            button.set_tooltip_text(Some(&match names.as_slice() {
                [one] => gettext("{name} reacted with {emoji}").replace("{name}", one).replace("{emoji}", &emoji),
                _ => gettext("{names} reacted with {emoji}").replace("{names}", &names.join(", ")).replace("{emoji}", &emoji),
            }));
            let id = message.id.clone();
            let chosen = if mine { String::new() } else { emoji.clone() };
            button.connect_clicked(move |button| {
                let _ = button.activate_action("conversation.react", Some(&(id.clone(), chosen.clone()).to_variant()));
            });
            let people: Vec<whatsapp::model::Reaction> = senders.iter().map(|reaction| (*reaction).clone()).collect();
            let open = std::rc::Rc::new(glib::clone!(
                #[weak]
                button,
                move || {
                    let refs: Vec<&whatsapp::model::Reaction> = people.iter().collect();
                    let popover = Self::reaction_popover(&refs);
                    popover.set_parent(&button);
                    popover.connect_closed(|popover| {
                        let popover = popover.clone();
                        glib::idle_add_local_once(move || popover.unparent());
                    });
                    popover.popup();
                }
            ));
            let show = gtk::GestureClick::new();
            show.set_button(gdk::BUTTON_SECONDARY);
            show.set_exclusive(true);
            let on_click = open.clone();
            show.connect_released(move |_, _, _, _| on_click());
            button.add_controller(show);
            let press = gtk::GestureLongPress::new();
            press.set_touch_only(true);
            press.set_exclusive(true);
            press.connect_pressed(move |_, _, _| open());
            button.add_controller(press);
            let child = gtk::FlowBoxChild::new();
            child.set_focusable(false);
            child.add_css_class("tile");
            child.set_child(Some(&button));
            imp.reactions_box.append(&child);
        }
    }

    fn reaction_popover(senders: &[&whatsapp::model::Reaction]) -> gtk::Popover {
        let client = ConversationsApplication::instance().whatsapp();
        let list = gtk::ListBox::new();
        list.add_css_class("navigation-sidebar");
        list.add_css_class("reactors");
        list.set_selection_mode(gtk::SelectionMode::None);
        for reaction in senders {
            let person = if reaction.from_me { client.me_id() } else { reaction.sender.clone() };
            let name = if reaction.from_me { gettext("You") } else { client.display_name(&person) };
            let row = adw::ActionRow::new();
            row.set_title(&glib::markup_escape_text(&name));
            let avatar = adw::Avatar::new(32, Some(&if reaction.from_me { client.me_name() } else { name.clone() }), true);
            crate::components::set_avatar_image(&avatar, client.avatar(&person).as_deref());
            row.add_prefix(&avatar);
            row.set_activatable(true);
            row.set_widget_name(&person);
            list.append(&row);
        }
        let scrolled = gtk::ScrolledWindow::new();
        scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
        scrolled.set_propagate_natural_height(true);
        scrolled.set_max_content_height(280);
        scrolled.set_child(Some(&list));
        let popover = gtk::Popover::new();
        popover.set_width_request(220);
        popover.set_child(Some(&scrolled));
        list.connect_row_activated(glib::clone!(
            #[weak]
            popover,
            move |_, row| {
                let person = row.widget_name().to_string();
                popover.popdown();
                if let Some(window) = ConversationsApplication::instance().window() {
                    crate::actions::chat_info(window.upcast_ref(), &person);
                }
            }
        ));
        popover
    }

    fn open_media(&self) {
        let Some(object) = self.object() else {
            return;
        };
        let (chat, id, path) = {
            let message = object.message();
            (message.chat.clone(), message.id.clone(), media(&message).and_then(|media| media.path.clone()))
        };
        let place = match &object.message().content {
            Content::Location { latitude, longitude, .. } | Content::LiveLocation { latitude, longitude, .. } => Some((*latitude, *longitude)),
            _ => None,
        };
        if let Some((latitude, longitude)) = place {
            let window = self.root().and_downcast::<gtk::Window>();
            let geo = format!("geo:{latitude},{longitude}");
            let web = format!("https://www.openstreetmap.org/?mlat={latitude}&mlon={longitude}#map=17/{latitude}/{longitude}");
            gtk::UriLauncher::new(&geo).launch(window.as_ref(), gio::Cancellable::NONE, move |result| {
                if result.is_err() {
                    gtk::UriLauncher::new(&web).launch(gtk::Window::NONE, gio::Cancellable::NONE, |_| {});
                }
            });
            return;
        }
        if let Content::Contact { vcard, .. } = &object.message().content {
            let client = ConversationsApplication::instance().whatsapp();
            if let Some(chat) = summary::vcard_number(vcard).and_then(|number| client.chat_with_number(&number))
                && let Some(window) = ConversationsApplication::instance().window()
            {
                window.show_chat(&chat);
            }
            return;
        }
        if matches!(object.message().content, Content::StickerPack { .. }) {
            let _ = self.activate_action("conversation.view-pack", Some(&id.to_variant()));
            return;
        }
        if super::media_viewer::viewable(&object.message()) {
            let _ = self.activate_action("conversation.view-media", Some(&id.to_variant()));
            return;
        }
        match path {
            Some(path) => {
                let file = gio::File::for_path(path);
                gtk::FileLauncher::new(Some(&file)).launch(
                    self.root().and_downcast_ref::<gtk::Window>(),
                    gio::Cancellable::NONE,
                    |result| {
                        if let Err(error) = result {
                            log::warn!("could not open the attachment: {error}");
                        }
                    },
                );
            }
            None => ConversationsApplication::instance().whatsapp().retry_download(&chat, &id),
        }
    }

    fn show_menu(&self, x: f64, y: f64) {
        let Some(object) = self.object() else {
            return;
        };
        let message = object.message();
        let id = message.id.clone();
        let target = id.to_variant();
        let menu = gio::Menu::new();

        let reactions = gio::MenuItem::new(None, None);
        reactions.set_attribute_value("custom", Some(&"reactions".to_variant()));
        let top = gio::Menu::new();
        top.append_item(&reactions);
        menu.append_section(None, &top);

        let revoked = matches!(message.content, Content::Revoked);
        let section = gio::Menu::new();
        let add = |menu: &gio::Menu, label: &str, action: &str| {
            let item = gio::MenuItem::new(Some(label), None);
            item.set_action_and_target_value(Some(action), Some(&target));
            menu.append_item(&item);
        };
        if !revoked {
            add(&section, &gettext("_Reply"), "conversation.reply");
        }
        if !revoked && !message.from_me && message.chat.ends_with("@g.us") && !object.is_notice() {
            add(&section, &gettext("Reply _Privately"), "conversation.reply-privately");
        }
        add(&section, &gettext("_Select"), "conversation.select");
        if !summary::copy_text(&message).is_empty() && !revoked {
            add(&section, &gettext("_Copy Text"), "conversation.copy");
        }
        let editable = message.from_me
            && matches!(message.content, Content::Text { .. })
            && whatsapp::util::now() - message.timestamp < EDIT_WINDOW;
        if editable {
            add(&section, &gettext("_Edit"), "conversation.edit");
        }
        let client = ConversationsApplication::instance().whatsapp();
        if !client.extras().edit_history(&message.chat, &message.id).is_empty() {
            add(&section, &gettext("Edit _History"), "conversation.edit-history");
        }
        if media(&message).is_some_and(|media| media.path.is_some()) {
            add(&section, &gettext("_Save As…"), "conversation.save");
        }
        if matches!(message.content, Content::Sticker { .. }) && media(&message).is_some_and(|media| media.path.is_some()) {
            add(&section, &gettext("Add Sticker to _Favorites"), "conversation.save-sticker");
        }
        if !revoked && !object.is_notice() {
            add(&section, &gettext("_Forward…"), "conversation.forward");
            let client = ConversationsApplication::instance().whatsapp();
            let starred = client.is_starred(&message.chat, &message.id);
            add(&section, &if starred { gettext("Uns_tar") } else { gettext("S_tar") }, "conversation.star");
            let pinned = client.pins(&message.chat).iter().any(|pin| pin.id == message.id);
            add(&section, &if pinned { gettext("Un_pin") } else { gettext("_Pin") }, "conversation.pin");
            let kept = client.is_kept(&message.chat, &message.id);
            add(&section, &if kept { gettext("Un_keep in Chat") } else { gettext("_Keep in Chat") }, "conversation.keep");
            if message.from_me {
                add(&section, &gettext("_Info"), "conversation.message-info");
            }
        }
        let remind = gio::Menu::new();
        for (label, minutes) in [
            (gettext("In 15 Minutes"), 15),
            (gettext("In 1 Hour"), 60),
            (gettext("Tomorrow Morning"), -1),
        ] {
            let item = gio::MenuItem::new(Some(&label), None);
            item.set_action_and_target_value(Some("conversation.remind"), Some(&(id.clone(), minutes as i32).to_variant()));
            remind.append_item(&item);
        }
        section.append_submenu(Some(&gettext("_Remind Me")), &remind);
        menu.append_section(None, &section);

        let danger = gio::Menu::new();
        if whatsapp::model::can_delete_for_everyone(&message, whatsapp::util::now()) {
            add(&danger, &gettext("Delete for _Everyone"), "conversation.delete-for-everyone");
        }
        add(&danger, &gettext("_Delete for Me"), "conversation.delete-for-me");
        if !message.from_me && !revoked && !object.is_notice() {
            add(&danger, &gettext("Re_port…"), "conversation.report");
        }
        menu.append_section(None, &danger);
        drop(message);

        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        if !revoked {
            popover.add_child(&self.reaction_picker(&id, &popover), "reactions");
        }
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        popover.set_parent(&*self.imp().bubble);
        let point = self.imp().bubble.compute_point(&*self.imp().bubble, &gtk::graphene::Point::new(x as f32, y as f32));
        if let Some(point) = point {
            popover.set_pointing_to(Some(&gdk::Rectangle::new(point.x() as i32, point.y() as i32, 1, 1)));
        }
        if let Some(old) = self.imp().menu.replace(Some(popover.clone())) {
            old.unparent();
        }
        popover.popup();
    }

    fn reaction_picker(&self, id: &str, popover: &gtk::PopoverMenu) -> gtk::Widget {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        for emoji in quick_reactions() {
            let button = gtk::Button::with_label(&emoji);
            button.add_css_class("flat");
            button.add_css_class("circular");
            button.add_css_class("title-3");
            let target = (id.to_owned(), emoji.to_owned()).to_variant();
            button.connect_clicked(glib::clone!(
                #[weak]
                popover,
                move |button| {
                    popover.popdown();
                    let _ = button.activate_action("conversation.react", Some(&target));
                }
            ));
            row.append(&button);
        }
        let more = gtk::MenuButton::new();
        more.set_icon_name("list-add-symbolic");
        more.set_tooltip_text(Some(&gettext("More Reactions")));
        more.add_css_class("flat");
        more.add_css_class("circular");
        let chooser = gtk::EmojiChooser::new();
        let id = id.to_owned();
        chooser.connect_emoji_picked(glib::clone!(
            #[weak]
            popover,
            #[weak(rename_to = row)]
            self,
            move |_, emoji| {
                popover.popdown();
                let _ = row.activate_action("conversation.react", Some(&(id.clone(), emoji.to_owned()).to_variant()));
            }
        ));
        more.set_popover(Some(&chooser));
        row.append(&more);
        row.upcast()
    }
}

fn fitted(width: u32, height: u32) -> (i32, i32) {
    let (width, height) = (width.max(1) as f64, height.max(1) as f64);
    let scale = (280.0 / width).min(320.0 / height);
    ((width * scale).round().max(80.0) as i32, (height * scale).round().max(60.0) as i32)
}

fn fetch_when_seen(chat: &str, id: &str) {
    thread_local! {
        static ASKED: RefCell<std::collections::HashSet<(String, String)>> = RefCell::default();
    }
    let fresh = ASKED.with(|asked| asked.borrow_mut().insert((chat.to_owned(), id.to_owned())));
    if fresh {
        ConversationsApplication::instance().whatsapp().download(chat, id, true);
    }
}

fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}

fn ics_text(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\n', "\\n")
}

fn ics_stamp(seconds: i64) -> String {
    let stamp = jiff::Timestamp::from_second(seconds)
        .unwrap_or_else(|_| jiff::Timestamp::now())
        .to_zoned(jiff::tz::TimeZone::UTC);
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        stamp.year(),
        stamp.month(),
        stamp.day(),
        stamp.hour(),
        stamp.minute(),
        stamp.second()
    )
}

fn write_event_file(name: &str, description: Option<&str>, start: i64, end: Option<i64>, place: Option<&str>) -> Option<std::path::PathBuf> {
    let dir = std::env::temp_dir().join("conversations-calendar");
    std::fs::create_dir_all(&dir).ok()?;
    let uid = format!("{}-{}@conversations", start, start ^ name.len() as i64);
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_owned(),
        "VERSION:2.0".to_owned(),
        "PRODID:-//Conversations//EN".to_owned(),
        "BEGIN:VEVENT".to_owned(),
        format!("UID:{uid}"),
        format!("DTSTAMP:{}", ics_stamp(whatsapp::util::now())),
        format!("DTSTART:{}", ics_stamp(start)),
        format!("DTEND:{}", ics_stamp(end.filter(|end| *end > start).unwrap_or(start + 3600))),
        format!("SUMMARY:{}", ics_text(name)),
    ];
    if let Some(description) = description {
        lines.push(format!("DESCRIPTION:{}", ics_text(description)));
    }
    if let Some(place) = place {
        lines.push(format!("LOCATION:{}", ics_text(place)));
    }
    lines.extend(["END:VEVENT".to_owned(), "END:VCALENDAR".to_owned()]);
    let path = dir.join(format!("{uid}.ics"));
    std::fs::write(&path, lines.join("\r\n") + "\r\n").ok()?;
    Some(path)
}
