//! The five pages. Each one only reads `App` state and asks for changes.
use crate::{
    app::{App, LogFilter, Metric, Page, Range, LIVE},
    chart::{self, Plot},
    format,
    live::{Status, MAX_LOGINS},
    model::*,
    theme::*,
    widgets::*,
};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CursorIcon, Id, Layout, Rect, Sense, Stroke, StrokeKind, Ui,
};
use egui_phosphor::regular as ph;

const GAP: f32 = 16.0;

impl App {
    fn header(&mut self, ui: &mut Ui, title: &str, note: &str, controls: impl FnOnce(&mut Self, &mut Ui)) {
        ui.horizontal(|ui| {
            ui.set_height(40.0);
            ui.label(text(title, bold(26.0), TEXT));
            ui.label(text(note, reg(14.0), MUTED));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let age = format::span(self.now - self.updated);
                if button(ui, ph::ARROWS_CLOCKWISE, "Refresh").on_hover_text(format!("Updated {age} ago")).clicked() {
                    self.refresh();
                }
                controls(self, ui);
            });
        });
        ui.add_space(10.0);
    }

    fn range_picker(&mut self, ui: &mut Ui) {
        segmented(ui, "range", &mut self.settings.range, &Range::ALL.map(|r| (r, r.short())));
    }

    /// The chosen range, or from when the data begins if that is later.
    fn shown_from(&self, who: &[usize], range: f64) -> f64 {
        let first = who.iter().filter_map(|i| self.accounts[*i].history.first()).map(|s| s.t).fold(f64::MAX, f64::min);
        first.clamp(self.updated - range, self.updated - HOUR)
    }

    /// Millions next to trillions on one scale would flatten the smaller line.
    fn needs_own_scale(&self, who: &[usize], metric: Metric) -> bool {
        let from = self.updated - self.settings.range.secs();
        let peak = |i: &usize| match metric {
            Metric::PerHour => self.accounts[*i].best(from),
            Metric::Earned => self.accounts[*i].earned(from),
        };
        let peaks = || who.iter().map(peak).filter(|p| *p > 0.0);
        peaks().fold(0.0, f64::max) > 12.0 * peaks().fold(f64::MAX, f64::min)
    }

    fn chart_card(&self, ui: &mut Ui, who: &[usize], metric: Metric, height: f32) {
        if self.needs_own_scale(who, metric) {
            ui.columns(who.len(), |cols| {
                for (ui, i) in cols.iter_mut().zip(who) {
                    self.one_chart(ui, &[*i], metric, height, true);
                }
            });
        } else {
            self.one_chart(ui, who, metric, height, who.len() > 1);
        }
    }

    fn one_chart(&self, ui: &mut Ui, who: &[usize], metric: Metric, height: f32, legend: bool) {
        let range = self.settings.range;
        // The chart ends at the latest data, so its line always reaches the edge.
        let (from, to) = (self.shown_from(who, range.secs()), self.updated);
        let width = to - from;
        let plot = Plot {
            id: Id::new(("chart", self.page_key(), who)),
            lines: who.iter().map(|i| (self.name(*i), self.color(*i))).collect(),
            from,
            to,
            reach: match metric {
                Metric::PerHour => (width / 14.0).max(420.0),
                Metric::Earned => width / 50.0,
            },
            drops: metric == Metric::PerHour,
            unit: if metric == Metric::PerHour { "/h" } else { "" },
            extra: Default::default(),
        };
        let points = |n: usize| {
            let samples = self.accounts[who[n]].window(from);
            match metric {
                Metric::PerHour => samples.iter().map(|s| (s.t, s.per_hour)).collect(),
                Metric::Earned => samples.iter().map(|s| s.t).zip(gains(samples)).collect(),
            }
        };
        let (icon, title) = match metric {
            Metric::PerHour => (ph::TREND_UP, "Honey per hour"),
            Metric::Earned => (ph::COINS, "Honey earned"),
        };
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(text(icon, reg(18.0), MUTED));
                ui.label(text(title, semi(17.0), TEXT));
                ui.label(text(self.earned_since(who), reg(13.0), MUTED));
                if legend {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        chart::legend(ui, &plot.lines);
                    });
                }
            });
            ui.add_space(6.0);
            let stamp = (to.to_bits(), range as u8, metric as u8);
            chart::show(ui, height, &plot, stamp, points);
        });
    }

    // ---------------------------------------------------------------- Home

    pub fn home(&mut self, ui: &mut Ui) {
        self.header(ui, "Accounts", "", |app, ui| {
            segmented(ui, "layout", &mut app.settings.list, &[(false, "Cards"), (true, "List")]);
            app.range_picker(ui);
        });

        let from = self.now - self.settings.range.secs();
        let sum = |f: &dyn Fn(&Account) -> f64| self.accounts.iter().map(f).sum::<f64>();
        let everyone: Vec<usize> = (0..self.accounts.len()).collect();
        let both = everyone.len() > 1;
        let online = self.accounts.iter().filter(|a| a.state == State::Online).count();
        let rate = sum(&|a| a.per_hour());
        let mut rate_stat = stat(ph::TREND_UP, "Honey per hour", format!("{}/h", format::short(rate)), if both { "Both accounts right now" } else { "Right now" });
        rate_stat.color = GREEN;
        stat_strip(ui, &[
            stat(ph::HEXAGON, if both { "Combined honey" } else { "Current honey" }, format::short(rolling(ui, "total", sum(&|a| a.honey()))), if both { "Both accounts" } else { "Right now" }),
            rate_stat,
            stat(ph::COINS, if both { "Earned together" } else { "Earned" }, format::short(sum(&|a| a.earned(from))), self.earned_since(&everyone)),
            stat(ph::PLUGS_CONNECTED, "Online", format!("{online} of {}", self.accounts.len()),
                self.health()),
        ]);
        ui.add_space(GAP - 8.0);

        if self.settings.list {
            self.account_list(ui);
        } else {
            let cols = if ui.available_width() < 760.0 { 1 } else { 2 };
            let w = (ui.available_width() - GAP * (cols - 1) as f32) / cols as f32;
            let ids: Vec<usize> = (0..self.accounts.len()).collect();
            for row in ids.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    for i in row {
                        self.account_card(ui, *i, w);
                    }
                });
                ui.add_space(GAP - 8.0);
            }
        }
        self.chart_card(ui, &everyone, Metric::PerHour, 230.0);
    }

    fn account_card(&mut self, ui: &mut Ui, i: usize, w: f32) {
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 318.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let a = &self.accounts[i];
        let p = ui.painter();
        card_bg(p, rect);
        if resp.hovered() || resp.has_focus() {
            p.rect_stroke(rect, RADIUS, Stroke::new(1.0_f32, BORDER_STRONG), StrokeKind::Inside);
        }
        let (l, r, t) = (rect.left() + 20.0, rect.right() - 20.0, rect.top());
        let mid = rect.center().x;

        p.circle_filled(pos2(l + 5.0, t + 29.0), 5.0, self.color(i));
        line(p, pos2(l + 20.0, t + 28.0), w - 90.0, &self.name(i), semi(18.0), TEXT);
        p.text(pos2(r, t + 28.0), Align2::RIGHT_CENTER, ph::CARET_RIGHT, reg(17.0), MUTED);
        status(p, pos2(l, t + 54.0), a.state, self.silence(i), &self.session(i));

        line(p, pos2(l, t + 90.0), 160.0, &format!("{} Honey", ph::HEXAGON), semi(13.0), MUTED);
        line(p, pos2(l, t + 117.0), w * 0.42, &format::short(rolling(ui, ("honey", a.id), a.honey())), bold(31.0), TEXT);
        let color = if a.state == State::Online { GREEN } else { MUTED };
        line(p, pos2(l, t + 147.0), w * 0.42, &format!("{} {}/h", ph::TREND_UP, format::short(a.per_hour())), semi(13.5), color);

        p.text(pos2(r, t + 90.0), Align2::RIGHT_CENTER, "Honey per hour", reg(12.0), MUTED);
        let spark = Rect::from_min_max(pos2(mid + 4.0, t + 106.0), pos2(r - 8.0, t + 156.0));
        let window = (self.shown_from(&[i], 6.0 * HOUR), self.updated);
        chart::sparkline(ui, resp.id.with("spark"), spark, self.color(i), self.updated.to_bits(), window, || {
            a.window(window.0).iter().map(|s| (s.t, s.per_hour)).collect()
        });

        let rule = Stroke::new(1.0_f32, BORDER);
        p.hline(rect.left()..=rect.right(), t + 172.0, rule);
        p.vline(mid, t + 186.0..=t + 248.0, rule);
        if a.planters.is_empty() {
            line(p, pos2(l, t + 217.0), w / 2.0 - 40.0, "No planters", reg(13.0), MUTED);
        }
        for (n, planter) in a.planters.iter().take(3).enumerate() {
            let y = t + 195.0 + n as f32 * 22.0;
            let (left, color) = if planter.ready(self.now) { ("Ready".into(), GREEN) } else { (planter_time(planter, self.now), MUTED) };
            let time = p.text(pos2(mid - 20.0, y), Align2::RIGHT_CENTER, left, reg(12.5), color);
            let bar = mid - 20.0 - 62.0;
            let mut end = time.left();
            if let Some(growth) = planter.growth {
                end = bar - 60.0;
                progress(ui, resp.id.with(("grow", n)), Rect::from_min_size(pos2(end, y - 2.0), vec2(52.0, 5.0)), growth, GREEN);
            }
            line(p, pos2(l, y), end - 10.0 - l, &planter.name, reg(13.0), TEXT);
        }
        let step = (r - mid - 20.0) / 5.0;
        for (n, secs) in a.nectars.iter().enumerate() {
            let c = pos2(mid + 20.0 + step * (n as f32 + 0.5), t + 207.0);
            let (name, [cr, cg, cb]) = NECTARS[n];
            ring(ui, resp.id.with(("ring", n)), c, 13.0, (*secs / DAY) as f32, Color32::from_rgb(cr, cg, cb));
            p.text(c, Align2::CENTER_CENTER, &name[..1], semi(11.5), TEXT);
            let left = if *secs > 0.0 { format!("{:.0}h", secs / HOUR) } else { "–".into() };
            p.text(c + vec2(0.0, 29.0), Align2::CENTER_CENTER, left, reg(12.0), MUTED);
            let hit = Rect::from_center_size(c + vec2(0.0, 8.0), vec2(step.min(40.0), 54.0));
            ui.interact(hit, resp.id.with(("nectar", n)), Sense::hover())
                .on_hover_text(format!("{name} nectar: {}", if *secs > 0.0 { format::span(*secs) + " left" } else { "none".into() }));
        }

        p.hline(rect.left()..=rect.right(), t + 262.0, rule);
        let bw = (w - 40.0 - 32.0 - 16.0) / 2.0;
        let at = |x: f32, w: f32| Rect::from_min_size(pos2(x, t + 273.0), vec2(w, 34.0));
        let details = button_at(ui, at(l, bw), resp.id.with("details"), ph::HEXAGON, "Details").clicked();
        let compare = button_at(ui, at(l + bw + 8.0, bw), resp.id.with("compare"), ph::SCALES, "Compare").clicked();
        let rename = icon_button_at(ui, at(r - 32.0, 32.0), resp.id.with("rename"), ph::PENCIL_SIMPLE, "Rename").clicked();
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Open account"));
        if rename {
            self.start_rename(i);
        } else if compare {
            self.go(Page::Compare);
        } else if details || resp.clicked() {
            self.go(Page::Account(i));
        }
    }

    fn account_list(&mut self, ui: &mut Ui) {
        let from = self.now - self.settings.range.secs();
        let w = ui.available_width();
        let cols = [0.0, 0.30, 0.50, 0.66, 0.82].map(|f| 20.0 + f * (w - 40.0));
        let (rect, _) = ui.allocate_exact_size(vec2(w, 40.0 + 64.0 * self.accounts.len() as f32), Sense::hover());
        let p = ui.painter();
        card_bg(p, rect);
        for (x, label) in cols.iter().zip(["Account", "Status", "Honey", "Per hour", "Earned"]) {
            line(p, rect.min + vec2(*x, 21.0), 150.0, label, semi(12.5), MUTED);
        }
        let mut open = None;
        for (i, a) in self.accounts.iter().enumerate() {
            let row = Rect::from_min_size(rect.min + vec2(0.0, 40.0 + 64.0 * i as f32), vec2(w, 64.0));
            let resp = ui.interact(row, ui.id().with(("row", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.hovered() || resp.has_focus() {
                p.rect_filled(row.shrink2(vec2(1.0, 1.0)), 8, RAISED.gamma_multiply(0.6));
            }
            p.hline(row.x_range(), row.top(), Stroke::new(1.0_f32, BORDER));
            let y = row.center().y;
            let at = |c: usize| pos2(rect.left() + cols[c], y);
            p.circle_filled(at(0) + vec2(5.0, 1.0), 5.0, self.color(i));
            line(p, at(0) + vec2(20.0, 0.0), cols[1] - cols[0] - 30.0, &self.name(i), semi(15.0), TEXT);
            let (label, color) = state_label(a.state, self.silence(i));
            line(p, at(1), 150.0, &label, semi(13.0), color);
            line(p, at(2), 120.0, &format::short(a.honey()), semi(15.0), TEXT);
            line(p, at(3), 120.0, &format!("{}/h", format::short(a.per_hour())), semi(14.0), if a.state == State::Online { GREEN } else { MUTED });
            line(p, at(4), 100.0, &format::short(a.earned(from)), semi(14.0), TEXT);
            p.text(pos2(row.right() - 18.0, y), Align2::RIGHT_CENTER, ph::CARET_RIGHT, reg(16.0), MUTED);
            if resp.clicked() {
                open = Some(i);
            }
        }
        ui.add_space(GAP - 8.0);
        if let Some(i) = open {
            self.go(Page::Account(i));
        }
    }

    // ------------------------------------------------------------- Account

    pub fn account(&mut self, ui: &mut Ui, i: usize) {
        ui.horizontal(|ui| {
            ui.set_height(40.0);
            if icon_button(ui, ph::CARET_LEFT, "Back to accounts").clicked() {
                self.go(Page::Home);
            }
            let (dot, _) = ui.allocate_exact_size(vec2(12.0, 40.0), Sense::hover());
            ui.painter().circle_filled(dot.center() + vec2(0.0, 2.0), 6.0, self.color(i));
            title(ui, &self.name(i), ui.available_width() - 330.0);
            if icon_button(ui, ph::PENCIL_SIMPLE, "Rename").clicked() {
                self.start_rename(i);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, ph::ARROWS_CLOCKWISE, "Refresh").clicked() {
                    self.refresh();
                }
                self.range_picker(ui);
            });
        });
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
        let a = &self.accounts[i];
        let detail = match a.state {
            State::Online => format!("since {}", format::time(a.since, "%-I:%M %p")),
            _ => format!("last heard from at {}", format::time(a.seen, "%-I:%M %p")),
        };
        status(ui.painter(), pos2(r.left() + 42.0, r.center().y), a.state, self.silence(i), &detail);
        ui.add_space(8.0);

        let a = &self.accounts[i];
        let from = self.now - self.settings.range.secs();
        let mut rate = stat(ph::TREND_UP, "Honey per hour", format!("{}/h", format::short(a.per_hour())),
            format!("{}/h average", format::short(a.average(from))));
        rate.color = if a.state == State::Online { GREEN } else { TEXT };
        stat_strip(ui, &[
            stat(ph::HEXAGON, "Current honey", format::short(rolling(ui, ("honey", a.id), a.honey())), if a.state == State::Online { "Right now" } else { "Last known" }),
            rate,
            stat(ph::COINS, "Earned", format::short(a.earned(from)), self.earned_since(&[i])),
            match a.state {
                State::Online => stat(ph::CLOCK, "Uptime", format::clock(self.uptime(i)), "This session"),
                State::Idle => stat(ph::CLOCK, "Uptime", format::clock(self.uptime(i)), "When it was last heard from"),
                State::Offline => stat(ph::CLOCK, "Offline for", format::clock(self.silence(i)), "Since it was last heard from"),
            },
        ]);
        ui.add_space(GAP - 8.0);
        self.chart_card(ui, &[i], Metric::PerHour, 230.0);
        ui.add_space(GAP - 8.0);
        self.hour(ui, i);

        if ui.available_width() < 760.0 {
            self.planters(ui, i);
            ui.add_space(GAP - 8.0);
            self.nectars(ui, i);
        } else {
            let w = (ui.available_width() - GAP) / 2.0;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Min), |ui| self.planters(ui, i));
                ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Min), |ui| self.nectars(ui, i));
            });
        }
        self.extras(ui, i);
        ui.add_space(GAP);
        ui.horizontal(|ui| {
            section(ui, ph::LIST_BULLETS, "Logs");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.log_filter(ui));
        });
        self.logs(ui, &[i], 80);
    }

    fn planters(&self, ui: &mut Ui, i: usize) {
        card(ui, |ui| {
            ui.set_min_height(190.0);
            section(ui, ph::PLANT, "Planters");
            ui.add_space(4.0);
            if self.accounts[i].planters.is_empty() {
                ui.label(text("No planters placed", reg(13.5), MUTED));
            }
            for planter in &self.accounts[i].planters {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
                let p = ui.painter();
                let name = line(p, r.min + vec2(0.0, 13.0), 140.0, &planter.name, semi(14.0), TEXT);
                let left = if planter.ready(self.now) { "Ready".into() } else { format!("{}{}", planter_time(planter, self.now), if planter.until.is_some() { " left" } else { " grown" }) };
                let when = p.text(pos2(r.right(), r.top() + 13.0), Align2::RIGHT_CENTER, left, reg(13.0), MUTED);
                line(p, pos2(name.right() + 8.0, r.top() + 13.0), when.left() - name.right() - 20.0, &planter.field, reg(13.0), MUTED);
                let bar = Rect::from_min_size(r.min + vec2(0.0, 28.0), vec2(r.width(), 6.0));
                if let Some(growth) = planter.growth.or(planter.ready(self.now).then_some(1.0)) {
                    progress(ui, resp.id, bar, growth, GREEN);
                } else {
                    p.hline(bar.x_range(), bar.center().y, Stroke::new(1.0_f32, BORDER));
                }
            }
        });
    }

    fn nectars(&self, ui: &mut Ui, i: usize) {
        card(ui, |ui| {
            ui.set_min_height(190.0);
            section(ui, ph::DROP, "Nectars");
            ui.add_space(4.0);
            for (secs, (name, [r, g, b])) in self.accounts[i].nectars.iter().zip(NECTARS) {
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                let p = ui.painter();
                line(p, row.left_center(), 96.0, name, reg(13.5), TEXT);
                let bar = Rect::from_min_max(pos2(row.left() + 104.0, row.center().y - 3.0), pos2(row.right() - 78.0, row.center().y + 3.0));
                progress(ui, resp.id, bar, (*secs / DAY) as f32, Color32::from_rgb(r, g, b));
                let left = if *secs > 0.0 { format::span(*secs) } else { "None".into() };
                p.text(row.right_center(), Align2::RIGHT_CENTER, left, reg(13.0), MUTED);
            }
        });
    }

    // ------------------------------------------------------------- Compare

    pub fn compare(&mut self, ui: &mut Ui) {
        if self.accounts.len() < 2 {
            title(ui, "Compare", 400.0);
            ui.add_space(10.0);
            let (head, note) = ("Add a second account to compare", "Once both accounts are signed in, you'll see who's ahead here.");
            if notice(ui, ph::SCALES, head, note, Some((ph::PLUS, "Add account"))) {
                self.start_connect();
            }
            return;
        }
        self.header(ui, "Compare", "", |app, ui| {
            app.range_picker(ui);
            segmented(ui, "metric", &mut app.metric, &[(Metric::PerHour, "Per hour"), (Metric::Earned, "Earned")]);
        });
        let from = self.now - self.settings.range.secs();
        let (a, b) = (&self.accounts[0], &self.accounts[1]);
        let (ea, eb) = (a.earned(from), b.earned(from));

        card(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 122.0), Sense::hover());
            let p = ui.painter();
            let half = r.width() / 2.0 - 90.0;
            p.circle_filled(r.min + vec2(5.0, 13.0), 5.0, self.color(0));
            line(p, r.min + vec2(18.0, 12.0), half, &self.name(0), semi(15.0), TEXT);
            line(p, r.min + vec2(0.0, 48.0), half, &format::short(ea), bold(34.0), TEXT);
            p.circle_filled(pos2(r.right() - 5.0, r.top() + 13.0), 5.0, self.color(1));
            // Right-aligned names are laid out by hand so long ones can be cut.
            let mut job = egui::text::LayoutJob::simple_singleline(self.name(1), semi(15.0), TEXT);
            job.wrap = egui::text::TextWrapping::truncate_at_width(half);
            let g = p.layout_job(job);
            p.galley(pos2(r.right() - 18.0 - g.size().x, r.top() + 12.0 - g.size().y / 2.0), g, TEXT);
            p.text(pos2(r.right(), r.top() + 48.0), Align2::RIGHT_CENTER, format::short(eb), bold(34.0), TEXT);

            let c = r.center().x;
            p.text(pos2(c, r.top() + 12.0), Align2::CENTER_CENTER, "Honey earned", semi(13.0), MUTED);
            let lead = if (ea - eb).abs() < 1.0 { "Tied".into() } else {
                format!("{} ahead", format::short((ea - eb).abs()))
            };
            p.text(pos2(c, r.top() + 48.0), Align2::CENTER_CENTER, lead, semi(15.0), TEXT);

            let share = if ea + eb > 0.0 { (ea / (ea + eb)) as f32 } else { 0.5 };
            let share = settle(ui, ui.id().with("share"), share, 0.5);
            let bar = Rect::from_min_size(r.min + vec2(0.0, 82.0), vec2(r.width(), 8.0));
            let split = bar.left() + bar.width() * share;
            p.rect_filled(Rect::from_min_max(bar.min, pos2((split - 1.0).max(bar.left()), bar.bottom())), 4, self.color(0));
            p.rect_filled(Rect::from_min_max(pos2((split + 1.0).min(bar.right()), bar.top()), bar.max), 4, self.color(1));
            let pct = if ea + eb > 0.0 { (ea / (ea + eb) * 100.0).round() } else { 50.0 };
            let of_total = |pct: f64, v: f64| if pct < 1.0 && v > 0.0 { "Under 1% of the total".into() } else { format!("{pct:.0}% of the total") };
            p.text(pos2(bar.left(), bar.bottom() + 16.0), Align2::LEFT_CENTER, of_total(pct, ea), reg(12.5), MUTED);
            p.text(pos2(bar.right(), bar.bottom() + 16.0), Align2::RIGHT_CENTER, of_total(100.0 - pct, eb), reg(12.5), MUTED);
        });
        ui.add_space(GAP - 8.0);
        self.chart_card(ui, &[0, 1], self.metric, 250.0);
        ui.add_space(GAP - 8.0);

        let rate = |v: f64| format!("{}/h", format::short(v));
                let (wa, wb) = (a.warnings(from) as f64, b.warnings(from) as f64);
        type Row<'a> = (&'a str, [f64; 2], &'a dyn Fn(f64) -> String, bool);
        let rows: [Row; 6] = [
            ("Current honey", [a.honey(), b.honey()], &format::short, true),
            ("Per hour now", [a.per_hour(), b.per_hour()], &rate, true),
            ("Average per hour", [a.average(from), b.average(from)], &rate, true),
            ("Best per hour", [a.best(from), b.best(from)], &rate, true),
            ("Uptime", [self.uptime(0), self.uptime(1)], &format::clock, true),
            ("Warnings", [wa, wb], &|v| format!("{v:.0}"), false),
        ];
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(w, 44.0 * (rows.len() + 1) as f32), Sense::hover());
        let p = ui.painter();
        card_bg(p, rect);
        let cols = [20.0, w * 0.42, w * 0.72];
        line(p, rect.min + vec2(cols[0], 22.0), 200.0, "Stat", semi(12.5), MUTED);
        for i in 0..2 {
            let at = rect.min + vec2(cols[i + 1], 22.0);
            p.circle_filled(at + vec2(4.0, 1.0), 4.0, self.color(i));
            line(p, at + vec2(15.0, 0.0), w * 0.25, &self.name(i), semi(12.5), MUTED);
        }
        for (n, (label, values, show, higher_wins)) in rows.iter().enumerate() {
            let y = rect.top() + 44.0 * (n + 1) as f32;
            p.hline(rect.x_range(), y, Stroke::new(1.0_f32, BORDER));
            line(p, pos2(rect.left() + cols[0], y + 22.0), w * 0.38, label, reg(14.0), MUTED);
            for i in 0..2 {
                let (me, other) = (values[i], values[1 - i]);
                let wins = if *higher_wins { me > other } else { me < other };
                let at = pos2(rect.left() + cols[i + 1], y + 22.0);
                let r = line(p, at, w * 0.22, &show(me), if wins { semi(14.5) } else { reg(14.5) }, if wins { TEXT } else { MUTED });
                if wins {
                    p.text(pos2(r.right() + 8.0, at.y), Align2::LEFT_CENTER, egui_phosphor::fill::TROPHY, icon_fill(14.0), TEXT);
                }
            }
        }
    }

    // ------------------------------------------------------------ Activity

    pub fn activity(&mut self, ui: &mut Ui) {
        self.header(ui, "Activity", "Newest first", |app, ui| app.log_filter(ui));
        let everyone: Vec<usize> = (0..self.accounts.len()).collect();
        self.logs(ui, &everyone, 200);
    }

    fn log_filter(&mut self, ui: &mut Ui) {
        segmented(ui, "logs", &mut self.log_filter, &[(LogFilter::All, "All"), (LogFilter::Warnings, "Warnings")]);
    }

    fn logs(&self, ui: &mut Ui, who: &[usize], limit: usize) {
        let mut rows: Vec<(usize, &Log)> = who
            .iter()
            .flat_map(|i| self.accounts[*i].logs.iter().map(|l| (*i, l)))
            .filter(|(_, l)| self.log_filter == LogFilter::All || l.level == Level::Warn)
            .collect();
        rows.sort_by(|a, b| b.1.t.total_cmp(&a.1.t));
        rows.truncate(limit);
        let w = ui.available_width();
        if rows.is_empty() {
            card(ui, |ui| ui.label(text(if self.log_filter == LogFilter::All { "No logs yet." } else { "No warnings. Everything is running fine." }, reg(14.0), MUTED)));
            return;
        }
        let (rect, _) = ui.allocate_exact_size(vec2(w, 40.0 * (rows.len() + 1) as f32), Sense::hover());
        let p = ui.painter();
        card_bg(p, rect);
        let both = who.len() > 1;
        let msg = if both { 290.0 } else { 150.0 };
        line(p, rect.min + vec2(20.0, 20.0), 100.0, "Time", semi(12.5), MUTED);
        if both {
            line(p, rect.min + vec2(150.0, 20.0), 100.0, "Account", semi(12.5), MUTED);
        }
        line(p, rect.min + vec2(msg, 20.0), 100.0, "Message", semi(12.5), MUTED);
        for (n, (i, log)) in rows.iter().enumerate() {
            let row = Rect::from_min_size(rect.min + vec2(0.0, 40.0 * (n + 1) as f32), vec2(w, 40.0));
            if !ui.is_rect_visible(row) {
                continue;
            }
            let warn = log.level == Level::Warn;
            if warn {
                p.rect_filled(row.shrink2(vec2(1.0, 0.0)), 0, WARN.gamma_multiply(0.09));
            }
            p.hline(row.left() + 1.0..=row.right() - 1.0, row.top(), Stroke::new(1.0_f32, BORDER));
            let at = |x: f32| pos2(row.left() + x, row.center().y);
            line(p, at(20.0), 120.0, &format::time(log.t, "%-I:%M:%S %p"), reg(13.0), MUTED);
            if both {
                p.circle_filled(at(154.0), 4.0, self.color(*i));
                line(p, at(166.0), 110.0, &self.name(*i), reg(13.5), TEXT);
            }
            let (icon, color) = if warn { (ph::WARNING, WARN) } else { (ph::INFO, MUTED) };
            p.text(at(msg), Align2::LEFT_CENTER, icon, reg(16.0), color);
            line(p, at(msg + 26.0), w - msg - 46.0, &log.text, reg(13.5), if warn { WARN } else { TEXT });
        }
    }

    // ------------------------------------------------------------ Settings

    pub fn settings_page(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_height(40.0);
            ui.label(text("Settings", bold(26.0), TEXT));
        });
        ui.add_space(10.0);
        ui.set_max_width(760.0);

        self.login_settings(ui);
        ui.add_space(GAP);
        setting_group(ui, "Dashboard", |ui| {
            setting(ui, "Check for new stats", "Live checks every 5 seconds.", false, |ui| {
                segmented(ui, "pace", &mut self.settings.pace, &[(LIVE, "Live"), (30, "30s"), (60, "60s")]);
            });
            setting(ui, "Offline alerts", "Show a message and flash the taskbar when an account disconnects.", true, |ui| {
                toggle(ui, &mut self.settings.alerts, "Offline alerts");
            });
            setting(ui, "Streamer mode", "Hide usernames. Nicknames you set stay visible.", true, |ui| {
                toggle(ui, &mut self.settings.streamer, "Streamer mode");
            });
        });
        ui.add_space(GAP);
        if !crate::install::is_installed_copy() {
            setting_group(ui, "Windows", |ui| {
                let (title, note) = if self.installed {
                    ("Update the installed app", "Replace it with the version you're using now.")
                } else {
                    ("Add to Windows", "Find it in Windows search and uninstall it from Settings > Apps.")
                };
                setting(ui, title, note, false, |ui| {
                    if button(ui, ph::DOWNLOAD_SIMPLE, if self.installed { "Update" } else { "Install" }).clicked() {
                        self.install();
                    }
                });
            });
            ui.add_space(GAP);
        }
        if !self.accounts.is_empty() {
            setting_group(ui, "Names", |ui| {
                for i in 0..self.accounts.len() {
                    let name = self.name(i);
                    let note = ["The amber account", "The blue account"][self.accounts[i].slot.min(1)];
                    setting(ui, &name, note, i > 0, |ui| {
                        if button(ui, ph::PENCIL_SIMPLE, "Rename").clicked() {
                            self.start_rename(i);
                        }
                    });
                }
            });
            ui.add_space(GAP);
        }
        if self.sample.is_some() {
            setting_group(ui, "Sample data", |ui| {
                let note = "See how the dashboard looks when an account disconnects.";
                setting(ui, "Take the blue account offline", note, false, |ui| {
                    let Some(sample) = &mut self.sample else { return };
                    if toggle(ui, &mut sample.friend_offline, "Take the blue account offline").changed() {
                        self.refresh();
                    }
                });
                setting(ui, "Stop showing sample data", "Go back to the start.", true, |ui| {
                    if button(ui, ph::X, "Stop").clicked() {
                        self.show_sample(false);
                    }
                });
            });
        }
    }

    fn login_settings(&mut self, ui: &mut Ui) {
        let logins = self.logins.clone();
        setting_group(ui, "gumtune accounts", |ui| {
            for (i, l) in logins.iter().enumerate() {
                let hidden = self.settings.streamer || l.name.is_empty();
                let name = if hidden { format!("Account {}", i + 1) } else { l.name.clone() };
                setting(ui, &name, status_text(&l.status), i > 0, |ui| {
                    if button(ui, ph::SIGN_OUT, "Remove").clicked() {
                        self.remove_login(&l.user);
                    }
                    if l.status == Status::Expired && button(ui, ph::SIGN_IN, "Sign in").clicked() {
                        self.start_connect();
                    }
                });
            }
            if logins.len() < MAX_LOGINS {
                let (title, note) = if logins.is_empty() {
                    ("Connect your account", "See your real stats instead of an empty dashboard.")
                } else {
                    ("Add a second account", "See both accounts side by side.")
                };
                setting(ui, title, note, !logins.is_empty(), |ui| {
                    if button(ui, ph::PLUS, "Add account").clicked() {
                        self.start_connect();
                    }
                });
            }
        });
    }

    fn health(&self) -> &'static str {
        let any = |s: State| self.accounts.iter().any(|a| a.state == s);
        if any(State::Offline) {
            "An account is offline"
        } else if any(State::Idle) {
            "An account isn't responding"
        } else {
            "Everything is running"
        }
    }

    // ------------------------------------------------------- Nothing to show

    /// Shown in place of a page when there are no accounts to put on it.
    pub fn welcome(&mut self, ui: &mut Ui) {
        ui.add_space(40.0);
        let (icon, head, note, action) = match self.logins.first().map(|l| &l.status) {
            None => (ph::PLUGS, "Connect your gumtune account", "Your honey, planters, nectars and logs will show up here.", Some((ph::PLUS, "Add account"))),
            Some(Status::Loading | Status::Connected) => (ph::ARROWS_CLOCKWISE, "Loading your stats", "This only takes a few seconds.", None),
            Some(Status::Empty) => (ph::HEXAGON, "No Roblox account yet", "You're signed in, but Atlas hasn't sent any stats for this login. Start the macro and they'll appear.", None),
            Some(Status::Unreachable) => (ph::WARNING, "Can't reach gumtune", "Check your internet. The app keeps trying by itself.", Some((ph::ARROWS_CLOCKWISE, "Try now"))),
            Some(Status::Expired) => (ph::SIGN_IN, "Sign in again", "This login has expired or was signed out.", Some((ph::SIGN_IN, "Sign in"))),
        };
        if notice(ui, icon, head, note, action) {
            if self.logins.first().is_some_and(|l| l.status == Status::Unreachable) {
                self.refresh();
            } else {
                self.start_connect();
            }
        }
        if self.logins.is_empty() {
            ui.add_space(8.0);
            ui.vertical_centered(|ui| {
                if button(ui, ph::FLASK, "Look around with sample data").clicked() {
                    self.show_sample(true);
                }
            });
        }
    }

    /// "Last 6 hours", or when the data begins if that is later.
    fn earned_since(&self, who: &[usize]) -> String {
        let range = self.settings.range;
        let from = self.now - range.secs();
        let first = |i: &usize| self.accounts[*i].history.first().map(|s| s.t);
        match who.iter().filter_map(first).fold(f64::MIN, f64::max) {
            t if t > from + 300.0 => format!("Since {}", format::time(t, "%-I:%M %p")),
            _ => range.long().to_owned(),
        }
    }
}

