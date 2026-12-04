pub mod attachments;
mod call_dialog;
mod chat_picker;
mod chat_row;
pub mod custom_entry;
pub mod sidebar_row;
pub mod donate;
pub mod images;
pub mod media_viewer;
mod message_info;
mod message_row;
pub mod picture_editor;
pub mod picker;
pub mod video_note_recorder;
pub mod video_player;
pub mod zoom_image;
mod window;

pub use call_dialog::CallDialog;
pub use chat_picker::ChatPicker;
pub use chat_row::ChatRow;
pub use media_viewer::MediaViewer;
pub use message_info::message_info;
pub use message_row::MessageRow;
pub use window::ConversationsWindow;

pub fn build_shortcuts() -> adw::ShortcutsDialog {
    let builder = gtk::Builder::from_resource("/io/github/riyaniii/Conversations/components/shortcuts.ui");
    builder
        .object::<adw::ShortcutsDialog>("shortcuts_dialog")
        .expect("the shortcuts dialog is in the resource")
}

pub fn set_avatar_image(avatar: &adw::Avatar, path: Option<&std::path::Path>) {
    thread_local! {
        static AVATARS: std::cell::RefCell<std::collections::HashMap<std::path::PathBuf, gtk::gdk::Texture>> =
            Default::default();
    }
    let texture = path.and_then(|path| {
        AVATARS.with(|avatars| {
            let mut avatars = avatars.borrow_mut();
            if let Some(texture) = avatars.get(path) {
                return Some(texture.clone());
            }
            let texture = gtk::gdk::Texture::from_filename(path).ok()?;
            avatars.insert(path.to_path_buf(), texture.clone());
            Some(texture)
        })
    });
    avatar.set_custom_image(texture.as_ref());
}

const MODULE: usize = 8;
const QUIET: usize = 2;

pub fn qr_texture(data: &str) -> Option<gtk::gdk::Texture> {
    if data.is_empty() {
        return None;
    }
    let code = qrcode::QrCode::new(data.as_bytes()).ok()?;
    let width = code.width();
    let colors = code.to_colors();
    let side = (width + QUIET * 2) * MODULE;
    let mut pixels = vec![255u8; side * side * 4];
    for (index, color) in colors.iter().enumerate() {
        if *color != qrcode::Color::Dark {
            continue;
        }
        let (mx, my) = (index % width + QUIET, index / width + QUIET);
        for y in my * MODULE..(my + 1) * MODULE {
            for x in mx * MODULE..(mx + 1) * MODULE {
                let at = (y * side + x) * 4;
                pixels[at..at + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
    }
    let texture = gtk::gdk::MemoryTexture::new(
        side as i32,
        side as i32,
        gtk::gdk::MemoryFormat::R8g8b8a8,
        &gtk::glib::Bytes::from_owned(pixels),
        side * 4,
    );
    Some(gtk::prelude::Cast::upcast(texture))
}

pub fn square_jpeg(path: &std::path::Path) -> Option<Vec<u8>> {
    let image = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let side = image.width().min(image.height());
    let square = image.crop_imm((image.width() - side) / 2, (image.height() - side) / 2, side, side);
    let square = square.resize_exact(640, 640, image::imageops::FilterType::Triangle).to_rgb8();
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(&square).ok()?;
    Some(bytes)
}

pub fn append_tile(grid: &gtk::FlowBox, tile: &impl gtk::prelude::IsA<gtk::Widget>) {
    use gtk::prelude::*;
    let child = gtk::FlowBoxChild::new();
    child.set_focusable(false);
    child.add_css_class("tile");
    child.set_child(Some(tile));
    grid.append(&child);
}
