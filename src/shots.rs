//! Developer tool: renders each page to a PNG so the design can be reviewed.
use crate::app::{App, LogFilter, Metric, Page, Range};
use eframe::egui::{self, pos2, vec2, Event, Pos2, ViewportCommand};

pub struct Shots {
    dir: std::path::PathBuf,
    at: usize,
    frame: u32,
    /// Only take shots whose names start with one of these.
    only: Vec<String>,
    /// Milliseconds spent on each frame, written to frames.txt.
    times: Vec<f32>,
    /// Uses the connection (to a fake server) instead of sample data.
    live: bool,
}

type Shot = (&'static str, [f32; 2], fn(&mut App), Option<Pos2>);

const SHOTS: &[Shot] = &[
    ("1-home", [1280.0, 860.0], |a| a.page = Page::Home, None),
    ("2-home-hover", [1280.0, 860.0], |_| (), Some(pos2(800.0, 740.0))),
    ("3-list", [1280.0, 860.0], |a| a.settings.list = true, None),
    ("4-account", [1280.0, 1400.0], |a| { a.settings.list = false; a.page = Page::Account(0) }, None),
    ("hour-hover", [1280.0, 1000.0], |_| (), Some(pos2(640.0, 720.0))),
    ("5-compare", [1280.0, 960.0], |a| { a.page = Page::Compare; a.settings.range = Range::Day }, Some(pos2(700.0, 420.0))),
    ("6-compare-rate", [1280.0, 960.0], |a| a.metric = Metric::PerHour, None),
    ("mid-range-morph", [1280.0, 960.0], |a| a.settings.range = Range::Hour, None),
    ("6b-compare-hour", [1280.0, 960.0], |_| (), Some(pos2(700.0, 420.0))),
    ("7-activity", [1280.0, 860.0], |a| a.page = Page::Activity, None),
    ("mid-sweep", [1280.0, 860.0], |a| { a.page = Page::Home; a.settings.range = Range::Day }, None),
    ("8-settings", [1280.0, 860.0], |a| { a.log_filter = LogFilter::All; a.page = Page::Settings }, None),
    ("9-rename", [1280.0, 860.0], |a| a.start_rename(1), None),
    ("10-offline-small", [900.0, 640.0], |a| {
        a.cancel_rename();
        a.settings.range = Range::SixHours;
        a.page = Page::Home;
        if let Some(s) = &mut a.sample { s.friend_offline = true }
        a.refresh();
    }, None),
    ("11-long-name", [900.0, 1100.0], |a| {
        a.settings.nicknames.insert(1, "WWWWWWWWWWWWWWWWWWWWWWWW".into());
        a.page = Page::Compare;
    }, None),
    ("12-long-name-account", [900.0, 860.0], |a| a.page = Page::Account(0), None),
    ("click-compare-button", [1280.0, 860.0], |a| { a.settings.nicknames.clear(); a.page = Page::Home }, Some(pos2(580.0, 498.0))),
    ("click-list-toggle", [1280.0, 860.0], |a| a.page = Page::Home, Some(pos2(1110.0, 43.0))),
    ("click-row-opens-account", [1280.0, 860.0], |_| (), Some(pos2(400.0, 345.0))),
    ("live-home", [1280.0, 860.0], |a| { a.settings.nicknames.clear(); a.settings.range = Range::SixHours; a.page = Page::Home }, Some(pos2(500.0, 700.0))),
    ("live-account", [1280.0, 1300.0], |a| a.page = Page::Account(0), None),
    ("live-idle", [1280.0, 1300.0], |a| a.page = Page::Account(1), None),
    ("live-bag", [1280.0, 860.0], |a| a.bag = Some((a.accounts[1].id, String::new())), None),
    ("live-narrow", [900.0, 2900.0], |a| { a.bag = None; a.settings.hide_done = true; }, None),
    ("live-compare", [1280.0, 960.0], |a| { a.page = Page::Compare; a.metric = Metric::Earned; a.settings.range = Range::Hour }, None),
    ("live-settings", [1280.0, 960.0], |a| a.page = Page::Settings, None),
    ("connect", [1280.0, 860.0], |a| { a.show_sample(false); a.start_connect() }, None),
    ("type-login", [1280.0, 860.0], |_| (), None),
    ("install", [1280.0, 860.0], |a| { a.cancel_rename(); a.installed = false; a.settings.install_asked = false }, None),
    ("welcome", [1280.0, 860.0], |a| { a.settings.install_asked = true; a.show_sample(false) }, None),
    ("type-rename", [1280.0, 860.0], |a| { a.show_sample(true); a.page = Page::Settings; a.start_rename(0) }, None),
];

impl Shots {
    pub fn from_args() -> Option<Self> {
        let mut args = std::env::args().skip_while(|a| a != "--shots").skip(1);
        args.next().map(|dir| Self { dir: dir.into(), at: 0, frame: 0, only: args.collect(), times: Vec::new(), live: std::env::var_os("ATLAS_API").is_some() })
    }
}

pub fn drive(app: &mut App, ctx: &egui::Context, last_frame: Option<f32>) {
    let Some(mut s) = app.shots.take() else { return };
    ctx.request_repaint();
    // Real accounts take a moment to arrive.
    if s.live && s.at == 0 && app.accounts.len() < 2 {
        app.shots = Some(s);
        return;
    }
    if let Some(secs) = last_frame.filter(|_| (2..110).contains(&s.frame)) {
        s.times.push(secs * 1000.0);
    }
    let image = ctx.input(|i| i.raw.events.iter().find_map(|e| match e {
        Event::Screenshot { image, .. } => Some(image.clone()),
        _ => None,
    }));
    if let Some(img) = image {
        let bytes: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
        let path = s.dir.join(format!("{}.png", SHOTS[s.at].0));
        image::save_buffer(path, &bytes, img.size[0] as u32, img.size[1] as u32, image::ColorType::Rgba8).expect("save shot");
        s.at += 1;
        s.frame = 0;
    }
    // Settings from skipped shots still apply, so each one looks the same either way.
    if s.at == 0 && s.frame == 0 {
        app.settings = Default::default();
        app.settings.install_asked = true;
        if !s.live {
            app.show_sample(true);
        }
    }
    while s.frame == 0 && !s.only.is_empty() {
        let Some(shot) = SHOTS.get(s.at).filter(|x| !s.only.iter().any(|o| x.0.starts_with(o.as_str()))) else { break };
        shot.2(app);
        s.at += 1;
    }
    let Some((name, [w, h], setup, _)) = SHOTS.get(s.at) else {
        s.times.sort_by(f32::total_cmp);
        let at = |f: f32| s.times.get((s.times.len() as f32 * f) as usize).copied().unwrap_or(0.0);
        let report = format!("{} frames, median {:.2} ms, 99% under {:.2} ms", s.times.len(), at(0.5), at(0.99));
        std::fs::write(s.dir.join("frames.txt"), report).expect("save timings");
        ctx.send_viewport_cmd(ViewportCommand::Close);
        return;
    };
    if s.frame == 0 {
        setup(app);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(*w, *h)));
    }
    s.frame += 1;
    // "mid" shots catch an animation halfway.
    if s.frame == if name.starts_with("mid") { 14 } else { 110 } {
        ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
    }
    app.shots = Some(s);
}

/// Pretends the mouse is where the current shot wants it.
pub fn mouse(app: &App, input: &mut egui::RawInput) {
    if let Some(s) = &app.shots {
        input.events.retain(|e| !matches!(e, Event::PointerMoved(_) | Event::PointerGone));
        match SHOTS.get(s.at).and_then(|s| s.3) {
            Some(p) => input.events.push(Event::PointerMoved(p)),
            None => input.events.push(Event::PointerGone),
        }
        let Some((name, _, _, at)) = SHOTS.get(s.at) else { return };
        if let (true, Some(pos), 10 | 12) = (name.starts_with("click"), at, s.frame) {
            let (button, modifiers) = (egui::PointerButton::Primary, Default::default());
            input.events.push(Event::PointerButton { pos: *pos, button, pressed: s.frame == 10, modifiers });
        }
        if name.starts_with("type") && s.frame == 10 {
            input.events.push(Event::Text("Bee Boss".into()));
        }
        if name.starts_with("type") && s.frame == 14 {
            let (key, modifiers) = (egui::Key::Enter, Default::default());
            input.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
        }
    }
}
