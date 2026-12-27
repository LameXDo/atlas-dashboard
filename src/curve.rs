//! Curve maths and drawing: trend fitting, smooth interpolation and
//! anti-aliased strokes. Knows nothing about axes, time or honey.
use eframe::egui::{pos2, vec2, Color32, Mesh, Painter, Pos2, Rect, Shape, Vec2};

/// Points a trend is evaluated at, evenly spaced across the chart.
pub const GRID: usize = 200;

/// Fits a smooth trend through noisy samples: a straight line is fitted around
/// every position, weighted towards nearby samples (LOESS). Unlike a moving
/// average it does not sag at the ends.
///
/// With `split_at_zero`, stretches at zero (disconnected) and stretches above
/// it are fitted apart, so a disconnect stays a clean drop.
pub fn trend(samples: &[(f64, f64)], from: f64, to: f64, reach: f64, split_at_zero: bool) -> Vec<f64> {
    (0..GRID)
        .map(|i| {
            let t = from + (to - from) * i as f64 / (GRID - 1) as f64;
            fit(samples, t, reach, split_at_zero)
        })
        .collect()
}

fn fit(samples: &[(f64, f64)], t: f64, reach: f64, split_at_zero: bool) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let here = samples.partition_point(|s| s.0 <= t).saturating_sub(1);
    let same_run = |v: f64| !split_at_zero || (v > 0.0) == (samples[here].1 > 0.0);

    let (mut s0, mut s1, mut s2, mut v0, mut v1) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let mut add = |(st, v): (f64, f64)| {
        let d = (st - t) / reach;
        if d.abs() >= 1.0 || !same_run(v) {
            return false;
        }
        let w = (1.0 - d.abs().powi(3)).powi(3);
        s0 += w;
        s1 += w * d;
        s2 += w * d * d;
        v0 += w * v;
        v1 += w * d * v;
        true
    };
    // Walk outwards and stop where the run or the reach ends.
    for s in samples[..=here].iter().rev() {
        if !add(*s) {
            break;
        }
    }
    for s in &samples[here + 1..] {
        if !add(*s) {
            break;
        }
    }
    if s0 <= 0.0 {
        return samples[here].1;
    }
    let det = s0 * s2 - s1 * s1;
    let v = if det > 1e-6 * s0 * s0 { (s2 * v0 - s1 * v1) / det } else { v0 / s0 };
    v.max(0.0)
}

/// Rounds the shoulders of sudden drops. Only a few neighbouring points mix, so
/// it changes how a corner looks and not what the chart says. Ends stay put.
pub fn soften(mut line: Vec<f64>) -> Vec<f64> {
    for _ in 0..2 {
        let old = line.clone();
        for i in 1..old.len().saturating_sub(1) {
            line[i] = (old[i - 1] + 2.0 * old[i] + old[i + 1]) / 4.0;
        }
    }
    line
}

/// Slopes for a monotone cubic (Fritsch-Carlson) through evenly spaced values.
/// The curve is smooth and never rises above or dips below its points.
fn slopes(y: &[f32]) -> Vec<f32> {
    let n = y.len();
    if n < 2 {
        return vec![0.0; n];
    }
    let d: Vec<f32> = y.windows(2).map(|w| w[1] - w[0]).collect();
    let mut m = vec![0.0; n];
    (m[0], m[n - 1]) = (d[0], d[n - 2]);
    for i in 1..n - 1 {
        let (a, b) = (d[i - 1], d[i]);
        // The harmonic mean keeps every segment within the monotone limit.
        m[i] = if a * b > 0.0 { 2.0 * a * b / (a + b) } else { 0.0 };
    }
    m
}

fn hermite(y: &[f32], m: &[f32], i: usize, u: f32) -> f32 {
    let (u2, u3) = (u * u, u * u * u);
    (2.0 * u3 - 3.0 * u2 + 1.0) * y[i]
        + (u3 - 2.0 * u2 + u) * m[i]
        + (3.0 * u2 - 2.0 * u3) * y[i + 1]
        + (u3 - u2) * m[i + 1]
}

/// A curve through evenly spaced heights, in screen space.
pub struct Curve {
    rect: Rect,
    /// Screen y at each grid position.
    y: Vec<f32>,
    m: Vec<f32>,
}

impl Curve {
    /// `heights` are fractions of `rect`: 0 is the bottom and 1 is the top.
    pub fn new(rect: Rect, heights: &[f32]) -> Self {
        let y: Vec<f32> = heights.iter().map(|h| rect.bottom() - h * rect.height()).collect();
        Self { rect, m: slopes(&y), y }
    }

    pub fn left(&self) -> f32 {
        self.rect.left()
    }

