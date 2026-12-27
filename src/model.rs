//! What the dashboard knows about each account, independent of where it came from.

pub const HOUR: f64 = 3600.0;
pub const DAY: f64 = 24.0 * HOUR;

/// Honey arrives in bursts, whenever the macro converts, so the rate is always
/// measured over this many seconds.
const RATE_WINDOW: f64 = 900.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Unix time in seconds.
    pub t: f64,
    pub honey: f64,
    pub per_hour: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Planter {
    pub name: String,
    pub field: String,
    /// When it is fully grown, if gumtune sent a time.
    pub until: Option<f64>,
    /// 0..=1, when it is known.
    pub growth: Option<f32>,
}

impl Planter {
    pub fn ready(&self, now: f64) -> bool {
        self.until.map_or(self.growth.is_some_and(|g| g >= 1.0), |t| t <= now)
    }
}

/// Seconds left are stored in this order.
pub const NECTARS: [(&str, [u8; 3]); 5] = [
    ("Comforting", [0x7e, 0x9e, 0xb3]),
    ("Motivating", [0x93, 0x7d, 0xb3]),
    ("Satisfying", [0xb3, 0x98, 0xa7]),
    ("Refreshing", [0x78, 0xb3, 0x75]),
    ("Invigorating", [0xb3, 0x59, 0x51]),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Info,
    Warn,
}

/// Atlas reports about once a minute, so silence means something is wrong.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Online,
    /// Quiet for a few minutes. gumtune shows these in orange.
    Idle,
    Offline,
}

impl State {
    /// The same limits gumtune uses.
    pub fn after(silence: f64) -> Self {
        if silence > 900.0 {
            Self::Offline
        } else if silence > 300.0 {
            Self::Idle
        } else {
            Self::Online
        }
    }
}

#[derive(Clone, Debug)]
pub struct Log {
    pub t: f64,
    pub level: Level,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Account {
    pub id: u64,
    /// 0 for the first login, 1 for the second. Decides the colour.
    pub slot: usize,
    pub username: String,
    pub state: State,
    /// When Atlas last sent something.
    pub seen: f64,
    /// Start of the session.
    pub since: f64,
    /// Honey per hour as Atlas reports it.
    pub rate: f64,
    /// Oldest first.
    pub history: Vec<Sample>,
    pub planters: Vec<Planter>,
    pub nectars: [f64; 5],
    /// Newest first.
    pub logs: Vec<Log>,
    pub details: std::sync::Arc<crate::details::Details>,
    pub hour: Option<std::sync::Arc<crate::hour::Hour>>,
}

/// Total gained along the way. Spending honey does not count against it.
pub fn gains(samples: &[Sample]) -> Vec<f64> {
    let mut total = 0.0;
    let mut out = Vec::with_capacity(samples.len());
    for (i, s) in samples.iter().enumerate() {
        if i > 0 {
            total += (s.honey - samples[i - 1].honey).max(0.0);
        }
        out.push(total);
    }
    out
}

impl Account {
    pub fn honey(&self) -> f64 {
        self.history.last().map_or(0.0, |s| s.honey)
    }

    pub fn per_hour(&self) -> f64 {
        if self.state == State::Offline { 0.0 } else { self.rate }
    }

    pub fn window(&self, from: f64) -> &[Sample] {
        &self.history[self.history.partition_point(|s| s.t < from)..]
    }

    /// Honey gained since `from`.
    pub fn earned(&self, from: f64) -> f64 {
        gains(self.window(from)).last().copied().unwrap_or(0.0)
    }

    pub fn average(&self, from: f64) -> f64 {
        match self.window(from) {
            [a, .., b] if b.t > a.t => self.earned(from) / (b.t - a.t) * HOUR,
            _ => 0.0,
        }
    }

    pub fn best(&self, from: f64) -> f64 {
        self.window(from).iter().map(|s| s.per_hour).fold(0.0, f64::max)
    }

    pub fn warnings(&self, from: f64) -> usize {
        self.logs.iter().filter(|l| l.level == Level::Warn && l.t >= from).count()
    }

