use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, graphene, gsk};

pub const PENS: [&str; 7] = ["#ffffff", "#000000", "#e53935", "#fdd835", "#43a047", "#1e88e5", "#8e24aa"];

pub const CAPTION_FONTS: [(&str, &str); 5] = [
    ("Bold", "Sans Bold"),
    ("Regular", "Sans"),
    ("Serif", "Serif Bold"),
    ("Script", "Serif Italic"),
    ("Typewriter", "Monospace Bold"),
];

#[derive(Clone)]
pub struct Stroke {
    pub colour: gdk::RGBA,
    pub points: Vec<(f64, f64)>,
}

#[derive(Clone)]
pub struct Caption {
    pub text: String,
    pub font: &'static str,
    pub colour: gdk::RGBA,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Default)]
pub struct Edits {
    pub strokes: Vec<Stroke>,
    pub captions: Vec<Caption>,
}

impl Edits {
    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty() && self.captions.is_empty()
    }

    pub fn undo(&mut self) {
        if self.strokes.pop().is_none() {
            self.captions.pop();
        }
    }
}

const PEN_WIDTH: f64 = 0.012;
const CAPTION_SIZE: f64 = 0.06;

fn image_rect(width: f64, height: f64, image: (f64, f64)) -> (f64, f64, f64, f64) {
    if image.0 <= 0.0 || image.1 <= 0.0 {
        return (0.0, 0.0, width, height);
    }
    let scale = (width / image.0).min(height / image.1);
    let (w, h) = (image.0 * scale, image.1 * scale);
    ((width - w) / 2.0, (height - h) / 2.0, w, h)
}

pub struct Layer {
    pub area: gtk::DrawingArea,
    pub edits: Rc<RefCell<Edits>>,
    pub pen: Rc<Cell<usize>>,
    pub drawing: Rc<Cell<bool>>,
    image: Rc<Cell<(f64, f64)>>,
}

impl Layer {
    pub fn new() -> Self {
        let area = gtk::DrawingArea::new();
        area.set_hexpand(true);
        area.set_vexpand(true);
        let layer = Self {
            area,
            edits: Rc::default(),
            pen: Rc::new(Cell::new(0)),
            drawing: Rc::new(Cell::new(false)),
            image: Rc::new(Cell::new((0.0, 0.0))),
        };
        let (edits, image) = (layer.edits.clone(), layer.image.clone());
        layer.area.set_draw_func(move |_, cairo, width, height| {
            let (x, y, w, h) = image_rect(f64::from(width), f64::from(height), image.get());
            cairo.set_line_cap(gtk::cairo::LineCap::Round);
            cairo.set_line_join(gtk::cairo::LineJoin::Round);
            let edits = edits.borrow();
            for stroke in &edits.strokes {
                cairo.set_source_rgba(f64::from(stroke.colour.red()), f64::from(stroke.colour.green()), f64::from(stroke.colour.blue()), 1.0);
                cairo.set_line_width(PEN_WIDTH * w.min(h));
                for (index, (px, py)) in stroke.points.iter().enumerate() {
                    let (px, py) = (x + px * w, y + py * h);
                    if index == 0 {
                        cairo.move_to(px, py);
                    }
                    cairo.line_to(px, py);
                }
                let _ = cairo.stroke();
            }
            cairo.set_font_size(CAPTION_SIZE * h);
            for caption in &edits.captions {
                let italic = caption.font.contains("Italic");
                let bold = caption.font.contains("Bold");
                let family = caption.font.split(' ').next().unwrap_or("Sans");
                cairo.select_font_face(
                    family,
                    if italic { gtk::cairo::FontSlant::Italic } else { gtk::cairo::FontSlant::Normal },
                    if bold { gtk::cairo::FontWeight::Bold } else { gtk::cairo::FontWeight::Normal },
                );
                let Ok(extents) = cairo.text_extents(&caption.text) else {
                    continue;
                };
                cairo.set_source_rgba(f64::from(caption.colour.red()), f64::from(caption.colour.green()), f64::from(caption.colour.blue()), 1.0);
                cairo.move_to(x + caption.x * w - extents.width() / 2.0, y + caption.y * h + extents.height() / 2.0);
                let _ = cairo.show_text(&caption.text);
            }
        });
        let drag = gtk::GestureDrag::new();
        let moving: Rc<Cell<Option<(usize, f64, f64)>>> = Rc::default();
        let (edits, image, pen, drawing, area) = (
            layer.edits.clone(),
            layer.image.clone(),
            layer.pen.clone(),
            layer.drawing.clone(),
            layer.area.clone(),
        );
        let normalise = {
            let (image, area) = (image.clone(), area.clone());
            move |px: f64, py: f64| {
                let (x, y, w, h) = image_rect(f64::from(area.width()), f64::from(area.height()), image.get());
                (((px - x) / w).clamp(0.0, 1.0), ((py - y) / h).clamp(0.0, 1.0))
            }
        };
        let still_drawing = drawing.clone();
        let begin_normalise = normalise.clone();
        let begin_edits = edits.clone();
        let begin_moving = moving.clone();
        drag.connect_drag_begin(move |_, px, py| {
            let (nx, ny) = begin_normalise(px, py);
            let mut edits = begin_edits.borrow_mut();
            if drawing.get() {
                let colour = gdk::RGBA::parse(PENS[pen.get()]).unwrap_or(gdk::RGBA::WHITE);
                edits.strokes.push(Stroke { colour, points: vec![(nx, ny)] });
                begin_moving.set(None);
            } else {
                let hit = edits
                    .captions
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(_, caption)| (caption.x - nx).abs() < 0.25 && (caption.y - ny).abs() < 0.06)
                    .map(|(index, caption)| (index, caption.x, caption.y));
                begin_moving.set(hit);
            }
        });
        let update_area = area.clone();
        drag.connect_drag_update(move |gesture, dx, dy| {
            let Some((sx, sy)) = gesture.start_point() else {
                return;
            };
            let (nx, ny) = normalise(sx + dx, sy + dy);
            let mut edits = edits.borrow_mut();
            if let Some((index, cx, cy)) = moving.get() {
                let (ox, oy) = normalise(sx, sy);
                if let Some(caption) = edits.captions.get_mut(index) {
                    caption.x = (cx + nx - ox).clamp(0.0, 1.0);
                    caption.y = (cy + ny - oy).clamp(0.0, 1.0);
                }
            } else if let Some(stroke) = edits.strokes.last_mut().filter(|_| still_drawing.get()) {
                stroke.points.push((nx, ny));
            }
            drop(edits);
            update_area.queue_draw();
        });
        layer.area.add_controller(drag);
        layer
    }

    pub fn set_image_size(&self, width: f64, height: f64) {
        self.image.set((width, height));
        self.area.queue_draw();
    }

    pub fn add_caption(&self, text: &str, font: &'static str) {
        let colour = gdk::RGBA::parse(PENS[self.pen.get()]).unwrap_or(gdk::RGBA::WHITE);
        self.edits.borrow_mut().captions.push(Caption { text: text.to_owned(), font, colour, x: 0.5, y: 0.5 });
        self.area.queue_draw();
    }
}

