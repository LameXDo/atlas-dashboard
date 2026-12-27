//! "Atlas-Dashboard-Setup.exe": downloads the newest release from GitHub and
//! has it install itself. `--quiet` does the same without a window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[allow(dead_code)]
mod theme;

use eframe::egui::{self, pos2, vec2, Align2, Context, CursorIcon, Key, Rect, Sense, Stroke, StrokeKind, Ui, ViewportCommand};
use egui_phosphor::regular as ph;
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::Duration,
};
use theme::*;

const NAME: &str = "Atlas Dashboard";
const DOWNLOAD: &str = "https://github.com/LameXDo/atlas-dashboard/releases/latest/download/Atlas-Dashboard.exe";
/// Far more than the app needs. Anything bigger is not the app.
const LARGEST: u64 = 100 << 20;

const OFFLINE: &str = "Couldn't reach GitHub. Check your internet and try again.";
const MISSING: &str = "GitHub doesn't have the download right now. Try again later.";
const BROKEN: &str = "The download didn't finish. Try again.";
const NOT_SAVED: &str = "Couldn't save the download. Check that the disk isn't full.";
const BLOCKED: &str = "Windows didn't let the app install. Your antivirus may have blocked it.";

#[derive(Clone, PartialEq, Debug)]
enum Step {
    Ready,
    /// From 0 to 1.
    Loading(f32),
    Installing,
    /// True when an older version is still open.
    Done(bool),
    Failed(&'static str),
}

fn source() -> String {
    #[cfg(feature = "shots")]
    if let Ok(url) = std::env::var("ATLAS_DOWNLOAD") {
        return url;
    }
    DOWNLOAD.to_owned()
}

fn installed() -> Option<PathBuf> {
    #[cfg(feature = "shots")]
    if let Some(home) = std::env::var_os("ATLAS_HOME").map(PathBuf::from) {
        return Some(home.join("app").join(format!("{NAME}.exe")));
    }
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs").join(NAME).join(format!("{NAME}.exe")))
}

fn download(url: &str, to: &Path, progress: &dyn Fn(f32)) -> Result<(), &'static str> {
    let tls = native_tls::TlsConnector::new().map_err(|_| OFFLINE)?;
    let agent = ureq::AgentBuilder::new()
        .https_only(!cfg!(any(test, feature = "shots")))
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(30))
        .user_agent("atlas-setup/1.0")
        .tls_connector(Arc::new(tls))
        .build();
    let reply = agent.get(url).call().map_err(|e| match e {
        ureq::Error::Status(..) => MISSING,
        _ => OFFLINE,
    })?;
    let total: u64 = reply.header("Content-Length").and_then(|v| v.parse().ok()).filter(|n| (1..=LARGEST).contains(n)).ok_or(MISSING)?;
    let mut body = reply.into_reader().take(total);
    let mut file = std::fs::File::create(to).map_err(|_| NOT_SAVED)?;
    let (mut chunk, mut done, mut start) = ([0; 64 << 10], 0, Vec::new());
    loop {
        let n = body.read(&mut chunk).map_err(|_| BROKEN)?;
        if n == 0 {
            break;
        }
        if start.len() < 2 {
            start.extend(&chunk[..n.min(2)]);
        }
        file.write_all(&chunk[..n]).map_err(|_| NOT_SAVED)?;
        done += n as u64;
        progress(done as f32 / total as f32);
    }
    // Every Windows program starts with these two letters.
    if done == total && start.starts_with(b"MZ") { Ok(()) } else { Err(BROKEN) }
}

fn install(url: &str, report: &dyn Fn(Step)) -> Step {
    let dir = std::env::temp_dir().join(format!("atlas-setup-{}", std::process::id()));
    let app = dir.join(format!("{NAME}.exe"));
    let run = || {
        std::fs::create_dir_all(&dir).map_err(|_| NOT_SAVED)?;
        download(url, &app, &|f| report(Step::Loading(f)))?;
        report(Step::Installing);
        let done = Command::new(&app).arg("--install").status().is_ok_and(|s| s.success());
        if done { Ok(()) } else { Err(BLOCKED) }
    };
    let result = run();
    let _ = std::fs::remove_file(&app);
    let _ = std::fs::remove_dir(&dir);
    match result {
        // The app moves its old version aside when that is still open.
        Ok(()) => Step::Done(installed().is_some_and(|exe| exe.with_extension("old").exists())),
        Err(why) => Step::Failed(why),
    }
}

