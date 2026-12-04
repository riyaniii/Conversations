use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};
use whatsapp::backend::Command;
use whatsapp::model::{PictureCrop, PictureSource};

use crate::application::ConversationsApplication;
use crate::integrations::WhatsApp;

const HANDLE: f64 = 18.0;
const MIN_SIDE: f64 = 32.0;

#[derive(Clone, Copy, Default)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[derive(Clone, Copy)]
enum Drag {
    Move,
    Corner(bool, bool),
}

struct State {
    surface: Option<gtk::cairo::ImageSurface>,
    width: u32,
    height: u32,
    turns: u8,
    crop: Rect,
    drag: Option<(Drag, Rect)>,
}

impl State {
    fn turned(&self) -> (f64, f64) {
        if self.turns % 2 == 1 {
            (f64::from(self.height), f64::from(self.width))
        } else {
            (f64::from(self.width), f64::from(self.height))
        }
    }

    fn reset_crop(&mut self) {
        let (w, h) = self.turned();
        self.crop = Rect { x: 0.0, y: 0.0, w, h };
    }

    fn layout(&self, area_w: f64, area_h: f64) -> (f64, f64, f64) {
        let (w, h) = self.turned();
        let scale = (area_w / w).min(area_h / h).min(1.0).max(0.01);
        ((area_w - w * scale) / 2.0, (area_h - h * scale) / 2.0, scale)
    }
}

fn surface(texture: &gdk::Texture) -> Option<gtk::cairo::ImageSurface> {
    let mut downloader = gdk::TextureDownloader::new(texture);
    downloader.set_format(gdk::MemoryFormat::B8g8r8a8Premultiplied);
    let (bytes, stride) = downloader.download_bytes();
    gtk::cairo::ImageSurface::create_for_data(
        bytes.to_vec(),
        gtk::cairo::Format::ARgb32,
        texture.width(),
        texture.height(),
        stride as i32,
    )
    .ok()
}

