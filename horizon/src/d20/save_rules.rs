//! Data-driven saving throws (Java `SaveRules`) against status effects and damage types from any mob, read from
//! `data/<namespace>/saving_throws/*.json` and reloaded with `/reload`. See the Java docs for the format:
//! `effect` | `damage_type`, `ability`, `dc`/`default_dc`, `dc_by_source`, `on_success`
//! (`half_duration` | `half` | `negate`), `hostile_source_only`, `label`, `tags`, `condition`, `window`, `enabled`.
//!
//! Horizon differences (see GAPS.md):
//! - Effect saves run after the effect lands (`mob_effect_added_detail`, which names no source): the source is
//!   the nearest hostile mob targeting the player within `SOURCE_SEARCH` blocks, and a halving save re-adds the
//!   effect with the shorter duration.
//! - Damage saves run in the damage hook, which has no server host: they roll from the cached character sheet
//!   and the conditions mirror (no pre-roll hooks or rerolls), and the save lane shows on the next tick.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use mod_api::{
    ActiveEffect, AddServerReloadListenersEvent, FileToIdConverter, Identifier, PlayerRef,
    ReloadApply, ReloadResourceError, ServerHost, ServerReloadContext, ServerReloadListener,
};

use crate::core::Ability;

use super::conditions::{self, Condition};
use super::dice::{self, Display, Outcome, Roll, RollKind};
use super::json::{self, Json};
use super::label::Label;
use super::saves::{self, MobSave};
use super::scores::{RollQuery, ability_by_id};
use super::{Creature, log, sheet};

pub const FOLDER: &str = "saving_throws";
/// One roll per source and rule for this long unless the rule sets `window`.
pub const DEFAULT_WINDOW: i64 = 40;
/// How far to look for the hostile mob behind an effect.
pub const SOURCE_SEARCH: f64 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnSuccess {
    HalfDuration,
    Half,
    Negate,
}

impl OnSuccess {
    pub fn effect_key(self) -> &'static str {
        match self {
            OnSuccess::HalfDuration => "save.dndclasses.effect.half_duration",
            OnSuccess::Half => "save.dndclasses.effect.half_damage",
            OnSuccess::Negate => "save.dndclasses.effect.negated",
        }
    }
}

/// One loaded rule. Exactly one of `effect` and `damage_type` is set.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub id: String,
    pub effect: Option<String>,
    pub damage_type: Option<String>,
    pub ability: Ability,
    pub default_dc: Option<i32>,
    pub dc_by_source: HashMap<String, i32>,
    pub on_success: OnSuccess,
    pub hostile_source_only: bool,
    pub label: Option<String>,
    pub tags: Vec<String>,
    pub window: i64,
    pub condition: Option<Condition>,
}

impl Rule {
    /// The DC against a source (entity type, and whether it is a hostile mob), or None when not covered.
    pub fn dc_for(&self, source_type: Option<&str>, hostile: bool) -> Option<i32> {
        let t = source_type?;
        if self.hostile_source_only && !hostile {
            return None;
        }
        self.dc_by_source.get(t).copied().or(self.default_dc)
    }

    pub fn label_key(&self) -> String {
        if let Some(l) = &self.label {
            return l.clone();
        }
        match &self.effect {
            Some(e) => {
                let (ns, path) = e.split_once(':').unwrap_or(("minecraft", e));
                format!("effect.{ns}.{path}")
            }
            None => "save.dndclasses.damage".into(),
        }
    }
}

fn qualify(id: &str) -> String {
    if id.contains(':') {
        id.to_string()
    } else {
        format!("minecraft:{id}")
    }
}

