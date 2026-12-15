//! Factions and reputation (Java `faction/`): the loaded factions, per-player standing, where
//! standing comes from (kills, hits, raids, bounties, trades, theft) and `/rep`.

pub mod command;
pub mod effects;
pub mod model;
pub mod reputation;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use mod_api::{EntityRef, Holder, ServerHost, Text};

pub use model::{EntityFacts, Faction, Matcher, ReputationTier, ids};
pub use reputation::{Cap, Entry, REPUTATION, ReputationData, Source};

use crate::quest::host as qh;
use crate::quest::util::{self, PlayerId, tr_or};

static FACTIONS: RwLock<Vec<Arc<Faction>>> = RwLock::new(Vec::new());

/// The loaded factions, in id order.
pub fn all() -> Vec<Arc<Faction>> {
    FACTIONS.read().map(|f| f.clone()).unwrap_or_default()
}

pub fn get(id: &str) -> Option<Arc<Faction>> {
    all().into_iter().find(|f| f.id == id)
}

/// A faction's coloured name, or its id's lang key when it isn't loaded.
pub fn faction_name(id: &str) -> Text {
    match get(id) {
        Some(f) => f.display_name(),
        None => {
            let (ns, path) = util::split_id(id);
            tr_or(
                format!("faction.{ns}.{}", path.replace('/', ".")),
                util::short_name(id),
                vec![],
            )
        }
    }
}

/// Parses every `data/<ns>/factions/<id>.json`; a bad file is logged and skipped.
pub fn load(files: &[(String, Vec<u8>)]) -> Vec<Arc<Faction>> {
    let mut loaded = Vec::new();
    for (id, bytes) in files {
        match util::parse_object(bytes).and_then(|json| Faction::parse(id, &json)) {
            Ok(f) => loaded.push(Arc::new(f)),
            Err(e) => util::log_warn("Factions", format!("Skipping faction {id}: {e}")),
        }
    }
    for f in &loaded {
        for (rival, _) in &f.rivals {
            if !loaded.iter().any(|o| &o.id == rival) {
                util::log_warn(
                    "Factions",
                    format!("Faction {} lists unknown rival {rival}", f.id),
                );
            }
        }
    }
    util::log_info("Factions", format!("Loaded {} factions", loaded.len()));
    loaded
}

pub fn publish(factions: Vec<Arc<Faction>>) {
    if let Ok(mut f) = FACTIONS.write() {
        *f = factions;
    }
}

// ------------------------------------------------------------------ reading and changing

/// Whether the player's actions don't change reputation: Dungeon Masters in DM mode.
pub fn ignored(host: &mut dyn ServerHost, player: PlayerId) -> bool {
    crate::dm::is_dm(host, player)
}

fn data(host: &mut dyn ServerHost, player: PlayerId) -> ReputationData {
    REPUTATION
        .get(host, Holder::Player(player))
        .unwrap_or_default()
}

fn save(host: &mut dyn ServerHost, player: PlayerId, mut d: ReputationData) {
    let race = qh::race_id(host, player);
    let factions: Vec<Faction> = all().iter().map(|f| (**f).clone()).collect();
    d.refresh_view(&factions, race.as_deref());
    let _ = REPUTATION.set(host, Holder::Player(player), d);
}

pub fn value(host: &mut dyn ServerHost, player: PlayerId, faction: &Faction) -> i32 {
    let race = qh::race_id(host, player);
    data(host, player).get(faction, race.as_deref())
}

pub fn tier(host: &mut dyn ServerHost, player: PlayerId, faction: &Faction) -> ReputationTier {
    ReputationTier::of(value(host, player, faction))
}

/// The tier NPCs treat the player with: a DM is Neutral to everyone (Java `TierEffects.tierWith`).
pub fn tier_with(host: &mut dyn ServerHost, player: PlayerId, faction: &Faction) -> ReputationTier {
    if ignored(host, player) {
        ReputationTier::Neutral
    } else {
        tier(host, player, faction)
    }
}

