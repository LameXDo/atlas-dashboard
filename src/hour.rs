//! The last hour in detail: honey each minute, how full the backpack was, and
//! what the macro was doing.
use crate::{
    app::App,
    chart::{self, Extra, Plot},
    curve, format,
    model::HOUR,
    theme::*,
    widgets::*,
};
use eframe::egui::{pos2, vec2, Align, Align2, Color32, Id, Layout, Rect, Sense, Ui};
use egui_phosphor::regular as ph;
use serde_json::Value;

const GATHER: Color32 = Color32::from_rgb(0xA6, 0xFF, 0x7C);
const CONVERT: Color32 = Color32::from_rgb(0xFE, 0xCA, 0x40);
const OTHER: Color32 = Color32::from_rgb(0x85, 0x9A, 0xAD);
const BACKPACK: Color32 = Color32::from_rgb(0xA7, 0x8B, 0xFA);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Doing {
    Gathering,
    Converting,
    Other,
}

#[derive(Clone, Debug)]
pub struct Hour {
    pub end: f64,
    pub earned: f64,
    /// Honey per hour over the whole session.
    pub average: f64,
    /// Seconds spent gathering, converting and on anything else.
    pub times: [f64; 3],
    /// Honey gained per minute, placed at the middle of each minute.
    pub honey: Vec<(f64, f64)>,
    /// Percent full.
    pub backpack: Vec<(f64, f64)>,
    /// When each activity began.
    doing: Vec<(f64, Doing)>,
    fields: Vec<(f64, String)>,
}

/// `{"0": x, "12": y}` or `[x, y]`, in order, as offset and value.
fn series(v: &Value) -> Vec<(f64, &Value)> {
    let mut out: Vec<(f64, &Value)> = match v {
        Value::Object(m) => m.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v))).collect(),
        Value::Array(a) => a.iter().enumerate().map(|(i, v)| (i as f64, v)).collect(),
        _ => Vec::new(),
    };
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Honey totals, one a minute, turned into what each minute brought in.
/// Spending honey is not a loss.
fn per_minute(totals: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let gain = |w: &[(f64, f64)]| ((w[0].0 + w[1].0) / 2.0, (w[1].1 - w[0].1).max(0.0) / (w[1].0 - w[0].0) * 60.0);
    totals.windows(2).filter(|w| w[1].0 > w[0].0).map(gain).collect()
}

pub fn read(graph: &Value, totals: &[(f64, f64)]) -> Option<Hour> {
    let end = graph["time"].as_f64().filter(|t| *t > 0.0)?;
    let at = |second: f64| end - HOUR + second;
    let number = |key: &str| graph[key].as_f64().unwrap_or(0.0);
    let doing: Vec<(f64, Doing)> = series(&graph["status_changes"])
        .into_iter()
        .filter_map(|(s, v)| {
            let what = match v.as_u64()? {
                1 => Doing::Gathering,
                2 => Doing::Converting,
                _ => Doing::Other,
            };
            Some((at(s), what))
        })
        .collect();
    let mut times = ["hourGatherTime", "hourConvertTime", "hourOtherTime"].map(|k| number(k).max(0.0));
    if times == [0.0; 3] {
        for (i, (from, what)) in doing.iter().enumerate() {
            times[*what as usize] += (doing.get(i + 1).map_or(end, |n| n.0) - from).max(0.0);
        }
    }
    let hour = Hour {
        end,
        earned: number("honey_earned"),
        average: number("honey_average"),
        times,
        honey: per_minute(totals),
        backpack: series(&graph["backpack_values"]).into_iter().filter_map(|(s, v)| Some((at(s), v.as_f64()?.clamp(0.0, 100.0)))).collect(),
        doing,
        fields: series(&graph["field"]).into_iter().filter_map(|(s, v)| Some((at(s), v.as_str()?.to_owned()))).collect(),
    };
    (!hour.honey.is_empty() || !hour.backpack.is_empty()).then_some(hour)
}

impl Hour {
    fn doing_at(&self, t: f64) -> Doing {
        self.doing[..self.doing.partition_point(|d| d.0 <= t)].last().map_or(Doing::Gathering, |d| d.1)
    }

    /// "Gathering, Pine Tree Forest"
    fn describe(&self, t: f64) -> String {
        let field = self.fields[..self.fields.partition_point(|f| f.0 <= t)].last();
        match (self.doing_at(t), field) {
            (Doing::Gathering, Some((_, field))) => format!("Gathering, {field}"),
            (Doing::Gathering, None) => "Gathering".into(),
            (Doing::Converting, _) => "Converting".into(),
            (Doing::Other, _) => "Doing something else".into(),
        }
    }

