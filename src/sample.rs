//! Made-up data that behaves like the real thing, for designing the app.
use crate::model::*;

const STEP: f64 = 60.0;

struct Rng(u64);
impl Rng {
    /// 0..1
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[(self.next() * items.len() as f64) as usize]
    }
}

const FIELDS: [&str; 7] = [
    "Pine Tree Forest", "Pineapple Patch", "Spider Field", "Bamboo Field",
    "Rose Field", "Mountain Top Field", "Blue Flower Field",
];

pub struct SampleSource {
    rng: Rng,
    pub friend_offline: bool,
}

impl SampleSource {
    pub fn new() -> Self {
        Self { rng: Rng(0x9E37_79B9_7F4A_7C15), friend_offline: false }
    }

    fn rate(&mut self, who: usize, t: f64) -> f64 {
        let (base, phase) = [(33.0e6, 0.4), (28.5e6, 2.6)][who];
        let wave = 0.16 * (t / 6100.0 + phase).sin() + 0.07 * (t / 1500.0 + phase * 3.0).sin();
        base * (1.0 + wave + (self.rng.next() - 0.5) * 0.05)
    }

    fn log(&mut self, t: f64) -> Log {
        let field = self.rng.pick(&FIELDS);
        let roll = self.rng.next();
        let (level, text) = if roll < 0.12 {
            (Level::Warn, format!("Failed to move to {field}"))
        } else if roll < 0.40 {
            (Level::Info, "Converting honey".into())
        } else if roll < 0.60 {
            (Level::Info, format!("Fireflies: Found in {field}"))
        } else if roll < 0.85 {
            (Level::Info, format!("Auto Quest: Collecting pollen in {field}"))
        } else {
            let task = self.rng.pick(&["Treat Dispenser", "Memory Match", "Honey Dispenser"]);
            (Level::Info, format!("Doing {task}"))
        };
        Log { t, level, text }
    }

    fn account(&mut self, who: usize, now: f64) -> Account {
        let mut honey = [612.0e6, 498.0e6][who];
        let mut history = Vec::new();
        let steps = (DAY / STEP) as i64;
        for i in (0..=steps).rev() {
            let t = now - i as f64 * STEP;
            let ago = (now - t) / HOUR;
            let down = who == 1 && (7.6..8.7).contains(&ago);
            let per_hour = if down { 0.0 } else { self.rate(who, t) };
            honey += per_hour * STEP / HOUR;
            history.push(Sample { t, honey, per_hour });
        }
        let mut logs = Vec::new();
        let mut t = now - 20.0;
        while t > now - 6.0 * HOUR {
            logs.push(self.log(t));
            t -= 40.0 + self.rng.next() * 260.0;
        }
        let planter = |name: &str, field: &str, growth: f32, hours: f64| Planter {
            name: name.into(),
            field: field.into(),
            until: Some(now + hours * HOUR * (1.0 - growth as f64)),
            growth: Some(growth),
        };
        let (planters, nectars) = if who == 0 {
            (
                vec![
                    planter("Blue Clay", "Pine Tree Forest", 0.82, 6.0),
                    planter("Tacky", "Sunflower Field", 0.46, 8.0),
                    planter("Petal", "Spider Field", 0.17, 14.0),
                ],
                [15.2, 9.4, 18.8, 6.1, 11.7],
            )
        } else {
            (
                vec![
                    planter("Red Clay", "Rose Field", 0.64, 6.0),
                    planter("Hydroponic", "Bamboo Field", 0.31, 12.0),
                ],
                [4.6, 13.9, 0.0, 10.3, 20.5],
            )
        };
        let mut details = crate::details::sample();
        details.shop.iter_mut().for_each(|s| s.resets_at += now);
        Account {
            id: who as u64 + 1,
            slot: who,
            rate: history.last().map_or(0.0, |s: &Sample| s.per_hour),
            username: ["You", "Friend"][who].into(),
            state: State::Online,
            seen: now,
            since: now - [5.4, 7.6][who] * HOUR,
            history,
            planters,
            nectars: nectars.map(|h| h * HOUR),
            logs,
            details: details.into(),
            hour: Some(crate::hour::sample(now, [33.0e6, 28.5e6][who]).into()),
        }
    }

    pub fn load(&mut self, now: f64) -> Vec<Account> {
        (0..2).map(|who| self.account(who, now)).collect()
    }

    pub fn refresh(&mut self, now: f64, accounts: &mut [Account]) {
        for (who, a) in accounts.iter_mut().enumerate() {
            let online = !(who == 1 && self.friend_offline);
            if online == (a.state == State::Offline) {
                a.state = if online { State::Online } else { State::Offline };
                (a.seen, a.since) = if online { (now, now) } else { (now - 901.0, a.since) };
                let (level, text) = if online { (Level::Info, "Connected") } else { (Level::Warn, "Disconnected") };
                a.logs.insert(0, Log { t: now, level, text: text.into() });
            }
            if online {
                a.seen = now;
                a.hour = Some(crate::hour::sample(now, [33.0e6, 28.5e6][who]).into());
            }
            let Some(&last) = a.history.last() else { continue };
            let dt = (now - last.t).max(0.0);
            let per_hour = if online { self.rate(who, now) } else { 0.0 };
            a.rate = per_hour;
            a.history.push(Sample { t: now, honey: last.honey + per_hour * dt / HOUR, per_hour });
            let old = a.history.partition_point(|s| s.t < now - DAY - HOUR);
            a.history.drain(..old);

            for n in &mut a.nectars {
                *n = (*n - dt).max(0.0);
            }
            if online {
                for p in &mut a.planters {
                    let grown = p.growth.unwrap_or(0.0) as f64;
                    let left = p.until.unwrap_or(now) - last.t;
                    let step = if left > 0.0 { (dt / left).min(1.0) } else { 1.0 };
                    p.growth = Some((grown + (1.0 - grown) * step) as f32);
                }
                if self.rng.next() < dt / 150.0 {
                    let log = self.log(now);
                    a.logs.insert(0, log);
                    a.logs.truncate(500);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_data_is_consistent() {
        let now = 1_800_000_000.0;
        let mut src = SampleSource::new();
        let mut accounts = src.load(now);
        for a in &accounts {
            assert!(a.history.windows(2).all(|w| w[0].t < w[1].t && w[0].honey <= w[1].honey));
            assert!(a.logs.windows(2).all(|w| w[0].t >= w[1].t));
        }
        src.friend_offline = true;
        src.refresh(now + 30.0, &mut accounts);
        assert!(accounts[0].state == State::Online && accounts[1].state == State::Offline);
        assert_eq!(accounts[1].per_hour(), 0.0);
        assert_eq!(accounts[1].logs[0].text, "Disconnected");
    }
}