/// The first faction an entity belongs to.
pub fn faction_of(entity: &dyn EntityFacts) -> Option<Arc<Faction>> {
    all().into_iter().find(|f| f.is_member(entity))
}

/// Applies a batch of deltas from one event, with caps, rivals and feedback.
pub fn change(host: &mut dyn ServerHost, player: PlayerId, source: Source, entries: &[Entry]) {
    if entries.is_empty() || ignored(host, player) {
        return;
    }
    let race = qh::race_id(host, player);
    let today = qh::day(host);
    let mut d = data(host, player);
    let lookup = |id: &str| get(id).map(|f| (*f).clone());
    let applied = d.apply(&lookup, race.as_deref(), source, entries, today);
    save(host, player, d);
    feedback(host, player, &applied);
}

fn feedback(host: &mut dyn ServerHost, player: PlayerId, applied: &[(Faction, i32, i32)]) {
    if applied.is_empty() {
        return;
    }
    for (f, before, after) in applied {
        if let Some((line, up)) = reputation::tier_change(f, *before, *after) {
            qh::tell(host, player, line);
            if up {
                qh::sound(
                    host,
                    player,
                    "minecraft:ui.toast.challenge_complete",
                    0.5,
                    1.2,
                );
            } else {
                qh::sound(host, player, "minecraft:block.note_block.bass", 1.0, 0.6);
            }
        }
    }
    let deltas: Vec<(Faction, i32)> = applied.iter().map(|(f, b, a)| (f.clone(), a - b)).collect();
    qh::action_bar(host, player, reputation::action_bar_line(&deltas));
}

/// One faction, no cap: quests, bounties and the like.
pub fn add(host: &mut dyn ServerHost, player: PlayerId, faction: &str, delta: i32, source: Source) {
    change(
        host,
        player,
        source,
        &[Entry {
            faction: faction.to_owned(),
            delta,
            cap: Cap::None,
            limit: 0,
        }],
    );
}

/// Sets the value outright (`/rep`); works on DMs too.
pub fn set(host: &mut dyn ServerHost, player: PlayerId, faction: &Faction, new: i32) {
    let before = value(host, player, faction);
    let mut d = data(host, player);
    d.store(&faction.id, new);
    save(host, player, d);
    let after = value(host, player, faction);
    if after != before {
        feedback(host, player, &[(faction.clone(), before, after)]);
    }
}

pub fn reset(host: &mut dyn ServerHost, player: PlayerId, faction: &Faction) {
    let mut d = data(host, player);
    d.reset(&faction.id);
    save(host, player, d);
}

/// Refreshes the client's view (join, respawn, data reload).
pub fn sync(host: &mut dyn ServerHost, player: PlayerId) {
    let d = data(host, player);
    save(host, player, d);
}

// ------------------------------------------------------------------ events (Java FactionEvents)

const DECAY_CHECK_INTERVAL: u64 = 100;
const THEFT_COOLDOWN: u64 = 200;
static LAST_THEFT: Mutex<Option<HashMap<PlayerId, u64>>> = Mutex::new(None);

