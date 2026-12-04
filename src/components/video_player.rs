use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;

const HIDE_AFTER: std::time::Duration = std::time::Duration::from_millis(2200);
const SEEK_STEP: i64 = 5_000_000;

fn clock(micros: i64) -> String {
    let seconds = (micros.max(0) / 1_000_000) as u32;
    crate::integrations::summary::duration(seconds)
}

pub struct VideoPlayer {
    pub widget: gtk::Widget,
    pub media: gtk::MediaFile,
}

pub fn toggle(media: &gtk::MediaFile) {
    if media.is_ended() {
        media.seek(0);
        media.play();
    } else {
        media.set_playing(!media.is_playing());
    }
}

pub fn seek_by(media: &gtk::MediaFile, step: i64) {
    let target = (media.timestamp() + step).clamp(0, media.duration().max(0));
    media.seek(target);
}

pub fn seek_step() -> i64 {
    SEEK_STEP
}

pub fn new(path: &Path) -> VideoPlayer {
    let media = gtk::MediaFile::for_filename(path);
    let picture = gtk::Picture::for_paintable(&media);
    picture.set_content_fit(gtk::ContentFit::Contain);
    picture.set_hexpand(true);
    picture.set_vexpand(true);

    let play = gtk::Button::from_icon_name("media-playback-start-symbolic");
    play.add_css_class("flat");
    play.set_tooltip_text(Some(&gettext("Play")));
    let elapsed = gtk::Label::new(Some("0:00"));
    elapsed.add_css_class("numeric");
    let remaining = gtk::Label::new(Some("0:00"));
    remaining.add_css_class("numeric");
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.001);
    scale.set_draw_value(false);
    scale.set_hexpand(true);
    scale.set_width_request(280);
    let mute = gtk::ToggleButton::new();
    mute.set_icon_name("audio-volume-high-symbolic");
    mute.add_css_class("flat");
    mute.set_tooltip_text(Some(&gettext("Mute")));

    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bar.add_css_class("osd");
    bar.add_css_class("toolbar");
    bar.append(&play);
    bar.append(&elapsed);
    bar.append(&scale);
    bar.append(&remaining);
    bar.append(&mute);

    let controls = gtk::Revealer::new();
    controls.set_transition_type(gtk::RevealerTransitionType::Crossfade);
    controls.set_reveal_child(true);
    controls.set_child(Some(&bar));
    controls.set_halign(gtk::Align::Center);
    controls.set_valign(gtk::Align::End);
    controls.set_margin_bottom(18);
    controls.set_margin_start(18);
    controls.set_margin_end(18);

    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&picture));
    overlay.add_overlay(&controls);

    let seeking = Rc::new(Cell::new(false));
    let refresh = {
        let (elapsed, remaining, scale, seeking) = (elapsed.clone(), remaining.clone(), scale.clone(), seeking.clone());
        move |media: &gtk::MediaFile| {
            let (now, total) = (media.timestamp(), media.duration());
            elapsed.set_label(&clock(now));
            remaining.set_label(&format!("−{}", clock(total - now)));
            if !seeking.get() && total > 0 {
                scale.set_value(now as f64 / total as f64);
            }
        }
    };
    let on_time = refresh.clone();
    media.connect_timestamp_notify(move |media| on_time(media));
    media.connect_duration_notify(move |media| refresh(media));
    let play_icon = play.clone();
    media.connect_playing_notify(move |media| {
        let playing = media.is_playing();
        play_icon.set_icon_name(if playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
        play_icon.set_tooltip_text(Some(&if playing { gettext("Pause") } else { gettext("Play") }));
    });
    let mute_media = media.clone();
    mute.connect_toggled(move |mute| {
        mute_media.set_muted(mute.is_active());
        mute.set_icon_name(if mute.is_active() { "audio-volume-muted-symbolic" } else { "audio-volume-high-symbolic" });
    });
    let play_media = media.clone();
    play.connect_clicked(move |_| toggle(&play_media));
    let seek_media = media.clone();
    let seek_flag = seeking.clone();
    scale.connect_change_value(move |_, _, value| {
        seek_flag.set(true);
        let total = seek_media.duration();
        if total > 0 {
            seek_media.seek((value.clamp(0.0, 1.0) * total as f64) as i64);
        }
        seek_flag.set(false);
        glib::Propagation::Proceed
    });

    let click = gtk::GestureClick::new();
    let click_media = media.clone();
    click.connect_released(move |gesture, presses, _, _| {
        if presses == 1 {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            toggle(&click_media);
        }
    });
    picture.add_controller(click);

    let hide_source: Rc<Cell<Option<glib::SourceId>>> = Rc::default();
    let reveal = {
        let (controls, media, hide_source) = (controls.clone(), media.clone(), hide_source.clone());
        move || {
            controls.set_reveal_child(true);
            if let Some(source) = hide_source.take() {
                source.remove();
            }
            let (controls, media, slot) = (controls.clone(), media.clone(), hide_source.clone());
            let id = glib::timeout_add_local_once(HIDE_AFTER, move || {
                slot.set(None);
                if media.is_playing() {
                    controls.set_reveal_child(false);
                }
            });
            hide_source.set(Some(id));
        }
    };
    let motion = gtk::EventControllerMotion::new();
    let on_motion = reveal.clone();
    motion.connect_motion(move |_, _, _| on_motion());
    overlay.add_controller(motion);
    let on_pause = controls.clone();
    media.connect_playing_notify(move |media| {
        if !media.is_playing() {
            on_pause.set_reveal_child(true);
        } else {
            reveal();
        }
    });

    VideoPlayer { widget: overlay.upcast(), media }
}
