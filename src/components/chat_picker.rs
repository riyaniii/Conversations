use std::cell::RefCell;
use std::collections::BTreeSet;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::glib;

use super::set_avatar_image;
use crate::application::ConversationsApplication;
use crate::integrations::ChatObject;

pub type Picked = Box<dyn Fn(Vec<String>, String, bool)>;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/riyaniii/Conversations/components/chat_picker.ui")]
    pub struct ChatPicker {
        #[template_child]
        pub done_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub message_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub strip_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub options_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub chats_list: TemplateChild<gtk::ListBox>,
        pub chosen: RefCell<BTreeSet<String>>,
        pub checks: RefCell<std::collections::HashMap<String, gtk::CheckButton>>,
        pub picked: RefCell<Option<Picked>>,
        pub needs_message: std::cell::Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ChatPicker {
        const NAME: &'static str = "ConversationsChatPicker";
        type Type = super::ChatPicker;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl ChatPicker {
        #[template_callback]
        fn on_done_clicked(&self) {
            let obj = self.obj();
            let chats: Vec<String> = self.chosen.borrow().iter().cloned().collect();
            if let Some(picked) = self.picked.borrow().as_ref() {
                picked(chats, self.message_row.text().to_string(), self.strip_row.is_active());
            }
            obj.close();
        }

        #[template_callback]
        fn on_cancel_clicked(&self) {
            self.obj().close();
        }

        #[template_callback]
        fn on_search_changed(&self) {
            self.chats_list.invalidate_filter();
        }

        #[template_callback]
        fn on_message_changed(&self) {
            self.obj().update_done();
        }
    }

    impl ObjectImpl for ChatPicker {}
    impl WidgetImpl for ChatPicker {}
    impl AdwDialogImpl for ChatPicker {}
}

glib::wrapper! {
    pub struct ChatPicker(ObjectSubclass<imp::ChatPicker>)
        @extends gtk::Widget, adw::Dialog,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl ChatPicker {
    pub fn forward(picked: impl Fn(Vec<String>, String, bool) + 'static) -> Self {
        let picker = Self::build(gettext("Forward To"), gettext("_Forward"), picked);
        let strip = ConversationsApplication::instance().whatsapp().extras().settings().strip_forward_tag;
        picker.imp().strip_row.set_active(strip);
        picker.imp().strip_row.set_visible(true);
        picker
    }

    pub fn broadcast(picked: impl Fn(Vec<String>, String, bool) + 'static) -> Self {
        let picker = Self::build(gettext("Broadcast Message"), gettext("_Send"), picked);
        picker.imp().needs_message.set(true);
        picker.imp().message_row.set_visible(true);
        picker.add_saved_lists();
        picker
    }

    fn add_saved_lists(&self) {
        let imp = self.imp();
        let client = ConversationsApplication::instance().whatsapp();
        let lists = client.extras().settings().broadcast_lists.clone();
        if !lists.is_empty() {
            let mut names = vec![gettext("None")];
            names.extend(lists.iter().map(|list| list.name.clone()));
            let row = adw::ComboRow::new();
            row.set_title(&gettext("Saved List"));
            row.set_model(Some(&gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>())));
            let delete = gtk::Button::from_icon_name("user-trash-symbolic");
            delete.add_css_class("flat");
            delete.set_valign(gtk::Align::Center);
            delete.set_tooltip_text(Some(&gettext("Delete This List")));
            delete.set_visible(false);
            row.add_suffix(&delete);
            row.connect_selected_notify(glib::clone!(
                #[weak(rename_to = picker)]
                self,
                #[weak]
                delete,
                move |row| {
                    let index = row.selected() as usize;
                    delete.set_visible(index > 0);
                    let Some(list) = index.checked_sub(1).and_then(|index| lists.get(index)) else {
                        return;
                    };
                    for (id, check) in picker.imp().checks.borrow().iter() {
                        check.set_active(list.chats.contains(id));
                    }
                }
            ));
            delete.connect_clicked(glib::clone!(
                #[weak]
                row,
                move |button| {
                    let Some(index) = (row.selected() as usize).checked_sub(1) else {
                        return;
                    };
                    ConversationsApplication::instance().whatsapp().update_extras(|settings| {
                        if index < settings.broadcast_lists.len() {
                            settings.broadcast_lists.remove(index);
                        }
                    });
                    button.set_visible(false);
                    row.set_sensitive(false);
                    row.set_subtitle(&gettext("List deleted"));
                }
            ));
            imp.options_list.prepend(&row);
        }
        let save = adw::ButtonRow::new();
        save.set_title(&gettext("Save Recipients as List…"));
        save.connect_activated(glib::clone!(
            #[weak(rename_to = picker)]
            self,
            move |_| picker.save_list()
        ));
        imp.options_list.append(&save);
    }

    fn save_list(&self) {
        let chats: Vec<String> = self.imp().chosen.borrow().iter().cloned().collect();
        if chats.is_empty() {
            return;
        }
        let dialog = adw::AlertDialog::new(Some(&gettext("Save List")), None);
        let entry = adw::EntryRow::new();
        entry.set_title(&gettext("Name"));
        entry.set_activates_default(true);
        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        list.append(&entry);
        dialog.set_extra_child(Some(&list));
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("save", &gettext("_Save"))]);
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("save"));
        dialog.set_close_response("cancel");
        dialog.connect_response(Some("save"), move |_, _| {
            let name = entry.text().trim().to_owned();
            if name.is_empty() {
                return;
            }
            let chats = chats.clone();
            ConversationsApplication::instance().whatsapp().update_extras(move |settings| {
                settings.broadcast_lists.retain(|list| list.name != name);
                settings.broadcast_lists.push(whatsapp::extras::BroadcastList { name, chats });
            });
            if let Some(window) = ConversationsApplication::instance().window() {
                window.toast(&gettext("List saved"));
            }
        });
        dialog.present(Some(self));
    }

    fn build(title: String, action: String, picked: impl Fn(Vec<String>, String, bool) + 'static) -> Self {
        let picker: Self = glib::Object::new();
        picker.set_title(&title);
        let imp = picker.imp();
        imp.done_button.set_label(&action);
        imp.picked.replace(Some(Box::new(picked)));
        picker.fill();
        picker
    }

    fn fill(&self) {
        let imp = self.imp();
        let client = ConversationsApplication::instance().whatsapp();
        let mut chats: Vec<ChatObject> = client
            .chats()
            .iter::<ChatObject>()
            .flatten()
            .filter(|chat| {
                let data = chat.chat();
                !data.locked && !data.read_only && !data.left
            })
            .collect();
        chats.sort_by_key(|chat| std::cmp::Reverse(chat.chat().last_activity));
        for chat in chats {
            let id = chat.id();
            let name = chat.name();
            let row = adw::ActionRow::new();
            row.set_title(&glib::markup_escape_text(&name));
            row.set_widget_name(&id);
            let avatar = adw::Avatar::new(32, Some(&name), true);
            set_avatar_image(&avatar, chat.avatar().or_else(|| client.avatar(&id)).as_deref());
            row.add_prefix(&avatar);
            let check = gtk::CheckButton::new();
            check.set_valign(gtk::Align::Center);
            check.connect_toggled(glib::clone!(
                #[weak(rename_to = picker)]
                self,
                move |check| {
                    if check.is_active() {
                        picker.imp().chosen.borrow_mut().insert(id.clone());
                    } else {
                        picker.imp().chosen.borrow_mut().remove(&id);
                    }
                    picker.update_done();
                }
            ));
            row.add_suffix(&check);
            row.set_activatable_widget(Some(&check));
            imp.checks.borrow_mut().insert(chat.id(), check.clone());
            imp.chats_list.append(&row);
        }
        imp.chats_list.set_filter_func(glib::clone!(
            #[weak(rename_to = picker)]
            self,
            #[upgrade_or]
            true,
            move |row| {
                let query = picker.imp().search_entry.text().to_lowercase();
                query.is_empty()
                    || row
                        .downcast_ref::<adw::ActionRow>()
                        .is_some_and(|row| row.title().to_lowercase().contains(query.trim()))
            }
        ));
    }

    fn update_done(&self) {
        let imp = self.imp();
        let message_ok = !imp.needs_message.get() || !imp.message_row.text().trim().is_empty();
        imp.done_button.set_sensitive(!imp.chosen.borrow().is_empty() && message_ok);
    }
}
