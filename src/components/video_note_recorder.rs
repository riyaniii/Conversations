use std::cell::{Cell, RefCell};
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gst::prelude::*;
use gtk::{gdk, glib};

const LIMIT: u32 = 60;
const SIZE: i32 = 480;

struct Recording {
    pipeline: gst::Pipeline,
    _watch: gst::bus::BusWatchGuard,
    _fd: Option<OwnedFd>,
}

#[derive(Default)]
struct State {
    recording: RefCell<Option<Recording>>,
    path: RefCell<Option<PathBuf>>,
    finishing: Cell<bool>,
    done: Cell<bool>,
    closed: Cell<bool>,
    seconds: Cell<u32>,
}

fn camera_source() -> Result<(String, Option<OwnedFd>), String> {
    if whatsapp::camera_portal::sandboxed() {
        let (fd, target) = whatsapp::camera_portal::pipewire_source(None)?;
        let description = format!("pipewiresrc fd={} {target} do-timestamp=true", fd.as_raw_fd());
        return Ok((description, Some(fd)));
    }
    let (device, _) = whatsapp::camera::cameras()
        .into_iter()
        .next()
        .ok_or_else(|| gettext("No camera is connected"))?;
    Ok((format!("v4l2src device=\"{device}\""), None))
}

fn output_path() -> PathBuf {
    let dir = glib::user_cache_dir().join("video-notes");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("{}.webm", glib::DateTime::now_utc().map(|now| now.to_unix()).unwrap_or_default()))
}

fn describe(source: &str, path: &std::path::Path) -> String {
    format!(
        "{source} ! videoconvert ! aspectratiocrop aspect-ratio=1/1 ! videoscale ! videorate \
         ! video/x-raw,width={SIZE},height={SIZE},framerate=30/1,pixel-aspect-ratio=1/1 ! tee name=split \
         split. ! queue leaky=downstream max-size-buffers=2 ! videoconvert ! gtk4paintablesink name=preview sync=false \
         split. ! queue ! videoconvert ! vp8enc deadline=1 cpu-used=8 target-bitrate=1200000 keyframe-max-dist=60 ! queue ! mux. \
         pulsesrc do-timestamp=true ! audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=1 ! opusenc bitrate=64000 ! queue ! mux. \
         webmmux name=mux ! filesink location=\"{}\"",
        path.display().to_string().replace('"', "")
    )
}