struct Setup {
    step: Arc<Mutex<Step>>,
    icon: egui::TextureHandle,
    /// Developer tool: saves a picture of the window here, then closes it.
    #[cfg(feature = "shots")]
    shot: Option<(PathBuf, u32)>,
}

impl Setup {
    fn new(ctx: &Context) -> Self {
        theme::install(ctx);
        let icon = icon();
        let image = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
        let setup = Self {
            step: Arc::new(Mutex::new(Step::Ready)),
            icon: ctx.load_texture("icon", image, egui::TextureOptions::LINEAR),
            #[cfg(feature = "shots")]
            shot: std::env::var_os("ATLAS_SHOT").map(|p| (p.into(), 0)),
        };
        #[cfg(feature = "shots")]
        match std::env::var("ATLAS_STEP").as_deref() {
            Ok("loading") => *setup.step.lock().unwrap() = Step::Loading(0.62),
            Ok("done") => *setup.step.lock().unwrap() = Step::Done(false),
            Ok("reopen") => *setup.step.lock().unwrap() = Step::Done(true),
            Ok("failed") => *setup.step.lock().unwrap() = Step::Failed(BLOCKED),
            Ok("run") => setup.start(ctx),
            _ => {}
        }
        setup
    }

    fn start(&self, ctx: &Context) {
        let (step, ctx) = (self.step.clone(), ctx.clone());
        *step.lock().unwrap() = Step::Loading(0.0);
        std::thread::spawn(move || {
            let report = |now| {
                *step.lock().unwrap() = now;
                ctx.request_repaint();
            };
            report(install(&source(), &report));
        });
    }

