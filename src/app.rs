//! App state, navigation and everything that happens over time.
use crate::{
    format,
    icons::Icons,
    live::{self, unix_now, Command, LoginInfo, Status, Update},
    model::*,
    sample::SampleSource,
    theme::*,
    vault::{self, Login},
    widgets::*,
};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, CursorIcon, Key, Layout, Rect, Sense, Stroke, StrokeKind, Ui,
};
use egui_phosphor::regular as ph;
use std::{
    collections::{BTreeSet, HashMap},
    sync::mpsc::{channel, Receiver, Sender},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Account(usize),
    Compare,
    Activity,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Range {
    Hour,
    SixHours,
    Day,
}

impl Range {
    pub const ALL: [Range; 3] = [Range::Hour, Range::SixHours, Range::Day];
    pub fn secs(self) -> f64 {
        match self {
            Range::Hour => HOUR,
            Range::SixHours => 6.0 * HOUR,
            Range::Day => DAY,
        }
    }
    pub fn short(self) -> &'static str {
        ["1h", "6h", "24h"][self as usize]
    }
    pub fn long(self) -> &'static str {
        ["Last hour", "Last 6 hours", "Last 24 hours"][self as usize]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    PerHour,
    Earned,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LogFilter {
    All,
    Warnings,
}

/// Checks this often are cheap: stats are only loaded when there are new ones.
pub const LIVE: u32 = 5;

/// Remembered between launches.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Seconds between checks for new stats.
    pub pace: u32,
    pub alerts: bool,
    pub streamer: bool,
    pub list: bool,
    pub range: Range,
    pub nicknames: std::collections::BTreeMap<u64, String>,
    /// Sections of the account page that are folded away.
    pub closed: BTreeSet<String>,
    pub hide_done: bool,
    pub install_asked: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            pace: LIVE,
            alerts: true,
            streamer: false,
            list: false,
            range: Range::SixHours,
            nicknames: Default::default(),
            closed: Default::default(),
            hide_done: false,
            install_asked: false,
        }
    }
}

struct Toast {
    text: String,
    state: State,
    until: f64,
}

pub struct App {
    pub settings: Settings,
    pub accounts: Vec<Account>,
    /// Set while the user is looking around with made-up data.
    pub sample: Option<SampleSource>,
    pub logins: Vec<LoginInfo>,
    commands: Sender<Command>,
    updates: Receiver<Update>,
    /// The refresh interval the worker was last told about.
    every: u32,
    loading: bool,
    not_saved: bool,
    pub connect: Option<Connect>,
    pub now: f64,
    pub updated: f64,
    pub page: Page,
    pub metric: Metric,
    pub log_filter: LogFilter,
    pub icons: Icons,
    /// Quests that are folded up.
    pub folded: BTreeSet<String>,
    /// Whose full inventory is open, and what is being searched for.
    pub bag: Option<(u64, String)>,
    pub installed: bool,
    states: HashMap<u64, State>,
    /// Account id and the text so far.
    rename: Option<(u64, String)>,
    toasts: Vec<Toast>,
    logo: egui::TextureHandle,
    flash: bool,
    #[cfg(feature = "shots")]
    pub shots: Option<crate::shots::Shots>,
    #[cfg(feature = "shots")]
    shooting: bool,
}

/// Puts the logged-in browser's tokens on the clipboard.
const COPY_LOGIN: &str = r#"copy(localStorage.token + " " + localStorage.refresh_token)"#;

