//! Time charts: axes, motion, crosshair and tooltip on top of `curve`.
use crate::{
    curve::{soften, trend, Curve, Fade},
    format,
    model::HOUR,
    theme::*,
    widgets::line,
};
use chrono::{Local, Offset, TimeZone};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, Context, Id, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::hash::Hash;

/// What a chart shows. `points` is only called when `stamp` changes.
pub struct Plot<'a> {
    pub id: Id,
    /// Name and colour of each line.
    pub lines: Vec<(String, Color32)>,
    pub from: f64,
    pub to: f64,
    /// Noise shorter than this many seconds is smoothed away.
    pub reach: f64,
    /// Zero means disconnected, and should stay a sharp drop.
    pub drops: bool,
    pub unit: &'a str,
    pub extra: Extra<'a>,
}

#[derive(Default)]
pub struct Extra<'a> {
    /// Charts with the same link share one crosshair.
    pub link: Option<Id>,
    /// Draws the values as they are, this many seconds apart, without smoothing.
    pub exact: Option<f64>,
    /// Fixes the top of the scale.
    pub top: Option<f64>,
    /// Stretches of time to shade.
    pub bands: Vec<(f64, f64)>,
    pub band_color: Color32,
    /// Hides the times, for a chart directly above one that shows them.
    pub no_times: bool,
    /// Extra line in the tooltip for a moment in time.
    pub note: Option<&'a dyn Fn(f64) -> String>,
}

const MORPH: f64 = 0.55;
const SWEEP: f64 = 0.9;

fn ease_out(t: f64) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0) as f32).powi(4)
}

fn ease_in_out(t: f64) -> f32 {
    let t = t.clamp(0.0, 1.0) as f32;
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// One line as fractions of the chart. It begins at `start`, because data may
/// not reach back to the left edge.
#[derive(Clone, Default)]
struct Shown {
    start: f32,
    heights: Vec<f32>,
}

/// Lives between frames, one per chart.
#[derive(Clone, Default)]
struct Motion {
    key: u64,
    top: f64,
    step: f64,
    /// Heights as fractions of the chart: where the morph started and ends.
    old: Vec<Shown>,
    new: Vec<Shown>,
    morph_from: f64,
    sweep_from: f64,
    last_pass: u64,
    tip: Option<Pos2>,
    hover_x: f32,
}

impl Motion {
    fn shown(&self, now: f64) -> Vec<Shown> {
        let t = ease_in_out((now - self.morph_from) / MORPH);
        let mix = |(a, b): (&Shown, &Shown)| Shown {
            start: a.start + (b.start - a.start) * t,
            heights: a.heights.iter().zip(&b.heights).map(|(a, b)| a + (b - a) * t).collect(),
        };
        self.old.iter().zip(&self.new).map(mix).collect()
    }

    /// Brings the state up to date and asks for more frames while moving.
    fn advance(&mut self, ctx: &Context, key: u64, fixed: Option<f64>, load: impl FnOnce() -> Vec<(f64, Vec<f64>)>) -> f64 {
        let (now, pass) = (ctx.input(|i| i.time), ctx.cumulative_pass_nr());
        let appeared = self.new.is_empty() || pass > self.last_pass + 1;
        self.last_pass = pass;
        if key != self.key || self.new.is_empty() {
            let shown = self.shown(now);
            self.key = key;
            let lines = load();
            let peak = lines.iter().flat_map(|l| &l.1).copied().fold(0.0, f64::max);
            self.step = nice_step(peak.max(1.0) * 1.04, 4.0);
            self.top = (peak * 1.04 / self.step).ceil().max(1.0) * self.step;
            if let Some(top) = fixed {
                (self.top, self.step) = (top, top / 4.0);
            }
            let top = self.top;
            self.new = lines
                .into_iter()
                .map(|(start, l)| Shown { start: start as f32, heights: l.iter().map(|v| (v / top) as f32).collect() })
                .collect();
            self.old = if shown.len() == self.new.len() { shown } else { self.new.clone() };
            self.morph_from = now;
        }
        if appeared {
            self.sweep_from = now;
            self.old.clone_from(&self.new);
        }
        if now < (self.morph_from + MORPH).max(self.sweep_from + SWEEP) {
            ctx.request_repaint();
        }
        now
    }
}

fn with_motion<R>(ctx: &Context, id: Id, f: impl FnOnce(&mut Motion) -> R) -> R {
    let mut m = ctx.data_mut(|d| d.remove_temp::<Motion>(id)).unwrap_or_default();
    let r = f(&mut m);
    ctx.data_mut(|d| d.insert_temp(id, m));
    r
}

/// Smallest round step that covers `max` in at most `ticks` steps.
fn nice_step(max: f64, ticks: f64) -> f64 {
    let raw = (max / ticks).max(1.0);
    let mag = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].into_iter().map(|m| m * mag).find(|s| *s >= raw * 0.999).unwrap_or(raw)
}

