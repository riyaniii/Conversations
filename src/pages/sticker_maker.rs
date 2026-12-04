use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};
use whatsapp::backend::Command;
use whatsapp::model::{StickerCrop, StickerSourceInspection, StickerSourceKind};

use crate::application::ConversationsApplication;
use crate::components::images;
use crate::integrations::WhatsApp;

const MAX_SECONDS: f64 = 10.0;

fn whatsapp() -> WhatsApp {
    ConversationsApplication::instance().whatsapp()
}

fn toast(message: &str) {
    if let Some(window) = ConversationsApplication::instance().window() {
        window.toast(message);
    }
}

fn kind_of(path: &Path) -> StickerSourceKind {
    let (content, _) = gio::content_type_guess(Some(path), None);
    let mime = gio::content_type_get_mime_type(&content).map(|mime| mime.to_string()).unwrap_or_default();
    if mime.starts_with("video/") {
        return StickerSourceKind::Video;
    }
    if mime == "image/gif" {
        return StickerSourceKind::Animated;
    }
    if mime == "image/webp" {
        let head = std::fs::read(path).map(|bytes| bytes.into_iter().take(64).collect::<Vec<_>>()).unwrap_or_default();
        if whatsapp::animation::webp_moves(&head) {
            return StickerSourceKind::Animated;
        }
    }
    StickerSourceKind::Static
}

pub fn open(parent: &impl IsA<gtk::Widget>, chat: Option<String>) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(&gettext("Pictures, GIFs and Videos")));
    filter.add_mime_type("image/*");
    filter.add_mime_type("video/*");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    let dialog = gtk::FileDialog::new();
    dialog.set_title(&gettext("Make a Sticker"));
    dialog.set_filters(Some(&filters));
    let parent = parent.clone().upcast::<gtk::Widget>();
    dialog.open(
        parent.root().and_downcast_ref::<gtk::Window>(),
        gio::Cancellable::NONE,
        move |result| {
            let Some(path) = result.ok().and_then(|file| file.path()) else {
                return;
            };
            let kind = kind_of(&path);
            let cache = whatsapp().sticker_maker_dir();
            glib::spawn_future_local(async move {
                let inspected = gio::spawn_blocking(move || {
                    let _ = std::fs::create_dir_all(&cache);
                    whatsapp::backend::sticker_maker::inspect_media(&path, kind, &cache)
                })
                .await;
                match inspected {
                    Ok(Ok(inspection)) => editor(&parent, inspection, chat),
                    Ok(Err(error)) => toast(&format!("{}: {error}", gettext("Could not use that file"))),
                    Err(_) => {}
                }
            });
        },
    );
}