#[derive(Default)]
pub struct Connect {
    pasted: String,
    /// The box takes the keyboard as soon as the window opens.
    opened: bool,
    error: Option<&'static str>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        install(&cc.egui_ctx);
        let settings: Settings = cc.storage.and_then(|s| eframe::get_value(s, "settings")).unwrap_or_default();
        let icon = crate::icon();
        let pixels = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
        let logo = cc.egui_ctx.load_texture("logo", pixels, egui::TextureOptions::LINEAR);
        let now = unix_now();
        let (commands, inbox) = channel();
        let (outbox, updates) = channel();
        #[cfg(not(feature = "shots"))]
        let logins = vault::load();
        #[cfg(feature = "shots")]
        let logins: Vec<Login> = match std::env::var("ATLAS_LOGINS") {
            Ok(list) => list.split_whitespace().filter_map(|l| Login::from_paste(l, now).ok()).collect(),
            Err(_) if crate::shots::Shots::from_args().is_some() => Vec::new(),
            Err(_) => vault::load(),
        };
        let waiting = LoginInfo { user: String::new(), name: String::new(), status: Status::Loading };
        let waiting = vec![waiting; logins.len()];
        let (ctx, every) = (cc.egui_ctx.clone(), settings.pace);
        std::thread::spawn(move || live::run(logins, every, inbox, outbox, move || ctx.request_repaint()));
        Self {
            settings,
            accounts: Vec::new(),
            sample: None,
            loading: !waiting.is_empty(),
            logins: waiting,
            commands,
            updates,
            every,
            not_saved: false,
            connect: None,
            now,
            updated: now,
            page: Page::Home,
            metric: Metric::Earned,
            log_filter: LogFilter::All,
            icons: Icons::new(cc.egui_ctx.clone()),
            folded: Default::default(),
            bag: None,
            installed: crate::install::installed(),
            states: Default::default(),
            rename: None,
            toasts: Vec::new(),
            logo,
            flash: false,
            #[cfg(feature = "shots")]
            shots: crate::shots::Shots::from_args(),
            #[cfg(feature = "shots")]
            shooting: crate::shots::Shots::from_args().is_some(),
        }
    }

    /// Charts on different pages move independently.
    pub fn page_key(&self) -> String {
        format!("{:?}", self.page)
    }

    pub fn go(&mut self, page: Page) {
        self.page = page;
    }

    pub fn name(&self, i: usize) -> String {
        let a = &self.accounts[i];
        match self.settings.nicknames.get(&a.id) {
            Some(n) => n.clone(),
            None if self.settings.streamer => format!("Player {}", i + 1),
            None => a.username.clone(),
        }
    }

    /// "05:24:10" of uptime, or "for 3m" while offline.
    pub fn session(&self, i: usize) -> String {
        let a = &self.accounts[i];
        match a.state {
            State::Offline => format!("for {}", format::span(self.silence(i))),
            _ => format::clock(self.uptime(i)),
        }
    }

    /// Seconds since Atlas last sent something.
    pub fn silence(&self, i: usize) -> f64 {
        (self.now - self.accounts[i].seen).max(0.0)
    }

    /// Stops counting when the account goes quiet.
    pub fn uptime(&self, i: usize) -> f64 {
        let a = &self.accounts[i];
        match a.state {
            State::Online => self.now - a.since,
            State::Idle => a.seen - a.since,
            State::Offline => 0.0,
        }
    }

    pub fn install(&mut self) {
        let done = crate::install::install().is_ok();
        self.installed = done;
        self.settings.install_asked = true;
        let text = if done { "Installed. Search Windows for Atlas Dashboard." } else { "Couldn't install. Try again." };
        let state = if done { State::Online } else { State::Offline };
        self.toasts.push(Toast { text: text.into(), state, until: self.now + 7.0 });
    }

    pub fn color(&self, i: usize) -> egui::Color32 {
        player(self.accounts[i].slot)
    }

    pub fn refresh(&mut self) {
        let Some(mut sample) = self.sample.take() else {
            self.loading = true;
            self.send(Command::Refresh);
            return;
        };
        let mut next = self.accounts.clone();
        sample.refresh(self.now, &mut next);
        self.sample = Some(sample);
        self.updated = self.now;
        self.accounts = next;
    }

    fn send(&self, command: Command) {
        // The worker only stops when this app does.
        let _ = self.commands.send(command);
    }

    pub fn show_sample(&mut self, on: bool) {
        self.sample = on.then(SampleSource::new);
        self.accounts = self.sample.as_mut().map_or(Vec::new(), |s| s.load(self.now));
        self.updated = self.now;
        self.page = Page::Home;
    }

    /// Takes in whatever the worker has loaded since the last frame.
    fn receive(&mut self) {
        while let Ok(u) = self.updates.try_recv() {
            self.loading = false;
            self.not_saved = !u.saved;
            self.logins = u.logins;
            if self.logins.is_empty() && self.sample.is_some() {
                continue;
            }
            if self.sample.take().is_some() {
                self.accounts.clear();
            }
            if u.fresh {
                self.updated = self.now;
            }
            self.accounts = u.accounts;
        }
        if matches!(self.page, Page::Account(i) if i >= self.accounts.len()) {
            self.page = Page::Home;
        }
    }

    /// Keeps everyone's status right as time passes, and says when it changes.
    fn watch(&mut self) {
        for i in 0..self.accounts.len() {
            let state = State::after(self.silence(i));
            self.accounts[i].state = state;
            let before = self.states.insert(self.accounts[i].id, state);
            if before.is_none_or(|b| b == state) || !self.settings.alerts {
                continue;
            }
            let what = match state {
                State::Online => "is back online",
                State::Idle => "hasn't responded for 5 minutes",
                State::Offline => "went offline",
            };
            self.toasts.push(Toast { text: format!("{} {what}", self.name(i)), state, until: self.now + 7.0 });
            self.flash |= state != State::Online;
        }
    }

    pub fn start_rename(&mut self, i: usize) {
        let id = self.accounts[i].id;
        self.rename = Some((id, self.settings.nicknames.get(&id).cloned().unwrap_or_default()));
    }

    pub fn start_connect(&mut self) {
        self.connect = Some(Connect::default());
    }

    pub fn remove_login(&mut self, user: &str) {
        self.loading = true;
        self.send(Command::Remove(user.to_owned()));
    }

    /// One line for the sidebar: icon, title and note.
    fn connection(&self) -> (&'static str, &'static str, String, egui::Color32) {
        let any = |s: Status| self.logins.iter().any(|l| l.status == s);
        let newest = self.accounts.iter().map(|a| a.seen).fold(0.0, f64::max);
        let age = format!("New stats {} ago", format::span(self.now - newest));
        if self.sample.is_some() {
            (ph::FLASK, "Sample data", "Not your real stats".into(), MUTED)
        } else if self.logins.is_empty() {
            (ph::PLUGS, "Not connected", "Add your account".into(), MUTED)
        } else if any(Status::Expired) {
            (ph::SIGN_IN, "Sign in again", "A login has expired".into(), WARN)
        } else if any(Status::Unreachable) {
            (ph::WARNING, "Can't reach gumtune", if self.accounts.is_empty() { "Trying again soon".into() } else { age }, WARN)
        } else if any(Status::Loading) {
            (ph::ARROWS_CLOCKWISE, "Connecting", "Loading stats".into(), MUTED)
        } else if self.not_saved {
            (ph::WARNING, "Login not saved", "You'll need to sign in again".into(), WARN)
        } else {
            (ph::CHECK_CIRCLE, "Live from gumtune", if self.loading || self.accounts.is_empty() { "Checking".into() } else { age }, GREEN)
        }
    }

    #[cfg(feature = "shots")]
    pub fn cancel_rename(&mut self) {
        self.rename = None;
        self.connect = None;
        self.bag = None;
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 4.0;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
        let p = ui.painter();
        let logo = Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), vec2(32.0, 32.0));
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        p.image(self.logo.id(), logo, uv, egui::Color32::WHITE);
        line(p, pos2(r.left() + 44.0, r.center().y - 1.0), 152.0, crate::NAME, bold(17.0), TEXT);
        ui.add_space(6.0);

        let items = [
            (Page::Home, ph::HOUSE, "Home"),
            (Page::Compare, ph::SCALES, "Compare"),
            (Page::Activity, ph::LIST_BULLETS, "Activity"),
            (Page::Settings, ph::GEAR_SIX, "Settings"),
        ];
        for (page, icon, label) in items {
            let selected = self.page == page || (page == Page::Home && matches!(self.page, Page::Account(_)));
            if nav_item(ui, icon, label, selected) {
                self.go(page);
            }
        }

        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let (icon, title, note, color) = self.connection();
            let p = ui.painter();
            let edge = if resp.hovered() || resp.has_focus() { BORDER_STRONG } else { BORDER };
            p.rect(r, 8, CARD, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
            p.text(pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, icon, reg(20.0), color);
            line(p, r.min + vec2(46.0, 20.0), 142.0, title, semi(13.5), TEXT);
            line(p, r.min + vec2(46.0, 39.0), 142.0, &note, reg(12.5), MUTED);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
            if resp.clicked() {
                self.go(Page::Settings);
            }
        });
    }

    fn rename_dialog(&mut self, ctx: &egui::Context) {
        let Some((id, mut value)) = self.rename.take() else { return };
        let Some(username) = self.accounts.iter().find(|a| a.id == id).map(|a| a.username.clone()) else { return };
        let hint = if self.settings.streamer { "Nickname".into() } else { username };
        let (mut save, mut close) = (false, false);
        let frame = egui::Frame::new().fill(CARD).stroke(Stroke::new(1.0_f32, BORDER_STRONG)).corner_radius(12).inner_margin(24);
        let modal = egui::Modal::new("rename".into()).frame(frame).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label(text("Rename account", semi(18.0), TEXT));
            ui.label(text("Only changes the name shown in this app. Leave it empty to use the username.", reg(13.0), MUTED));
            ui.add_space(6.0);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut value)
                    .hint_text(text(&hint, reg(15.0), FAINT))
                    .char_limit(24)
                    .font(reg(15.0))
                    .margin(vec2(12.0, 9.0))
                    .desired_width(f32::INFINITY),
            );
            if ui.memory(|m| m.focused().is_none()) && !edit.lost_focus() {
                edit.request_focus();
            }
            save = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                save |= button(ui, ph::CHECK, "Save name").clicked();
                close = button(ui, ph::X, "Cancel").clicked();
            });
        });
        if save {
            match value.trim() {
                "" => self.settings.nicknames.remove(&id),
                name => self.settings.nicknames.insert(id, name.to_owned()),
            };
        } else if !close && !modal.should_close() {
            self.rename = Some((id, value));
        }
    }

    fn connect_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut c) = self.connect.take() else { return };
        let (mut save, mut close) = (false, false);
        let frame = egui::Frame::new().fill(CARD).stroke(Stroke::new(1.0_f32, BORDER_STRONG)).corner_radius(12).inner_margin(24);
        let modal = egui::Modal::new("connect".into()).frame(frame).show(ctx, |ui| {
            ui.set_width(540.0);
            ui.label(text("Add a gumtune account", semi(18.0), TEXT));
            ui.add_space(4.0);
            let step = |ui: &mut Ui, n: &str, what: &str| {
                ui.horizontal_top(|ui| {
                    ui.label(text(n, semi(14.0), MUTED));
                    ui.label(text(what, reg(14.0), TEXT));
                });
            };
            step(ui, "1", "Open gumtune.net in your browser, signed in to the account you want.");
            step(ui, "2", "Press F12, open the Console tab, paste this and press Enter:");
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - 91.0, 36.0), Sense::hover());
                ui.painter().rect(r, 8, BG, Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
                line(ui.painter(), pos2(r.left() + 12.0, r.center().y), r.width() - 24.0, COPY_LOGIN, egui::FontId::monospace(12.0), MUTED);
                if button(ui, ph::COPY, "Copy").clicked() {
                    ui.ctx().copy_text(COPY_LOGIN.into());
                }
            });
            ui.label(text("It copies your login. Chrome may ask you to type \"allow pasting\" first.", reg(13.0), MUTED));
            step(ui, "3", "Paste your login here:");
            let edit = ui.add(
                egui::TextEdit::singleline(&mut c.pasted)
                    .password(true)
                    .hint_text(text("Login", reg(15.0), FAINT))
                    .font(reg(15.0))
                    .margin(vec2(12.0, 9.0))
                    .desired_width(f32::INFINITY),
            );
            if !std::mem::replace(&mut c.opened, true) {
                edit.request_focus();
            }
            if edit.changed() {
                c.error = None;
            }
            save = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if let Some(e) = c.error {
                ui.label(text(format!("{} {e}", ph::WARNING), reg(13.5), RED));
            }
            let note = "A login works like a password. It's encrypted on this PC and only ever sent to gumtune.";
            ui.label(text(note, reg(13.0), MUTED));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                save |= button(ui, ph::CHECK, "Connect").clicked();
                close = button(ui, ph::X, "Cancel").clicked();
            });
        });
        if save {
            match Login::from_paste(&c.pasted, self.now) {
                Ok(login) => {
                    let known = self.logins.iter().any(|l| l.user == login.user);
                    if !known && self.logins.len() >= live::MAX_LOGINS {
                        c.error = Some("Two accounts are already connected. Remove one first.");
                    } else {
                        self.loading = true;
                        self.send(Command::Add(login));
                        self.page = Page::Home;
                        return;
                    }
                }
                Err(e) => c.error = Some(e),
            }
        }
        if !close && !modal.should_close() {
            self.connect = Some(c);
        }
    }

    fn show_toasts(&mut self, ctx: &egui::Context) {
        let now = self.now;
        self.toasts.retain(|t| t.until > now);
        for (n, t) in self.toasts.iter().rev().take(3).enumerate() {
            egui::Area::new(egui::Id::new(("toast", n)))
                .order(egui::Order::Foreground)
                .anchor(Align2::RIGHT_BOTTOM, vec2(-24.0, -24.0 - n as f32 * 64.0))
                .interactable(false)
                .show(ctx, |ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(300.0, 54.0), Sense::hover());
                    let (icon, color) = match t.state {
                        State::Online => (ph::CHECK_CIRCLE, GREEN),
                        State::Idle => (ph::WARNING_CIRCLE, WARN),
                        State::Offline => (ph::X_CIRCLE, RED),
                    };
                    let p = ui.painter();
                    p.rect(r, 10, RAISED, Stroke::new(1.0_f32, BORDER_STRONG), StrokeKind::Inside);
                    p.text(pos2(r.left() + 16.0, r.center().y), Align2::LEFT_CENTER, icon, reg(20.0), color);
                    line(p, pos2(r.left() + 48.0, r.center().y), 236.0, &t.text, semi(14.0), TEXT);
                });
        }
    }
}