/// Parses one rule; Ok(None) when it's switched off (`"enabled": false`).
pub fn parse(id: &str, o: &Json) -> Result<Option<Rule>, String> {
    if o.as_object().is_none() {
        return Err("not a JSON object".into());
    }
    if o.get("enabled").and_then(Json::as_bool) == Some(false) {
        return Ok(None);
    }
    let effect = o.get("effect").and_then(Json::as_str).map(qualify);
    let damage_type = o.get("damage_type").and_then(Json::as_str).map(qualify);
    if effect.is_none() == damage_type.is_none() {
        return Err("needs exactly one of \"effect\" and \"damage_type\"".into());
    }
    let ability_text = o
        .get("ability")
        .and_then(Json::as_str)
        .ok_or("missing \"ability\"")?;
    let ability =
        ability_by_id(ability_text).ok_or_else(|| format!("unknown ability {ability_text}"))?;
    let default_dc = o
        .get("default_dc")
        .or_else(|| o.get("dc"))
        .and_then(Json::as_i32);
    let mut dc_by_source = HashMap::new();
    if let Some(m) = o.get("dc_by_source").and_then(Json::as_object) {
        for (k, v) in m {
            dc_by_source.insert(
                qualify(k),
                v.as_i32().ok_or_else(|| format!("bad dc for {k}"))?,
            );
        }
    }
    if default_dc.is_none() && dc_by_source.is_empty() {
        return Err("needs \"dc\"/\"default_dc\" or \"dc_by_source\"".into());
    }
    let success = o
        .get("on_success")
        .and_then(Json::as_str)
        .unwrap_or(if effect.is_some() {
            "half_duration"
        } else {
            "half"
        });
    let on_success = match success.to_ascii_lowercase().as_str() {
        "half_duration" => OnSuccess::HalfDuration,
        "half" => OnSuccess::Half,
        "negate" => OnSuccess::Negate,
        other => return Err(format!("unknown on_success {other}")),
    };
    if on_success == OnSuccess::HalfDuration && effect.is_none() {
        return Err("half_duration needs an \"effect\"".into());
    }
    if on_success == OnSuccess::Half && damage_type.is_none() {
        return Err("half needs a \"damage_type\"".into());
    }
    let tags = o
        .get("tags")
        .and_then(Json::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|t| t.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let condition = match o.get("condition").and_then(Json::as_str) {
        Some(c) => {
            let cond = Condition::by_id(c).ok_or_else(|| format!("unknown condition {c}"))?;
            if effect.is_none() {
                return Err("\"condition\" needs an \"effect\"".into());
            }
            Some(cond)
        }
        None => None,
    };
    Ok(Some(Rule {
        id: id.to_string(),
        effect,
        damage_type,
        ability,
        default_dc,
        dc_by_source,
        on_success,
        hostile_source_only: o
            .get("hostile_source_only")
            .and_then(Json::as_bool)
            .unwrap_or(false),
        label: o.get("label").and_then(Json::as_str).map(String::from),
        tags,
        window: o
            .get("window")
            .and_then(Json::as_i32)
            .map_or(DEFAULT_WINDOW, |w| i64::from(w.max(1))),
        condition,
    }))
}

static RULES: RwLock<Vec<Rule>> = RwLock::new(Vec::new());

pub fn rules() -> Vec<Rule> {
    RULES.read().map(|r| r.clone()).unwrap_or_default()
}

struct Listener;

impl ServerReloadListener for Listener {
    fn prepare(
        &self,
        context: &ServerReloadContext,
    ) -> Result<Box<dyn ReloadApply>, ReloadResourceError> {
        let mut loaded = Vec::new();
        for id in context.list() {
            let Some(bytes) = context.read(id) else {
                continue;
            };
            let parsed = std::str::from_utf8(bytes)
                .map_err(|e| e.to_string())
                .and_then(json::parse)
                .and_then(|j| parse(&id.to_string(), &j));
            match parsed {
                Ok(Some(rule)) => loaded.push(rule),
                Ok(None) => {}
                Err(e) => log(format!("[SaveRules] Skipping saving throw {id}: {e}")),
            }
        }
        Ok(<dyn ReloadApply>::new(move || {
            log(format!(
                "[SaveRules] Loaded {} data-driven saving throws",
                loaded.len()
            ));
            if let Ok(mut r) = RULES.write() {
                *r = loaded;
            }
        }))
    }
}

pub(crate) fn add_reload_listener(event: &mut AddServerReloadListenersEvent<'_>) {
    let (Ok(id), Ok(converter)) = (
        Identifier::parse("dndclasses:saving_throws"),
        FileToIdConverter::json(FOLDER),
    ) else {
        return;
    };
    let _ = event
        .listeners
        .add_listener(id, converter, Arc::new(Listener));
}

pub(crate) fn register() {
    saves::register_mob_save_provider(|entity_type| {
        rules()
            .iter()
            .filter_map(|r| {
                let dc = *r.dc_by_source.get(entity_type)?;
                Some(MobSave {
                    label_key: r.label_key(),
                    ability: r.ability,
                    dc,
                    halves_damage: r.on_success == OnSuccess::Half,
                    effect_key: r.on_success.effect_key().into(),
                })
            })
            .collect()
    });
}

// ---------------------------------------------------------------- entity types for host-less hooks

/// Entity id to entity type, kept from `entity_join_level`/`entity_leave_level` for the damage hook.
static TYPES: Mutex<Option<HashMap<u32, String>>> = Mutex::new(None);

pub(crate) fn entity_joined(id: u32, kind: &str) {
    if let Ok(mut t) = TYPES.lock() {
        t.get_or_insert_with(HashMap::new)
            .insert(id, kind.to_string());
    }
}

pub(crate) fn entity_left(id: u32) {
    if let Ok(mut t) = TYPES.lock()
        && let Some(t) = t.as_mut()
    {
        t.remove(&id);
    }
}

fn type_of(id: u32) -> Option<String> {
    TYPES
        .lock()
        .ok()
        .and_then(|t| t.as_ref().and_then(|t| t.get(&id).cloned()))
}

/// Enemy entity types seen (from `entity_type_is_enemy`), for the host-less hostile check.
static ENEMY_TYPES: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);

