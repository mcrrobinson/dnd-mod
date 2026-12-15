//! Class features that change saving throws, by class level (Java `ClassSaveFeatures`):
//! Aura of Protection (classes package supplies the aura via `set_aura_source`), Evasion (Rogue, Monk 7),
//! Danger Sense (Barbarian 2), Rage (classes package supplies `set_rage_source`), Indomitable (Fighter 9),
//! Jack of All Trades (Bard 2) and Diamond Soul (Monk 10). The condition-side features are in
//! `conditions::class_features`.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use mod_api::{Host, PlayerRef, ServerHost};

use crate::core::{Ability, DndClass};

use super::Creature;
use super::dice::Roll;
use super::label::Label;
use super::saves::{self, SaveResult};
use super::scores::{Proficiency, RollFilter, Skill};
use super::sheet;

pub const LEVEL_FEATURES: &str = "dndclasses:class/save_features";
/// Rage and the Paladin's aura change from second to second, so they're a dynamic contributor.
pub const LIVE_FEATURES: &str = "dndclasses:class/save_features_live";

pub const EVASION_LEVEL: i32 = 7;
pub const DANGER_SENSE_LEVEL: i32 = 2;
pub const INDOMITABLE_LEVEL: i32 = 9;
pub const INDOMITABLE_COOLDOWN_TICKS: u64 = 5 * 60 * 20;
pub const JACK_OF_ALL_TRADES_LEVEL: i32 = 2;
pub const DIAMOND_SOUL_LEVEL: i32 = 10;
pub const EVASION_SUCCESS_DAMAGE: f32 = 0.0;
pub const EVASION_FAILURE_DAMAGE: f32 = 0.5;
pub const EVASION_KEY: &str = "feature.dndclasses.evasion";
pub const INDOMITABLE_KEY: &str = "feature.dndclasses.indomitable";

/// Whether a Barbarian is raging (Java `BarbarianSkills.isRaging`).
pub type RageSource = fn(&mut dyn ServerHost, u128) -> bool;
/// The best Aura of Protection reaching a player: (bonus, the Paladin's UUID, the Paladin's name). Java
/// `PaladinSkills.auraSave`; it should read the Paladin's CHA with `sheet::peek` so two Paladins' sheets
/// never rebuild each other.
pub type AuraSource = fn(&mut dyn ServerHost, PlayerRef) -> Option<(i32, u128, String)>;

// TODO(merge): classes — `d20::class_features::set_rage_source(barbarian::is_raging)` and
// `set_aura_source(paladin::aura_save)` from the classes package's register. Call `sheet::invalidate` when
// Rage starts so it applies at once.
static RAGE: RwLock<Option<RageSource>> = RwLock::new(None);
static AURA: RwLock<Option<AuraSource>> = RwLock::new(None);

pub fn set_rage_source(f: RageSource) {
    if let Ok(mut s) = RAGE.write() {
        *s = Some(f);
    }
}

pub fn set_aura_source(f: AuraSource) {
    if let Ok(mut s) = AURA.write() {
        *s = Some(f);
    }
}

pub fn is_raging(host: &mut dyn ServerHost, player: u128) -> bool {
    sheet::class_of(host, player) == DndClass::Barbarian
        && RAGE
            .read()
            .ok()
            .and_then(|r| *r)
            .is_some_and(|f| f(host, player))
}

/// Fighter UUID to the server tick Indomitable is ready again. Kept across relogs; cleared when the server stops.
static INDOMITABLE_READY: Mutex<Option<HashMap<u128, u64>>> = Mutex::new(None);

pub(crate) fn server_stopped() {
    if let Ok(mut m) = INDOMITABLE_READY.lock() {
        *m = None;
    }
}

pub fn has_evasion(host: &mut dyn ServerHost, player: u128) -> bool {
    sheet::has_feature(
        host,
        player,
        EVASION_LEVEL,
        &[DndClass::Rogue, DndClass::Monk],
    )
}

pub fn has_indomitable(host: &mut dyn ServerHost, player: u128) -> bool {
    sheet::has_feature(host, player, INDOMITABLE_LEVEL, &[DndClass::Fighter])
}

