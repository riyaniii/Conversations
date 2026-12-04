use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use gtk::glib::subclass::Signal;
use whatsapp::model::{CallStatus, Content, Message};

use crate::application::ConversationsApplication;
use crate::components::set_avatar_image;
use crate::components::sidebar_row::SidebarRow;
use crate::integrations::{WhatsApp, summary};

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/pages/calls/page.ui")]
    pub struct CallsPage {
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub list: TemplateChild<gtk::ListBox>,
        pub groups: std::cell::RefCell<Vec<Vec<Message>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CallsPage {
        const NAME: &'static str = "ConversationsCallsPage";
        type Type = super::CallsPage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
            klass.install_action("calls.new-call", None, |page, _, _| crate::pages::new_chat::new_call(page));
            klass.install_action("calls.new-link", None, |page, _, _| page.new_call_link());
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl CallsPage {
        #[template_callback]
        fn on_row_activated(&self, row: &gtk::ListBoxRow) {
            let entries = usize::try_from(row.index()).ok().and_then(|index| self.groups.borrow().get(index).cloned());
            let Some(info) = entries.as_deref().and_then(super::super::info::call_info) else {
                return;
            };
            if let Some(window) = ConversationsApplication::instance().window() {
                window.show_detail(&info);
            }
        }
    }

    impl ObjectImpl for CallsPage {
        fn signals() -> &'static [Signal] {
            static SIGNALS: std::sync::OnceLock<Vec<Signal>> = std::sync::OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("chat-activated").param_types([String::static_type()]).build()])
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            let client = obj.whatsapp();
            for signal in ["call-log-changed", "extras-changed"] {
                client.connect_closure(
                    signal,
                    false,
                    glib::closure_local!(
                        #[weak]
                        obj,
                        move |_: WhatsApp| obj.refresh()
                    ),
                );
            }
            obj.refresh();
        }
    }

    impl WidgetImpl for CallsPage {}
    impl BinImpl for CallsPage {}
}