pub(crate) fn note_enemy(host: &mut dyn ServerHost, kind: &str) {
    let enemy = host.entity_type_is_enemy(kind);
    if let Ok(mut m) = ENEMY_TYPES.lock() {
        m.get_or_insert_with(HashMap::new)
            .insert(kind.to_string(), enemy);
    }
}

fn is_enemy_type(kind: &str) -> bool {
    ENEMY_TYPES
        .lock()
        .ok()
        .and_then(|m| m.as_ref().and_then(|m| m.get(kind).copied()))
        .unwrap_or(false)
}

// ---------------------------------------------------------------- effects

static REAPPLYING: AtomicBool = AtomicBool::new(false);

fn nearest_hostile_source(
    host: &mut dyn ServerHost,
    player: PlayerRef,
) -> Option<mod_api::EntityRef> {
    let me = player.entity();
    let (level, [x, y, z]) = (me.level(host)?, me.position(host)?);
    let r = SOURCE_SEARCH;
    let mut best: Option<(f64, mod_api::EntityRef)> = None;
    for e in level.entities_in(host, [x - r, y - r, z - r], [x + r, y + r, z + r])? {
        let Some(mob) = host.mob(e) else { continue };
        if mob.target(host).is_some_and(|t| t.entity() == me) {
            let d = e.distance_to_sqr(host, [x, y, z]).unwrap_or(f64::MAX);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, e));
            }
        }
    }
    best.map(|(_, e)| e)
}

