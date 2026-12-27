//! Everything beyond honey: quests, inventory, amulets, shop, blender, stars.
use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct Details {
    pub amulets: Vec<Amulet>,
    /// Fields the Guiding Star may pick next, with their chance in percent.
    pub stars: Vec<(String, u32)>,
    pub blender: Option<Blender>,
    pub shop: Vec<ShopItem>,
    pub dapper_quests: u64,
    pub quests: Vec<Quest>,
    /// Bears without an active quest, and how many of theirs are finished.
    pub resting: Vec<(String, u64)>,
    /// Most first.
    pub inventory: Vec<(String, f64)>,
    /// Biggest first.
    pub changes: Vec<(String, f64)>,
}

#[derive(Clone, Debug)]
pub struct Amulet {
    pub name: &'static str,
    pub icon: String,
    pub tier: String,
    pub passives: Vec<String>,
    pub stats: Vec<AmuletStat>,
}

#[derive(Clone, Debug)]
pub struct AmuletStat {
    pub name: String,
    pub value: String,
    pub good: bool,
}

#[derive(Clone, Debug)]
pub struct Blender {
    pub item: String,
    pub ready: f64,
    pub amount: f64,
}

#[derive(Clone, Debug)]
pub struct ShopItem {
    pub name: String,
    pub potential: f64,
    pub needs: u64,
    pub resets_at: f64,
}

#[derive(Clone, Debug)]
pub struct Quest {
    pub name: String,
    pub giver: String,
    pub note: String,
    pub beesmas: bool,
    pub current: bool,
    pub tasks: Vec<Task>,
}

#[derive(Clone, Debug)]
pub struct Task {
    pub text: String,
    pub done: bool,
    pub progress: Option<(f64, f64)>,
}

impl Quest {
    pub fn done(&self) -> usize {
        self.tasks.iter().filter(|t| t.done).count()
    }
}

/// Bears with a main questline, and how long it is.
const QUESTLINES: [(&str, u64); 6] =
    [("Black Bear", 75), ("Mother Bear", 14), ("Science Bear", 31), ("Panda Bear", 27), ("Dapper Bear", 20), ("Spirit Bear", 30)];

const AMULETS: [(&str, &str); 7] = [
    ("king_beetle", "King Beetle Amulet"), ("moon", "Moon Amulet"), ("ant", "Ant Amulet"), ("shell", "Shell Amulet"),
    ("stick_bug", "Stick Bug Amulet"), ("cog", "Cog Amulet"), ("star", "Star Amulet"),
];

/// Badge name to field name.
const FIELDS: [(&str, &str); 17] = [
    ("Dandelion", "Dandelion Field"), ("Bamboo", "Bamboo Field"), ("Pine Tree", "Pine Tree Forest"), ("Mushroom", "Mushroom Field"),
    ("Spider", "Spider Field"), ("Stump", "Stump Field"), ("Rose", "Rose Field"), ("Sunflower", "Sunflower Field"),
    ("Pineapple", "Pineapple Patch"), ("Pumpkin", "Pumpkin Patch"), ("Blue Flower", "Blue Flower Field"),
    ("Strawberry", "Strawberry Field"), ("Coconut", "Coconut Field"), ("Clover", "Clover Field"), ("Cactus", "Cactus Field"),
    ("Mountain Top", "Mountain Top Field"), ("Pepper", "Pepper Patch"),
];

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_owned()
}

fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// `{"Treat": 5}` as pairs.
fn pairs(v: &Value) -> Vec<(String, f64)> {
    v.as_object().map_or(Vec::new(), |m| m.iter().map(|(k, n)| (k.trim().to_owned(), number(n))).collect())
}

