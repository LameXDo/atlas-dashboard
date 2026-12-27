//! Small building blocks shared by every page.
use crate::{model::State, theme::*};
use eframe::egui::{
    self, pos2, text::LayoutJob, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Painter,
    Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType,
};
use egui_phosphor::regular as ph;

pub const RADIUS: u8 = 10;
const CONTROL_H: f32 = 36.0;

pub fn text(s: impl Into<String>, font: FontId, color: Color32) -> RichText {
    RichText::new(s).font(font).color(color)
}

/// Paints one line, vertically centred on `pos`, cut with "…" if wider than `max_w`.
pub fn line(p: &Painter, pos: Pos2, max_w: f32, s: &str, font: FontId, color: Color32) -> Rect {
    let mut job = LayoutJob::simple_singleline(s.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(0.0));
    let galley = p.layout_job(job);
    let rect = Align2::LEFT_CENTER.anchor_size(pos, galley.size());
    p.galley(rect.min, galley, color);
    rect
}

pub fn card_bg(p: &Painter, rect: Rect) {
    p.rect(rect, RADIUS, CARD, Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(RADIUS)
        .inner_margin(20)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn focus_ring(ui: &Ui, resp: &Response, radius: u8) {
    if resp.has_focus() {
        let r = CornerRadius::same(radius + 2);
        ui.painter().rect_stroke(resp.rect.expand(2.0), r, Stroke::new(1.5_f32, MUTED), StrokeKind::Inside);
    }
}

fn describe(resp: &Response, label: &str) {
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
}

/// Button with an icon and label, drawn in a given place.
pub fn button_at(ui: &Ui, rect: Rect, id: egui::Id, icon: &str, label: &str) -> Response {
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let hover = ui.ctx().animate_bool(id.with("hover"), resp.hovered());
    let p = ui.painter();
    let fill = RAISED.lerp_to_gamma(RAISED_HOVER, hover);
    p.rect(rect, 8, fill, Stroke::new(1.0_f32, BORDER_STRONG), StrokeKind::Inside);
    let icon = p.layout_no_wrap(icon.into(), reg(16.0), TEXT);
    let label_g = p.layout_no_wrap(label.into(), semi(13.5), TEXT);
    let gap = if label.is_empty() { 0.0 } else { 8.0 };
    let x = rect.center().x - (icon.size().x + gap + label_g.size().x) / 2.0;
    let y = rect.center().y;
    let after = x + icon.size().x + gap;
    p.galley(pos2(x, y - icon.size().y / 2.0), icon, TEXT);
    p.galley(pos2(after, y - label_g.size().y / 2.0), label_g, TEXT);
    focus_ring(ui, &resp, 8);
    describe(&resp, label);
    resp
}

pub fn button(ui: &mut Ui, icon: &str, label: &str) -> Response {
    let w = ui.painter().layout_no_wrap(label.into(), semi(13.5), TEXT).size().x + 24.0 + 28.0;
    let (id, rect) = ui.allocate_space(vec2(w, CONTROL_H));
    button_at(ui, rect, id, icon, label)
}

/// Icon with no frame until hovered. `name` is its tooltip.
pub fn icon_button_at(ui: &Ui, rect: Rect, id: egui::Id, icon: &str, name: &str) -> Response {
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(name);
    let hover = ui.ctx().animate_bool(id.with("hover"), resp.hovered());
    let p = ui.painter();
    p.rect_filled(rect, 8, RAISED.gamma_multiply(hover));
    let color = MUTED.lerp_to_gamma(TEXT, hover);
    p.text(rect.center(), Align2::CENTER_CENTER, icon, reg(17.0), color);
    focus_ring(ui, &resp, 8);
    describe(&resp, name);
    resp
}

pub fn icon_button(ui: &mut Ui, icon: &str, name: &str) -> Response {
    let (id, rect) = ui.allocate_space(vec2(32.0, 32.0));
    icon_button_at(ui, rect, id, icon, name)
}

/// A row of options where exactly one is on.
pub fn segmented<T: Copy + PartialEq>(ui: &mut Ui, name: &str, value: &mut T, options: &[(T, &str)]) {
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, s)| ui.painter().layout_no_wrap((*s).into(), semi(13.0), TEXT).size().x + 24.0)
        .collect();
    let total = widths.iter().sum::<f32>() + 6.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total, CONTROL_H), Sense::hover());
    let id = ui.id().with(name);
    ui.painter().rect(rect, 8, SIDEBAR, Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
    let mut x = rect.left() + 3.0;
    let mut cells = Vec::new();
    for ((option, label), w) in options.iter().zip(widths) {
        let cell = Rect::from_min_size(pos2(x, rect.top() + 3.0), vec2(w, CONTROL_H - 6.0));
        let resp = ui
            .interact(cell, id.with(*label), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() {
            *value = *option;
        }
        resp.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, *value == *option, *label));
        cells.push((cell, resp, *option, *label));
        x += w;
    }
    if let Some((cell, ..)) = cells.iter().find(|c| c.2 == *value) {
        // The highlight slides between options.
        let left = ui.ctx().animate_value_with_time(id.with("x"), cell.left() - rect.left(), 0.12);
        let width = ui.ctx().animate_value_with_time(id.with("w"), cell.width(), 0.12);
        let pill = Rect::from_min_size(pos2(rect.left() + left, cell.top()), vec2(width, cell.height()));
        ui.painter().rect_filled(pill, 6, RAISED_HOVER);
    }
    for (cell, resp, option, label) in cells {
        let color = if option == *value || resp.hovered() { TEXT } else { MUTED };
        ui.painter().text(cell.center(), Align2::CENTER_CENTER, label, semi(13.0), color);
        focus_ring(ui, &resp, 6);
    }
}