    #[cfg(feature = "shots")]
    fn take_shot(&mut self, ctx: &Context) {
        let Some((path, frame)) = &mut self.shot else { return };
        ctx.request_repaint();
        *frame += 1;
        let running = matches!(*self.step.lock().unwrap(), Step::Loading(_) | Step::Installing) && std::env::var("ATLAS_STEP").is_ok_and(|s| s == "run");
        if *frame >= 40 && !running && *frame % 40 == 0 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
        }
        let image = ctx.input(|i| i.raw.events.iter().find_map(|e| match e {
            egui::Event::Screenshot { image, .. } => Some(image.clone()),
            _ => None,
        }));
        if let Some(img) = image {
            let bytes: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
            image::save_buffer(&*path, &bytes, img.size[0] as u32, img.size[1] as u32, image::ColorType::Rgba8).expect("save shot");
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

/// Wide button along the bottom. Enter presses it too.
fn button(ui: &Ui, area: Rect, icon: &str, label: &str) -> bool {
    let rect = Rect::from_min_max(pos2(area.left(), area.bottom() - 42.0), area.max);
    let resp = ui.interact(rect, ui.id().with(label), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let hover = ui.ctx().animate_bool(resp.id, resp.hovered() || resp.has_focus());
    let p = ui.painter();
    p.rect_filled(rect, 8, TEXT.lerp_to_gamma(MUTED, hover * 0.35));
    let icon = p.layout_no_wrap(icon.into(), reg(18.0), BG);
    let text = p.layout_no_wrap(label.into(), semi(14.5), BG);
    let x = rect.center().x - (icon.size().x + 8.0 + text.size().x) / 2.0;
    p.galley(pos2(x + icon.size().x + 8.0, rect.center().y - text.size().y / 2.0), text, BG);
    p.galley(pos2(x, rect.center().y - icon.size().y / 2.0), icon, BG);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    resp.clicked() || (!resp.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
}

fn bar(ui: &Ui, area: Rect, fraction: f32) {
    let rect = Rect::from_min_size(pos2(area.left(), area.bottom() - 25.0), vec2(area.width(), 8.0));
    let f = ui.ctx().animate_value_with_time(ui.id().with("bar"), fraction, 0.15);
    ui.painter().rect_filled(rect, 4, RAISED);
    let fill = Rect::from_min_size(rect.min, vec2((rect.width() * f).max(8.0), 8.0));
    ui.painter().rect_filled(fill, 4, GREEN);
}

impl eframe::App for Setup {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        #[cfg(feature = "shots")]
        self.take_shot(ctx);
        let step = self.step.lock().unwrap().clone();
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG)).show(ctx, |ui| {
            let area = ui.max_rect().shrink(28.0);
            let p = ui.painter();
            let tile = Rect::from_min_size(area.min, vec2(56.0, 56.0));
            p.rect(tile, 12, CARD, Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(self.icon.id(), tile.shrink(11.0), whole, egui::Color32::WHITE);
            p.text(tile.right_top() + vec2(16.0, 17.0), Align2::LEFT_CENTER, NAME, bold(21.0), TEXT);
            p.text(tile.right_top() + vec2(16.0, 42.0), Align2::LEFT_CENTER, "Live stats for your Atlas accounts", reg(13.5), MUTED);

            let (title, note, color) = match &step {
                Step::Ready => ("Ready to install", "It gets added to Windows search, and you can remove it any time in Settings > Apps.".to_owned(), TEXT),
                Step::Loading(f) => ("Downloading", format!("{:.0}%", f * 100.0), TEXT),
                Step::Installing => ("Installing", "Almost there".to_owned(), TEXT),
                Step::Done(false) => ("Installed", "Find it any time by searching Windows for Atlas Dashboard.".to_owned(), GREEN),
                Step::Done(true) => ("Updated", "Atlas Dashboard is still open. Close it and open it again to get the new version.".to_owned(), GREEN),
                Step::Failed(why) => ("That didn't work", (*why).to_owned(), RED),
            };
            let top = tile.bottom() + 24.0;
            p.text(pos2(area.left(), top), Align2::LEFT_TOP, title, semi(16.0), color);
            let note = p.layout(note, reg(13.5), MUTED, area.width());
            p.galley(pos2(area.left(), top + 26.0), note, MUTED);

            match step {
                Step::Ready if button(ui, area, ph::DOWNLOAD_SIMPLE, "Install") => self.start(ctx),
                Step::Failed(_) if button(ui, area, ph::ARROWS_CLOCKWISE, "Try again") => self.start(ctx),
                Step::Loading(f) => bar(ui, area, f),
                Step::Installing => bar(ui, area, 1.0),
                Step::Done(false) if button(ui, area, ph::ARROW_SQUARE_OUT, "Open Atlas Dashboard") => {
                    let opened = installed().is_some_and(|exe| Command::new(exe).spawn().is_ok());
                    if opened {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    } else {
                        *self.step.lock().unwrap() = Step::Failed(BLOCKED);
                    }
                }
                Step::Done(true) if button(ui, area, ph::CHECK, "Got it") => ctx.send_viewport_cmd(ViewportCommand::Close),
                _ => {}
            }
        });
    }
}

fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/atlas.png")).expect("bundled icon is a valid PNG")
}

fn main() -> eframe::Result {
    if std::env::args().any(|a| a == "--quiet") {
        let done = matches!(install(&source(), &|_| ()), Step::Done(_));
        std::process::exit(!done as i32);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Atlas Dashboard Setup")
            .with_inner_size([430.0, 280.0])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(icon()),
        centered: true,
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native("Atlas Dashboard Setup", options, Box::new(|cc| Ok(Box::new(Setup::new(&cc.egui_ctx)))))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers one request with exactly these bytes.
    fn serve(reply: &'static [u8]) -> String {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/app.exe", server.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut c, _) = server.accept().unwrap();
            let _ = c.read(&mut [0; 2048]);
            c.write_all(reply).unwrap();
        });
        url
    }

    #[test]
    fn only_keeps_whole_programs() {
        let file = std::env::temp_dir().join(format!("atlas-setup-test-{}", std::process::id()));
        let get = |reply| download(&serve(reply), &file, &|_| ());
        assert_eq!(get(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nMZok"), Ok(()));
        assert_eq!(std::fs::read(&file).unwrap(), b"MZok");
        assert_eq!(get(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nMZok"), Err(BROKEN));
        assert_eq!(get(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello"), Err(BROKEN));
        assert_eq!(get(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"), Err(MISSING));
        assert_eq!(download("http://127.0.0.1:1/x", &file, &|_| ()), Err(OFFLINE));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_failed_download_leaves_nothing_behind() {
        let url = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello");
        assert_eq!(install(&url, &|_| ()), Step::Failed(BROKEN));
        assert!(!std::env::temp_dir().join(format!("atlas-setup-{}", std::process::id())).exists());
    }
}
