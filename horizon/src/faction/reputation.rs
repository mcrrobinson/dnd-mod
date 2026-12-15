//! Per-player faction standing, -1000 to 1000 per faction (Java `Reputation`). Stored as a player
//! attachment, kept on death like the Java's persistent data, and synced so the Journal's
//! Factions tab can draw it (it carries each faction's name and colour, as the Java's
//! `reputation_sync` packet did, since a client has no faction data of its own).
//!
//! The arithmetic is pure ([`ReputationData::apply`], [`ReputationData::decay`]); the host glue
//! in `faction::mod` turns its results into action-bar lines, chat and sounds.

use std::collections::BTreeMap;

use mod_api::{AttachmentCodec, AttachmentError, AttachmentType, Compound, Tag, Text};

use super::model::{Faction, MAX, MIN, ReputationTier};
use crate::quest::util::{self, Color, TextExt, lit, tr};

/// What caused a change. Rivals only react to gains from sources that allow it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Kill,
    Hit,
    Raid,
    Bounty,
    Trade,
    Theft,
    Quest,
    Command,
    Rescue,
    Tribute,
}

impl Source {
    pub fn rivals(self) -> bool {
        matches!(
            self,
            Source::Bounty | Source::Trade | Source::Quest | Source::Rescue | Source::Tribute
        )
    }
}

/// Daily caps on gains (reset each in-game day).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    None,
    Kill,
    Trade,
    Tribute,
}

impl Cap {
    fn key(self) -> &'static str {
        match self {
            Cap::None => "none",
            Cap::Kill => "kill",
            Cap::Trade => "trade",
            Cap::Tribute => "tribute",
        }
    }
}

/// One delta in a batch.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub faction: String,
    pub delta: i32,
    pub cap: Cap,
    pub limit: i32,
}

/// A faction as the client sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct FactionView {
    pub id: String,
    pub name: String,
    pub color: u32,
    pub value: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReputationData {
    pub values: BTreeMap<String, i32>,
    /// The day the cap counters belong to; `None` before the first change.
    pub cap_day: Option<i64>,
    pub decay_day: Option<i64>,
    pub caps: BTreeMap<String, i32>,
    /// Per rival faction, the fraction of a point of rival loss not applied yet (-1 to 0).
    pub carry: BTreeMap<String, f64>,
    /// Every loaded faction with this player's value, for the client.
    pub view: Vec<FactionView>,
}

impl ReputationData {
    pub fn start_of(faction: &Faction, race: Option<&str>) -> i32 {
        race.and_then(|r| faction.start_by_race.get(r).copied())
            .unwrap_or(faction.start)
    }

    pub fn get(&self, faction: &Faction, race: Option<&str>) -> i32 {
        self.values
            .get(&faction.id)
            .copied()
            .unwrap_or_else(|| Self::start_of(faction, race))
    }

    pub fn store(&mut self, faction: &str, value: i32) {
        self.values
            .insert(faction.to_owned(), value.clamp(MIN, MAX));
    }

    /// Drops the stored value so the standing reads as the start again.
    pub fn reset(&mut self, faction: &str) {
        self.values.remove(faction);
        self.carry.remove(faction);
    }

    /// Today's cap counters; reset when the day changes.
    fn roll_caps(&mut self, today: i64) {
        if self.cap_day != Some(today) {
            if self.decay_day.is_none() {
                self.decay_day = Some(today);
            }
            self.cap_day = Some(today);
            self.caps.clear();
        }
    }

    /// Whole points of a rival loss of `exact`; the part under one point is carried, so small
    /// gains add up.
    pub fn rival_loss(&mut self, rival: &str, exact: f64) -> i32 {
        let total = self.carry.get(rival).copied().unwrap_or(0.0) + exact;
        let whole = (total.signum() * (total.abs() + 1.0e-9).floor()) as i32;
        let carry = total - f64::from(whole);
        if carry.abs() < 1.0e-9 {
            self.carry.remove(rival);
        } else {
            self.carry.insert(rival.to_owned(), carry);
        }
        whole
    }