fn time_step(window: f64, max_labels: f64) -> f64 {
    [300.0, 600.0, 900.0, 1800.0, HOUR, 2.0 * HOUR, 3.0 * HOUR, 4.0 * HOUR, 6.0 * HOUR]
        .into_iter()
        .find(|s| window / s <= max_labels)
        .unwrap_or(12.0 * HOUR)
}

/// Dot with a soft halo that sits on the line.
fn dot(p: &Painter, at: Pos2, r: f32, color: Color32, alpha: f32) {
    p.circle_filled(at, r * 2.1, color.gamma_multiply(0.20 * alpha));
    p.circle_filled(at, r, color.gamma_multiply(alpha));
}

/// Vertical line that fades out towards the top.
fn crosshair(p: &Painter, x: f32, plot: Rect, alpha: f32) {
    let x = p.round_to_pixel_center(x);
    let half = 0.5 / p.ctx().pixels_per_point();
    let mut mesh = Mesh::default();
    for (y, a) in [(plot.top(), 0.15), (plot.bottom(), 1.0)] {
        let c = FAINT.gamma_multiply(a * alpha);
        mesh.colored_vertex(pos2(x - half, y), c);
        mesh.colored_vertex(pos2(x + half, y), c);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    p.add(Shape::mesh(mesh));
}

/// Smooths samples into a line, and says how far across the chart it begins.
fn fit(samples: &[(f64, f64)], from: f64, to: f64, reach: f64, drops: bool) -> (f64, Vec<f64>) {
    let first = samples.first().map_or(from, |s| s.0);
    // Leaves room for at least a short line when data has only just begun.
    let start = ((first - from) / (to - from)).clamp(0.0, 0.995);
    let start = if start < 0.02 { 0.0 } else { start };
    let begin = from + (to - from) * start;
    (start, soften(trend(samples, begin, to, reach, drops)))
}

/// Values read straight off the samples, so a peak keeps its height.
fn exact(samples: &[(f64, f64)], from: f64, to: f64, gap: f64) -> Vec<f64> {
    let steps = ((to - from) / gap).round().max(1.0) as usize;
    let at = |t: f64| {
        let next = samples.partition_point(|s| s.0 < t);
        match (next.checked_sub(1).map(|i| samples[i]), samples.get(next)) {
            (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0),
            (Some(s), None) => s.1,
            (None, Some(s)) => s.1,
            (None, None) => 0.0,
        }
    };
    (0..=steps).map(|i| at(from + (to - from) * i as f64 / steps as f64)).collect()
}

fn curve(area: Rect, shown: &Shown) -> Curve {
    let left = area.left() + area.width() * shown.start;
    Curve::new(Rect::from_min_max(pos2(left, area.top()), area.max), &shown.heights)
}

pub fn sparkline<'a>(
    ui: &Ui,
    id: Id,
    rect: Rect,
    color: Color32,
    stamp: impl Hash,
    (from, to): (f64, f64),
    points: impl FnOnce() -> Vec<(f64, f64)> + 'a,
) {
    with_motion(ui.ctx(), id, |m| {
        let load = || vec![fit(&points(), from, to, (to - from) / 14.0, true)];
        let now = m.advance(ui.ctx(), key(stamp, 1), None, load);
        let reveal = ease_out((now - m.sweep_from) / SWEEP);
        let p = sweep(ui.painter(), rect, reveal);
        for shown in m.shown(now) {
            let c = curve(rect, &shown);
            c.fill(&p, Fade::ToBase, color, 0.26);
            c.stroke(&p, 2.0, color);
            dot(ui.painter(), pos2(rect.right(), c.y_at(rect.right())), 3.5, color, end_alpha(reveal));
        }
    });
}