    /// Adds readings of the honey total. Points next to a known one are skipped.
    pub fn record(&mut self, points: impl IntoIterator<Item = (f64, f64)>, now: f64) {
        for (t, honey) in points {
            let i = self.history.partition_point(|s| s.t < t);
            let near = |s: Option<&Sample>| s.is_some_and(|s| (s.t - t).abs() < 10.0);
            // The newest total always counts, or a live number would lag behind.
            if i == self.history.len() && near(self.history.last()) {
                self.history[i - 1].honey = honey;
            } else if !near(self.history.get(i)) && !near(i.checked_sub(1).and_then(|i| self.history.get(i))) {
                self.history.insert(i, Sample { t, honey, per_hour: 0.0 });
            }
        }
        // One day at one reading a minute is plenty; only the last hour is denser.
        let mut kept = f64::MIN;
        self.history.retain(|s| {
            let keep = s.t >= now - DAY - HOUR && (s.t >= now - HOUR || s.t - kept >= 50.0);
            if keep {
                kept = s.t;
            }
            keep
        });
        self.measure_rates();
    }

    fn measure_rates(&mut self) {
        let (Some(first), Some(last)) = (self.history.first(), self.history.last()) else { return };
        let (start, end) = (first.t, last.t);
        let span = (end - start).min(RATE_WINDOW);
        let total = gains(&self.history);
        let gained_by = |h: &[Sample], t: f64| {
            let i = h.partition_point(|s| s.t <= t).clamp(1, h.len() - 1);
            let f = ((t - h[i - 1].t) / (h[i].t - h[i - 1].t)).clamp(0.0, 1.0);
            total[i - 1] + (total[i] - total[i - 1]) * f
        };
        let rates: Vec<f64> = if span < 60.0 {
            vec![self.rate; self.history.len()]
        } else {
            let h = &self.history;
            let rate = |s: &Sample| {
                let to = s.t.max(start + span);
                (gained_by(h, to) - gained_by(h, to - span)) / span * HOUR
            };
            h.iter().map(rate).collect()
        };
        for (s, r) in self.history.iter_mut().zip(rates) {
            s.per_hour = r;
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn account(history: Vec<Sample>) -> Account {
        Account {
            id: 1, slot: 0, username: "a".into(), state: State::Online, seen: 0.0, since: 0.0, rate: 24.0, history,
            planters: vec![], nectars: [0.0; 5], logs: vec![], details: Default::default(), hour: None,
        }
    }

    #[test]
    fn earnings_only_count_the_window() {
        let a = account(
            (0..=4).map(|i| Sample { t: i as f64 * 1800.0, honey: i as f64 * 10.0, per_hour: 20.0 + i as f64 }).collect(),
        );
        assert_eq!(a.earned(0.0), 40.0);
        assert_eq!(a.earned(3600.0), 20.0);
        assert_eq!(a.average(3600.0), 20.0);
        assert_eq!(a.best(0.0), 24.0);
        assert_eq!(a.earned(99_999.0), 0.0);
    }

    #[test]
    fn offline_accounts_have_no_rate() {
        let mut a = account(vec![Sample { t: 0.0, honey: 40.0, per_hour: 9.0 }]);
        a.state = State::Offline;
        assert_eq!(a.per_hour(), 0.0);
        assert_eq!(a.honey(), 40.0);
    }

    #[test]
    fn silence_turns_orange_then_offline() {
        assert_eq!([60.0, 299.0, 660.0, 901.0].map(State::after), [State::Online, State::Online, State::Idle, State::Offline]);
    }

    #[test]
    fn rates_even_out_bursts() {
        // 300 honey every 5 minutes is 3600 an hour, however it arrives.
        let mut a = account(vec![]);
        a.record((0..=120).map(|m| (m as f64 * 60.0, (m / 5 * 300) as f64)), 7200.0);
        assert!(a.history.iter().all(|s| (s.per_hour - 3600.0).abs() < 1300.0));
        assert!((a.average(0.0) - 3600.0).abs() < 1.0);
    }

    #[test]
    fn spending_is_not_a_loss() {
        let mut a = account(vec![]);
        a.record([(0.0, 100.0), (600.0, 200.0), (1200.0, 20.0), (1800.0, 70.0)], 1800.0);
        assert_eq!(a.earned(0.0), 150.0);
        assert!(a.history.iter().all(|s| s.per_hour >= 0.0));
        assert_eq!(a.honey(), 70.0);
    }

    #[test]
    fn readings_merge_in_order_without_duplicates() {
        let mut a = account(vec![]);
        a.record([(1000.0, 5.0)], 1000.0);
        a.record([(400.0, 1.0), (1003.0, 5.0), (700.0, 3.0)], 1000.0);
        assert_eq!(a.history.iter().map(|s| s.t).collect::<Vec<_>>(), [400.0, 700.0, 1000.0]);
        a.record([(1004.0, 6.0)], 1004.0);
        assert_eq!((a.history.len(), a.honey()), (3, 6.0));
        a.record([(200_000.0, 9.0)], 200_000.0);
        assert_eq!(a.history.len(), 1);
    }
}