    pub fn y_at(&self, x: f32) -> f32 {
        let last = self.y.len() - 1;
        let f = ((x - self.rect.left()) / self.rect.width()).clamp(0.0, 1.0) * last as f32;
        let i = (f as usize).min(last - 1);
        hermite(&self.y, &self.m, i, f - i as f32)
    }

    /// Points close enough together that no corner can be seen.
    fn flatten(&self) -> Vec<Pos2> {
        let segments = self.y.len() - 1;
        let dx = self.rect.width() / segments as f32;
        let mut out = Vec::with_capacity(self.rect.width() as usize + segments);
        for i in 0..segments {
            let longest = dx.max((self.y[i + 1] - self.y[i]).abs());
            let steps = (longest / 1.2).ceil().clamp(1.0, 400.0) as usize;
            for s in 0..steps {
                let u = s as f32 / steps as f32;
                out.push(pos2(self.rect.left() + (i as f32 + u) * dx, hermite(&self.y, &self.m, i, u)));
            }
        }
        out.push(pos2(self.rect.right(), self.y[segments]));
        out
    }

    pub fn stroke(&self, p: &Painter, width: f32, color: Color32) {
        stroke(p, &self.flatten(), width, color);
    }

    /// Fades from the line down over `depth` points.
    pub fn fill(&self, p: &Painter, depth: Fade, color: Color32, alpha: f32) {
        let pts = self.flatten();
        let mut mesh = Mesh::default();
        for (i, pt) in pts.iter().enumerate() {
            let (end, at_line, at_end) = match depth {
                // Strength follows height, so the fill reads as light from above.
                Fade::ToBase => {
                    let base = self.rect.bottom();
                    (base, alpha * ((base - pt.y) / self.rect.height()).clamp(0.0, 1.0).sqrt(), 0.0)
                }
                Fade::Below(d) => {
                    let end = (pt.y + d).min(self.rect.bottom());
                    (end, alpha, alpha * (1.0 - (end - pt.y) / d))
                }
            };
            mesh.colored_vertex(*pt, color.gamma_multiply(at_line));
            mesh.colored_vertex(pos2(pt.x, end.max(pt.y)), color.gamma_multiply(at_end));
            if i > 0 {
                let v = i as u32 * 2;
                mesh.add_triangle(v - 2, v - 1, v);
                mesh.add_triangle(v - 1, v, v + 1);
            }
        }
        p.add(Shape::mesh(mesh));
    }
}

#[derive(Clone, Copy)]
pub enum Fade {
    ToBase,
    Below(f32),
}

/// Anti-aliased line with round ends. Points must be dense.
pub fn stroke(p: &Painter, pts: &[Pos2], width: f32, color: Color32) {
    if pts.len() < 2 || color.a() == 0 {
        return;
    }
    // One physical pixel of soft edge, whatever the display scaling is.
    let soft = 1.0 / p.ctx().pixels_per_point();
    let (inner, outer) = ((width - soft).max(0.0) / 2.0, (width + soft) / 2.0);
    let clear = Color32::TRANSPARENT;
    let mut mesh = Mesh::default();
    let mut across = |c: Pos2, n: Vec2, edge: Color32| {
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(c - n * outer, clear);
        mesh.colored_vertex(c - n * inner, edge);
        mesh.colored_vertex(c + n * inner, edge);
        mesh.colored_vertex(c + n * outer, clear);
        if i > 0 {
            for k in 0..3 {
                mesh.add_triangle(i - 4 + k, i - 3 + k, i + k);
                mesh.add_triangle(i - 3 + k, i + k, i + 1 + k);
            }
        }
    };
    // Round ends are the same strip, narrowed along a half circle.
    let n = pts.len();
    let normal = |i: usize| (pts[(i + 1).min(n - 1)] - pts[i.saturating_sub(1)]).normalized().rot90();
    let cap = |k: usize| std::f32::consts::FRAC_PI_2 * k as f32 / 6.0;
    let (first, last) = (normal(0), normal(n - 1));
    let along = |n: Vec2| vec2(n.y, -n.x) * -1.0;
    for k in 0..6 {
        let a = cap(k);
        across(pts[0] - along(first) * (inner * a.cos()), first * a.sin().max(0.05), color);
    }
    for (i, pt) in pts.iter().enumerate() {
        across(*pt, normal(i), color);
    }
    for k in (0..6).rev() {
        let a = cap(k);
        across(pts[n - 1] + along(last) * (inner * a.cos()), last * a.sin().max(0.05), color);
    }
    p.add(Shape::mesh(mesh));
}

/// Part of a circle, clockwise from the top.
pub fn arc(p: &Painter, center: Pos2, radius: f32, fraction: f32, width: f32, color: Color32) {
    let sweep = std::f32::consts::TAU * fraction.clamp(0.0, 1.0);
    let steps = (sweep * radius / 0.8).ceil().max(2.0) as usize;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = sweep * i as f32 / steps as f32;
            center + radius * vec2(a.sin(), -a.cos())
        })
        .collect();
    stroke(p, &pts, width, color);
}

