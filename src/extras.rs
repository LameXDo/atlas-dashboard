//! The rest of an account's page: amulets, stars, blender, shop, quests, inventory.
use crate::{app::App, details::*, format, icons, theme::*, widgets::*};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, CursorIcon, Id, Layout, Rect, Sense, Stroke, Ui};
use egui_phosphor::regular as ph;

const GAP: f32 = 12.0;

/// Like `card`, but tighter, for grids of small things.
fn tile<R>(ui: &mut Ui, tint: Option<Color32>, add: impl FnOnce(&mut Ui) -> R) -> R {
    let edge = tint.map_or(BORDER, |c| c.gamma_multiply(0.45));
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, edge))
        .corner_radius(RADIUS)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Columns of different heights, filled left to right.
fn columns(ui: &mut Ui, min_width: f32, count: usize, mut add: impl FnMut(&mut Ui, usize)) {
    if count == 0 {
        return;
    }
    let n = ((ui.available_width() / min_width) as usize).clamp(1, 4);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        ui.columns(n, |cols| (0..count).for_each(|i| add(&mut cols[i % n], i)));
    });
}

impl App {
    /// A heading that opens and closes what is below it. Remembered between launches.
    fn foldable(&mut self, ui: &mut Ui, key: &str, icon: &str, title: &str, note: &str) -> bool {
        ui.add_space(16.0);
        let open = !self.settings.closed.contains(key);
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let p = ui.painter();
        let y = r.center().y;
        let caret = if resp.hovered() || resp.has_focus() { TEXT } else { MUTED };
        p.text(pos2(r.left(), y), Align2::LEFT_CENTER, if open { ph::CARET_DOWN } else { ph::CARET_RIGHT }, reg(15.0), caret);
        p.text(pos2(r.left() + 24.0, y), Align2::LEFT_CENTER, icon, reg(18.0), MUTED);
        let t = line(p, pos2(r.left() + 52.0, y), 400.0, title, semi(17.0), TEXT);
        line(p, pos2(t.right() + 8.0, y), 200.0, note, reg(13.0), MUTED);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, open, title));
        if resp.clicked() && !self.settings.closed.remove(key) {
            self.settings.closed.insert(key.to_owned());
        }
        if open {
            ui.add_space(4.0);
        }
        open
    }

    pub fn extras(&mut self, ui: &mut Ui, i: usize) {
        let d = self.accounts[i].details.clone();
        if !d.quests.is_empty() || !d.resting.is_empty() {
            let note = if d.quests.is_empty() { String::new() } else { d.quests.len().to_string() };
            if self.foldable(ui, "quests", ph::SCROLL, "Active quests", &note) {
                self.quests(ui, &d);
            }
        }
        if self.foldable(ui, "inventory", ph::BACKPACK, "Inventory", "Recent changes") {
            self.inventory(ui, i, &d);
        }
        if !d.amulets.is_empty() && self.foldable(ui, "amulets", ph::DIAMOND, "Amulets", "") {
            columns(ui, 270.0, d.amulets.len(), |ui, n| self.amulet(ui, &d.amulets[n]));
        }
        if !d.stars.is_empty() && self.foldable(ui, "stars", ph::STAR, "Guiding Star chances", "") {
            self.stars(ui, &d.stars);
        }
        if !d.shop.is_empty() && self.foldable(ui, "shop", ph::STOREFRONT, "Dapper Bear shop", "") {
            columns(ui, 300.0, d.shop.len(), |ui, n| self.shop_item(ui, &d.shop[n], d.dapper_quests));
        }
        if let Some(b) = &d.blender {
            if self.foldable(ui, "blender", ph::FLASK, "Blender", "") {
                columns(ui, 420.0, 1, |ui, _| self.blender(ui, b));
            }
        }
    }

    fn quests(&mut self, ui: &mut Ui, d: &Details) {
        if !d.quests.is_empty() {
            ui.horizontal(|ui| {
                toggle(ui, &mut self.settings.hide_done, "Hide completed tasks");
                ui.label(text("Hide completed tasks", reg(13.5), MUTED));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let any_open = d.quests.iter().any(|q| !self.folded.contains(&q.name));
                    let (icon, label) =
                        if any_open { (ph::ARROWS_IN_LINE_VERTICAL, "Collapse all") } else { (ph::ARROWS_OUT_LINE_VERTICAL, "Expand all") };
                    if button(ui, icon, label).clicked() {
                        self.folded.clear();
                        if any_open {
                            self.folded.extend(d.quests.iter().map(|q| q.name.clone()));
                        }
                    }
                });
            });
        }
        columns(ui, 310.0, d.quests.len() + d.resting.len(), |ui, n| match d.quests.get(n) {
            Some(q) => self.quest(ui, q),
            None => {
                let (bear, done) = &d.resting[n - d.quests.len()];
                tile(ui, None, |ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
                    self.icons.draw(ui, Rect::from_min_size(r.min, vec2(38.0, 38.0)), &format!("quest_givers/{}", icons::file_name(bear)), bear);
                    line(ui.painter(), r.min + vec2(50.0, 10.0), r.width() - 50.0, "No active quest", semi(14.0), MUTED);
                    line(ui.painter(), r.min + vec2(50.0, 29.0), r.width() - 50.0, &format!("{bear}, {done} completed"), reg(12.5), MUTED);
                });
            }
        });
    }

    fn quest(&mut self, ui: &mut Ui, q: &Quest) {
        let open = !self.folded.contains(&q.name);
        let tint = if q.current { Some(TEXT) } else { q.beesmas.then_some(RED) };
        tile(ui, tint, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            self.icons.draw(ui, Rect::from_min_size(r.min, vec2(38.0, 38.0)), &format!("quest_givers/{}", icons::file_name(&q.giver)), &q.giver);
            let p = ui.painter();
            let caret = if resp.hovered() || resp.has_focus() { TEXT } else { MUTED };
            p.text(pos2(r.right(), r.center().y), Align2::RIGHT_CENTER, if open { ph::CARET_DOWN } else { ph::CARET_RIGHT }, reg(14.0), caret);
            let count = format!("{}/{}", q.done(), q.tasks.len());
            let count = p.text(pos2(r.right() - 22.0, r.center().y), Align2::RIGHT_CENTER, count, semi(13.0), MUTED);
            let x = r.left() + 50.0;
            let w = count.left() - x - 8.0;
            line(p, pos2(x, r.top() + 10.0), w, &q.name, semi(14.5), TEXT);
            let mut at = pos2(x, r.top() + 29.0);
            for (on, tag, color) in [(q.current, "Current", TEXT), (q.beesmas, "Beesmas", RED)] {
                if on {
                    at.x = line(p, at, w, tag, semi(12.0), color).right() + 8.0;
                }
            }
            let who = if q.note.is_empty() { q.giver.clone() } else { format!("{}, {}", q.giver, q.note) };
            line(p, at, count.left() - at.x - 8.0, &who, reg(12.5), MUTED);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, open, &q.name));
            if resp.clicked() && !self.folded.remove(&q.name) {
                self.folded.insert(q.name.clone());
            }
            if !open {
                return;
            }
            let hide = self.settings.hide_done;
            for (n, t) in q.tasks.iter().enumerate().filter(|(_, t)| !(hide && t.done)) {
                task(ui, resp.id.with(n), t);
            }
            if hide && q.done() > 0 {
                let note = if q.done() == q.tasks.len() { "All tasks done".into() } else { format!("{} done", q.done()) };
                ui.label(text(note, reg(12.5), MUTED));
            }
        });
    }

    fn inventory(&mut self, ui: &mut Ui, i: usize, d: &Details) {
        card(ui, |ui| {
            if d.changes.is_empty() {
                ui.label(text("No recent changes", reg(13.5), MUTED));
            }
            let amount = |name: &str| d.inventory.iter().find(|x| x.0 == name).map_or(0.0, |x| x.1);
            self.items(ui, &d.changes.iter().map(|(n, c)| (n.as_str(), amount(n), Some(*c))).collect::<Vec<_>>());
            ui.add_space(4.0);
            if button(ui, ph::BACKPACK, "View full inventory").clicked() {
                self.bag = Some((self.accounts[i].id, String::new()));
            }
        });
    }

    /// Name, amount and recent change of each item, in as many columns as fit.
    fn items(&self, ui: &mut Ui, items: &[(&str, f64, Option<f64>)]) {
        let width = ui.available_width();
        let cols = ((width / 215.0) as usize).max(1);
        let cell = vec2(width / cols as f32, 48.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, cell.y * items.len().div_ceil(cols) as f32), Sense::hover());
        for (n, (name, amount, change)) in items.iter().enumerate() {
            let r = Rect::from_min_size(rect.min + vec2((n % cols) as f32 * cell.x, (n / cols) as f32 * cell.y), cell);
            if !ui.is_rect_visible(r) {
                continue;
            }
            let y = r.center().y;
            self.icons.draw(ui, Rect::from_center_size(pos2(r.left() + 18.0, y), vec2(36.0, 36.0)), &icons::item(name), name);
            let p = ui.painter();
            let mut right = r.right() - 18.0;
            if let Some(c) = change.filter(|c| *c != 0.0) {
                let (icon, color) = if c > 0.0 { (ph::ARROW_UP, GREEN) } else { (ph::ARROW_DOWN, RED) };
                let t = format!("{icon} {}", format::grouped(c.abs()));
                right = p.text(pos2(right, y), Align2::RIGHT_CENTER, t, semi(13.0), color).left() - 6.0;
            }
            let x = r.left() + 46.0;
            line(p, pos2(x, y - 9.0), right - x, name, semi(13.5), TEXT);
            line(p, pos2(x, y + 10.0), right - x, &format::grouped(*amount), reg(12.5), MUTED);
        }
    }

    pub fn inventory_dialog(&mut self, ctx: &egui::Context) {
        let Some((mut id, mut search)) = self.bag.take() else { return };
        let Some(i) = self.accounts.iter().position(|a| a.id == id) else { return };
        let mut close = false;
        let frame = egui::Frame::new().fill(CARD).stroke(Stroke::new(1.0_f32, BORDER_STRONG)).corner_radius(12).inner_margin(24);
        let modal = egui::Modal::new("inventory".into()).frame(frame).show(ctx, |ui| {
            let screen = ctx.screen_rect().size();
            ui.set_width((screen.x - 120.0).min(940.0));
            ui.horizontal(|ui| {
                ui.label(text("Inventory", semi(18.0), TEXT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = icon_button(ui, ph::X, "Close").clicked();
                    if self.accounts.len() > 1 {
                        let names: Vec<_> = (0..self.accounts.len()).map(|i| (self.accounts[i].id, short_name(&self.name(i)))).collect();
                        segmented(ui, "who", &mut id, &names.iter().map(|(id, n)| (*id, n.as_str())).collect::<Vec<_>>());
                    }
                });
            });
            ui.add(
                egui::TextEdit::singleline(&mut search)
                    .hint_text(text("Search items", reg(14.0), FAINT))
                    .font(reg(14.0))
                    .margin(vec2(12.0, 8.0))
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(4.0);
            let d = &self.accounts[i].details;
            let wanted = search.trim().to_lowercase();
            let change = |name: &str| d.changes.iter().find(|c| c.0 == name).map(|c| c.1);
            let found: Vec<_> =
                d.inventory.iter().filter(|x| x.0.to_lowercase().contains(&wanted)).map(|(n, a)| (n.as_str(), *a, change(n))).collect();
            egui::ScrollArea::vertical().id_salt(id).max_height(screen.y - 270.0).auto_shrink(false).show(ui, |ui| {
                if found.is_empty() {
                    ui.label(text(if d.inventory.is_empty() { "No items yet" } else { "No matching items" }, reg(14.0), MUTED));
                }
                self.items(ui, &found);
            });
        });
        if !close && !modal.should_close() {
            self.bag = Some((id, search));
        }
    }

    fn amulet(&self, ui: &mut Ui, a: &Amulet) {
        tile(ui, None, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
            self.icons.draw(ui, Rect::from_min_size(r.min, vec2(38.0, 38.0)), &a.icon, a.name);
            let p = ui.painter();
            let w = r.width() - 50.0;
            if a.tier.is_empty() {
                line(p, r.min + vec2(50.0, 19.0), w, a.name, semi(14.0), TEXT);
            } else {
                line(p, r.min + vec2(50.0, 10.0), w, a.name, semi(14.0), TEXT);
                line(p, r.min + vec2(50.0, 29.0), w, &a.tier, reg(12.5), MUTED);
            }
            for passive in &a.passives {
                ui.label(text(format!("{} {passive}", ph::STAR), semi(12.5), WARN));
            }
            for s in &a.stats {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                let p = ui.painter();
                let v = p.text(r.right_center(), Align2::RIGHT_CENTER, &s.value, semi(13.0), if s.good { GREEN } else { RED });
                line(p, r.left_center(), v.left() - r.left() - 8.0, &s.name, reg(13.0), MUTED);
            }
        });
    }

    fn stars(&self, ui: &mut Ui, stars: &[(String, u32)]) {
        card(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
            let w = (r.width() / stars.len() as f32).min(150.0);
            for (n, (field, percent)) in stars.iter().enumerate() {
                let c = pos2(r.left() + w * (n as f32 + 0.5), r.top());
                self.icons.draw(ui, Rect::from_center_size(c + vec2(0.0, 23.0), vec2(46.0, 46.0)), &format!("fields/{}", icons::file_name(field)), field);
                let p = ui.painter();
                p.text(c + vec2(0.0, 62.0), Align2::CENTER_CENTER, format!("{percent}%"), semi(16.0), TEXT);
                let mut job = egui::text::LayoutJob::simple_singleline(field.clone(), reg(12.5), MUTED);
                job.wrap = egui::text::TextWrapping::truncate_at_width(w - 8.0);
                let g = p.layout_job(job);
                p.galley(c + vec2(-g.size().x / 2.0, 77.0), g, MUTED);
            }
        });
    }

    fn shop_item(&self, ui: &mut Ui, item: &ShopItem, done: u64) {
        tile(ui, None, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
            let icon = Rect::from_center_size(pos2(r.left() + 22.0, r.center().y), vec2(42.0, 42.0));
            self.icons.draw(ui, icon, &format!("beequips/{}", icons::file_name(&item.name)), &item.name);
            let p = ui.painter();
            let (x, w) = (r.left() + 56.0, r.width() - 56.0);
            let locked = done < item.needs;
            let y = r.top() + if locked { 9.0 } else { 19.0 };
            let name = line(p, pos2(x, y), w - 50.0, &item.name, semi(14.0), TEXT);
            let great = if item.potential >= 4.0 { GREEN } else { TEXT };
            let n = line(p, pos2(name.right() + 8.0, y), 40.0, &format!("{:.1}", item.potential), semi(13.0), great);
            p.text(pos2(n.right() + 3.0, y), Align2::LEFT_CENTER, egui_phosphor::fill::STAR, icon_fill(12.0), WARN);
            let left = item.resets_at - self.now;
            let when = if item.resets_at <= 0.0 {
                "Reset time unknown".into()
            } else if left > 0.0 {
                format!("Resets in {}", format::span(left))
            } else {
                format!("Reset {} ago", format::span(-left))
            };
            line(p, pos2(x, y + 20.0), w, &format!("{} {when}", ph::CLOCK), reg(12.5), MUTED);
            if locked {
                line(p, pos2(x, y + 39.0), w, &format!("{done}/{} quests needed", item.needs), semi(12.5), RED);
            }
        });
    }

    fn blender(&self, ui: &mut Ui, b: &Blender) {
        tile(ui, None, |ui| {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
            self.icons.draw(ui, Rect::from_min_size(r.min + vec2(0.0, 2.0), vec2(42.0, 42.0)), &icons::item(&b.item), &b.item);
            let p = ui.painter();
            let x = r.left() + 56.0;
            let count = format!("{} / {}", format::grouped(b.ready), format::grouped(b.amount));
            let count = p.text(pos2(r.right(), r.top() + 9.0), Align2::RIGHT_CENTER, count, reg(13.0), MUTED);
            line(p, pos2(x, r.top() + 9.0), count.left() - x - 8.0, &b.item, semi(14.0), TEXT);
            let bar = Rect::from_min_size(pos2(x, r.top() + 22.0), vec2(r.right() - x, 5.0));
            progress(ui, resp.id, bar, (b.ready / b.amount.max(1.0)) as f32, GREEN);
            // Each item takes five minutes.
            let left = (b.amount - b.ready).max(0.0) * 300.0;
            let (note, color) = if left > 0.0 { (format!("{} left", format::span(left)), MUTED) } else { ("Done".into(), GREEN) };
            line(ui.painter(), pos2(x, r.top() + 38.0), 200.0, &note, reg(12.5), color);
        });
    }
}

