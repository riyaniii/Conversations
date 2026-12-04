use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;

use super::{COLOURS, audience_chip, send_button, shell, tool_button};
use crate::application::ConversationsApplication;
use crate::integrations::summary;

const FONTS: [(i32, &str, &str); 6] = [
    (6, "status-font-bold", "Bold"),
    (0, "status-font-plain", "Regular"),
    (2, "status-font-script", "Script"),
    (8, "status-font-display", "Display"),
    (10, "status-font-mono", "Typewriter"),
    (9, "status-font-heavy", "Heavy"),
];

struct State {
    colour: Cell<usize>,
    font: Cell<usize>,
    recording: Cell<bool>,
    watch: RefCell<Option<glib::SignalHandlerId>>,
}

fn swap_class(widget: &impl IsA<gtk::Widget>, old: &str, new: &str) {
    widget.remove_css_class(old);
    widget.add_css_class(new);
}

pub fn text(parent: &impl IsA<gtk::Widget>) {
    let state = Rc::new(State {
        colour: Cell::new(0),
        font: Cell::new(0),
        recording: Cell::new(false),
        watch: RefCell::default(),
    });
    let canvas = adw::Bin::new();
    canvas.add_css_class("status-canvas");
    canvas.add_css_class("status-colour-0");

    let view = gtk::TextView::new();
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_justification(gtk::Justification::Center);
    view.set_valign(gtk::Align::Center);
    view.set_hexpand(true);
    view.add_css_class("title-1");
    view.add_css_class(FONTS[0].1);
    view.set_left_margin(24);
    view.set_right_margin(24);
    let placeholder = gtk::Label::new(Some(&gettext("Type a status")));
    placeholder.add_css_class("title-1");
    placeholder.add_css_class(FONTS[0].1);
    placeholder.add_css_class("dimmed");
    placeholder.set_can_target(false);

    let recording = gtk::Box::new(gtk::Orientation::Vertical, 12);
    recording.set_valign(gtk::Align::Center);
    let mic = gtk::Image::from_icon_name("audio-input-microphone-symbolic");
    mic.set_pixel_size(64);
    let elapsed = gtk::Label::new(Some("0:00"));
    elapsed.add_css_class("title-1");
    elapsed.add_css_class("numeric");
    recording.append(&mic);
    recording.append(&elapsed);

    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    let writing = gtk::Overlay::new();
    writing.set_child(Some(&view));
    writing.add_overlay(&placeholder);
    stack.add_named(&writing, Some("text"));
    stack.add_named(&recording, Some("voice"));
    canvas.set_child(Some(&stack));

    let emoji = tool_button("face-smile-symbolic", &gettext("Emoji"));
    let chooser = gtk::EmojiChooser::new();
    chooser.set_parent(&emoji);
    emoji.connect_clicked(glib::clone!(
        #[weak]
        chooser,
        move |_| chooser.popup()
    ));
    chooser.connect_emoji_picked(glib::clone!(
        #[weak]
        view,
        move |_, picked| {
            view.buffer().insert_at_cursor(picked);
            view.grab_focus();
        }
    ));
    let font = gtk::MenuButton::new();
    font.set_child(Some(&gtk::Label::new(Some("T"))));
    font.add_css_class("circular");
    font.add_css_class("osd");
    font.add_css_class("status-font-button");
    font.set_tooltip_text(Some(&gettext("Font")));
    let palette = gtk::MenuButton::new();
    palette.set_icon_name("color-select-symbolic");
    palette.add_css_class("circular");
    palette.add_css_class("osd");
    palette.set_tooltip_text(Some(&gettext("Background Colour")));

    let send = send_button();
    let chip = audience_chip();
    let bar = gtk::CenterBox::new();
    bar.set_margin_top(12);
    bar.set_margin_bottom(12);
    bar.set_margin_start(12);
    bar.set_margin_end(12);
    bar.set_start_widget(Some(&chip));
    bar.set_end_widget(Some(&send));

    let (dialog, header) = shell(&gettext("Text Status"), &canvas, &bar);
    for button in [palette.upcast_ref::<gtk::Widget>(), font.upcast_ref(), emoji.upcast_ref()] {
        header.pack_end(button);
    }

    let refresh_send = glib::clone!(
        #[weak]
        view,
        #[weak]
        send,
        #[strong]
        state,
        move || {
            let empty = view.buffer().char_count() == 0;
            let (icon, tooltip) = if state.recording.get() {
                ("mail-send-symbolic", gettext("Send Voice Status"))
            } else if empty {
                ("audio-input-microphone-symbolic", gettext("Record Voice Status"))
            } else {
                ("mail-send-symbolic", gettext("Send"))
            };
            send.set_icon_name(icon);
            send.set_tooltip_text(Some(&tooltip));
        }
    );
    refresh_send();
    view.buffer().connect_changed(glib::clone!(
        #[weak]
        placeholder,
        #[strong]
        refresh_send,
        move |buffer| {
            placeholder.set_visible(buffer.char_count() == 0);
            refresh_send();
        }
    ));
    let swatches = gtk::FlowBox::new();
    swatches.set_selection_mode(gtk::SelectionMode::None);
    swatches.set_min_children_per_line(4);
    swatches.set_max_children_per_line(4);
    swatches.set_column_spacing(6);
    swatches.set_row_spacing(6);
    let colours = gtk::Popover::new();
    colours.set_child(Some(&swatches));
    palette.set_popover(Some(&colours));
    for index in 0..COLOURS.len() {
        let swatch = gtk::Button::new();
        swatch.add_css_class("circular");
        swatch.add_css_class("status-swatch");
        swatch.add_css_class(&format!("status-colour-{index}"));
        swatch.connect_clicked(glib::clone!(
            #[weak]
            canvas,
            #[weak]
            colours,
            #[strong]
            state,
            move |_| {
                let old = format!("status-colour-{}", state.colour.get());
                state.colour.set(index);
                swap_class(&canvas, &old, &format!("status-colour-{index}"));
                colours.popdown();
            }
        ));
        crate::components::append_tile(&swatches, &swatch);
    }
    let list = gtk::ListBox::new();
    list.add_css_class("navigation-sidebar");
    list.set_selection_mode(gtk::SelectionMode::None);
    for (_, class, name) in FONTS {
        let label = gtk::Label::new(Some(&gettext(name)));
        label.add_css_class(class);
        label.add_css_class("title-4");
        label.set_margin_top(4);
        label.set_margin_bottom(4);
        label.set_margin_start(6);
        label.set_margin_end(6);
        label.set_xalign(0.0);
        list.append(&label);
    }
    let fonts = gtk::Popover::new();
    fonts.set_child(Some(&list));
    font.set_popover(Some(&fonts));
    list.connect_row_activated(glib::clone!(
        #[weak]
        view,
        #[weak]
        placeholder,
        #[weak]
        fonts,
        #[strong]
        state,
        move |_, row| {
            let index = row.index().max(0) as usize;
            let old = FONTS[state.font.get()].1;
            state.font.set(index);
            let new = FONTS[index].1;
            swap_class(&view, old, new);
            swap_class(&placeholder, old, new);
            fonts.popdown();
        }
    ));

    let stop_watching = glib::clone!(
        #[strong]
        state,
        move || {
            if let Some(id) = state.watch.borrow_mut().take() {
                ConversationsApplication::instance().whatsapp().voice().disconnect(id);
            }
        }
    );
    send.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        view,
        #[weak]
        stack,
        #[weak]
        elapsed,
        #[weak]
        emoji,
        #[weak]
        font,
        #[strong]
        state,
        #[strong]
        refresh_send,
        #[strong]
        stop_watching,
        move |_| {
            let client = ConversationsApplication::instance().whatsapp();
            let voice = client.voice();
            if state.recording.get() {
                state.recording.set(false);
                stop_watching();
                match voice.finish_recording() {
                    Some(Ok(samples)) if !samples.is_empty() => {
                        client.publish_voice_status(samples, COLOURS[state.colour.get()]);
                        dialog.close();
                    }
                    Some(Err(error)) => {
                        if let Some(window) = ConversationsApplication::instance().window() {
                            window.toast(&format!("{}: {error}", gettext("Could not record")));
                        }
                        stack.set_visible_child_name("text");
                    }
                    _ => stack.set_visible_child_name("text"),
                }
                emoji.set_sensitive(true);
                font.set_sensitive(true);
                refresh_send();
                return;
            }
            let buffer = view.buffer();
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).trim().to_owned();
            if !text.is_empty() {
                client.publish_text_status(text, COLOURS[state.colour.get()], FONTS[state.font.get()].0);
                dialog.close();
                return;
            }
            voice.start_recording();
            state.recording.set(true);
            stack.set_visible_child_name("voice");
            elapsed.set_label("0:00");
            emoji.set_sensitive(false);
            font.set_sensitive(false);
            refresh_send();
            let id = voice.connect_closure(
                "changed",
                false,
                glib::closure_local!(
                    #[weak]
                    elapsed,
                    move |voice: crate::integrations::Voice| {
                        if let Some((_, time, None)) = voice.recording() {
                            elapsed.set_label(&summary::duration(time.as_secs() as u32));
                        }
                    }
                ),
            );
            state.watch.replace(Some(id));
        }
    ));
    dialog.connect_closed(glib::clone!(
        #[strong]
        state,
        #[strong]
        stop_watching,
        move |_| {
            stop_watching();
            if state.recording.replace(false) {
                ConversationsApplication::instance().whatsapp().voice().cancel_recording();
            }
        }
    ));
    dialog.connect_unrealize(glib::clone!(
        #[weak]
        chooser,
        move |_| chooser.unparent()
    ));
    dialog.present(Some(parent));
    view.grab_focus();
}