/// A player was given an effect. Rolls the matching rule's save and shortens or removes the effect.
pub fn on_effect_added(
    host: &mut dyn ServerHost,
    entity: Option<i32>,
    effect: &str,
    duration: i32,
    amplifier: i32,
    new: bool,
) {
    if REAPPLYING.load(Ordering::Relaxed) || !new || duration < 0 {
        return;
    }
    let Some(uuid) = entity
        .and_then(|e| u32::try_from(e).ok())
        .and_then(conditions::player_uuid_cached)
    else {
        return;
    };
    let Some(player) = host.player(uuid) else {
        return;
    };
    if player.is_creative(host).unwrap_or(false) || player.is_spectator(host).unwrap_or(false) {
        return;
    }
    let candidates: Vec<Rule> = rules()
        .into_iter()
        .filter(|r| r.effect.as_deref() == Some(effect))
        .collect();
    if candidates.is_empty() {
        return;
    }
    // TODO(horizon-api): the effect hook names no source; the nearest hostile mob targeting the player stands in.
    let Some(source) = nearest_hostile_source(host, player) else {
        return;
    };
    let kind = source.kind(host).map(|k| k.id(host));
    let hostile = kind
        .as_deref()
        .is_some_and(|k| host.entity_type_is_enemy(k));
    let Some((rule, dc)) = candidates
        .into_iter()
        .find_map(|r| r.dc_for(kind.as_deref(), hostile).map(|dc| (r, dc)))
    else {
        return;
    };
    let me = Creature::player(player);
    if saves::saved_this_tick(host, me) {
        return;
    }
    let tags: Vec<&str> = rule.tags.iter().map(String::as_str).collect();
    let result = saves::of(me, rule.ability, dc)
        .label(Label::tr(rule.label_key()))
        .source(Some(source))
        .exposure_entity(Some(source), &format!("rule:{}", rule.id), rule.window)
        .tags(&tags)
        .on_success(Label::tr(rule.on_success.effect_key()))
        .on_failure(Label::tr("save.dndclasses.effect.full_effect"))
        .roll(host);
    let apply_condition = |host: &mut dyn ServerHost, ticks: i32| {
        if let Some(c) = rule.condition {
            conditions::of(me, c)
                .source(host, Some(source))
                .key(&format!("rule:{}", rule.id))
                .ticks(ticks)
                .apply(host);
        }
    };
    if result.failed() {
        apply_condition(host, duration);
        return;
    }
    let (Some(l), Some(key)) = (host.living(player.entity()), host.effect_key(effect)) else {
        return;
    };
    let ticks = if rule.on_success == OnSuccess::Negate {
        0
    } else {
        result.duration(duration)
    };
    let current = l.effect(host, key);
    REAPPLYING.store(true, Ordering::Relaxed);
    l.remove_effect(host, key);
    if ticks > 0 {
        let (visible, icon) = current.map_or((true, true), |c| (c.visible, c.show_icon));
        l.add_effect(
            host,
            &ActiveEffect::new(key, ticks, amplifier, false, visible, icon),
        );
        apply_condition(host, ticks);
    }
    REAPPLYING.store(false, Ordering::Relaxed);
}

// ---------------------------------------------------------------- damage

/// player uuid + rule + exposure entity to the tick the window ends.
type ExposureKey = (u128, String, u32);
static EXPOSED: Mutex<Option<HashMap<ExposureKey, u64>>> = Mutex::new(None);
/// Damage saves rolled in the damage hook, shown on the next tick.
static PENDING_LANE: Mutex<Vec<(u128, Roll, Label)>> = Mutex::new(Vec::new());