pub fn bake(widget: &impl IsA<gtk::Widget>, source: &Path, edits: &Edits, out_dir: &Path) -> Result<PathBuf, String> {
    let texture = gdk::Texture::from_filename(source).map_err(|error| error.to_string())?;
    let (width, height) = (texture.width() as f32, texture.height() as f32);
    let snapshot = gtk::Snapshot::new();
    let bounds = graphene::Rect::new(0.0, 0.0, width, height);
    snapshot.append_texture(&texture, &bounds);
    let short = width.min(height);
    for stroke in &edits.strokes {
        let builder = gsk::PathBuilder::new();
        for (index, (x, y)) in stroke.points.iter().enumerate() {
            let (x, y) = (*x as f32 * width, *y as f32 * height);
            if index == 0 {
                builder.move_to(x, y);
            }
            builder.line_to(x, y);
        }
        let line = gsk::Stroke::new(PEN_WIDTH as f32 * short);
        line.set_line_cap(gsk::LineCap::Round);
        line.set_line_join(gsk::LineJoin::Round);
        snapshot.append_stroke(&builder.to_path(), &line, &stroke.colour);
    }
    for caption in &edits.captions {
        let layout = widget.as_ref().create_pango_layout(Some(&caption.text));
        let mut font = gtk::pango::FontDescription::from_string(caption.font);
        font.set_absolute_size(f64::from(CAPTION_SIZE as f32 * height) * f64::from(gtk::pango::SCALE));
        layout.set_font_description(Some(&font));
        let (_, logical) = layout.pixel_extents();
        snapshot.save();
        snapshot.translate(&graphene::Point::new(
            caption.x as f32 * width - logical.width() as f32 / 2.0,
            caption.y as f32 * height - logical.height() as f32 / 2.0,
        ));
        snapshot.append_layout(&layout, &caption.colour);
        snapshot.restore();
    }
    let node = snapshot.to_node().ok_or("nothing to draw")?;
    let renderer = widget
        .as_ref()
        .native()
        .and_then(|native| native.renderer())
        .ok_or("the dialog has no renderer")?;
    let baked = renderer.render_texture(node, Some(&bounds));
    std::fs::create_dir_all(out_dir).map_err(|error| error.to_string())?;
    let path = out_dir.join(format!("status-{}.png", glib_now()));
    baked.save_to_png(&path).map_err(|error| error.to_string())?;
    Ok(path)
}

fn glib_now() -> i64 {
    gtk::glib::real_time()
}