pub fn edit(parent: &impl IsA<gtk::Widget>, path: PathBuf, done: impl Fn(PathBuf) + 'static) {
    let state = Rc::new(RefCell::new(State {
        surface: None,
        width: 1,
        height: 1,
        turns: 0,
        crop: Rect::default(),
        drag: None,
    }));
    let dialog = adw::Dialog::new();
    dialog.set_title(&gettext("Edit Picture"));
    dialog.set_content_width(720);
    dialog.set_content_height(620);
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);
    let cancel = gtk::Button::with_mnemonic(&gettext("_Cancel"));
    header.pack_start(&cancel);
    let apply = gtk::Button::with_mnemonic(&gettext("_Done"));
    apply.add_css_class("suggested-action");
    apply.set_sensitive(false);
    header.pack_end(&apply);
    toolbar.add_top_bar(&header);

    let area = gtk::DrawingArea::new();
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.set_margin_top(12);
    area.set_margin_bottom(12);
    area.set_margin_start(12);
    area.set_margin_end(12);
    toolbar.set_content(Some(&area));

    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bar.add_css_class("toolbar");
    bar.set_halign(gtk::Align::Center);
    let left = gtk::Button::from_icon_name("object-rotate-left-symbolic");
    left.set_tooltip_text(Some(&gettext("Rotate Left")));
    let right = gtk::Button::from_icon_name("object-rotate-right-symbolic");
    right.set_tooltip_text(Some(&gettext("Rotate Right")));
    let whole = gtk::Button::with_mnemonic(&gettext("_Original"));
    let square = gtk::Button::with_mnemonic(&gettext("_Square"));
    for button in [&left, &right, &whole, &square] {
        button.add_css_class("flat");
        bar.append(button);
    }
    toolbar.add_bottom_bar(&bar);
    dialog.set_child(Some(&toolbar));

    area.set_draw_func(glib::clone!(
        #[strong]
        state,
        move |_, cairo, width, height| {
            let state = state.borrow();
            let Some(picture) = &state.surface else {
                return;
            };
            let (ox, oy, scale) = state.layout(f64::from(width), f64::from(height));
            let (tw, th) = state.turned();
            cairo.save().ok();
            cairo.translate(ox, oy);
            cairo.scale(scale, scale);
            match state.turns % 4 {
                1 => {
                    cairo.translate(tw, 0.0);
                    cairo.rotate(std::f64::consts::FRAC_PI_2);
                }
                2 => {
                    cairo.translate(tw, th);
                    cairo.rotate(std::f64::consts::PI);
                }
                3 => {
                    cairo.translate(0.0, th);
                    cairo.rotate(-std::f64::consts::FRAC_PI_2);
                }
                _ => {}
            }
            let _ = cairo.set_source_surface(picture, 0.0, 0.0);
            let _ = cairo.paint();
            cairo.restore().ok();

            let crop = state.crop;
            let (cx, cy, cw, ch) = (ox + crop.x * scale, oy + crop.y * scale, crop.w * scale, crop.h * scale);
            cairo.set_fill_rule(gtk::cairo::FillRule::EvenOdd);
            cairo.rectangle(ox, oy, tw * scale, th * scale);
            cairo.rectangle(cx, cy, cw, ch);
            cairo.set_source_rgba(0.0, 0.0, 0.0, 0.55);
            let _ = cairo.fill();
            cairo.set_source_rgba(1.0, 1.0, 1.0, 1.0);
            cairo.set_line_width(2.0);
            cairo.rectangle(cx, cy, cw, ch);
            let _ = cairo.stroke();
            for (hx, hy) in [(cx, cy), (cx + cw, cy), (cx, cy + ch), (cx + cw, cy + ch)] {
                cairo.arc(hx, hy, 6.0, 0.0, std::f64::consts::TAU);
                let _ = cairo.fill();
            }
        }
    ));

    let drag = gtk::GestureDrag::new();
    drag.connect_drag_begin(glib::clone!(
        #[strong]
        state,
        #[weak]
        area,
        move |_, x, y| {
            let mut state = state.borrow_mut();
            let (ox, oy, scale) = state.layout(f64::from(area.width()), f64::from(area.height()));
            let crop = state.crop;
            let (cx, cy, cw, ch) = (ox + crop.x * scale, oy + crop.y * scale, crop.w * scale, crop.h * scale);
            let near = |a: f64, b: f64| (a - b).abs() <= HANDLE;
            let corner = [(false, false), (true, false), (false, true), (true, true)]
                .into_iter()
                .find(|(right, bottom)| near(x, if *right { cx + cw } else { cx }) && near(y, if *bottom { cy + ch } else { cy }));
            state.drag = match corner {
                Some((right, bottom)) => Some((Drag::Corner(right, bottom), crop)),
                None if x >= cx && x <= cx + cw && y >= cy && y <= cy + ch => Some((Drag::Move, crop)),
                None => None,
            };
        }
    ));
    drag.connect_drag_update(glib::clone!(
        #[strong]
        state,
        #[weak]
        area,
        move |_, dx, dy| {
            let mut state = state.borrow_mut();
            let Some((kind, start)) = state.drag else {
                return;
            };
            let (_, _, scale) = state.layout(f64::from(area.width()), f64::from(area.height()));
            let (tw, th) = state.turned();
            let (dx, dy) = (dx / scale, dy / scale);
            let mut crop = start;
            match kind {
                Drag::Move => {
                    crop.x = (start.x + dx).clamp(0.0, tw - start.w);
                    crop.y = (start.y + dy).clamp(0.0, th - start.h);
                }
                Drag::Corner(right, bottom) => {
                    if right {
                        crop.w = (start.w + dx).clamp(MIN_SIDE, tw - start.x);
                    } else {
                        let x = (start.x + dx).clamp(0.0, start.x + start.w - MIN_SIDE);
                        crop.w = start.w + (start.x - x);
                        crop.x = x;
                    }
                    if bottom {
                        crop.h = (start.h + dy).clamp(MIN_SIDE, th - start.y);
                    } else {
                        let y = (start.y + dy).clamp(0.0, start.y + start.h - MIN_SIDE);
                        crop.h = start.h + (start.y - y);
                        crop.y = y;
                    }
                }
            }
            state.crop = crop;
            drop(state);
            area.queue_draw();
        }
    ));
    area.add_controller(drag);

    let turn = |by: u8| {
        let (state, area) = (state.clone(), area.clone());
        move |_: &gtk::Button| {
            let mut state = state.borrow_mut();
            state.turns = (state.turns + by) % 4;
            state.reset_crop();
            drop(state);
            area.queue_draw();
        }
    };
    left.connect_clicked(turn(3));
    right.connect_clicked(turn(1));
    whole.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        area,
        move |_| {
            state.borrow_mut().reset_crop();
            area.queue_draw();
        }
    ));
    square.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        area,
        move |_| {
            let mut state = state.borrow_mut();
            let (tw, th) = state.turned();
            let side = tw.min(th);
            state.crop = Rect { x: (tw - side) / 2.0, y: (th - side) / 2.0, w: side, h: side };
            drop(state);
            area.queue_draw();
        }
    ));
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));

    let source = path.clone();
    glib::spawn_future_local(glib::clone!(
        #[strong]
        state,
        #[weak]
        area,
        #[weak]
        apply,
        async move {
            let texture = gio::spawn_blocking(move || gdk::Texture::from_filename(&source).ok()).await.ok().flatten();
            let Some(texture) = texture else {
                return;
            };
            let mut state = state.borrow_mut();
            state.width = texture.width() as u32;
            state.height = texture.height() as u32;
            state.surface = surface(&texture);
            state.reset_crop();
            drop(state);
            apply.set_sensitive(true);
            area.queue_draw();
        }
    ));

    let done = Rc::new(done);
    let waiting = Rc::new(Cell::new(None::<glib::SignalHandlerId>));
    apply.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[strong]
        state,
        move |button| {
            button.set_sensitive(false);
            let client = ConversationsApplication::instance().whatsapp();
            let target = client.next_id();
            let state = state.borrow();
            let crop = PictureCrop {
                x: state.crop.x.round() as u32,
                y: state.crop.y.round() as u32,
                width: state.crop.w.round().max(1.0) as u32,
                height: state.crop.h.round().max(1.0) as u32,
            };
            let handler = client.connect_closure(
                "picture-edited",
                false,
                glib::closure_local!(
                    #[weak]
                    dialog,
                    #[strong]
                    done,
                    #[strong]
                    waiting,
                    move |client: WhatsApp, edited: u64| {
                        if edited != target {
                            return;
                        }
                        if let Some(handler) = waiting.take() {
                            client.disconnect(handler);
                        }
                        match client.take_picture_edit(target) {
                            Some(Ok(path)) => done(path),
                            Some(Err(error)) => {
                                if let Some(window) = ConversationsApplication::instance().window() {
                                    window.toast(&format!("{}: {error}", gettext("Could not edit the picture")));
                                }
                            }
                            None => {}
                        }
                        dialog.close();
                    }
                ),
            );
            waiting.set(Some(handler));
            client.send(Command::ApplyPictureEdit {
                target,
                source: PictureSource::File(path.clone()),
                width: state.width,
                height: state.height,
                crop,
                turns: state.turns,
            });
        }
    ));
    dialog.present(Some(parent));
}