/// A kill by `player` (or their pet) of `killed`.
pub fn on_kill(host: &mut dyn ServerHost, player: PlayerId, killed: EntityRef) {
    if crate::quest::contracts::is_boss_minion(host, killed) {
        return;
    }
    let mut entries = Vec::new();
    {
        let Some(facts) = qh::LiveEntity::of(host, killed) else {
            return;
        };
        let factions = all();
        let mut tiers = Vec::new();
        for f in &factions {
            tiers.push(f.betrayal != 0 && f.is_member(&facts));
        }
        drop(facts);
        let betrayal_tiers: Vec<bool> = factions
            .iter()
            .zip(tiers)
            .map(|(f, need)| need && tier(host, player, f).at_least(ReputationTier::Neutral))
            .collect();
        let Some(facts) = qh::LiveEntity::of(host, killed) else {
            return;
        };
        for (f, betrayed) in factions.iter().zip(betrayal_tiers) {
            if f.is_member(&facts) {
                let mut penalty = f.kill_penalty(&facts);
                if betrayed {
                    penalty = penalty.min(f.betrayal);
                }
                entries.push(Entry {
                    faction: f.id.clone(),
                    delta: penalty,
                    cap: Cap::None,
                    limit: 0,
                });
                continue;
            }
            let mut enemy = false;
            for (enemy_id, gain) in &f.enemy_kills {
                let Some(enemy_faction) = factions.iter().find(|o| &o.id == enemy_id) else {
                    continue;
                };
                if !enemy_faction.is_member(&facts) {
                    continue;
                }
                match model::lookup(&f.enemy_kill_overrides, &facts) {
                    Some(special) => entries.push(Entry {
                        faction: f.id.clone(),
                        delta: special,
                        cap: Cap::None,
                        limit: 0,
                    }),
                    None => entries.push(Entry {
                        faction: f.id.clone(),
                        delta: *gain,
                        cap: Cap::Kill,
                        limit: f.kill_cap,
                    }),
                }
                enemy = true;
                break;
            }
            if !enemy {
                if let Some(o) = model::lookup(&f.monster_kill_overrides, &facts) {
                    entries.push(Entry {
                        faction: f.id.clone(),
                        delta: o,
                        cap: Cap::None,
                        limit: 0,
                    });
                } else if let Some(m) = model::lookup(&f.monster_kills, &facts) {
                    entries.push(Entry {
                        faction: f.id.clone(),
                        delta: m,
                        cap: Cap::Kill,
                        limit: f.kill_cap,
                    });
                }
            }
        }
    }
    change(host, player, Source::Kill, &entries);
}

/// A hit that didn't kill.
pub fn on_hit(host: &mut dyn ServerHost, player: PlayerId, hit: EntityRef) {
    let entries: Vec<Entry> = {
        let Some(facts) = qh::LiveEntity::of(host, hit) else {
            return;
        };
        all()
            .iter()
            .filter(|f| f.hit_member != 0 && f.is_member(&facts))
            .map(|f| Entry {
                faction: f.id.clone(),
                delta: f.hit_member,
                cap: Cap::None,
                limit: 0,
            })
            .collect()
    };
    change(host, player, Source::Hit, &entries);
}

/// Every 100 ticks: grudges fade for each online player.
pub fn tick(host: &mut dyn ServerHost, tick: u64) {
    if !tick.is_multiple_of(DECAY_CHECK_INTERVAL) {
        return;
    }
    let today = qh::day(host);
    let factions: Vec<Faction> = all().iter().map(|f| (**f).clone()).collect();
    for p in qh::online(host) {
        let uuid = p.uuid();
        let race = qh::race_id(host, uuid);
        let mut d = data(host, uuid);
        let changed = d.decay(&factions, race.as_deref(), today);
        if changed || d.cap_day != Some(today) {
            save(host, uuid, d);
        }
    }
}

/// Whether a settlement structure id belongs to this faction.
pub fn owns_settlement(host: &mut dyn ServerHost, faction: &Faction, structure: &str) -> bool {
    match faction.settlements.as_deref() {
        None => false,
        Some(s) => match s.strip_prefix('#') {
            Some(tag) => qh::in_tag(host, "minecraft:worldgen/structure", structure, tag),
            None => s == structure,
        },
    }
}

/// Whether `pos` is inside one of the faction's settlements.
pub fn in_settlement(
    host: &mut dyn ServerHost,
    faction: &Faction,
    level: mod_api::LevelRef,
    pos: [i32; 3],
) -> bool {
    let Some(s) = faction.settlements.as_deref() else {
        return false;
    };
    let m = match s.strip_prefix('#') {
        Some(tag) => crate::quest::model::IdOrTag::Tag(tag.to_owned()),
        None => crate::quest::model::IdOrTag::Id(s.to_owned()),
    };
    qh::in_structure(host, level, pos, &m)
}