fn format_time(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn stop(state: &State) {
    if let Some(recording) = state.recording.take() {
        let _ = recording.pipeline.set_state(gst::State::Null);
    }
}

fn discard(state: &State) {
    stop(state);
    if let Some(path) = state.path.take() {
        let _ = std::fs::remove_file(path);
    }
}

fn finish(state: &State) {
    if state.finishing.replace(true) {
        return;
    }
    match state.recording.borrow().as_ref() {
        Some(recording) => {
            recording.pipeline.send_event(gst::event::Eos::new());
        }
        None => state.finishing.set(false),
    }
}

pub fn record(parent: &impl IsA<gtk::Widget>, on_done: impl Fn(PathBuf) + 'static) {
    let dialog = adw::Dialog::new();
    dialog.set_title(&gettext("Video Message"));
    dialog.set_content_width(420);
    dialog.set_content_height(560);

    let header = adw::HeaderBar::new();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);

    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_size_request(280, 280);
    picture.set_halign(gtk::Align::Center);
    picture.set_valign(gtk::Align::Center);
    picture.set_overflow(gtk::Overflow::Hidden);
    picture.add_css_class("video-note-preview");

    let time = gtk::Label::new(Some(&format_time(0)));
    time.add_css_class("numeric");
    time.add_css_class("title-4");

    let send = gtk::Button::from_icon_name("mail-send-symbolic");
    send.set_tooltip_text(Some(&gettext("Send")));
    send.add_css_class("suggested-action");
    send.add_css_class("circular");
    send.add_css_class("pill");
    send.set_halign(gtk::Align::Center);
    send.set_sensitive(false);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
    content.set_valign(gtk::Align::Center);
    content.set_margin_top(24);
    content.set_margin_bottom(24);
    content.append(&picture);
    content.append(&time);
    content.append(&send);

    let spinner = adw::Spinner::new();
    spinner.set_size_request(32, 32);
    let failed = adw::StatusPage::new();
    failed.set_icon_name(Some("camera-web-symbolic"));
    failed.set_title(&gettext("Camera Unavailable"));

    let stack = gtk::Stack::new();
    stack.add_named(&spinner, Some("starting"));
    stack.add_named(&content, Some("recording"));
    stack.add_named(&failed, Some("failed"));
    view.set_content(Some(&stack));
    dialog.set_child(Some(&view));

    let state = Rc::new(State::default());
    let on_done = Rc::new(on_done);

    send.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |button| {
            button.set_sensitive(false);
            finish(&state);
        }
    ));

    dialog.connect_closed(glib::clone!(
        #[strong]
        state,
        move |_| {
            state.closed.set(true);
            if !state.done.get() {
                discard(&state);
            }
        }
    ));

    let show_error = glib::clone!(
        #[weak]
        stack,
        #[weak]
        failed,
        move |message: &str| {
            failed.set_description(Some(message));
            stack.set_visible_child_name("failed");
        }
    );

    glib::spawn_future_local(glib::clone!(
        #[weak]
        dialog,
        #[strong]
        state,
        async move {
            let source = gtk::gio::spawn_blocking(camera_source).await;
            let (source, fd) = match source {
                Ok(Ok(source)) => source,
                Ok(Err(error)) => {
                    show_error(&error);
                    return;
                }
                Err(_) => {
                    show_error(&gettext("The camera could not be opened"));
                    return;
                }
            };
            if state.closed.get() {
                return;
            }
            if let Err(error) = gst::init() {
                show_error(&error.to_string());
                return;
            }
            let path = output_path();
            let pipeline = match gst::parse::launch(&describe(&source, &path))
                .map_err(|error| error.to_string())
                .and_then(|element| element.downcast::<gst::Pipeline>().map_err(|_| String::new()))
            {
                Ok(pipeline) => pipeline,
                Err(error) => {
                    log::warn!("video message pipeline: {error}");
                    show_error(&gettext("Recording video messages needs GStreamer's VP8, Opus and PipeWire plugins"));
                    return;
                }
            };
            if let Some(paintable) = pipeline
                .by_name("preview")
                .map(|sink| sink.property::<gdk::Paintable>("paintable"))
            {
                picture.set_paintable(Some(&paintable));
            }
            let Some(bus) = pipeline.bus() else {
                return;
            };
            let watch_error = show_error.clone();
            let watch = bus.add_watch_local(glib::clone!(
                #[weak]
                dialog,
                #[strong]
                state,
                #[strong]
                on_done,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move |_, message| {
                    match message.view() {
                        gst::MessageView::Eos(_) => {
                            stop(&state);
                            if let Some(path) = state.path.take() {
                                state.done.set(true);
                                on_done(path);
                            }
                            dialog.close();
                            return glib::ControlFlow::Break;
                        }
                        gst::MessageView::Error(error) => {
                            log::warn!("video message: {}", error.error());
                            discard(&state);
                            watch_error(&error.error().to_string());
                            return glib::ControlFlow::Break;
                        }
                        _ => {}
                    }
                    glib::ControlFlow::Continue
                }
            ));
            let Ok(watch) = watch else {
                return;
            };
            if pipeline.set_state(gst::State::Playing).is_err() {
                show_error(&gettext("The camera could not be opened"));
                let _ = pipeline.set_state(gst::State::Null);
                return;
            }
            state.path.replace(Some(path));
            state.recording.replace(Some(Recording {
                pipeline,
                _watch: watch,
                _fd: fd,
            }));
            stack.set_visible_child_name("recording");
            send.set_sensitive(true);
            glib::timeout_add_seconds_local(
                1,
                glib::clone!(
                    #[weak]
                    time,
                    #[strong]
                    state,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || {
                        if state.recording.borrow().is_none() || state.finishing.get() {
                            return glib::ControlFlow::Break;
                        }
                        let seconds = state.seconds.get() + 1;
                        state.seconds.set(seconds);
                        time.set_label(&format_time(seconds));
                        if seconds >= LIMIT {
                            finish(&state);
                            return glib::ControlFlow::Break;
                        }
                        glib::ControlFlow::Continue
                    }
                ),
            );
        }
    ));

    dialog.present(Some(parent));
}
