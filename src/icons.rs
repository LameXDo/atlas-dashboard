//! Game pictures from gumtune.net. Each is downloaded once and then kept on disk.
use crate::{live::Api, theme::*, vault};
use eframe::egui::{self, pos2, Align2, Color32, ColorImage, Rect, TextureHandle, Ui};
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::mpsc::{channel, Receiver, Sender},
};

const SITE: &str = "https://gumtune.net";
/// Twice the largest size shown, so they stay sharp on scaled screens.
const SIZE: u32 = 96;

pub struct Icons {
    /// None while loading, or when there is no such picture.
    ready: RefCell<HashMap<String, Option<TextureHandle>>>,
    wanted: Sender<String>,
    loaded: Receiver<(String, ColorImage)>,
}

/// "7-Pronged Cog" to "7_pronged_cog", the way gumtune names its files.
pub fn file_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out
}

pub fn item(name: &str) -> String {
    format!("{}/{}", if name.to_lowercase().contains("planter") { "planters" } else { "items" }, file_name(name))
}

fn decode(png: &[u8]) -> Option<ColorImage> {
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(2048), Some(2048));
    reader.limits(limits);
    let small = reader.decode().ok()?.resize(SIZE, SIZE, image::imageops::FilterType::Triangle).to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], &small))
}

fn load(site: &Api, path: &str) -> Option<ColorImage> {
    let file = format!("icons/{}.png", path.replace('/', "-"));
    if let Some(image) = std::fs::read(vault::folder().join(&file)).ok().and_then(|b| decode(&b)) {
        return Some(image);
    }
    let bytes = site.picture(&format!("{path}.png"))?;
    let image = decode(&bytes)?;
    // If this fails it is simply downloaded again next time.
    let _ = vault::write(&file, &bytes);
    Some(image)
}

impl Icons {
    pub fn new(ctx: egui::Context) -> Self {
        let (wanted, inbox) = channel::<String>();
        let (outbox, loaded) = channel();
        std::thread::spawn(move || {
            let site = Api::new(SITE);
            for path in inbox {
                if let Some(image) = load(&site, &path) {
                    if outbox.send((path, image)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            }
        });
        Self { ready: Default::default(), wanted, loaded }
    }

    /// Draws a picture inside `rect`, or the first letter of `name` without one.
    pub fn draw(&self, ui: &Ui, rect: Rect, path: &str, name: &str) {
        let mut ready = self.ready.borrow_mut();
        for (path, image) in self.loaded.try_iter() {
            let texture = ui.ctx().load_texture(&path, image, egui::TextureOptions::LINEAR);
            ready.insert(path, Some(texture));
        }
        if !ui.is_rect_visible(rect) {
            return;
        }
        let texture = ready.entry(path.to_owned()).or_insert_with(|| {
            // The other side only stops when the app does.
            let _ = self.wanted.send(path.to_owned());
            None
        });
        if let Some(t) = texture {
            let size = t.size_vec2() * (rect.width() / t.size_vec2().max_elem());
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(t.id(), Rect::from_center_size(rect.center(), size), uv, Color32::WHITE);
        } else {
            ui.painter().rect_filled(rect, 8, RAISED);
            let letter: String = name.chars().find(|c| c.is_alphanumeric()).into_iter().collect();
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, letter, semi(rect.height() * 0.42), MUTED);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_the_site() {
        assert_eq!(item("7-Pronged Cog"), "items/7_pronged_cog");
        assert_eq!(item("Blue Clay Planter"), "planters/blue_clay_planter");
        assert_eq!(file_name("../x"), "_x");
    }

    #[test]
    fn broken_pictures_are_ignored() {
        assert!(decode(b"not a png").is_none());
        assert_eq!(decode(include_bytes!("../assets/atlas.png")).unwrap().size, [96, 96]);
    }
}