    /// Applies a batch: daily caps, rivals and clamping. Returns `(faction, before, after)` for each
    /// faction whose value moved, in batch order.
    pub fn apply(
        &mut self,
        factions: &dyn Fn(&str) -> Option<Faction>,
        race: Option<&str>,
        source: Source,
        entries: &[Entry],
        today: i64,
    ) -> Vec<(Faction, i32, i32)> {
        self.roll_caps(today);
        let mut deltas: Vec<(String, i32)> = Vec::new();
        let merge = |deltas: &mut Vec<(String, i32)>, id: &str, d: i32| match deltas
            .iter_mut()
            .find(|(f, _)| f == id)
        {
            Some((_, v)) => *v += d,
            None => deltas.push((id.to_owned(), d)),
        };
        for entry in entries {
            let Some(faction) = factions(&entry.faction) else {
                continue;
            };
            let mut delta = entry.delta;
            if delta > 0 && entry.cap != Cap::None && entry.limit > 0 {
                let key = format!("{}/{}", faction.id, entry.cap.key());
                let used = self.caps.get(&key).copied().unwrap_or(0);
                delta = delta.min(entry.limit - used);
                if delta <= 0 {
                    continue;
                }
                self.caps.insert(key, used + delta);
            }
            merge(&mut deltas, &faction.id, delta);
            // Rivals lose a share of a gain; computed from the base delta, so rivals never chain.
            if delta > 0 && source.rivals() {
                for (rival, factor) in &faction.rivals {
                    if factions(rival).is_none() {
                        continue;
                    }
                    let loss = self.rival_loss(rival, f64::from(delta) * factor);
                    if loss != 0 {
                        merge(&mut deltas, rival, loss);
                    }
                }
            }
        }
        let mut applied = Vec::new();
        for (id, delta) in deltas {
            let Some(faction) = factions(&id) else {
                continue;
            };
            let before = self.get(&faction, race);
            self.store(&id, before + delta);
            let after = self.get(&faction, race);
            if after != before {
                applied.push((faction, before, after));
            }
        }
        applied
    }

    /// Grudges fade: each new day moves negative standing up by the faction's `decay_per_day`,
    /// never past 0. Returns whether anything changed.
    pub fn decay(&mut self, all: &[Faction], race: Option<&str>, today: i64) -> bool {
        self.roll_caps(today);
        let last = self.decay_day.unwrap_or(today);
        self.decay_day = Some(today);
        if today <= last {
            return false;
        }
        let days = (today - last).min(400);
        let mut changed = false;
        for faction in all {
            let value = self.get(faction, race);
            if faction.decay_per_day > 0 && value < 0 {
                self.store(
                    &faction.id,
                    (i64::from(value) + days * i64::from(faction.decay_per_day)).min(0) as i32,
                );
                changed = true;
            }
        }
        changed
    }

    pub fn refresh_view(&mut self, all: &[Faction], race: Option<&str>) {
        self.view = all
            .iter()
            .map(|f| FactionView {
                id: f.id.clone(),
                name: f.name.clone(),
                color: f.color,
                value: self.get(f, race),
            })
            .collect();
    }
}

/// True when `a` should be named over `b`: bigger amount, then a loss before a gain.
fn bigger_change(a: i32, b: i32) -> bool {
    if a.abs() != b.abs() {
        return a.abs() > b.abs();
    }
    a < 0 && b > 0
}

fn delta_text(faction: &Faction, delta: i32) -> Text {
    lit(format!("{} ", util::signed(delta)))
        .color(if delta > 0 { Color::Green } else { Color::Red })
        .append(faction.display_name())
}

/// One short action-bar line: one or two factions by name; with three or more the biggest change
/// is named and the rest fold into a count.
pub fn action_bar_line(deltas: &[(Faction, i32)]) -> Text {
    let mut line = util::empty();
    if deltas.len() <= 2 {
        for (i, (f, d)) in deltas.iter().enumerate() {
            if i > 0 {
                line = line.append(lit(", ").color(Color::Gray));
            }
            line = line.append(delta_text(f, *d));
        }
        return line;
    }
    let mut top = 0;
    for (i, (_, d)) in deltas.iter().enumerate() {
        if bigger_change(*d, deltas[top].1) {
            top = i;
        }
    }
    line = line
        .append(delta_text(&deltas[top].0, deltas[top].1))
        .append(lit(", ").color(Color::Gray));
    let others: Vec<i32> = deltas
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != top)
        .map(|(_, (_, d))| *d)
        .collect();
    let shared = others[0];
    if others.iter().all(|d| *d == shared) {
        line.append(
            tr(
                "faction.dndclasses.actionbar.others_same",
                vec![lit(util::signed(shared)), lit(others.len().to_string())],
            )
            .color(if shared > 0 { Color::Green } else { Color::Red }),
        )
    } else {
        line.append(
            tr(
                "faction.dndclasses.actionbar.others_mixed",
                vec![lit(others.len().to_string())],
            )
            .color(Color::Gray),
        )
    }
}