pub fn has_diamond_soul(host: &mut dyn ServerHost, player: u128) -> bool {
    sheet::has_feature(host, player, DIAMOND_SOUL_LEVEL, &[DndClass::Monk])
}

/// Registers the contributors and save hooks; called from `d20::register`.
pub(crate) fn register() {
    sheet::register(LEVEL_FEATURES, false, |host, player, c| {
        let uuid = player.uuid();
        if sheet::has_feature(host, uuid, JACK_OF_ALL_TRADES_LEVEL, &[DndClass::Bard]) {
            c.check_proficiency_floor(Proficiency::Half, "Jack of All Trades");
        }
        if has_diamond_soul(host, uuid) {
            for a in Ability::ALL {
                c.save_proficiency(a, Proficiency::Proficient, "Diamond Soul");
            }
        }
        if sheet::has_feature(host, uuid, DANGER_SENSE_LEVEL, &[DndClass::Barbarian]) {
            // Checked at roll time: no advantage while you can't see it coming.
            let filter =
                RollFilter::Save(Ability::Dex).and(RollFilter::live(move |h: &dyn Host, _| {
                    !has_effect(h, player, "minecraft:blindness")
                        && !has_effect(h, player, "minecraft:darkness")
                }));
            c.advantage(
                filter,
                "DEX saves, unless blinded or in Darkness",
                "Danger Sense",
            );
        }
        if has_evasion(host, uuid) {
            c.feature(
                "half-damage DEX saves: no damage on a success, half on a failure",
                "Evasion",
            );
        }
        if has_indomitable(host, uuid) {
            c.feature("reroll a failed save, once every 5 minutes", "Indomitable");
        }
    });
    sheet::register(LIVE_FEATURES, true, |host, player, c| {
        if is_raging(host, player.uuid()) {
            c.advantage(
                RollFilter::Save(Ability::Str).or(RollFilter::Check(Skill::Athletics)),
                "STR saves and Athletics",
                "Rage",
            );
        }
        let aura = AURA.read().ok().and_then(|a| *a);
        if let Some(f) = aura
            && let Some((bonus, paladin, name)) = f(host, player)
        {
            let source = if paladin == player.uuid() {
                "Aura of Protection".to_string()
            } else {
                format!("Aura of Protection ({name})")
            };
            c.save_bonus(None, bonus, &source);
        }
    });
    saves::register_result_hook(evasion);
    saves::register_reroll(indomitable);
}

/// Whether a player has a status effect, by id.
pub fn has_effect(host: &dyn Host, player: PlayerRef, effect: &str) -> bool {
    let Some(key) = host.effect_key(effect) else {
        return false;
    };
    host.living(player.entity())
        .and_then(|l| l.effect(host, key))
        .is_some()
}

/// Evasion: a Rogue's or Monk's half-damage DEX save takes nothing on a success and half on a failure.
fn evasion(
    host: &mut dyn ServerHost,
    target: Creature,
    ability: Ability,
    result: SaveResult,
) -> SaveResult {
    let Some(player) = target.player else {
        return result;
    };
    if ability != Ability::Dex || !result.halves_damage || !has_evasion(host, player) {
        return result;
    }
    result.with_damage_multipliers(
        EVASION_SUCCESS_DAMAGE,
        EVASION_FAILURE_DAMAGE,
        Some(Label::tr(EVASION_KEY)),
    )
}

/// Indomitable: a Fighter's failed save is rolled again, once every 5 minutes.
fn indomitable(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    _: Ability,
    _: &Roll,
) -> Option<Label> {
    if !has_indomitable(host, player.uuid()) {
        return None;
    }
    let now = sheet::now_ticks();
    let mut guard = INDOMITABLE_READY.lock().ok()?;
    let map = guard.get_or_insert_with(HashMap::new);
    if map.get(&player.uuid()).is_some_and(|ready| now < *ready) {
        return None;
    }
    map.insert(player.uuid(), now + INDOMITABLE_COOLDOWN_TICKS);
    Some(Label::tr(INDOMITABLE_KEY))
}
