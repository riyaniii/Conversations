use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib};

use super::drawing::{CAPTION_FONTS, Edits, Layer, PENS, bake};
use super::{audience_chip, send_button, shell, tool_button};
use crate::application::ConversationsApplication;

struct Item {
    path: PathBuf,
    video: bool,
    caption: String,
    edits: Edits,
}

struct Editor {
    items: RefCell<Vec<Item>>,
    current: Cell<usize>,
    layer: Layer,
    picture: gtk::Picture,
    video: gtk::Video,
    stage: gtk::Stack,
    strip: gtk::Box,
    caption: gtk::Entry,
    image_tools: Vec<gtk::Widget>,
    pens: gtk::Box,
    draw: gtk::ToggleButton,
}

fn is_video(path: &std::path::Path) -> bool {
    gio::content_type_guess(Some(path), None::<&[u8]>).0.starts_with("video/")
}

impl Editor {
    fn save_current(&self) {
        let mut items = self.items.borrow_mut();
        if let Some(item) = items.get_mut(self.current.get()) {
            item.caption = self.caption.text().to_string();
            item.edits = self.layer.edits.borrow().clone();
        }
    }

    fn show(self: &Rc<Self>, index: usize) {
        self.save_current();
        self.load(index);
    }

    fn load(self: &Rc<Self>, index: usize) {
        self.current.set(index);
        let items = self.items.borrow();
        let Some(item) = items.get(index) else {
            return;
        };
        self.caption.set_text(&item.caption);
        *self.layer.edits.borrow_mut() = item.edits.clone();
        self.draw.set_active(false);
        if item.video {
            self.video.set_filename(Some(&item.path));
            self.stage.set_visible_child_name("video");
        } else {
            self.video.set_file(None::<&gio::File>);
            match gdk::Texture::from_filename(&item.path) {
                Ok(texture) => {
                    self.layer.set_image_size(f64::from(texture.width()), f64::from(texture.height()));
                    self.picture.set_paintable(Some(&crate::components::images::smooth(&texture)));
                }
                Err(_) => self.picture.set_paintable(None::<&gdk::Paintable>),
            }
            self.stage.set_visible_child_name("picture");
        }
        for tool in &self.image_tools {
            tool.set_sensitive(!item.video);
        }
        drop(items);
        self.layer.area.queue_draw();
        self.refresh_strip();
    }

    fn refresh_strip(self: &Rc<Self>) {
        while let Some(child) = self.strip.first_child() {
            self.strip.remove(&child);
        }
        let items = self.items.borrow();
        for (index, item) in items.iter().enumerate() {
            let thumb = gtk::Picture::new();
            thumb.set_content_fit(gtk::ContentFit::Cover);
            thumb.set_can_shrink(true);
            thumb.set_size_request(44, 44);
            if !item.video {
                thumb.set_filename(Some(&item.path));
            }
            let tall = adw::Clamp::builder()
                .orientation(gtk::Orientation::Vertical)
                .maximum_size(44)
                .tightening_threshold(44)
                .child(&thumb)
                .build();
            let square = adw::Clamp::builder().maximum_size(44).tightening_threshold(44).child(&tall).build();
            let overlay = gtk::Overlay::new();
            overlay.set_overflow(gtk::Overflow::Hidden);
            overlay.set_child(Some(&square));
            if item.video {
                let play = gtk::Image::from_icon_name("media-playback-start-symbolic");
                overlay.add_overlay(&play);
            }
            let button = gtk::ToggleButton::new();
            button.set_child(Some(&overlay));
            button.add_css_class("status-thumb");
            button.set_active(index == self.current.get());
            button.set_tooltip_text(Some(&gettext("Item {}").replace("{}", &(index + 1).to_string())));
            let editor = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(editor) = editor.upgrade() {
                    editor.show(index);
                }
            });
            self.strip.append(&button);
        }
        if items.len() < 30 {
            let add = gtk::Button::from_icon_name("list-add-symbolic");
            add.add_css_class("status-thumb");
            add.add_css_class("osd");
            add.set_tooltip_text(Some(&gettext("Add Photos or Videos")));
            let editor = Rc::downgrade(self);
            add.connect_clicked(move |button| {
                if let Some(editor) = editor.upgrade() {
                    editor.pick_more(button.upcast_ref());
                }
            });
            self.strip.append(&add);
        }
        if items.len() > 1 {
            let remove = gtk::Button::from_icon_name("user-trash-symbolic");
            remove.add_css_class("status-thumb");
            remove.add_css_class("osd");
            remove.set_tooltip_text(Some(&gettext("Remove This Item")));
            let editor = Rc::downgrade(self);
            remove.connect_clicked(move |_| {
                if let Some(editor) = editor.upgrade() {
                    let index = editor.current.get();
                    editor.items.borrow_mut().remove(index);
                    let next = index.min(editor.items.borrow().len().saturating_sub(1));
                    editor.load(next);
                }
            });
            self.strip.append(&remove);
        }
    }

    fn pick_more(self: &Rc<Self>, anchor: &gtk::Widget) {
        let dialog = file_dialog();
        let editor = Rc::downgrade(self);
        dialog.open_multiple(anchor.root().and_downcast_ref::<gtk::Window>(), gio::Cancellable::NONE, move |result| {
            let (Some(editor), Ok(files)) = (editor.upgrade(), result) else {
                return;
            };
            editor.save_current();
            let start = editor.items.borrow().len();
            for file in files.iter::<gio::File>().flatten() {
                if let Some(path) = file.path() {
                    let video = is_video(&path);
                    editor.items.borrow_mut().push(Item { path, video, caption: String::new(), edits: Edits::default() });
                }
            }
            if editor.items.borrow().len() > start {
                editor.load(start);
            }
        });
    }
}