/// The chat line for a tier change, and whether it went up; `None` when the tier is the same.
pub fn tier_change(faction: &Faction, before: i32, after: i32) -> Option<(Text, bool)> {
    let was = ReputationTier::of(before);
    let now = ReputationTier::of(after);
    if was == now {
        return None;
    }
    Some((
        tr(
            "faction.dndclasses.tier_change",
            vec![faction.display_name(), now.display_name()],
        ),
        now > was,
    ))
}

// ------------------------------------------------------------------ codec

fn map_int(map: &BTreeMap<String, i32>) -> Tag {
    let mut c = Compound::new();
    for (k, v) in map {
        c.insert(k.as_str().into(), Tag::Int(*v));
    }
    Tag::Compound(c)
}

fn encode(data: &ReputationData) -> Result<Compound, AttachmentError> {
    let mut c = Compound::new();
    c.insert("values".into(), map_int(&data.values));
    c.insert("caps".into(), map_int(&data.caps));
    if let Some(d) = data.cap_day {
        c.insert("day".into(), Tag::Long(d));
    }
    if let Some(d) = data.decay_day {
        c.insert("decay_day".into(), Tag::Long(d));
    }
    let mut carry = Compound::new();
    for (k, v) in &data.carry {
        carry.insert(k.as_str().into(), Tag::Double(v.to_bits()));
    }
    c.insert("carry".into(), Tag::Compound(carry));
    let view = data
        .view
        .iter()
        .map(|v| {
            let mut e = Compound::new();
            e.insert("id".into(), Tag::String(v.id.as_str().into()));
            e.insert("name".into(), Tag::String(v.name.as_str().into()));
            e.insert("color".into(), Tag::Int(v.color as i32));
            e.insert("value".into(), Tag::Int(v.value));
            Tag::Compound(e)
        })
        .collect();
    c.insert("view".into(), Tag::List(view));
    Ok(c)
}

fn read_int_map(c: &Compound, key: &str) -> BTreeMap<String, i32> {
    let mut out = BTreeMap::new();
    if let Some(Tag::Compound(m)) = c.get(&key.into()) {
        for (k, v) in m.iter() {
            if let Tag::Int(i) = v {
                out.insert(k.to_string_lossy(), *i);
            }
        }
    }
    out
}

fn long(c: &Compound, key: &str) -> Option<i64> {
    match c.get(&key.into()) {
        Some(Tag::Long(v)) => Some(*v),
        Some(Tag::Int(v)) => Some(i64::from(*v)),
        _ => None,
    }
}

fn decode(c: &Compound) -> Result<ReputationData, AttachmentError> {
    let mut carry = BTreeMap::new();
    if let Some(Tag::Compound(m)) = c.get(&"carry".into()) {
        for (k, v) in m.iter() {
            if let Tag::Double(d) = v {
                carry.insert(k.to_string_lossy(), f64::from_bits(*d));
            }
        }
    }
    let mut view = Vec::new();
    if let Some(Tag::List(items)) = c.get(&"view".into()) {
        for item in items {
            if let Tag::Compound(e) = item {
                view.push(FactionView {
                    id: crate::core::nbt::string(e, "id").unwrap_or_default(),
                    name: crate::core::nbt::string(e, "name").unwrap_or_default(),
                    color: crate::core::nbt::int_or(e, "color", 0xAAAAAA) as u32,
                    value: crate::core::nbt::int_or(e, "value", 0),
                });
            }
        }
    }
    Ok(ReputationData {
        values: read_int_map(c, "values"),
        caps: read_int_map(c, "caps"),
        cap_day: long(c, "day"),
        decay_day: long(c, "decay_day"),
        carry,
        view,
    })
}