/// The damage a player takes after a matching rule's save, rolled host-less.
pub fn on_damage(
    victim: u32,
    damage_type: &str,
    causing: Option<u32>,
    direct: Option<u32>,
    amount: f32,
) -> f32 {
    if amount <= 0.0 {
        return amount;
    }
    let Some(player) = conditions::player_uuid_cached(victim) else {
        return amount;
    };
    if causing.is_some_and(conditions::is_player_entity) {
        return amount;
    }
    let source = causing.or(direct);
    let source_type = source.and_then(type_of);
    let hostile = source_type.as_deref().is_some_and(is_enemy_type);
    let Some((rule, dc)) = rules()
        .into_iter()
        .filter(|r| r.damage_type.as_deref() == Some(damage_type))
        .find_map(|r| r.dc_for(source_type.as_deref(), hostile).map(|dc| (r, dc)))
    else {
        return amount;
    };
    let Some(sheet) = sheet::peek(player) else {
        return amount;
    };
    let now = sheet::now_ticks();
    let exposure = direct.or(causing).unwrap_or(0);
    let key = (player, format!("rule:{}", rule.id), exposure);
    let fresh = EXPOSED.lock().ok().is_some_and(|mut m| {
        let m = m.get_or_insert_with(HashMap::new);
        m.retain(|_, t| *t > now);
        match m.entry(key) {
            std::collections::hash_map::Entry::Occupied(_) => false,
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(now + rule.window as u64);
                true
            }
        }
    });
    if !fresh {
        // TODO(horizon-api): Java reused the cached result within the window; host-less, a repeat hit takes it full.
        return amount;
    }
    let tags: Vec<&str> = rule.tags.iter().map(String::as_str).collect();
    let mode = sheet.advantage(None, &RollQuery::save(rule.ability, &tags));
    let auto_fail = matches!(rule.ability, Ability::Str | Ability::Dex)
        && [
            Condition::Stunned,
            Condition::Paralyzed,
            Condition::Petrified,
        ]
        .iter()
        .any(|c| conditions::mask_by_entity_id(victim) & c.bit() != 0);
    let modifier = sheet.save(rule.ability);
    let d = dice::DiceResult::roll(|| dice::dice(1, 20), mode, sheet.reroll_natural_ones);
    let outcome = if auto_fail {
        Outcome::Failure
    } else {
        dice::judge(d.natural, modifier, dc, 20, 1)
    };
    let roll = Roll {
        label: Label::tr(rule.label_key()),
        ability: Some(rule.ability),
        kind: RollKind::Save,
        natural: if auto_fail { 0 } else { d.natural },
        natural2: d.natural2,
        mode,
        rerolled: d.rerolled,
        modifier,
        bonuses: Vec::new(),
        dc,
        outcome,
        display: Display::SaveLane,
        flags: 0,
    };
    let succeeded = roll.succeeded();
    let detail = if succeeded {
        Label::tr(rule.on_success.effect_key())
    } else if rule.on_success == OnSuccess::Half {
        Label::tr("save.dndclasses.effect.half_damage.failure")
    } else {
        Label::tr("save.dndclasses.effect.full_damage")
    };
    if let Ok(mut q) = PENDING_LANE.lock() {
        q.push((player, roll, detail));
    }
    match (succeeded, rule.on_success) {
        (true, OnSuccess::Negate) => 0.0,
        (true, OnSuccess::Half) => amount * 0.5,
        _ => amount,
    }
}

pub(crate) fn tick(host: &mut dyn ServerHost) {
    let pending: Vec<(u128, Roll, Label)> = PENDING_LANE
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default();
    for (uuid, roll, detail) in pending {
        if let Some(p) = host.player(uuid) {
            log(roll.log_line(&Creature::player(p).name(host)));
            saves::send_lane(host, p, &roll, detail);
        }
    }
}

pub(crate) fn server_stopped() {
    if let Ok(mut m) = EXPOSED.lock() {
        *m = None;
    }
    if let Ok(mut t) = TYPES.lock() {
        *t = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_shipped_rules() {
        let j = json::parse(r#"{"damage_type": "minecraft:indirect_magic", "ability": "CON", "dc_by_source": {"minecraft:ender_dragon": 14},
            "on_success": "half", "label": "save.dndclasses.dragon_breath_cloud", "tags": ["breath"], "window": 600}"#)
        .unwrap();
        let r = parse("dndclasses:dragon_breath", &j).unwrap().unwrap();
        assert_eq!(r.dc_for(Some("minecraft:ender_dragon"), true), Some(14));
        assert_eq!(r.dc_for(Some("minecraft:zombie"), true), None);
        assert_eq!(r.window, 600);
        assert_eq!(r.on_success, OnSuccess::Half);
        let off = json::parse(r#"{"enabled": false}"#).unwrap();
        assert_eq!(parse("x:y", &off), Ok(None));
        let bad = json::parse(
            r#"{"effect": "minecraft:poison", "ability": "CON", "dc": 12, "on_success": "half"}"#,
        )
        .unwrap();
        assert!(parse("x:y", &bad).is_err());
        let hostile = json::parse(r#"{"effect": "poison", "ability": "con", "default_dc": 12, "hostile_source_only": true}"#).unwrap();
        let r = parse("x:p", &hostile).unwrap().unwrap();
        assert_eq!(r.effect.as_deref(), Some("minecraft:poison"));
        assert_eq!(r.dc_for(Some("minecraft:cow"), false), None);
        assert_eq!(r.dc_for(Some("minecraft:spider"), true), Some(12));
        assert_eq!(r.label_key(), "effect.minecraft.poison");
    }
}