    /// From when until when it was converting.
    fn converting(&self) -> Vec<(f64, f64)> {
        let mut out: Vec<(f64, f64)> = Vec::new();
        for (i, (t, what)) in self.doing.iter().enumerate() {
            if *what == Doing::Converting {
                let until = self.doing.get(i + 1).map_or(self.end, |n| n.0);
                match out.last_mut() {
                    Some(last) if last.1 >= *t => last.1 = until,
                    _ => out.push((*t, until)),
                }
            }
        }
        out
    }
}

/// Made-up rounds of six minutes: fill the backpack, convert it, walk back.
pub fn sample(now: f64, per_hour: f64) -> Hour {
    const ROUND: f64 = 360.0;
    let phase = |t: f64| t.rem_euclid(ROUND);
    let total = |t: f64| ((t / ROUND).floor() + ((phase(t) - 285.0) / 50.0).clamp(0.0, 1.0)) * per_hour / 10.0;
    let start = now - HOUR;
    let totals: Vec<_> = (0..=60).map(|m| start + m as f64 * 60.0).map(|t| (t, total(t))).collect();
    let fill = |t: f64| match phase(t) {
        p if p < 285.0 => 100.0 * (p / 270.0).min(1.0),
        p => 100.0 * (1.0 - (p - 285.0) / 50.0).max(0.0),
    };
    let mut doing = Vec::new();
    let mut round = (start / ROUND).floor() * ROUND;
    while round < now {
        doing.extend([(round, Doing::Gathering), (round + 285.0, Doing::Converting), (round + 335.0, Doing::Other)]);
        round += ROUND;
    }
    doing.retain(|d| d.0 < now);
    Hour {
        end: now,
        earned: totals[60].1 - totals[0].1,
        average: per_hour * 0.96,
        times: [2850.0, 500.0, 250.0],
        honey: per_minute(&totals),
        backpack: (0..=720).map(|i| start + i as f64 * 5.0).map(|t| (t, fill(t))).collect(),
        doing,
        fields: vec![(start, "Pine Tree Forest".into())],
    }
}

impl App {
    /// Both graphs share one time axis, next to a summary of the same hour.
    pub fn hour(&self, ui: &mut Ui, i: usize) {
        const GAP: f32 = 16.0;
        const SIDE: f32 = 290.0;
        let Some(hour) = self.accounts[i].hour.clone() else { return };
        let w = ui.available_width();
        if w < 860.0 {
            self.hour_graphs(ui, i, &hour);
            ui.add_space(GAP - 8.0);
            summary(ui, i, &hour, 0.0);
        } else {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                let left = vec2(w - SIDE - GAP, 0.0);
                let size = ui.allocate_ui_with_layout(left, Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    self.hour_graphs(ui, i, &hour);
                }).response.rect;
                ui.allocate_ui_with_layout(vec2(SIDE, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    summary(ui, i, &hour, size.height());
                });
            });
        }
        ui.add_space(GAP - 8.0);
    }

    fn hour_graphs(&self, ui: &mut Ui, i: usize, hour: &Hour) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(text(ph::BACKPACK, reg(18.0), MUTED));
                ui.label(text("Honey and backpack", semi(17.0), TEXT));
                ui.label(text(when(hour, self.now), reg(13.0), MUTED));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(text("Converting", reg(13.0), MUTED));
                    let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    ui.painter().rect_filled(r, 3, CONVERT.gamma_multiply(0.45));
                });
            });
            let link = Id::new(("hour", self.accounts[i].id));
            let plot = |name: &str, color, gap, unit, extra| Plot {
                id: link.with(name),
                lines: vec![(name.to_owned(), color)],
                from: hour.end - HOUR,
                to: hour.end,
                reach: 1.0,
                drops: false,
                unit,
                extra: Extra { link: Some(link), exact: Some(gap), bands: hour.converting(), band_color: CONVERT, ..extra },
            };
            let stamp = hour.end.to_bits();
            ui.label(text("Honey per minute", semi(13.0), MUTED));
            let describe = |t: f64| hour.describe(t);
            let honey = plot("Honey", self.color(i), 30.0, "/min", Extra { note: Some(&describe), no_times: true, ..Default::default() });
            chart::show(ui, 170.0, &honey, stamp, |_| hour.honey.clone());
            ui.label(text("Backpack", semi(13.0), MUTED));
            let backpack = plot("Backpack", BACKPACK, 10.0, "%", Extra { top: Some(100.0), ..Default::default() });
            chart::show(ui, 150.0, &backpack, stamp, |_| hour.backpack.clone());
        });
    }
}