glib::wrapper! {
    pub struct CallsPage(ObjectSubclass<imp::CallsPage>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl CallsPage {
    fn whatsapp(&self) -> WhatsApp {
        ConversationsApplication::instance().whatsapp()
    }

    fn refresh(&self) {
        let imp = self.imp();
        imp.list.remove_all();
        let mut log = self.whatsapp().call_log();
        log.sort_by_key(|entry| std::cmp::Reverse(entry.timestamp));
        let kind = |entry: &Message| match &entry.content {
            Content::Call { video, status, .. } => Some((entry.chat.clone(), entry.from_me, *video, matches!(status, CallStatus::Missed))),
            _ => None,
        };
        let mut groups: Vec<Vec<Message>> = Vec::new();
        for entry in log.iter() {
            let Some(this) = kind(entry) else { continue };
            match groups.last_mut() {
                Some(group) if kind(&group[0]).as_ref() == Some(&this) && summary::same_day(group[0].timestamp, entry.timestamp) => group.push(entry.clone()),
                _ => groups.push(vec![entry.clone()]),
            }
        }
        let mut shown = Vec::new();
        for group in groups {
            if let Some(row) = self.row(&group[0], group.len()) {
                imp.list.append(&row);
                shown.push(group);
            }
        }
        let groups = shown;
        imp.stack.set_visible_child_name(if groups.is_empty() { "empty" } else { "list" });
        imp.groups.replace(groups);
    }

    fn row(&self, entry: &Message, count: usize) -> Option<gtk::ListBoxRow> {
        let Content::Call { video, status, duration, .. } = &entry.content else {
            return None;
        };
        let client = self.whatsapp();
        let name = client.display_name(&entry.chat);
        let missed = matches!(status, CallStatus::Missed) && !entry.from_me;
        let avatar = adw::Avatar::new(48, Some(&name), true);
        set_avatar_image(&avatar, client.avatar(&entry.chat).as_deref());
        let peek = gtk::GestureClick::new();
        let peek_chat = entry.chat.clone();
        peek.connect_released(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            if let Some(widget) = gesture.widget() {
                crate::actions::chat_info(&widget, &peek_chat);
            }
        });
        avatar.add_controller(peek);
        avatar.set_cursor_from_name(Some("pointer"));
        let title = if count > 1 { format!("{name} ({count})") } else { name.clone() };
        let mut subtitle = summary::day_and_time(entry.timestamp);
        if *duration > 0 && count == 1 {
            subtitle = format!("{subtitle} · {}", summary::duration(*duration as u32));
        }
        let row = SidebarRow::new(&avatar, &title, &subtitle, None);
        if missed {
            if let Some(title) = row.title_line.first_child() {
                title.add_css_class("error");
            }
        }
        let direction = gtk::Image::from_icon_name(if missed {
            "call-missed-symbolic"
        } else if entry.from_me {
            "call-outgoing-symbolic"
        } else {
            "call-incoming-symbolic"
        });
        direction.set_pixel_size(12);
        direction.add_css_class(if missed { "error" } else { "dimmed" });
        direction.set_tooltip_text(Some(&if entry.from_me {
            gettext("Outgoing")
        } else if missed {
            gettext("Missed")
        } else {
            gettext("Incoming")
        }));
        row.title_line.append(&direction);

        if !client.extras().settings().hide_call_buttons {
            let call_back = gtk::Button::from_icon_name(if *video { "camera-video-symbolic" } else { "call-start-symbolic" });
            call_back.add_css_class("flat");
            call_back.add_css_class("call-back");
            call_back.set_tooltip_text(Some(&gettext("Call Back")));
            let (chat, video) = (entry.chat.clone(), *video);
            call_back.connect_clicked(move |button| {
                crate::actions::start_call(button.upcast_ref(), &chat, video);
            });
            row.add_suffix(&call_back);
        }
        Some(row.into_list_row(&entry.chat))
    }

    fn new_call_link(&self) {
        let dialog = adw::AlertDialog::new(
            Some(&gettext("Create Call Link")),
            Some(&gettext("Anyone on WhatsApp with the link can join the call.")),
        );
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("voice", &gettext("_Voice")), ("video", &gettext("Vi_deo"))]);
        dialog.set_response_appearance("video", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("video"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_, response| {
                    let video = match response {
                        "video" => true,
                        "voice" => false,
                        _ => return,
                    };
                    let client = ConversationsApplication::instance().whatsapp();
                    let handler: std::rc::Rc<std::cell::RefCell<Option<glib::SignalHandlerId>>> = std::rc::Rc::default();
                    let id = client.connect_closure(
                        "call-link",
                        false,
                        glib::closure_local!(
                            #[weak]
                            page,
                            #[strong]
                            handler,
                            move |client: crate::integrations::WhatsApp, url: String, token: String, video: bool| {
                                if let Some(id) = handler.take() {
                                    client.disconnect(id);
                                }
                                page.show_call_link(&url, &token, video);
                            }
                        ),
                    );
                    handler.replace(Some(id));
                    client.send(whatsapp::backend::Command::CreateCallLink { video });
                }
            ),
        );
        dialog.present(Some(self));
    }

    fn show_call_link(&self, url: &str, token: &str, video: bool) {
        let dialog = adw::AlertDialog::new(Some(&gettext("Call Link")), Some(url));
        dialog.set_body_use_markup(false);
        dialog.add_responses(&[("close", &gettext("_Close")), ("copy", &gettext("_Copy Link")), ("join", &gettext("_Start Call"))]);
        dialog.set_response_appearance("join", adw::ResponseAppearance::Suggested);
        dialog.set_close_response("close");
        dialog.set_response_enabled("copy", true);
        let (url, token) = (url.to_owned(), token.to_owned());
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_, response| match response {
                    "copy" => {
                        page.clipboard().set_text(&url);
                        if let Some(window) = ConversationsApplication::instance().window() {
                            window.toast(&gettext("Link copied"));
                        }
                    }
                    "join" => ConversationsApplication::instance().whatsapp().join_call_link(&token, video),
                    _ => {}
                }
            ),
        );
        dialog.present(Some(self));
    }
}
