#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod chart;
mod curve;
mod details;
mod extras;
mod format;
mod hour;
mod icons;
mod install;
mod live;
mod model;
mod pages;
mod sample;
#[cfg(feature = "shots")]
mod shots;
mod theme;
mod vault;
mod widgets;

use eframe::egui;

pub const NAME: &str = "Atlas Dashboard";

pub fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/atlas.png")).expect("bundled icon is a valid PNG")
}

fn main() -> eframe::Result {
    #[cfg(windows)]
    {
        let has = |flag: &str| std::env::args().any(|a| a == flag);
        if has("--install") {
            std::process::exit(install::install().is_err() as i32);
        }
        if has("--uninstall") {
            std::process::exit(!install::uninstall(has("--quiet")) as i32);
        }
        // Pages can be drawn for review while the app itself is open.
        if !cfg!(feature = "shots") && !install::claim() {
            install::show_open_window();
            return Ok(());
        }
        install::tidy();
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(NAME)
            .with_inner_size([1280.0, 860.0])
            .with_min_inner_size([860.0, 600.0])
            .with_icon(icon()),
        ..Default::default()
    };
    eframe::run_native(NAME, options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