pub fn file_dialog() -> gtk::FileDialog {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(&gettext("Photos and Videos")));
    filter.add_mime_type("image/*");
    filter.add_mime_type("video/*");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    let dialog = gtk::FileDialog::new();
    dialog.set_title(&gettext("Photo or Video Status"));
    dialog.set_filters(Some(&filters));
    dialog
}

pub fn media(parent: &impl IsA<gtk::Widget>, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let layer = Layer::new();
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Contain);
    picture.set_vexpand(true);
    let picture_stage = gtk::Overlay::new();
    picture_stage.set_child(Some(&picture));
    picture_stage.add_overlay(&layer.area);
    let video = gtk::Video::new();
    video.set_autoplay(true);
    video.set_loop(true);
    video.set_vexpand(true);
    let stage = gtk::Stack::new();
    stage.add_named(&picture_stage, Some("picture"));
    stage.add_named(&video, Some("video"));
    stage.add_css_class("status-preview");

    let pens = gtk::Box::new(gtk::Orientation::Vertical, 6);
    pens.add_css_class("status-pens");
    pens.set_halign(gtk::Align::End);
    pens.set_valign(gtk::Align::Center);
    pens.set_margin_end(12);
    pens.set_visible(false);
    let content = gtk::Overlay::new();
    content.set_child(Some(&stage));
    content.add_overlay(&pens);

    let crop = tool_button("object-rotate-right-symbolic", &gettext("Crop and Rotate"));
    let draw = gtk::ToggleButton::new();
    draw.set_icon_name("document-edit-symbolic");
    draw.add_css_class("circular");
    draw.add_css_class("osd");
    draw.set_tooltip_text(Some(&gettext("Draw")));
    let text = gtk::Button::with_label("T");
    text.add_css_class("circular");
    text.add_css_class("osd");
    text.add_css_class("status-font-button");
    text.set_tooltip_text(Some(&gettext("Add Text")));
    let undo = tool_button("edit-undo-symbolic", &gettext("Undo"));
    let hd = gtk::ToggleButton::with_label("HD");
    hd.add_css_class("circular");
    hd.add_css_class("osd");
    hd.add_css_class("caption-heading");
    hd.set_tooltip_text(Some(&gettext("Send in HD")));
    hd.set_active(ConversationsApplication::instance().whatsapp().extras().settings().status_hd_quality);

    let caption = gtk::Entry::new();
    caption.set_placeholder_text(Some(&gettext("Add a caption")));
    caption.set_hexpand(true);
    caption.add_css_class("status-caption-entry");
    let strip = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let strip_scroll = gtk::ScrolledWindow::new();
    strip_scroll.set_vscrollbar_policy(gtk::PolicyType::Never);
    strip_scroll.set_child(Some(&strip));
    let send = send_button();
    let chip = audience_chip();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.append(&chip);
    row.append(&gtk::Box::builder().hexpand(true).build());
    row.append(&send);
    let bottom = gtk::Box::new(gtk::Orientation::Vertical, 12);
    bottom.add_css_class("status-composer-bar");
    bottom.append(&strip_scroll);
    bottom.append(&caption);
    bottom.append(&row);

    let (dialog, header) = shell(&gettext("Photo or Video Status"), &content, &bottom);
    if let Some(toolbar) = header.ancestor(adw::ToolbarView::static_type()) {
        toolbar.add_css_class("media");
    }
    for widget in [hd.upcast_ref::<gtk::Widget>(), undo.upcast_ref(), text.upcast_ref(), draw.upcast_ref(), crop.upcast_ref()] {
        header.pack_end(widget);
    }

    let items = paths
        .into_iter()
        .map(|path| {
            let video = is_video(&path);
            Item { path, video, caption: String::new(), edits: Edits::default() }
        })
        .collect();
    let editor = Rc::new(Editor {
        items: RefCell::new(items),
        current: Cell::new(usize::MAX),
        layer,
        picture,
        video,
        stage,
        strip,
        caption,
        image_tools: vec![crop.clone().upcast(), draw.clone().upcast(), text.clone().upcast(), undo.clone().upcast()],
        pens: pens.clone(),
        draw: draw.clone(),
    });

    for (index, colour) in PENS.iter().enumerate() {
        let swatch = gtk::Button::new();
        swatch.add_css_class("circular");
        swatch.add_css_class("status-pen");
        swatch.add_css_class(&format!("status-pen-{index}"));
        swatch.set_tooltip_text(Some(colour));
        let pen = editor.layer.pen.clone();
        swatch.connect_clicked(move |_| pen.set(index));
        pens.append(&swatch);
    }

    let weak = Rc::downgrade(&editor);
    draw.connect_toggled(move |button| {
        if let Some(editor) = weak.upgrade() {
            editor.layer.drawing.set(button.is_active());
            editor.pens.set_visible(button.is_active());
        }
    });
    let weak = Rc::downgrade(&editor);
    undo.connect_clicked(move |_| {
        if let Some(editor) = weak.upgrade() {
            editor.layer.edits.borrow_mut().undo();
            editor.layer.area.queue_draw();
        }
    });
    let weak = Rc::downgrade(&editor);
    text.connect_clicked(move |button| {
        let Some(editor) = weak.upgrade() else {
            return;
        };
        let prompt = adw::AlertDialog::new(Some(&gettext("Add Text")), None);
        let entry = gtk::Entry::new();
        entry.set_activates_default(true);
        let names: Vec<String> = CAPTION_FONTS.iter().map(|(name, _)| gettext(*name)).collect();
        let fonts = gtk::DropDown::from_strings(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let pens = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        pens.set_halign(gtk::Align::Center);
        for (index, colour) in PENS.iter().enumerate() {
            let swatch = gtk::Button::new();
            swatch.add_css_class("circular");
            swatch.add_css_class("status-pen");
            swatch.add_css_class(&format!("status-pen-{index}"));
            swatch.set_tooltip_text(Some(colour));
            let pen = editor.layer.pen.clone();
            swatch.connect_clicked(move |_| pen.set(index));
            pens.append(&swatch);
        }
        let fields = gtk::Box::new(gtk::Orientation::Vertical, 12);
        fields.append(&entry);
        fields.append(&fonts);
        fields.append(&pens);
        prompt.set_extra_child(Some(&fields));
        prompt.add_responses(&[("cancel", &gettext("_Cancel")), ("add", &gettext("_Add"))]);
        prompt.set_response_appearance("add", adw::ResponseAppearance::Suggested);
        prompt.set_default_response(Some("add"));
        prompt.set_close_response("cancel");
        let weak = Rc::downgrade(&editor);
        prompt.connect_response(Some("add"), move |_, _| {
            let typed = entry.text().trim().to_owned();
            let font = CAPTION_FONTS.get(fonts.selected() as usize).map_or("Sans Bold", |(_, font)| *font);
            if let (Some(editor), false) = (weak.upgrade(), typed.is_empty()) {
                editor.layer.add_caption(&typed, font);
            }
        });
        prompt.present(Some(button));
    });
    let weak = Rc::downgrade(&editor);
    crop.connect_clicked(move |button| {
        let Some(editor) = weak.upgrade() else {
            return;
        };
        let index = editor.current.get();
        let Some(path) = editor.items.borrow().get(index).map(|item| item.path.clone()) else {
            return;
        };
        let weak = Rc::downgrade(&editor);
        crate::components::picture_editor::edit(button, path, move |edited| {
            if let Some(editor) = weak.upgrade() {
                editor.save_current();
                if let Some(item) = editor.items.borrow_mut().get_mut(index) {
                    item.path = edited;
                    item.edits = Edits::default();
                }
                editor.load(index);
            }
        });
    });

    let weak = Rc::downgrade(&editor);
    let post = glib::clone!(
        #[weak]
        dialog,
        #[weak]
        hd,
        move || {
            let Some(editor) = weak.upgrade() else {
                return;
            };
            editor.save_current();
            let client = ConversationsApplication::instance().whatsapp();
            let out = glib::user_cache_dir().join("status-edits");
            let items = std::mem::take(&mut *editor.items.borrow_mut());
            for item in items {
                let path = if !item.video && !item.edits.is_empty() {
                    match bake(&dialog, &item.path, &item.edits, &out) {
                        Ok(path) => path,
                        Err(error) => {
                            log::warn!("could not draw on the status picture: {error}");
                            item.path.clone()
                        }
                    }
                } else {
                    item.path.clone()
                };
                let caption = item.caption.trim().to_owned();
                client.publish_media_status_with(path, (!caption.is_empty()).then_some(caption), hd.is_active());
            }
            dialog.close();
        }
    );
    let on_send = post.clone();
    send.connect_clicked(move |_| on_send());
    editor.caption.connect_activate(move |_| post());

    editor.load(0);
    dialog.present(Some(parent));
    editor.caption.grab_focus();
}