fn key(stamp: impl Hash, lines: usize) -> u64 {
    Id::new((stamp, lines)).value()
}

/// Limits drawing to the part of the chart that has been revealed so far.
fn sweep(p: &Painter, rect: Rect, reveal: f32) -> Painter {
    let mut clip = rect.expand(6.0);
    if reveal < 1.0 {
        clip.set_right(rect.left() + rect.width() * reveal);
    }
    p.with_clip_rect(clip.intersect(p.clip_rect()))
}

fn end_alpha(reveal: f32) -> f32 {
    ((reveal - 0.94) / 0.06).clamp(0.0, 1.0)
}

/// Expects a right-to-left layout, so the last line is placed first.
pub fn legend(ui: &mut Ui, lines: &[(String, Color32)]) {
    let max = (ui.available_width() / lines.len() as f32 - 40.0).clamp(20.0, 150.0);
    for (name, color) in lines.iter().rev() {
        let text = ui.painter().layout_no_wrap(name.clone(), reg(13.0), MUTED).size().x.ceil().min(max);
        let (r, _) = ui.allocate_exact_size(vec2(22.0 + text, 20.0), Sense::hover());
        let y = r.center().y + 1.0;
        let key = Rect::from_min_max(pos2(r.left(), y - 1.5), pos2(r.left() + 14.0, y + 1.5));
        ui.painter().rect_filled(key, 2, *color);
        line(ui.painter(), pos2(r.left() + 22.0, r.center().y), text + 0.5, name, reg(13.0), MUTED);
        ui.add_space(8.0);
    }
}

pub fn show(ui: &mut Ui, height: f32, plot: &Plot, stamp: impl Hash, points: impl Fn(usize) -> Vec<(f64, f64)>) {
    let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let ctx = ui.ctx().clone();
    with_motion(&ctx, plot.id, |m| {
        let load = || {
            (0..plot.lines.len())
                .map(|i| match plot.extra.exact {
                    Some(gap) => (0.0, exact(&points(i), plot.from, plot.to, gap)),
                    None => fit(&points(i), plot.from, plot.to, plot.reach, plot.drops),
                })
                .collect()
        };
        let now = m.advance(&ctx, key(stamp, plot.lines.len()), plot.extra.top, load);
        draw(ui, outer, &resp, plot, m, now);
    });
}

