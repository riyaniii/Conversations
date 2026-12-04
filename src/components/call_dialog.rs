use std::cell::{Cell, RefCell};
use std::time::Instant;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gio, glib};
use whatsapp::backend::Command;
use whatsapp::calls::{CallPhase, CallUpdate};
use whatsapp::model::CallDirection;

use super::set_avatar_image;
use crate::application::ConversationsApplication;
use crate::integrations::WhatsApp;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/components/call_dialog.ui")]
    pub struct CallDialog {
        #[template_child]
        pub view_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub name_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub status_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub participants_box: TemplateChild<gtk::FlowBox>,
        #[template_child]
        pub remote_picture: TemplateChild<gtk::Picture>,
        #[template_child]
        pub local_picture: TemplateChild<gtk::Picture>,
        #[template_child]
        pub controls_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub mute_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub camera_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub screen_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub hand_button: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub reactions_button: TemplateChild<gtk::MenuButton>,
        pub before_screen: RefCell<Option<(Option<String>, bool)>>,
        #[template_child]
        pub devices_button: TemplateChild<gtk::MenuButton>,
        pub devices_handler: RefCell<Option<glib::SignalHandlerId>>,
        pub device_actions: RefCell<Option<gio::SimpleActionGroup>>,
        pub call: RefCell<Option<CallUpdate>>,
        pub syncing: Cell<bool>,
        pub ended: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CallDialog {
        const NAME: &'static str = "ConversationsCallDialog";
        type Type = super::CallDialog;
        type ParentType = adw::Window;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl CallDialog {
        #[template_callback]
        fn on_close_request(&self) -> glib::Propagation {
            if self.ended.get() {
                return glib::Propagation::Proceed;
            }
            let obj = self.obj();
            let incoming = self.call.borrow().as_ref().is_some_and(|call| call.phase == CallPhase::Incoming);
            obj.whatsapp().send(if incoming { Command::DeclineCall } else { Command::HangupCall });
            glib::Propagation::Stop
        }

        #[template_callback]
        fn on_add_clicked(&self) {
            let obj = self.obj();
            crate::pages::new_chat::pick_contacts(&*obj, &gettext("Add to Call"), &gettext("_Add"), |people| {
                ConversationsApplication::instance().whatsapp().send(Command::InviteToCall(people));
            });
        }

        #[template_callback]
        fn on_answer_clicked(&self) {
            self.obj().whatsapp().send(Command::AnswerCall);
        }

        #[template_callback]
        fn on_decline_clicked(&self) {
            self.obj().whatsapp().send(Command::DeclineCall);
        }

        #[template_callback]
        fn on_hangup_clicked(&self) {
            self.obj().whatsapp().send(Command::HangupCall);
        }

        #[template_callback]
        fn on_mute_toggled(&self) {
            if !self.syncing.get() {
                self.obj().whatsapp().send(Command::SetCallMuted(self.mute_button.is_active()));
            }
        }

        #[template_callback]
        fn on_camera_toggled(&self) {
            if !self.syncing.get() {
                self.obj().whatsapp().send(Command::SetCallCamera(self.camera_button.is_active()));
            }
        }

        #[template_callback]
        fn on_hand_toggled(&self) {
            if !self.syncing.get() {
                self.obj().whatsapp().send(Command::SetCallHand(self.hand_button.is_active()));
            }
        }

        #[template_callback]
        fn on_screen_toggled(&self) {
            if self.syncing.get() {
                return;
            }
            let client = self.obj().whatsapp();
            let call = self.call.borrow().clone();
            if self.screen_button.is_active() {
                let previous = call.as_ref().map(|call| (call.camera.clone(), call.camera_on)).unwrap_or((None, false));
                self.before_screen.replace(Some(previous));
                client.send(Command::SetCallCameraDevice(Some(whatsapp::screen::DEVICE.to_owned())));
                client.send(Command::SetCallCamera(true));
            } else {
                let (camera, on) = self.before_screen.take().unwrap_or((None, false));
                client.send(Command::SetCallCameraDevice(camera.filter(|id| id != whatsapp::screen::DEVICE)));
                if !on {
                    client.send(Command::SetCallCamera(false));
                }
            }
        }
    }

    impl ObjectImpl for CallDialog {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.setup_devices();
            glib::timeout_add_seconds_local(
                1,
                glib::clone!(
                    #[weak]
                    obj,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || {
                        obj.update_status();
                        glib::ControlFlow::Continue
                    }
                ),
            );
        }
    }

    impl WidgetImpl for CallDialog {}

    impl Drop for CallDialog {
        fn drop(&mut self) {
            if let Some(handler) = self.devices_handler.take() {
                ConversationsApplication::instance().whatsapp().disconnect(handler);
            }
        }
    }
    impl WindowImpl for CallDialog {}

    impl AdwWindowImpl for CallDialog {}
}

