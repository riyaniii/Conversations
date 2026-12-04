use adw::prelude::*;

pub struct SidebarRow {
    pub row: gtk::Grid,
    pub title_line: gtk::Box,
}

impl SidebarRow {
    pub fn new(front: &impl IsA<gtk::Widget>, title: &str, subtitle: &str, end: Option<&str>) -> Self {
        let row = gtk::Grid::new();
        row.set_column_spacing(12);
        row.set_row_spacing(4);
        row.set_margin_top(9);
        row.set_margin_bottom(9);
        front.set_valign(gtk::Align::Center);
        row.attach(front, 0, 0, 1, 2);

        let title_line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        title_line.set_valign(gtk::Align::End);
        let title_label = gtk::Inscription::new(Some(title));
        title_label.set_hexpand(true);
        title_label.set_xalign(0.0);
        title_label.set_text_overflow(gtk::InscriptionOverflow::EllipsizeEnd);
        title_label.set_nat_chars(999);
        title_line.append(&title_label);
        if let Some(end) = end {
            let end = gtk::Label::new(Some(end));
            end.add_css_class("caption");
            end.add_css_class("dimmed");
            end.add_css_class("numeric");
            title_line.append(&end);
        }
        row.attach(&title_line, 1, 0, 1, 1);

        let subtitle_line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        subtitle_line.set_valign(gtk::Align::Start);
        let subtitle_label = gtk::Inscription::new(Some(subtitle));
        subtitle_label.set_hexpand(true);
        subtitle_label.set_xalign(0.0);
        subtitle_label.set_text_overflow(gtk::InscriptionOverflow::EllipsizeEnd);
        subtitle_label.set_nat_chars(999);
        subtitle_label.add_css_class("dimmed");
        subtitle_line.append(&subtitle_label);
        row.attach(&subtitle_line, 1, 1, 1, 1);
        Self { row, title_line }
    }

    pub fn add_suffix(&self, widget: &impl IsA<gtk::Widget>) {
        widget.set_valign(gtk::Align::Center);
        self.row.attach(widget, 2, 0, 1, 2);
    }

    pub fn into_list_row(self, name: &str) -> gtk::ListBoxRow {
        let list_row = gtk::ListBoxRow::new();
        list_row.set_child(Some(&self.row));
        list_row.set_widget_name(name);
        list_row
    }
}

pub fn status_avatar(avatar: &adw::Avatar, total: usize, unseen: usize) -> gtk::Overlay {
    avatar.set_size(40);
    avatar.set_halign(gtk::Align::Center);
    avatar.set_valign(gtk::Align::Center);
    let ring = gtk::DrawingArea::new();
    ring.set_content_width(48);
    ring.set_content_height(48);
    ring.set_draw_func(move |area, cairo, width, height| {
        let (cx, cy) = (width as f64 / 2.0, height as f64 / 2.0);
        let radius = cx.min(cy) - 1.5;
        let accent = adw::StyleManager::default().accent_color_rgba();
        let seen = area.color();
        cairo.set_line_width(2.0);
        let count = total.max(1);
        let gap = if count > 1 { 0.12 } else { 0.0 };
        let step = std::f64::consts::TAU / count as f64;
        for index in 0..count {
            let colour = if index >= count - unseen.min(count) { accent } else { seen.with_alpha(0.3) };
            cairo.set_source_rgba(colour.red() as f64, colour.green() as f64, colour.blue() as f64, colour.alpha() as f64);
            let start = -std::f64::consts::FRAC_PI_2 + index as f64 * step + gap / 2.0;
            cairo.arc(cx, cy, radius, start, start + step - gap);
            let _ = cairo.stroke();
        }
    });
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&ring));
    overlay.add_overlay(avatar);
    overlay
}

pub fn with_add_badge(avatar: &impl IsA<gtk::Widget>) -> gtk::Overlay {
    let badge = gtk::Image::from_icon_name("list-add-symbolic");
    badge.add_css_class("add-badge");
    badge.set_pixel_size(12);
    badge.set_halign(gtk::Align::End);
    badge.set_valign(gtk::Align::End);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(avatar));
    overlay.add_overlay(&badge);
    overlay
}