fn planter_time(p: &Planter, now: f64) -> String {
    // gumtune sometimes sends how far along a planter is instead of a time.
    match p.until {
        Some(t) => format::span(t - now),
        None => format!("{:.0}%", p.growth.unwrap_or(0.0) * 100.0),
    }
}

pub fn status_text(s: &Status) -> &'static str {
    match s {
        Status::Loading => "Connecting",
        Status::Connected => "Connected",
        Status::Empty => "Signed in, waiting for Atlas to send stats",
        Status::Unreachable => "Can't reach gumtune, trying again soon",
        Status::Expired => "Signed out. Sign in again to keep getting stats.",
    }
}

/// Centred message with an optional button. True when it is clicked.
fn notice(ui: &mut Ui, icon: &str, head: &str, note: &str, action: Option<(&str, &str)>) -> bool {
    card(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(28.0);
            ui.label(text(icon, reg(38.0), MUTED));
            ui.add_space(4.0);
            ui.label(text(head, semi(20.0), TEXT));
            ui.label(text(note, reg(14.0), MUTED));
            ui.add_space(10.0);
            let clicked = action.is_some_and(|(icon, label)| button(ui, icon, label).clicked());
            ui.add_space(28.0);
            clicked
        })
        .inner
    })
}

fn setting_group(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.label(text(title, semi(14.0), MUTED));
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(RADIUS)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui)
        });
}

fn setting(ui: &mut Ui, title: &str, note: &str, rule: bool, control: impl FnOnce(&mut Ui)) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
    let p = ui.painter();
    if rule {
        p.hline(r.left() + 20.0..=r.right() - 20.0, r.top(), Stroke::new(1.0_f32, BORDER));
    }
    let w = r.width() - 240.0;
    line(p, r.min + vec2(20.0, 26.0), w, title, semi(14.5), TEXT);
    line(p, r.min + vec2(20.0, 47.0), w, note, reg(13.0), MUTED);
    let area = r.shrink2(vec2(20.0, 0.0));
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(title).max_rect(area).layout(Layout::right_to_left(Align::Center)));
    control(&mut child);
}