fn editor(parent: &gtk::Widget, inspection: StickerSourceInspection, chat: Option<String>) {
    let engine = whatsapp();
    engine.reset_sticker_maker();
    let dialog = adw::Dialog::new();
    dialog.set_title(&gettext("Make a Sticker"));
    dialog.set_content_width(480);
    dialog.set_content_height(720);
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    let create = gtk::Button::with_mnemonic(&gettext("_Create"));
    create.add_css_class("suggested-action");
    header.pack_end(&create);
    toolbar.add_top_bar(&header);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
    let stack = gtk::Stack::new();
    let area = gtk::DrawingArea::new();
    area.set_size_request(320, 320);
    area.set_halign(gtk::Align::Center);
    stack.add_named(&area, Some("crop"));
    let result = gtk::Picture::new();
    result.set_size_request(256, 256);
    result.add_css_class("sticker-result");
    stack.add_named(&result, Some("result"));
    let spinner = adw::Spinner::new();
    spinner.set_size_request(48, 48);
    stack.add_named(&spinner, Some("working"));
    content.append(&stack);

    let options = gtk::ListBox::new();
    options.add_css_class("boxed-list");
    options.set_selection_mode(gtk::SelectionMode::None);
    let video = inspection.kind == StickerSourceKind::Video;
    let length = f64::from(inspection.duration_secs.unwrap_or(0.0));
    let start = adw::SpinRow::with_range(0.0, length.max(0.1), 0.5);
    start.set_title(&gettext("Start (Seconds)"));
    start.set_digits(1);
    let duration = adw::SpinRow::with_range(0.5, MAX_SECONDS, 0.5);
    duration.set_title(&gettext("Length (Seconds)"));
    duration.set_digits(1);
    duration.set_value(length.min(MAX_SECONDS).max(0.5));
    let sound = adw::SwitchRow::new();
    sound.set_title(&gettext("Keep the Sound"));
    if video {
        options.append(&start);
        options.append(&duration);
        if inspection.has_audio {
            options.append(&sound);
        }
    }
    let pack = adw::EntryRow::new();
    pack.set_title(&gettext("Pack Name"));
    pack.set_text("Conversations");
    options.append(&pack);
    let emojis = adw::EntryRow::new();
    emojis.set_title(&gettext("Emoji"));
    emojis.set_text("😀");
    options.append(&emojis);
    content.append(&options);

    let actions = gtk::Box::new(gtk::Orientation::Vertical, 12);
    actions.set_halign(gtk::Align::Center);
    let send = gtk::Button::with_mnemonic(&gettext("_Send to Chat"));
    send.add_css_class("pill");
    send.add_css_class("suggested-action");
    send.set_visible(false);
    let favorite = gtk::Button::with_mnemonic(&gettext("Add to _Favorites"));
    favorite.add_css_class("pill");
    favorite.set_visible(false);
    actions.append(&send);
    actions.append(&favorite);
    content.append(&actions);

    let clamp = adw::Clamp::new();
    clamp.set_margin_top(12);
    clamp.set_margin_bottom(18);
    clamp.set_margin_start(12);
    clamp.set_margin_end(12);
    clamp.set_child(Some(&content));
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);
    scrolled.set_child(Some(&clamp));
    toolbar.set_content(Some(&scrolled));
    dialog.set_child(Some(&toolbar));

    let (width, height) = (f64::from(inspection.width.max(1)), f64::from(inspection.height.max(1)));
    let side = width.min(height);
    let crop = Rc::new(Cell::new(((width - side) / 2.0, (height - side) / 2.0, side)));
    let picture: Rc<RefCell<Option<gtk::cairo::ImageSurface>>> = Rc::default();
    let layout = move |area_w: f64, area_h: f64| {
        let scale = (area_w / width).min(area_h / height);
        ((area_w - width * scale) / 2.0, (area_h - height * scale) / 2.0, scale)
    };
    area.set_draw_func(glib::clone!(
        #[strong]
        picture,
        #[strong]
        crop,
        move |_, cairo, w, h| {
            let (ox, oy, scale) = layout(f64::from(w), f64::from(h));
            if let Some(surface) = picture.borrow().as_ref() {
                cairo.save().ok();
                cairo.translate(ox, oy);
                cairo.scale(scale * width / f64::from(surface.width()), scale * height / f64::from(surface.height()));
                let _ = cairo.set_source_surface(surface, 0.0, 0.0);
                let _ = cairo.paint();
                cairo.restore().ok();
            }
            let (x, y, s) = crop.get();
            let (cx, cy, cs) = (ox + x * scale, oy + y * scale, s * scale);
            cairo.set_fill_rule(gtk::cairo::FillRule::EvenOdd);
            cairo.rectangle(ox, oy, width * scale, height * scale);
            cairo.rectangle(cx, cy, cs, cs);
            cairo.set_source_rgba(0.0, 0.0, 0.0, 0.55);
            let _ = cairo.fill();
            cairo.set_source_rgba(1.0, 1.0, 1.0, 1.0);
            cairo.set_line_width(2.0);
            cairo.rectangle(cx, cy, cs, cs);
            let _ = cairo.stroke();
            cairo.arc(cx + cs, cy + cs, 6.0, 0.0, std::f64::consts::TAU);
            let _ = cairo.fill();
        }
    ));
    let drag = gtk::GestureDrag::new();
    let grab: Rc<Cell<Option<(bool, (f64, f64, f64))>>> = Rc::default();
    drag.connect_drag_begin(glib::clone!(
        #[strong]
        crop,
        #[strong]
        grab,
        #[weak]
        area,
        move |_, px, py| {
            let (ox, oy, scale) = layout(f64::from(area.width()), f64::from(area.height()));
            let (x, y, s) = crop.get();
            let (cx, cy, cs) = (ox + x * scale, oy + y * scale, s * scale);
            let corner = (px - (cx + cs)).abs() <= 18.0 && (py - (cy + cs)).abs() <= 18.0;
            let inside = px >= cx && px <= cx + cs && py >= cy && py <= cy + cs;
            grab.set((corner || inside).then_some((corner, (x, y, s))));
        }
    ));
    drag.connect_drag_update(glib::clone!(
        #[strong]
        crop,
        #[strong]
        grab,
        #[weak]
        area,
        move |_, dx, dy| {
            let Some((corner, (x, y, s))) = grab.get() else {
                return;
            };
            let (_, _, scale) = layout(f64::from(area.width()), f64::from(area.height()));
            let (dx, dy) = (dx / scale, dy / scale);
            let next = if corner {
                let grown = (s + dx.max(dy)).clamp(32.0, (width - x).min(height - y));
                (x, y, grown)
            } else {
                ((x + dx).clamp(0.0, width - s), (y + dy).clamp(0.0, height - s), s)
            };
            crop.set(next);
            area.queue_draw();
        }
    ));
    area.add_controller(drag);

    let preview = inspection.preview.clone();
    glib::spawn_future_local(glib::clone!(
        #[strong]
        picture,
        #[weak]
        area,
        async move {
            let texture = gio::spawn_blocking(move || gdk::Texture::from_filename(&preview).ok()).await.ok().flatten();
            if let Some(texture) = texture {
                let mut downloader = gdk::TextureDownloader::new(&texture);
                downloader.set_format(gdk::MemoryFormat::B8g8r8a8Premultiplied);
                let (bytes, stride) = downloader.download_bytes();
                let surface = gtk::cairo::ImageSurface::create_for_data(
                    bytes.to_vec(),
                    gtk::cairo::Format::ARgb32,
                    texture.width(),
                    texture.height(),
                    stride as i32,
                )
                .ok();
                picture.replace(surface);
                area.queue_draw();
            }
        }
    ));

    let source = inspection.source.clone();
    let kind = inspection.kind;
    let transparent = inspection.transparent;
    create.connect_clicked(glib::clone!(
        #[weak]
        stack,
        #[weak]
        options,
        move |button| {
            let (x, y, s) = crop.get();
            button.set_sensitive(false);
            options.set_sensitive(false);
            stack.set_visible_child_name("working");
            whatsapp().send(Command::CreateSticker {
                source: source.clone(),
                kind,
                crop: StickerCrop { x: x.round() as u32, y: y.round() as u32, side: s.round().max(1.0) as u32 },
                transparent,
                trim_start: start.value() as f32,
                trim_duration: duration.value() as f32,
                include_audio: sound.is_active(),
                pack_name: pack.text().trim().to_owned(),
                emojis: emojis.text().split_whitespace().map(str::to_owned).collect(),
            });
        }
    ));
    let created: Rc<RefCell<Option<PathBuf>>> = Rc::default();
    let handler = engine.connect_closure(
        "sticker-maker",
        false,
        glib::closure_local!(
            #[weak]
            stack,
            #[weak]
            result,
            #[weak]
            send,
            #[weak]
            favorite,
            #[weak]
            create,
            #[weak]
            options,
            #[strong]
            created,
            #[strong]
            chat,
            move |client: WhatsApp| match client.sticker_created() {
                Some(Ok(path)) => {
                    stack.set_visible_child_name("result");
                    let shown = path.clone();
                    glib::spawn_future_local(async move {
                        if let Some(texture) = images::load(shown).await {
                            result.set_paintable(Some(&crate::components::images::smooth(&texture)));
                        }
                    });
                    created.replace(Some(path));
                    send.set_visible(chat.is_some());
                    favorite.set_visible(true);
                }
                Some(Err(error)) => {
                    toast(&format!("{}: {error}", gettext("Could not make the sticker")));
                    stack.set_visible_child_name("crop");
                    create.set_sensitive(true);
                    options.set_sensitive(true);
                }
                None => {}
            }
        ),
    );
    let handler = RefCell::new(Some(handler));
    dialog.connect_closed(move |_| {
        if let Some(handler) = handler.borrow_mut().take() {
            whatsapp().disconnect(handler);
        }
        whatsapp().reset_sticker_maker();
    });
    send.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[strong]
        created,
        move |_| {
            if let (Some(chat), Some(path)) = (chat.as_ref(), created.borrow().clone()) {
                whatsapp().send_sticker(chat, path, None);
            }
            dialog.close();
        }
    ));
    favorite.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            if let Some(path) = created.borrow().clone() {
                whatsapp().send(Command::AddCreatedStickerToWhatsApp(path));
            }
            dialog.close();
        }
    ));
    dialog.present(Some(parent));
}