/// A goblin raid on `settlement` was won with `player` taking part; the settlement's gain is
/// scaled by `scale`, the share of it left standing.
pub fn raid_won(
    host: &mut dyn ServerHost,
    player: PlayerId,
    settlement: &str,
    raider_kind: &str,
    scale: f32,
) {
    let mut entries = Vec::new();
    for f in all() {
        if f.raid_won != 0 && owns_settlement(host, &f, settlement) {
            let gain = (f.raid_won as f32 * scale).round() as i32;
            if gain != 0 {
                entries.push(Entry {
                    faction: f.id.clone(),
                    delta: gain,
                    cap: Cap::None,
                    limit: 0,
                });
            }
        }
        if f.raid_defeated != 0
            && f.members.matches_type(raider_kind, |t| {
                qh::entity_type_in_tag(host, raider_kind, t)
            })
        {
            entries.push(Entry {
                faction: f.id.clone(),
                delta: f.raid_defeated,
                cap: Cap::None,
                limit: 0,
            });
        }
    }
    change(host, player, Source::Raid, &entries);
}

pub fn raid_lost(host: &mut dyn ServerHost, player: PlayerId, settlement: &str) {
    let mut entries = Vec::new();
    for f in all() {
        if f.raid_lost != 0 && owns_settlement(host, &f, settlement) {
            entries.push(Entry {
                faction: f.id.clone(),
                delta: f.raid_lost,
                cap: Cap::None,
                limit: 0,
            });
        }
    }
    change(host, player, Source::Raid, &entries);
}

/// A finished bounty was handed in at `pos`: local factions gain, or every faction with a reward.
pub fn bounty_claimed(
    host: &mut dyn ServerHost,
    player: PlayerId,
    major: bool,
    level: mod_api::LevelRef,
    pos: [i32; 3],
) {
    let (mut local, mut anywhere) = (Vec::new(), Vec::new());
    for f in all() {
        let reward = if major {
            f.bounty_major
        } else {
            f.bounty_minor
        };
        if reward == 0 {
            continue;
        }
        let e = Entry {
            faction: f.id.clone(),
            delta: reward,
            cap: Cap::None,
            limit: 0,
        };
        anywhere.push(e.clone());
        if in_settlement(host, &f, level, pos) {
            local.push(e);
        }
    }
    let chosen = if local.is_empty() { anywhere } else { local };
    change(host, player, Source::Bounty, &chosen);
}

/// A trade with an NPC: its faction gains `trade`, up to `trade_cap` a day.
pub fn traded(host: &mut dyn ServerHost, player: PlayerId, npc: EntityRef) {
    let f = qh::LiveEntity::of(host, npc).and_then(|facts| faction_of(&facts));
    if let Some(f) = f.filter(|f| f.trade != 0) {
        change(
            host,
            player,
            Source::Trade,
            &[Entry {
                faction: f.id.clone(),
                delta: f.trade,
                cap: Cap::Trade,
                limit: f.trade_cap,
            }],
        );
    }
}

/// `witness` saw the player meddling with their faction's things.
pub fn theft_witnessed(host: &mut dyn ServerHost, player: PlayerId, witness: EntityRef, now: u64) {
    let Some(f) = qh::LiveEntity::of(host, witness).and_then(|facts| faction_of(&facts)) else {
        return;
    };
    if f.theft_witnessed == 0 {
        return;
    }
    {
        let mut guard = LAST_THEFT.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(HashMap::new);
        if map
            .get(&player)
            .is_some_and(|last| now.saturating_sub(*last) < THEFT_COOLDOWN)
        {
            return;
        }
        map.insert(player, now);
    }
    add(host, player, &f.id, f.theft_witnessed, Source::Theft);
}

pub fn on_logout(player: PlayerId) {
    if let Some(map) = LAST_THEFT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
    {
        map.remove(&player);
    }
}
