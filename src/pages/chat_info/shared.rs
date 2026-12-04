use std::cell::RefCell;

use adw::prelude::*;
use gtk::glib;

use super::ChatInfoDialog;
use crate::integrations::WhatsApp;

pub fn push(dialog: &ChatInfoDialog, title: &str, content: &impl IsA<gtk::Widget>) -> adw::HeaderBar {
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(content));
    dialog.push(&adw::NavigationPage::new(&toolbar, title));
    header
}

pub fn empty(icon: &str, title: &str) -> adw::StatusPage {
    let page = adw::StatusPage::new();
    page.set_icon_name(Some(icon));
    page.set_title(title);
    page.add_css_class("compact");
    page
}

pub fn scrolled(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
    scrolled.set_vexpand(true);
    scrolled.set_child(Some(child));
    scrolled
}

pub fn boxed_list() -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    list.set_valign(gtk::Align::Start);
    list
}

pub fn clamped(child: &impl IsA<gtk::Widget>) -> adw::Clamp {
    let clamp = adw::Clamp::new();
    clamp.set_child(Some(child));
    clamp.set_margin_top(12);
    clamp.set_margin_bottom(12);
    clamp.set_margin_start(12);
    clamp.set_margin_end(12);
    clamp
}

pub fn disconnect_on_destroy(widget: &impl IsA<gtk::Widget>, client: WhatsApp, handler: glib::SignalHandlerId) {
    let handler = RefCell::new(Some(handler));
    widget.connect_destroy(move |_| {
        if let Some(handler) = handler.borrow_mut().take() {
            client.disconnect(handler);
        }
    });
}
