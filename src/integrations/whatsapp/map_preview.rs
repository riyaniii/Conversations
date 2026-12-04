use std::io::Read;
use std::path::{Path, PathBuf};

const TILE: i64 = 256;
const ZOOM: u32 = 15;
const WIDTH: i64 = 480;
const HEIGHT: i64 = 240;
const USER_AGENT: &str = "Conversations/0.1 (GNOME desktop client)";

fn world_pixel(latitude: f64, longitude: f64) -> (f64, f64) {
    let scale = (TILE as f64) * f64::from(1u32 << ZOOM);
    let x = (longitude + 180.0) / 360.0 * scale;
    let lat = latitude.clamp(-85.0511, 85.0511).to_radians();
    let y = (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0 * scale;
    (x, y)
}

fn fetch_tile(x: i64, y: i64) -> Result<image::RgbaImage, String> {
    let limit = 1i64 << ZOOM;
    let x = x.rem_euclid(limit);
    if !(0..limit).contains(&y) {
        return Ok(image::RgbaImage::from_pixel(TILE as u32, TILE as u32, image::Rgba([170, 211, 223, 255])));
    }
    let url = format!("https://tile.openstreetmap.org/{ZOOM}/{x}/{y}.png");
    let response = crate::proxy::agent()
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(2 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    image::load_from_memory(&bytes)
        .map(|tile| tile.to_rgba8())
        .map_err(|error| error.to_string())
}

pub fn cached(cache_dir: &Path, latitude: f64, longitude: f64) -> PathBuf {
    cache_dir.join("maps").join(format!("{ZOOM}-{latitude:.5}-{longitude:.5}.jpg"))
}

pub fn render(cache_dir: &Path, latitude: f64, longitude: f64) -> Result<PathBuf, String> {
    let path = cached(cache_dir, latitude, longitude);
    if path.is_file() {
        return Ok(path);
    }
    let (center_x, center_y) = world_pixel(latitude, longitude);
    let left = center_x.round() as i64 - WIDTH / 2;
    let top = center_y.round() as i64 - HEIGHT / 2;
    let mut canvas = image::RgbaImage::new(WIDTH as u32, HEIGHT as u32);
    for tile_y in top.div_euclid(TILE)..=(top + HEIGHT - 1).div_euclid(TILE) {
        for tile_x in left.div_euclid(TILE)..=(left + WIDTH - 1).div_euclid(TILE) {
            let tile = fetch_tile(tile_x, tile_y)?;
            image::imageops::overlay(&mut canvas, &tile, tile_x * TILE - left, tile_y * TILE - top);
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    image::DynamicImage::ImageRgba8(canvas)
        .to_rgb8()
        .save_with_format(&path, image::ImageFormat::Jpeg)
        .map_err(|error| error.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_origin_lands_in_the_middle_of_the_world() {
        let (x, y) = world_pixel(0.0, 0.0);
        let half = (TILE as f64) * f64::from(1u32 << ZOOM) / 2.0;
        assert!((x - half).abs() < 1e-6);
        assert!((y - half).abs() < 1e-6);
    }

    #[test]
    fn the_cache_name_rounds_coordinates() {
        let path = cached(Path::new("/c"), 52.520008, 13.404954);
        assert_eq!(path, PathBuf::from("/c/maps/15-52.52001-13.40495.jpg"));
    }
}
