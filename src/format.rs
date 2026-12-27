//! Turning numbers and times into short, readable text.
use chrono::{Local, TimeZone};

/// 1_362_000_000 -> "1.36b", 204_700_000 -> "204.7m"
pub fn short(v: f64) -> String {
    let a = v.abs();
    let (n, suffix) = if a >= 999_950_000_000_000.0 {
        (v / 1e15, "qd")
    } else if a >= 999_950_000_000.0 {
        (v / 1e12, "t")
    } else if a >= 999_950_000.0 {
        (v / 1e9, "b")
    } else if a >= 999_950.0 {
        (v / 1e6, "m")
    } else if a >= 1e3 {
        (v / 1e3, "k")
    } else {
        return format!("{v:.0}");
    };
    if n.abs() >= 99.995 { format!("{n:.1}{suffix}") } else { format!("{n:.2}{suffix}") }
}

/// Axis labels: like `short`, without trailing zeros.
pub fn axis(v: f64) -> String {
    let s = short(v);
    let n = s.trim_end_matches(char::is_alphabetic);
    let suffix = &s[n.len()..];
    if suffix.is_empty() {
        return s;
    }
    let n = if n.contains('.') { n.trim_end_matches('0').trim_end_matches('.') } else { n };
    format!("{n}{suffix}")
}

/// 1092 -> "1,092", 2.5 -> "2.5"
pub fn grouped(v: f64) -> String {
    let s = format!("{:.2}", v.abs());
    let (whole, part) = s.split_once('.').unwrap_or((&s, ""));
    let mut out = String::from(if v < 0.0 { "-" } else { "" });
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    let part = part.trim_end_matches('0');
    if part.is_empty() { out } else { format!("{out}.{part}") }
}

/// Exact while it is short enough to read, otherwise like `axis`.
pub fn compact(v: f64) -> String {
    if v.abs() < 100_000.0 { grouped(v) } else { axis(v) }
}

pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    let (d, h, m, s) = (s / 86400, s / 3600 % 24, s / 60 % 60, s % 60);
    if d > 0 { format!("{d}d {h:02}:{m:02}:{s:02}") } else { format!("{h:02}:{m:02}:{s:02}") }
}

/// Rough length of time: "2h 05m", "14m", "40s"
pub fn span(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m", s / 60),
        _ => format!("{}h {:02}m", s / 3600, s / 60 % 60),
    }
}

pub fn time(t: f64, pattern: &str) -> String {
    Local.timestamp_opt(t as i64, 0).single().map(|d| d.format(pattern).to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_numbers() {
        assert_eq!(short(0.0), "0");
        assert_eq!(short(1_500.0), "1.50k");
        assert_eq!(short(28_230_000.0), "28.23m");
        assert_eq!(short(204_700_000.0), "204.7m");
        assert_eq!(short(999_990_000.0), "1.00b");
        assert_eq!(short(130_800_124_107_683.0), "130.8t");
        assert_eq!(short(2.5e15), "2.50qd");
        assert_eq!((grouped(1_234_567.0), grouped(2.5), grouped(-11.0)), ("1,234,567".into(), "2.5".into(), "-11".into()));
        assert_eq!((compact(4137.0), compact(30e6)), ("4,137".into(), "30m".into()));
        assert_eq!(short(-3_579_000.0), "-3.58m");
    }

    #[test]
    fn trims_axis_labels() {
        assert_eq!(axis(0.0), "0");
        assert_eq!(axis(40_000_000.0), "40m");
        assert_eq!(axis(2_500_000.0), "2.5m");
        assert_eq!(axis(100_000_000.0), "100m");
    }

    #[test]
    fn formats_time_spans() {
        assert_eq!(clock(2132.0), "00:35:32");
        assert_eq!(clock(90_061.0), "1d 01:01:01");
        assert_eq!(span(59.0), "59s");
        assert_eq!(span(7_500.0), "2h 05m");
    }
}