/// Filled circle divided into shares, clockwise from the top. `grow` opens it.
pub fn pie(p: &Painter, center: Pos2, radius: f32, grow: f32, slices: &[(f32, Color32)]) {
    let soft = 1.0 / p.ctx().pixels_per_point();
    let spoke = |turn: f32| {
        let a = std::f32::consts::TAU * turn * grow;
        vec2(a.sin(), -a.cos())
    };
    let mut turn = 0.0;
    for (share, color) in slices.iter().filter(|s| s.0 > 0.0) {
        let steps = (share * std::f32::consts::TAU * radius / 1.5).ceil().max(1.0) as u32;
        let mut mesh = Mesh::default();
        mesh.colored_vertex(center, *color);
        for i in 0..=steps {
            let d = spoke(turn + share * i as f32 / steps as f32);
            mesh.colored_vertex(center + d * (radius - soft / 2.0), *color);
            mesh.colored_vertex(center + d * (radius + soft / 2.0), Color32::TRANSPARENT);
        }
        for i in 0..steps {
            let v = 1 + 2 * i;
            mesh.add_triangle(0, v, v + 2);
            mesh.add_triangle(v, v + 1, v + 2);
            mesh.add_triangle(v + 1, v + 3, v + 2);
        }
        p.add(Shape::mesh(mesh));
        turn += share;
    }
    // Lines in the background colour keep neighbours apart.
    if slices.iter().filter(|s| s.0 > 0.0).count() > 1 {
        let mut turn = 0.0;
        for (share, _) in slices.iter().filter(|s| s.0 > 0.0) {
            stroke(p, &[center, center + spoke(turn) * (radius + 1.0)], 2.0, crate::theme::CARD);
            turn += share;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noisy(level: impl Fn(f64) -> f64) -> Vec<(f64, f64)> {
        (0..=360).map(|i| (i as f64, level(i as f64) + if i % 2 == 0 { 1.0 } else { -1.0 })).collect()
    }

    #[test]
    fn trend_removes_noise_and_keeps_slopes_to_the_edges() {
        let line = trend(&noisy(|t| 50.0 + t), 0.0, 360.0, 20.0, true);
        assert_eq!(line.len(), GRID);
        for (i, v) in line.iter().enumerate() {
            let t = 360.0 * i as f64 / (GRID - 1) as f64;
            assert!((v - (50.0 + t)).abs() < 0.5, "{t}: {v}");
        }
    }

    #[test]
    fn a_disconnect_is_not_smeared() {
        let samples: Vec<_> = (0..=100).map(|i| (i as f64, if i < 50 { 30.0 } else { 0.0 })).collect();
        let line = trend(&samples, 0.0, 100.0, 20.0, true);
        assert!(line.iter().all(|v| *v < 1e-6 || (*v - 30.0).abs() < 1e-6));
        assert_eq!(*line.last().unwrap(), 0.0);
    }

    #[test]
    fn soften_keeps_ends_and_long_drops() {
        let line: Vec<f64> = (0..40).map(|i| if (10..30).contains(&i) { 0.0 } else { 30.0 }).collect();
        let soft = soften(line);
        assert_eq!((soft[0], soft[39], soft[20]), (30.0, 30.0, 0.0));
        assert!(soft[9] < 30.0 && soft[10] > 0.0);
        assert!(soft.iter().all(|v| (0.0..=30.0).contains(v)));
    }

    #[test]
    fn handles_too_little_data() {
        assert!(trend(&[], 0.0, 1.0, 1.0, true).iter().all(|v| *v == 0.0));
        assert!(trend(&[(0.5, 7.0)], 0.0, 1.0, 0.1, true).iter().all(|v| (*v - 7.0).abs() < 1e-9));
    }

    #[test]
    fn curve_never_overshoots() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 100.0));
        let heights = [0.2, 0.2, 0.9, 0.9, 0.0, 0.5];
        let c = Curve::new(rect, &heights);
        for p in c.flatten() {
            assert!((10.0 - 1e-3..=100.0 + 1e-3).contains(&p.y), "{p:?}");
        }
        for (i, h) in heights.iter().enumerate() {
            assert!((c.y_at(60.0 * i as f32) - (100.0 - h * 100.0)).abs() < 1e-2);
        }
    }

    #[test]
    fn flattened_points_are_dense() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0));
        let pts = Curve::new(rect, &[0.0, 1.0, 0.0, 0.4]).flatten();
        assert!(pts.windows(2).all(|w| w[0].distance(w[1]) < 3.0 && w[0].x < w[1].x));
    }
}