/// Saved with the player, kept on death, synced to them for the Journal.
pub static REPUTATION: AttachmentType<ReputationData> = AttachmentType {
    namespace: "dndclasses",
    name: "reputation",
    default: ReputationData::default,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: true,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::faction::model::Matcher;

    fn faction(id: &str, rivals: Vec<(&str, f64)>) -> Faction {
        Faction {
            id: id.into(),
            name: format!("faction.{id}"),
            color: 0,
            members: Matcher::Tag(id.into()),
            settlements: None,
            start: 0,
            start_by_race: [("dndclasses:halfling".to_owned(), 150)]
                .into_iter()
                .collect(),
            rivals: rivals.into_iter().map(|(r, f)| (r.to_owned(), f)).collect(),
            decay_per_day: 5,
            hit_member: 0,
            kill_member: 0,
            kill_member_overrides: vec![],
            betrayal: 0,
            enemy_kills: vec![],
            enemy_kill_overrides: vec![],
            kill_cap: 30,
            raid_won: 0,
            raid_defeated: 0,
            raid_lost: 0,
            bounty_minor: 0,
            bounty_major: 0,
            trade: 1,
            trade_cap: 15,
            theft_witnessed: 0,
            monster_kills: vec![],
            monster_kill_overrides: vec![],
        }
    }

    fn lookup(id: &str) -> Option<Faction> {
        match id {
            "h" => Some(faction("h", vec![("g", -0.5)])),
            "g" => Some(faction("g", vec![])),
            _ => None,
        }
    }

    #[test]
    fn start_by_race() {
        let d = ReputationData::default();
        assert_eq!(
            d.get(&lookup("h").unwrap(), Some("dndclasses:halfling")),
            150
        );
        assert_eq!(d.get(&lookup("h").unwrap(), None), 0);
    }

    #[test]
    fn rivals_carry_fractions() {
        let mut d = ReputationData::default();
        let e = |delta| Entry {
            faction: "h".into(),
            delta,
            cap: Cap::None,
            limit: 0,
        };
        let r = d.apply(&lookup, None, Source::Trade, &[e(1)], 0);
        assert_eq!(r.len(), 1);
        assert_eq!(d.values.get("g"), None);
        d.apply(&lookup, None, Source::Trade, &[e(1)], 0);
        assert_eq!(d.values.get("g"), Some(&-1));
        // Kills don't move rivals.
        d.apply(&lookup, None, Source::Kill, &[e(10)], 0);
        assert_eq!(d.values.get("g"), Some(&-1));
    }

    #[test]
    fn daily_caps() {
        let mut d = ReputationData::default();
        let e = Entry {
            faction: "h".into(),
            delta: 20,
            cap: Cap::Kill,
            limit: 30,
        };
        d.apply(&lookup, None, Source::Kill, std::slice::from_ref(&e), 0);
        d.apply(&lookup, None, Source::Kill, std::slice::from_ref(&e), 0);
        assert_eq!(d.values.get("h"), Some(&30));
        d.apply(&lookup, None, Source::Kill, std::slice::from_ref(&e), 1);
        assert_eq!(d.values.get("h"), Some(&50));
    }

    #[test]
    fn clamps_and_decays() {
        let mut d = ReputationData::default();
        d.store("h", -5000);
        assert_eq!(d.values.get("h"), Some(&-1000));
        let all = vec![lookup("h").unwrap()];
        assert!(!d.decay(&all, None, 10));
        assert!(d.decay(&all, None, 12));
        assert_eq!(d.values.get("h"), Some(&-990));
        d.store("h", -3);
        assert!(d.decay(&all, None, 13));
        assert_eq!(d.values.get("h"), Some(&0));
    }

    #[test]
    fn codec_round_trips() {
        let mut d = ReputationData::default();
        d.store("h", 42);
        d.cap_day = Some(3);
        d.carry.insert("g".into(), -0.5);
        d.refresh_view(&[lookup("h").unwrap()], None);
        assert_eq!(decode(&encode(&d).unwrap()).unwrap(), d);
    }

    #[test]
    fn bigger_change_order() {
        assert!(bigger_change(-5, 5));
        assert!(!bigger_change(5, -5));
        assert!(bigger_change(6, -5));
    }
}