pub fn toggle(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *on, name));
    let t = ui.ctx().animate_bool(resp.id, *on);
    let p = ui.painter();
    p.rect_filled(rect, 12, RAISED_HOVER.lerp_to_gamma(TEXT, t));
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, t);
    p.circle_filled(pos2(x, rect.center().y), 9.0, MUTED.lerp_to_gamma(BG, t));
    focus_ring(ui, &resp, 12);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn state_label(state: State, silence: f64) -> (String, Color32) {
    match state {
        State::Online => (format!("{} Online", ph::CHECK_CIRCLE), GREEN),
        State::Idle => (format!("{} {:.0}m ago", ph::WARNING_CIRCLE, (silence / 60.0).floor()), WARN),
        State::Offline => (format!("{} Offline", ph::X_CIRCLE), RED),
    }
}

/// Counts up to a new value, so live numbers move instead of jumping.
pub fn rolling(ui: &Ui, id: impl std::hash::Hash, value: f64) -> f64 {
    let id = ui.id().with(id);
    let now = ui.input(|i| i.time);
    let (from, to, start) = ui.data(|d| d.get_temp::<(f64, f64, f64)>(id)).unwrap_or((value, value, now - 1.0));
    let ease = |t: f64| 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3);
    let shown = from + (to - from) * ease((now - start) / 0.8);
    let (next, shown) = if to == value { ((from, to, start), shown) } else { ((shown, value, now), shown) };
    ui.data_mut(|d| d.insert_temp(id, next));
    if now - next.2 < 0.8 {
        ui.ctx().request_repaint();
        return shown;
    }
    value
}

/// Status always pairs its colour with an icon and a word.
pub fn status(p: &Painter, pos: Pos2, state: State, silence: f64, detail: &str) {
    let (label, color) = state_label(state, silence);
    let r = line(p, pos, 200.0, &label, semi(13.0), color);
    line(p, pos2(r.right() + 10.0, pos.y), 220.0, &format!("{} {detail}", ph::CLOCK), reg(12.5), MUTED);
}