fn draw(ui: &Ui, outer: Rect, resp: &egui::Response, plot: &Plot, m: &mut Motion, now: f64) {
    let ctx = ui.ctx();
    let p = ui.painter();
    let area = Rect::from_min_max(outer.min + vec2(46.0, 10.0), outer.max - vec2(12.0, if plot.extra.no_times { 8.0 } else { 28.0 }));
    let span = plot.to - plot.from;
    let x = |t: f64| area.left() + ((t - plot.from) / span) as f32 * area.width();

    for (a, b) in &plot.extra.bands {
        let r = Rect::from_x_y_ranges(x(*a).max(area.left())..=x(*b).min(area.right()), area.y_range());
        if r.width() > 0.0 {
            p.rect_filled(r, 0, plot.extra.band_color.gamma_multiply(0.13));
        }
    }

    // Labels fade in with the new scale while the lines morph to it.
    let fresh = ease_out((now - m.morph_from) / MORPH);
    let label = MUTED.gamma_multiply(fresh);
    for i in 0..=(m.top / m.step).round() as usize {
        let v = i as f64 * m.step;
        let y = p.round_to_pixel_center(area.bottom() - (v / m.top) as f32 * area.height());
        let color = if i == 0 { BORDER_STRONG } else { GRID_LINE };
        p.hline(area.x_range(), y, Stroke::new(1.0_f32, color));
        p.text(pos2(area.left() - 12.0, y), Align2::RIGHT_CENTER, format!("{}{}", format::axis(v), if plot.unit == "%" { "%" } else { "" }), reg(12.0), label);
    }
    // Times fall on round local hours.
    let offset = Local
        .timestamp_opt(plot.to as i64, 0)
        .single()
        .map_or(0.0, |d| d.offset().fix().local_minus_utc() as f64);
    let step = time_step(span, (area.width() / 95.0).max(2.0) as f64);
    let mut t = ((plot.from + offset) / step).ceil() * step - offset;
    while t <= plot.to && !plot.extra.no_times {
        if x(t) > area.left() + 24.0 && x(t) < area.right() - 24.0 {
            p.text(pos2(x(t), area.bottom() + 17.0), Align2::CENTER_CENTER, format::time(t, "%-I:%M %p"), reg(12.0), label);
        }
        t += step;
    }

    let reveal = ease_out((now - m.sweep_from) / SWEEP);
    let clipped = sweep(p, area, reveal);
    let curves: Vec<Curve> = m.shown(now).iter().map(|s| curve(area, s)).collect();
    let alone = curves.len() == 1;
    for (c, (_, color)) in curves.iter().zip(&plot.lines) {
        // Two full fills would mix into mud, so shared charts get a short glow.
        let (fade, alpha) = if alone { (Fade::ToBase, 0.30) } else { (Fade::Below(44.0), 0.07) };
        c.fill(&clipped, fade, *color, alpha);
    }
    for (c, (_, color)) in curves.iter().zip(&plot.lines) {
        c.stroke(&clipped, 2.25, *color);
    }
    for (c, (_, color)) in curves.iter().zip(&plot.lines) {
        dot(p, pos2(area.right(), c.y_at(area.right())), 4.0, *color, end_alpha(reveal));
    }

    // Hover: the crosshair follows the mouse exactly and the dots ride the curve.
    let mouse = resp.hover_pos().filter(|at| area.expand(8.0).contains(*at));
    // Linked charts leave a note of where the mouse is, as a share of the width.
    let pass = ctx.cumulative_pass_nr();
    let mut elsewhere = None;
    if let Some(link) = plot.extra.link {
        let note = ctx.data(|d| d.get_temp::<(u64, Id, f32)>(link));
        if let Some(at) = mouse {
            let share = ((at.x - area.left()) / area.width()).clamp(0.0, 1.0);
            if note.is_none_or(|n| n.1 != plot.id || n.2 != share) {
                ctx.request_repaint();
            }
            ctx.data_mut(|d| d.insert_temp(link, (pass, plot.id, share)));
        } else {
            elsewhere = note.filter(|n| n.1 != plot.id && n.0 + 1 >= pass).map(|n| area.left() + n.2 * area.width());
        }
    }
    let shown = ctx.animate_bool_with_time(plot.id.with("hover"), mouse.is_some() || elsewhere.is_some(), 0.14);
    if let Some(x) = elsewhere {
        m.hover_x = x;
    }
    if let Some(at) = mouse {
        m.hover_x = at.x.clamp(area.left(), area.right());
    }
    if shown <= 0.0 {
        m.tip = None;
        return;
    }
    let hx = m.hover_x;
    crosshair(p, hx, area, shown);
    for (c, (_, color)) in curves.iter().zip(&plot.lines) {
        if hx < c.left() {
            continue;
        }
        let at = pos2(hx, c.y_at(hx));
        p.circle_filled(at, 9.0, color.gamma_multiply(0.22 * shown));
        p.circle_filled(at, 5.0, CARD.gamma_multiply(shown));
        p.circle_filled(at, 3.75, color.gamma_multiply(shown));
    }

    let f = ((hx - area.left()) / area.width()) as f64;
    let note = plot.extra.note.map(|n| n(plot.from + f * span));
    let size = vec2(200.0, 40.0 + 22.0 * (curves.len() + note.is_some() as usize) as f32);
    let left = if hx + 18.0 + size.x > area.right() { hx - 18.0 - size.x } else { hx + 18.0 };
    let mid = mouse.map_or(area.center().y, |at| at.y);
    let lowest = (area.bottom() - size.y - 4.0).max(area.top());
    let goal = pos2(left, (mid - size.y / 2.0).clamp(area.top(), lowest));
    // The tooltip glides after the mouse at the same pace on any frame rate.
    let dt = ctx.input(|i| i.stable_dt).min(0.05);
    let mut pos = m.tip.map_or(goal, |now| now + (goal - now) * (1.0 - (-26.0 * dt).exp()));
    if pos.distance(goal) < 0.3 {
        pos = goal;
    } else {
        ctx.request_repaint();
    }
    m.tip = Some(pos);

    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, resp.id));
    let a = |c: Color32| c.gamma_multiply(shown);
    let tip = Rect::from_min_size(pos, size);
    p.add(egui::Shadow { offset: [0, 6], blur: 20, spread: 0, color: a(Color32::from_black_alpha(110)) }.as_shape(tip, 10));
    p.rect(tip, 10, a(RAISED), Stroke::new(1.0_f32, a(BORDER_STRONG)), StrokeKind::Inside);
    line(&p, tip.min + vec2(14.0, 19.0), 172.0, &format::time(plot.from + f * span, "%a %-I:%M %p"), reg(12.0), a(MUTED));
    for (i, (c, (name, color))) in curves.iter().zip(&plot.lines).enumerate() {
        let at = tip.min + vec2(14.0, 42.0 + 22.0 * i as f32);
        p.rect_filled(Rect::from_min_size(at - vec2(0.0, 1.0), vec2(12.0, 3.0)), 2, a(*color));
        let value = ((area.bottom() - c.y_at(hx)) / area.height()) as f64 * m.top;
        let value = if hx < c.left() { "No data".into() } else { format!("{}{}", format::short(value), plot.unit) };
        let r = line(&p, at + vec2(20.0, 0.0), 90.0, &value, semi(13.5), a(TEXT));
        line(&p, pos2(r.right() + 8.0, at.y), tip.right() - r.right() - 20.0, name, reg(12.5), a(MUTED));
    }
    if let Some(note) = note {
        line(&p, tip.min + vec2(14.0, 42.0 + 22.0 * curves.len() as f32), 176.0, &note, reg(12.5), a(MUTED));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_lines_reach_their_peak() {
        let line = exact(&[(10.0, 0.0), (20.0, 100.0), (30.0, 0.0)], 0.0, 40.0, 5.0);
        assert_eq!(line, [0.0, 0.0, 0.0, 50.0, 100.0, 50.0, 0.0, 0.0, 0.0]);
        assert_eq!(exact(&[], 0.0, 10.0, 5.0), [0.0; 3]);
    }
    use crate::curve::GRID;

    #[test]
    fn picks_round_steps() {
        assert_eq!(nice_step(40.0e6, 4.0), 10.0e6);
        assert_eq!(nice_step(33.0e6, 4.0), 10.0e6);
        assert_eq!(nice_step(720.0e6, 4.0), 200.0e6);
    }

    #[test]
    fn morph_starts_at_the_old_shape_and_ends_at_the_new_one() {
        let flat = |v: f32| vec![Shown { start: v / 2.0, heights: vec![v; GRID] }];
        let m = Motion { old: flat(0.0), new: flat(1.0), morph_from: 10.0, ..Default::default() };
        assert_eq!(m.shown(10.0)[0].heights[0], 0.0);
        assert_eq!((m.shown(10.0 + MORPH)[0].heights[0], m.shown(10.0 + MORPH)[0].start), (1.0, 0.5));
        assert!((m.shown(10.0 + MORPH / 2.0)[0].heights[0] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn a_line_begins_where_its_data_begins() {
        let samples: Vec<_> = (50..=100).map(|t| (t as f64, 5.0)).collect();
        assert_eq!(fit(&samples, 0.0, 100.0, 10.0, true).0, 0.5);
        assert_eq!(fit(&samples, 49.5, 100.0, 10.0, true).0, 0.0);
    }
}