/// gumtune's hour can lag behind, so an old one says when it ended.
fn when(hour: &Hour, now: f64) -> String {
    if now - hour.end < 300.0 { "Last hour".into() } else { format!("Hour until {}", format::time(hour.end, "%-I:%M %p")) }
}

fn summary(ui: &mut Ui, i: usize, hour: &Hour, height: f32) {
    card(ui, |ui| {
        ui.set_min_height((height - 42.0).max(0.0));
        section(ui, ph::CLOCK_COUNTER_CLOCKWISE, "Last hour");
        ui.add_space(4.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::hover());
        let half = r.width() / 2.0;
        for (n, (label, value, note, color)) in
            [("Earned", hour.earned, "honey", GREEN), ("Average", hour.average, "per hour this session", TEXT)].into_iter().enumerate()
        {
            let at = r.min + vec2(half * n as f32, 0.0);
            line(ui.painter(), at + vec2(0.0, 9.0), half - 8.0, label, semi(13.0), MUTED);
            line(ui.painter(), at + vec2(0.0, 32.0), half - 8.0, &format::short(value), bold(20.0), color);
            line(ui.painter(), at + vec2(0.0, 53.0), half, note, reg(12.0), MUTED);
        }
        ui.add_space(8.0);
        let total: f64 = hour.times.iter().sum();
        if total <= 0.0 {
            return;
        }
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 148.0), Sense::hover());
        let grow = settle(ui, resp.id.with(i), 1.0, 0.0);
        let parts: [(&str, f64, Color32); 3] =
            [("Gathering", hour.times[0], GATHER), ("Converting", hour.times[1], CONVERT), ("Other", hour.times[2], OTHER)];
        let slices = parts.map(|(_, secs, color)| ((secs / total) as f32, color));
        curve::pie(ui.painter(), r.center(), 68.0, grow, &slices);
        let mut turn = 0.0;
        for (share, _) in slices {
            // Thin slices have no room for a number. The list below has them all.
            if share >= 0.07 && grow > 0.98 {
                let a = std::f32::consts::TAU * (turn + share / 2.0);
                let far = if share < 0.15 { 50.0 } else { 42.0 };
                let at = r.center() + if share > 0.99 { vec2(0.0, 0.0) } else { far * vec2(a.sin(), -a.cos()) };
                ui.painter().text(at, Align2::CENTER_CENTER, format!("{:.0}%", share * 100.0), bold(14.0), BG);
            }
            turn += share;
        }
        ui.add_space(4.0);
        for (name, secs, color) in parts {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(Rect::from_center_size(pos2(r.left() + 5.0, r.center().y), vec2(10.0, 10.0)), 3, color);
            line(p, pos2(r.left() + 20.0, r.center().y), 140.0, name, reg(13.5), TEXT);
            let share = format!("{}, {:.0}%", format::span(secs), secs / total * 100.0);
            p.text(r.right_center(), Align2::RIGHT_CENTER, share, reg(13.0), MUTED);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_hour() {
        let g = json!({"time": 7200, "honey_earned": 50, "honey_average": 40, "hourGatherTime": 3000, "hourConvertTime": 400, "hourOtherTime": 200,
            "backpack_values": {"10": 90, "9": 80, "3600": 140}, "status_changes": {"0": 1, "100": 2, "160": 2, "200": 3}, "field": {"50": "Rose Field"}});
        let h = read(&g, &[(3600.0, 10.0), (3660.0, 70.0), (3720.0, 5.0)]).unwrap();
        assert_eq!(h.honey, [(3630.0, 60.0), (3690.0, 0.0)]);
        assert_eq!(h.backpack, [(3609.0, 80.0), (3610.0, 90.0), (7200.0, 100.0)]);
        assert_eq!(h.converting(), [(3700.0, 3800.0)]);
        assert_eq!(h.describe(3660.0), "Gathering, Rose Field");
        assert_eq!(h.describe(3750.0), "Converting");
        assert_eq!(h.times, [3000.0, 400.0, 200.0]);
        let bare = json!({"time": 7200, "backpack_values": {"0": 1}, "status_changes": {"0": 1, "100": 2, "200": 3}});
        assert_eq!(read(&bare, &[]).unwrap().times, [100.0, 100.0, 3400.0]);
        assert!(read(&json!({}), &[]).is_none() && read(&json!({"time": 7200}), &[]).is_none());
    }

    #[test]
    fn sample_honey_peaks_while_converting() {
        let h = sample(1_800_000_000.0, 36e6);
        assert!((h.earned - 36e6).abs() < 1.0);
        let peak = h.honey.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0;
        assert!(h.converting().iter().any(|c| peak > c.0 - 60.0 && peak < c.1 + 60.0));
    }
}