fn amulet((key, name): (&str, &'static str), all: &Value) -> Option<Amulet> {
    let v = all.get(key).filter(|v| v.is_object())?;
    let tier = text(&v["tier"]);
    let stat = |s: &Value| {
        let (n, how) = (number(&s["value"]), text(&s["modifier"]));
        let before = if how == "x" { "x" } else if how.starts_with('+') && n >= 0.0 { "+" } else if how.starts_with('-') && n > 0.0 { "-" } else { "" };
        let after = if how.ends_with('%') { "%" } else { "" };
        let value = format!("{before}{}{after}", crate::format::grouped(n));
        AmuletStat { name: text(&s["name"]), value, good: n > 0.0 && !how.starts_with('-') }
    };
    Some(Amulet {
        name,
        icon: if tier.is_empty() { format!("amulets/{key}") } else { format!("amulets/{key}_{}", tier.to_lowercase()) },
        passives: list(&v["passives"]).iter().map(text).collect(),
        stats: list(&v["stats"]).iter().map(stat).collect(),
        tier,
    })
}

fn quest(v: &Value, current: &str) -> Quest {
    let (name, giver) = (text(&v["name"]), text(&v["giver"]));
    let note = match v["previous_completed_quests"].as_u64() {
        None => String::new(),
        Some(n) if v["is_main_questline"] != true => format!("{n} completed"),
        Some(n) => match QUESTLINES.iter().find(|q| q.0 == giver) {
            Some((_, total)) => format!("Quest {} of {total}", n + 1),
            None => format!("Quest {}", n + 1),
        },
    };
    let task = |t: &Value| Task {
        text: text(&t["description"]),
        done: t["completed"] == true,
        progress: t["progress"].as_f64().zip(t["goal"].as_f64()),
    };
    Quest {
        current: !name.is_empty() && name == current,
        beesmas: v["is_beesmas"] == true,
        tasks: list(&v["nodes"]).iter().map(task).collect(),
        name,
        giver,
        note,
    }
}

/// "RedExtract" to "Red Extract".
fn spaced(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_uppercase() && !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

pub fn read(stats: &Value, inventory: &Value) -> Details {
    let completed = pairs(&stats["quests_completed"]);
    let quests: Vec<Quest> =
        list(&stats["quests"]["quests_list"]).iter().map(|q| quest(q, &text(&stats["quests"]["current_quest"]))).collect();

    // The five weakest field badges are the candidates, the weakest most likely.
    let mut badges: Vec<(&str, f64)> = list(&stats["badges"])
        .iter()
        .filter_map(|b| Some((FIELDS.iter().find(|f| f.0 == text(&b["name"]))?.1, number(&b["value"]))))
        .collect();
    badges.sort_by(|a, b| a.1.total_cmp(&b.1));
    let stars = badges.iter().take(5).enumerate().map(|(i, b)| (b.0.to_owned(), ((5 - i) as f64 / 15.0 * 100.0).round() as u32)).collect();

    let mut shop: Vec<&Value> = list(&stats["dapper_bear_shop"]["items"]).iter().collect();
    shop.sort_by_key(|i| i["index"].as_i64().unwrap_or(0));
    let finished = |bear: &str| completed.iter().filter(|c| c.0 == bear).map(|c| c.1).fold(0.0, f64::max) as u64;
    let dapper_line = list(&stats["quests"]["quests_list"])
        .iter()
        .find(|q| text(&q["giver"]) == "Dapper Bear" && q["is_main_questline"] == true)
        .and_then(|q| q["previous_completed_quests"].as_u64());

    let mut resting: Vec<(String, u64)> = QUESTLINES
        .iter()
        .filter(|q| finished(q.0) > 0 && !quests.iter().any(|a| a.giver == q.0))
        .map(|q| (q.0.to_owned(), finished(q.0)))
        .collect();
    resting.sort_by_key(|r| std::cmp::Reverse(r.1));

    let by_size = |mut v: Vec<(String, f64)>| {
        v.retain(|i| i.1 != 0.0);
        v.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()).then_with(|| a.0.cmp(&b.0)));
        v
    };
    let blender = &stats["blender_data"];
    let item = text(&blender["item"]);
    Details {
        amulets: AMULETS.iter().filter_map(|a| amulet(*a, &stats["amulets"])).collect(),
        stars,
        blender: (!item.is_empty())
            .then(|| Blender { item: spaced(&item), ready: number(&blender["ready"]), amount: number(&blender["amount"]) }),
        shop: shop
            .into_iter()
            .map(|i| ShopItem {
                name: text(&i["name"]),
                potential: number(&i["potential"]),
                needs: i["quest_requirement"].as_u64().unwrap_or(0),
                resets_at: number(&i["resets_at"]),
            })
            .collect(),
        dapper_quests: finished("Dapper Bear").max(dapper_line.unwrap_or(0)),
        quests,
        resting,
        inventory: by_size(pairs(&inventory["inventory"])),
        changes: by_size(pairs(&inventory["changes"])),
    }
}

pub fn sample() -> Details {
    let v: Value = serde_json::from_str(include_str!("../assets/sample.json")).expect("bundled sample is valid");
    read(&v, &v["inventory"])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_everything() {
        let d = sample();
        assert_eq!(d.amulets.len(), 5);
        assert_eq!(d.amulets[3].icon, "amulets/shell_diamond");
        assert_eq!(d.amulets[0].stats[0].value, "+89%");
        assert_eq!(d.amulets[4].stats[0].value, "x2.5");
        assert_eq!(d.stars.iter().map(|s| s.1).collect::<Vec<_>>(), [33, 27, 20, 13, 7]);
        assert_eq!(d.stars[0].0, "Coconut Field");
        assert_eq!(d.blender.unwrap().item, "Red Extract");
        assert_eq!((d.shop.len(), d.dapper_quests), (6, 4));
        assert_eq!(d.quests[1].note, "Quest 12 of 14");
        assert_eq!((d.quests[1].done(), d.quests[2].current), (2, true));
        assert_eq!(d.resting, [("Science Bear".to_owned(), 31), ("Dapper Bear".to_owned(), 4)]);
        assert_eq!(d.changes[0], ("Treat".to_owned(), 237.0));
    }

    #[test]
    fn missing_or_odd_data_is_just_empty() {
        for v in [json!({}), Value::Null, json!({"quests": 5, "amulets": [], "badges": "x", "dapper_bear_shop": {"items": null}, "blender_data": {"item": null}})] {
            let d = read(&v, &v);
            assert!(d.quests.is_empty() && d.amulets.is_empty() && d.stars.is_empty() && d.blender.is_none() && d.inventory.is_empty());
        }
    }
}