fn nav_item(ui: &mut Ui, icon: &str, label: &str, selected: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let hover = ui.ctx().animate_bool(resp.id, resp.hovered() || resp.has_focus());
    let p = ui.painter();
    let fill = if selected { RAISED } else { RAISED.gamma_multiply(hover * 0.55) };
    p.rect_filled(r, 8, fill);
    let color = if selected { TEXT } else { MUTED.lerp_to_gamma(TEXT, hover) };
    p.text(pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, icon, reg(18.0), color);
    p.text(pos2(r.left() + 44.0, r.center().y), Align2::LEFT_CENTER, label, if selected { semi(14.5) } else { reg(14.5) }, color);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label));
    resp.clicked()
}

impl eframe::App for App {
    #[cfg(feature = "shots")]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        crate::shots::mouse(self, input);
    }

    /// Settings and graph history are written this often, and on closing.
    fn auto_save_interval(&self) -> Duration {
        Duration::from_secs(120)
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        #[cfg(feature = "shots")]
        if self.shooting {
            return;
        }
        eframe::set_value(storage, "settings", &self.settings);
        if self.sample.is_none() && !self.accounts.is_empty() {
            live::save_history(&self.accounts);
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.now = unix_now();
        self.receive();
        if self.sample.is_some() && self.now - self.updated >= self.settings.pace as f64 {
            self.refresh();
        }
        self.watch();
        if self.every != self.settings.pace {
            self.every = self.settings.pace;
            self.send(Command::Every(self.every));
        }
        // Redraw once a second for the clocks. Input redraws right away.
        ctx.request_repaint_after(Duration::from_secs(1));

        #[cfg(feature = "shots")]
        crate::shots::drive(self, ctx, frame.info().cpu_usage);
        #[cfg(not(feature = "shots"))]
        let _ = frame;

        if std::mem::take(&mut self.flash) {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical));
        }

        egui::SidePanel::left("nav")
            .exact_width(224.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(SIDEBAR).inner_margin(14))
            .show(ctx, |ui| {
                let r = ui.max_rect().expand(14.0);
                ui.painter().vline(r.right(), r.y_range(), Stroke::new(1.0_f32, BORDER));
                self.sidebar(ui)
            });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG)).show(ctx, |ui| {
            // Each page keeps its own scroll position.
            egui::ScrollArea::vertical().id_salt(format!("{:?}", self.page)).auto_shrink(false).show(ui, |ui| {
                let full = ui.available_width();
                let width = (full - 64.0).min(1240.0);
                let left = ui.cursor().left() + ((full - width) / 2.0).round();
                let rect = Rect::from_min_size(pos2(left, ui.cursor().top() + 22.0), vec2(width, f32::INFINITY));
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| match self.page {
                    Page::Settings => self.settings_page(ui),
                    _ if self.accounts.is_empty() => self.welcome(ui),
                    Page::Home => self.home(ui),
                    Page::Account(i) => self.account(ui, i),
                    Page::Compare => self.compare(ui),
                    Page::Activity => self.activity(ui),
                });
                ui.add_space(28.0);
            });
        });
        self.rename_dialog(ctx);
        self.connect_dialog(ctx);
        self.inventory_dialog(ctx);
        self.install_dialog(ctx);
        self.show_toasts(ctx);
    }
}
