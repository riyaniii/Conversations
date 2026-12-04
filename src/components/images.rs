use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, graphene, gsk};

const SIDE: u32 = 1280;
const KEPT: usize = 120;

thread_local! {
    static CACHE: RefCell<(HashMap<PathBuf, gdk::Texture>, Vec<PathBuf>)> = RefCell::default();
}

fn cached(path: &Path) -> Option<gdk::Texture> {
    CACHE.with(|cache| cache.borrow().0.get(path).cloned())
}

fn keep(path: PathBuf, texture: gdk::Texture) {
    CACHE.with(|cache| {
        let (map, order) = &mut *cache.borrow_mut();
        if map.insert(path.clone(), texture).is_none() {
            order.push(path);
        }
        while order.len() > KEPT {
            let oldest = order.remove(0);
            map.remove(&oldest);
        }
    });
}

pub async fn load(path: PathBuf) -> Option<gdk::Texture> {
    if let Some(texture) = cached(&path) {
        return Some(texture);
    }
    let source = path.clone();
    let decoded = gio::spawn_blocking(move || {
        let image = image::ImageReader::open(&source).ok()?.with_guessed_format().ok()?.decode().ok()?;
        let image = if image.width().max(image.height()) > SIDE {
            image.resize(SIDE, SIDE, image::imageops::FilterType::Triangle)
        } else {
            image
        };
        let rgba = image.to_rgba8();
        Some((rgba.width(), rgba.height(), rgba.into_raw()))
    })
    .await
    .ok()
    .flatten()?;
    let (width, height, pixels) = decoded;
    let texture = gdk::MemoryTexture::new(
        width as i32,
        height as i32,
        gdk::MemoryFormat::R8g8b8a8,
        &glib::Bytes::from_owned(pixels),
        width as usize * 4,
    )
    .upcast::<gdk::Texture>();
    keep(path, texture.clone());
    Some(texture)
}

pub fn thumbnail(bytes: &[u8]) -> Option<gdk::Texture> {
    gdk::Texture::from_bytes(&glib::Bytes::from(bytes)).ok()
}


mod smooth_imp {
    use super::*;

    #[derive(Default)]
    pub struct SmoothTexture {
        pub texture: std::cell::RefCell<Option<gdk::Texture>>,
        pub sharp: std::cell::RefCell<Option<(i32, i32, gdk::Texture)>>,
        pub pending: std::cell::Cell<Option<(i32, i32)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SmoothTexture {
        const NAME: &'static str = "ConversationsSmoothTexture";
        type Type = super::SmoothTexture;
        type Interfaces = (gdk::Paintable,);
    }

    impl ObjectImpl for SmoothTexture {}

    impl PaintableImpl for SmoothTexture {
        fn intrinsic_width(&self) -> i32 {
            self.texture.borrow().as_ref().map_or(0, |texture| texture.width())
        }

        fn intrinsic_height(&self) -> i32 {
            self.texture.borrow().as_ref().map_or(0, |texture| texture.height())
        }

        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            let Some(texture) = self.texture.borrow().clone() else {
                return;
            };
            let Some(snapshot) = snapshot.downcast_ref::<gtk::Snapshot>() else {
                return;
            };
            let bounds = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
            let scale = super::device_scale();
            let target = ((width * scale).round() as i32, (height * scale).round() as i32);
            if let Some((w, h, sharp)) = self.sharp.borrow().as_ref()
                && (*w, *h) == target
            {
                snapshot.append_scaled_texture(sharp, gsk::ScalingFilter::Linear, &bounds);
                return;
            }
            snapshot.append_scaled_texture(&texture, gsk::ScalingFilter::Trilinear, &bounds);
            let shrinking = target.0 > 0 && target.1 > 0 && target.0 < texture.width() && target.1 < texture.height();
            if shrinking && self.pending.get() != Some(target) {
                self.pending.set(Some(target));
                self.obj().resample(texture, target);
            }
        }
    }
}

fn device_scale() -> f64 {
    let Some(display) = gdk::Display::default() else {
        return 1.0;
    };
    let monitors = display.monitors();
    (0..monitors.n_items())
        .filter_map(|index| monitors.item(index).and_downcast::<gdk::Monitor>())
        .map(|monitor| monitor.scale())
        .fold(1.0, f64::max)
}

glib::wrapper! {
    pub struct SmoothTexture(ObjectSubclass<smooth_imp::SmoothTexture>)
        @implements gdk::Paintable;
}

impl SmoothTexture {
    fn resample(&self, texture: gdk::Texture, target: (i32, i32)) {
        let paintable = self.downgrade();
        resample(texture, target, move |sharp| {
            if let Some(paintable) = paintable.upgrade() {
                paintable.imp().sharp.replace(Some((target.0, target.1, sharp)));
                paintable.invalidate_contents();
            }
        });
    }
}

pub fn resample(texture: gdk::Texture, (width, height): (i32, i32), done: impl FnOnce(gdk::Texture) + 'static) {
    let mut downloader = gdk::TextureDownloader::new(&texture);
    downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, stride) = downloader.download_bytes();
    let (source_width, source_height) = (texture.width() as u32, texture.height() as u32);
    glib::spawn_future_local(async move {
        let resized = gio::spawn_blocking(move || {
            let mut packed = Vec::with_capacity(source_width as usize * source_height as usize * 4);
            for row in bytes.chunks(stride).take(source_height as usize) {
                packed.extend_from_slice(&row[..source_width as usize * 4]);
            }
            let image = image::RgbaImage::from_raw(source_width, source_height, packed)?;
            let resized = image::imageops::resize(&image, width as u32, height as u32, image::imageops::FilterType::Lanczos3);
            Some(resized.into_raw())
        })
        .await
        .ok()
        .flatten();
        if let Some(pixels) = resized {
            let sharp = gdk::MemoryTexture::new(
                width,
                height,
                gdk::MemoryFormat::R8g8b8a8,
                &glib::Bytes::from_owned(pixels),
                width as usize * 4,
            )
            .upcast::<gdk::Texture>();
            done(sharp);
        }
    });
}

pub fn smooth(texture: &gdk::Texture) -> gdk::Paintable {
    let paintable: SmoothTexture = glib::Object::new();
    paintable.imp().texture.replace(Some(texture.clone()));
    paintable.upcast()
}
