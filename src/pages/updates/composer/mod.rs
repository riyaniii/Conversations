mod drawing;
mod sheet;
mod media_status;
mod text_status;

use adw::prelude::*;
use gettextrs::gettext;

pub use sheet::StatusSheet;

pub use media_status::media;
pub use text_status::text;

pub const COLOURS: [u32; 16] = [
    0xFF00_8069,
    0xFF7E_90A3,
    0xFF8B_6990,
    0xFFC1_A03F,
    0xFF54_C265,
    0xFFE2_6B5D,
    0xFF24_83C5,
    0xFF6E_267D,
    0xFF24_3640,
    0xFFAE_8774,
    0xFFF0_B330,
    0xFFFF_8A8C,
    0xFF57_C9FF,
    0xFF26_C4DC,
    0xFF55_7178,
    0xFFC6_9FCC,
];

fn shell(title: &str, content: &impl IsA<gtk::Widget>, bottom: &impl IsA<gtk::Widget>) -> (StatusSheet, adw::HeaderBar) {
    let sheet = StatusSheet::default();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_css_class("status-composer");
    toolbar.set_extend_content_to_top_edge(true);
    toolbar.set_extend_content_to_bottom_edge(true);
    let header = adw::HeaderBar::new();
    header.add_css_class("flat");
    header.set_title_widget(Some(&adw::WindowTitle::new(title, "")));
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(content));
    toolbar.add_bottom_bar(bottom);
    sheet.set_child(Some(&toolbar));
    (sheet, header)
}

fn tool_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("circular");
    button.add_css_class("osd");
    button.set_tooltip_text(Some(tooltip));
    button
}

fn send_button() -> gtk::Button {
    let send = gtk::Button::from_icon_name("mail-send-symbolic");
    send.add_css_class("suggested-action");
    send.add_css_class("circular");
    send.set_size_request(48, 48);
    send.set_tooltip_text(Some(&gettext("Send")));
    send
}

fn audience_chip() -> gtk::Button {
    let content = adw::ButtonContent::new();
    content.set_icon_name("system-users-symbolic");
    content.set_label(&gettext("Status (Contacts)"));
    let chip = gtk::Button::new();
    chip.set_child(Some(&content));
    chip.set_valign(gtk::Align::Center);
    chip.set_tooltip_text(Some(&gettext("Who Can See My Status")));
    chip.connect_clicked(|chip| {
        crate::pages::updates::privacy::open(chip.upcast_ref());
    });
    chip
}
