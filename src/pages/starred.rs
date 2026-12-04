use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use whatsapp::backend::Command;

use crate::application::ConversationsApplication;
use crate::components::ChatRow;
use crate::integrations::{WhatsApp, MessageObject};

pub fn starred(parent: &gtk::Widget) {
    let client = ConversationsApplication::instance().whatsapp();
    let dialog = adw::Dialog::new();
    dialog.set_title(&gettext("Starred Messages"));
    dialog.set_content_width(440);
    dialog.set_content_height(600);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    let stack = gtk::Stack::new();
    let empty = adw::StatusPage::new();
    empty.set_icon_name(Some("starred-symbolic"));
    empty.set_title(&gettext("No Starred Messages"));
    empty.set_description(Some(&gettext("Star messages from their menu to find them here")));
    stack.add_named(&empty, Some("empty"));
    let list = gtk::ListBox::new();
    list.add_css_class("navigation-sidebar");
    list.set_valign(gtk::Align::Start);
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
    scrolled.set_child(Some(&list));
    stack.add_named(&scrolled, Some("list"));
    toolbar.set_content(Some(&stack));
    dialog.set_child(Some(&toolbar));

    let fill = glib::clone!(
        #[weak]
        list,
        #[weak]
        stack,
        move |client: &WhatsApp| {
            list.remove_all();
            let mut starred = client.starred();
            starred.sort_by_key(|item| std::cmp::Reverse(item.starred_at));
            stack.set_visible_child_name(if starred.is_empty() { "empty" } else { "list" });
            for item in starred {
                let (chat, id) = (item.message.chat.clone(), item.message.id.clone());
                let row = ChatRow::default();
                row.show_message_hit(&MessageObject::new(item.message, None), "");
                let list_row = gtk::ListBoxRow::new();
                list_row.set_child(Some(&row));
                list_row.set_widget_name(&format!("{chat}\n{id}"));
                list.append(&list_row);
            }
        }
    );
    fill(&client);
    let handler = client.connect_closure("starred-changed", false, glib::closure_local!(move |client: WhatsApp| fill(&client)));
    let handler = std::cell::RefCell::new(Some(handler));
    let watcher = client.clone();
    dialog.connect_closed(move |_| {
        if let Some(handler) = handler.borrow_mut().take() {
            watcher.disconnect(handler);
        }
    });
    list.connect_row_activated(glib::clone!(
        #[weak]
        dialog,
        move |_, row| {
            let name = row.widget_name();
            let Some((chat, id)) = name.split_once('\n') else {
                return;
            };
            if let Some(window) = ConversationsApplication::instance().window() {
                window.show_chat(chat);
                window.jump_to(id);
            }
            dialog.close();
        }
    ));
    client.send(Command::LoadStarred);
    dialog.present(Some(parent));
}