fn short_name(name: &str) -> String {
    if name.chars().count() > 16 { name.chars().take(15).chain(['…']).collect() } else { name.to_owned() }
}

fn task(ui: &mut Ui, id: Id, t: &Task) {
    let w = ui.available_width();
    let progress_of = t.progress.filter(|_| !t.done);
    let color = if t.done { GREEN } else { TEXT };
    let p = ui.painter();
    let count = progress_of.map(|(n, goal)| p.layout_no_wrap(format!("{} / {}", format::compact(n), format::compact(goal)), reg(12.0), MUTED));
    let count_w = count.as_ref().map_or(0.0, |g| g.size().x + 10.0);
    let words = p.layout(t.text.clone(), reg(13.0), color, (w - 24.0 - count_w).max(40.0));
    let h = words.size().y;
    let (r, _) = ui.allocate_exact_size(vec2(w, h + if progress_of.is_some() { 9.0 } else { 0.0 }), Sense::hover());
    let p = ui.painter();
    p.text(pos2(r.left(), r.top() + 9.0), Align2::LEFT_CENTER, if t.done { ph::CHECK_CIRCLE } else { ph::CIRCLE }, reg(15.0), if t.done { GREEN } else { MUTED });
    p.galley(pos2(r.left() + 24.0, r.top()), words, color);
    if let Some(g) = count {
        p.galley(pos2(r.right() - g.size().x, r.top() + 1.0), g, MUTED);
    }
    if let Some((n, goal)) = progress_of {
        let bar = Rect::from_min_size(pos2(r.left() + 24.0, r.top() + h + 4.0), vec2(w - 24.0, 4.0));
        progress(ui, id, bar, if goal > 0.0 { (n / goal) as f32 } else { 0.0 }, GREEN);
    }
}

/// Offered once, when a downloaded copy is opened.
impl App {
    pub fn install_dialog(&mut self, ctx: &egui::Context) {
        if self.settings.install_asked || self.installed || self.connect.is_some() {
            return;
        }
        let frame = egui::Frame::new().fill(CARD).stroke(Stroke::new(1.0_f32, BORDER_STRONG)).corner_radius(12).inner_margin(24);
        let modal = egui::Modal::new("install".into()).frame(frame).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(text("Add to Windows?", semi(18.0), TEXT));
            ui.label(text("You'll find Atlas Dashboard in Windows search, and can uninstall it from Settings > Apps.", reg(14.0), MUTED));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if button(ui, ph::DOWNLOAD_SIMPLE, "Install").clicked() {
                    self.install();
                }
                if button(ui, ph::X, "Not now").clicked() {
                    self.settings.install_asked = true;
                }
            });
        });
        if modal.should_close() {
            self.settings.install_asked = true;
        }
    }
}