glib::wrapper! {
    pub struct CallDialog(ObjectSubclass<imp::CallDialog>)
        @extends gtk::Widget, gtk::Window, adw::Window,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl Default for CallDialog {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl CallDialog {
    fn whatsapp(&self) -> WhatsApp {
        ConversationsApplication::instance().whatsapp()
    }

    fn setup_devices(&self) {
        let actions = gio::SimpleActionGroup::new();
        for (name, command) in [
            ("microphone", Command::SetCallMicrophone as fn(Option<String>) -> Command),
            ("speaker", Command::SetCallSpeaker),
            ("camera", Command::SetCallCameraDevice),
        ] {
            let action = gio::SimpleAction::new_stateful(name, Some(glib::VariantTy::STRING), &"".to_variant());
            action.connect_activate(move |action, value| {
                let Some(id) = value.and_then(|value| value.get::<String>()) else {
                    return;
                };
                action.set_state(&id.to_variant());
                ConversationsApplication::instance().whatsapp().send(command((!id.is_empty()).then_some(id)));
            });
            actions.add_action(&action);
        }
        self.insert_action_group("call", Some(&actions));
        self.imp().device_actions.replace(Some(actions));
        let client = self.whatsapp();
        let handler = client.connect_closure(
            "call-devices",
            false,
            glib::closure_local!(
                #[weak(rename_to = dialog)]
                self,
                move |_: WhatsApp| dialog.update_devices()
            ),
        );
        self.imp().devices_handler.replace(Some(handler));
        client.send(Command::RefreshCallDevices);
        self.update_devices();
    }

    fn update_devices(&self) {
        let devices = self.whatsapp().call_devices().unwrap_or_default();
        let menu = gio::Menu::new();
        let section = |title: String, action: &str, entries: Vec<(String, String)>| {
            let section = gio::Menu::new();
            let item = gio::MenuItem::new(Some(&gettext("System Default")), None);
            item.set_action_and_target_value(Some(action), Some(&"".to_variant()));
            section.append_item(&item);
            for (id, label) in entries {
                let item = gio::MenuItem::new(Some(&label), None);
                item.set_action_and_target_value(Some(action), Some(&id.to_variant()));
                section.append_item(&item);
            }
            menu.append_section(Some(&title), &section);
        };
        section(gettext("Microphone"), "call.microphone", devices.microphones.iter().map(|d| (d.id.clone(), d.label.clone())).collect());
        section(gettext("Speaker"), "call.speaker", devices.speakers.iter().map(|d| (d.id.clone(), d.label.clone())).collect());
        if self.imp().call.borrow().as_ref().is_some_and(|call| call.video) {
            section(gettext("Camera"), "call.camera", devices.cameras.iter().map(|d| (d.id.clone(), d.label.clone())).collect());
        }
        self.imp().devices_button.set_menu_model(Some(&menu));
    }

    pub fn is_ended(&self) -> bool {
        self.imp().ended.get()
    }

    pub fn update(&self, call: &CallUpdate) {
        let imp = self.imp();
        let client = self.whatsapp();
        let name = client.display_name(&call.chat);
        imp.name_label.set_label(&name);
        imp.avatar.set_text(Some(&name));
        set_avatar_image(&imp.avatar, client.avatar(&call.chat).as_deref());
        self.set_title(Some(&name));

        imp.syncing.set(true);
        imp.mute_button.set_active(call.muted);
        imp.camera_button.set_active(call.camera_on);
        imp.screen_button.set_active(call.camera_on && call.camera.as_deref() == Some(whatsapp::screen::DEVICE));
        imp.syncing.set(false);
        imp.hand_button.set_active(call.group.as_ref().is_some_and(|group| group.my_hand));
        imp.camera_button.set_visible(call.video);
        imp.screen_button.set_visible(call.video);
        let group_call = call.group.is_some() && call.phase == CallPhase::Active;
        imp.hand_button.set_visible(group_call);
        imp.reactions_button.set_visible(group_call);
        if group_call && imp.reactions_button.popover().is_none() {
            imp.reactions_button.set_popover(Some(&self.reactions_popover()));
        }

        let incoming = call.phase == CallPhase::Incoming && call.direction == CallDirection::Incoming;
        imp.controls_stack.set_visible_child_name(if incoming { "incoming" } else { "active" });
        let over = matches!(call.phase, CallPhase::Ended | CallPhase::Failed);
        imp.controls_stack.set_sensitive(!over);
        imp.view_stack
            .set_visible_child_name(if call.remote_video && !over { "video" } else { "voice" });
        imp.local_picture.set_visible(call.camera_on && !over);
        if let Some(group) = imp.device_actions.borrow().clone() {
            for (name, id) in [("microphone", &call.microphone), ("speaker", &call.speaker), ("camera", &call.camera)] {
                group.change_action_state(name, &id.clone().unwrap_or_default().to_variant());
            }
        }
        self.update_participants(call);
        imp.call.replace(Some(call.clone()));
        self.update_status();

        if over && !imp.ended.replace(true) {
            glib::timeout_add_seconds_local_once(
                2,
                glib::clone!(
                    #[weak(rename_to = dialog)]
                    self,
                    move || {
                        dialog.close();
                    }
                ),
            );
        }
    }

    pub fn update_video(&self) {
        let (local, remote) = self.whatsapp().call_textures();
        let imp = self.imp();
        if let Some(local) = local {
            imp.local_picture.set_paintable(Some(&local));
        }
        if let Some(remote) = remote {
            imp.remote_picture.set_paintable(Some(&remote));
        }
    }

    fn reactions_popover(&self) -> gtk::Popover {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        for emoji in ["👍", "❤️", "😂", "😮", "😢", "🙏", "👏"] {
            let button = gtk::Button::with_label(emoji);
            button.add_css_class("flat");
            button.add_css_class("circular");
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |button| {
                    dialog.whatsapp().send(Command::SendCallReaction(emoji.to_owned()));
                    if let Some(popover) = button.ancestor(gtk::Popover::static_type()).and_downcast::<gtk::Popover>() {
                        popover.popdown();
                    }
                }
            ));
            row.append(&button);
        }
        let popover = gtk::Popover::new();
        popover.set_child(Some(&row));
        popover
    }

    fn update_participants(&self, call: &CallUpdate) {
        let imp = self.imp();
        let list = &imp.participants_box;
        list.remove_all();
        let Some(group) = &call.group else {
            list.set_visible(false);
            imp.avatar.set_size(128);
            return;
        };
        imp.avatar.set_size(72);
        let client = self.whatsapp();
        let me = client.me_id();
        let user = |id: &str| id.split(['@', ':']).next().unwrap_or_default().to_owned();
        let mut people: Vec<&whatsapp::calls::Participant> = group
            .participants
            .iter()
            .filter(|person| user(&person.id) != user(&me))
            .collect();
        people.sort_by_key(|person| !person.joined);
        for person in people {
            let name = client.display_name(&person.id);
            let tile = gtk::Box::new(gtk::Orientation::Vertical, 6);
            tile.set_width_request(84);
            let avatar = adw::Avatar::new(48, Some(&name), true);
            set_avatar_image(&avatar, client.avatar(&person.id).as_deref());
            let label = gtk::Label::new(Some(&name));
            label.add_css_class("caption");
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_max_width_chars(12);
            let badge = group
                .reactions
                .iter()
                .find(|(who, _)| user(who) == user(&person.id))
                .map(|(_, emoji)| emoji.clone())
                .or_else(|| group.hands.iter().any(|who| user(who) == user(&person.id)).then(|| "✋".to_owned()));
            let overlay = gtk::Overlay::new();
            overlay.set_halign(gtk::Align::Center);
            overlay.set_child(Some(&avatar));
            if let Some(badge) = badge {
                let mark = gtk::Label::new(Some(&badge));
                mark.add_css_class("title-3");
                mark.set_halign(gtk::Align::End);
                mark.set_valign(gtk::Align::End);
                overlay.add_overlay(&mark);
            }
            tile.append(&overlay);
            tile.append(&label);
            if !person.joined {
                tile.set_opacity(0.5);
                tile.set_tooltip_text(Some(&gettext("Not joined yet")));
            } else if person.video {
                tile.set_tooltip_text(Some(&gettext("Camera on")));
            }
            list.append(&tile);
        }
        list.set_visible(list.first_child().is_some());
    }

    fn update_status(&self) {
        let imp = self.imp();
        let Some(call) = imp.call.borrow().clone() else {
            return;
        };
        let text = match call.phase {
            CallPhase::Placing | CallPhase::Dialing => gettext("Calling…"),
            CallPhase::Ringing => gettext("Ringing…"),
            CallPhase::Incoming if call.group.as_ref().and_then(|group| group.caller.as_ref()).is_some() => {
                let caller = call.group.as_ref().and_then(|group| group.caller.clone()).unwrap_or_default();
                let name = self.whatsapp().display_name(&caller);
                if call.video {
                    gettext("{} is inviting you to a video call").replace("{}", &name)
                } else {
                    gettext("{} is inviting you to a voice call").replace("{}", &name)
                }
            }
            CallPhase::Incoming if call.video => gettext("Incoming Video Call"),
            CallPhase::Incoming => gettext("Incoming Voice Call"),
            CallPhase::Connecting | CallPhase::Accepted => gettext("Connecting…"),
            CallPhase::Active => {
                let seconds = call.started.map(|started| Instant::now().duration_since(started).as_secs()).unwrap_or(0);
                let time = format!("{}:{:02}", seconds / 60, seconds % 60);
                match &call.group {
                    Some(group) => {
                        let joined = group.joined().count() + 1;
                        format!("{time} · {}", gettext("{} in call").replace("{}", &joined.to_string()))
                    }
                    None => time,
                }
            }
            CallPhase::Ended => gettext("Call Ended"),
            CallPhase::Failed => gettext("Call Failed"),
        };
        imp.status_label.set_label(&text);
    }
}