/// Moves smoothly to `value`, starting from `start` the first time it is seen.
pub fn settle(ui: &Ui, id: egui::Id, value: f32, start: f32) -> f32 {
    let seen = ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or(id, false), true));
    let goal = if seen { value } else { start };
    if !seen {
        ui.ctx().request_repaint();
    }
    ui.ctx().animate_value_with_time(id.with("v"), goal, 0.6)
}

pub fn progress(ui: &Ui, id: egui::Id, rect: Rect, fraction: f32, color: Color32) {
    let r = CornerRadius::same((rect.height() / 2.0).ceil() as u8);
    let f = settle(ui, id, fraction.clamp(0.0, 1.0), 0.0);
    ui.painter().rect_filled(rect, r, color.gamma_multiply(0.18));
    if f > 0.0 {
        // Never narrower than it is tall, so the ends stay round.
        let fill = Rect::from_min_size(rect.min, vec2((rect.width() * f).max(rect.height()), rect.height()));
        ui.painter().rect_filled(fill, r, color);
    }
}

/// Ring that empties as time runs out.
pub fn ring(ui: &Ui, id: egui::Id, center: Pos2, radius: f32, fraction: f32, color: Color32) {
    let f = settle(ui, id, fraction.clamp(0.0, 1.0), 0.0);
    crate::curve::arc(ui.painter(), center, radius, 1.0, 3.5, color.gamma_multiply(0.20));
    if f > 0.0 {
        crate::curve::arc(ui.painter(), center, radius, f, 3.5, color);
    }
}

pub struct Stat {
    pub icon: &'static str,
    pub label: String,
    pub value: String,
    pub note: String,
    pub color: Color32,
}

pub fn stat(icon: &'static str, label: impl Into<String>, value: String, note: impl Into<String>) -> Stat {
    Stat { icon, label: label.into(), value, note: note.into(), color: TEXT }
}

/// Headline numbers side by side in one card. Wraps to two rows when narrow.
pub fn stat_strip(ui: &mut Ui, stats: &[Stat]) {
    let width = ui.available_width();
    let cols = if width < 720.0 { 2 } else { stats.len() };
    let rows = stats.len().div_ceil(cols);
    let cell = vec2(width / cols as f32, 112.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, cell.y * rows as f32), Sense::hover());
    let p = ui.painter();
    card_bg(p, rect);
    for (i, s) in stats.iter().enumerate() {
        let (cx, cy) = (i % cols, i / cols);
        let r = Rect::from_min_size(rect.min + vec2(cx as f32 * cell.x, cy as f32 * cell.y), cell);
        if cx > 0 {
            p.vline(r.left(), r.top() + 22.0..=r.bottom() - 22.0, Stroke::new(1.0_f32, BORDER));
        }
        if cy > 0 {
            p.hline(r.left() + 20.0..=r.right() - 20.0, r.top(), Stroke::new(1.0_f32, BORDER));
        }
        let x = r.left() + 22.0;
        let w = cell.x - 44.0;
        line(p, pos2(x, r.top() + 26.0), w - 24.0, &s.label, semi(13.0), MUTED);
        p.text(pos2(r.right() - 22.0, r.top() + 26.0), Align2::RIGHT_CENTER, s.icon, reg(18.0), FAINT);
        line(p, pos2(x, r.top() + 56.0), w, &s.value, bold(27.0), s.color);
        line(p, pos2(x, r.top() + 86.0), w, &s.note, reg(12.5), MUTED);
    }
}

/// Page title that is cut with "…" when there is no room.
pub fn title(ui: &mut Ui, s: &str, max_w: f32) {
    let w = ui.painter().layout_no_wrap(s.to_owned(), bold(26.0), TEXT).size().x.ceil().min(max_w);
    let (r, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
    line(ui.painter(), r.left_center(), w + 0.5, s, bold(26.0), TEXT);
}

pub fn section(ui: &mut Ui, icon: &str, title: &str) {
    ui.horizontal(|ui| {
        ui.label(text(icon, reg(18.0), MUTED));
        ui.label(text(title, semi(17.0), TEXT));
    });
}
