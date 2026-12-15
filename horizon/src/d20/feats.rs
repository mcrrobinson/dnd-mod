//! Feats (Java `Feat`, `FeatChoice`, `Feats`, `FeatEffects`, `FeatPackets`, `FeatKeyClient`).
//!
//! Which feats a player has is class progress, kept by the systems package (`set_feats_source`); this module
//! holds the definitions, the per-player state (the N toggle and Lucky's points), the sheet contributor
//! (`dndclasses:feats`), the attribute bonuses (Tough, Mobile) and the effects. See docs/systems/feats.md.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock, RwLock};

use mod_api::{
    ActiveEffect, AttachmentType, AttributeModifier, AttributeOperation, ClientHost, Compound,
    EntityRef, Holder, Identifier, ModifierLifetime, PayloadCodec, PayloadId, PlayerRef, Registrar,
    ServerHost, SoundSource, ToClient, ToServer, VarInt,
};

use crate::core::{Ability, DndClass, MOD_ID};

use super::conditions::{self, Condition};
use super::dice::{self, Advantage, RollKind};
use super::label::Label;
use super::scores::{Proficiency, RollFilter, Skill, ability_by_id};
use super::{Creature, attacks, item_in_tag, log, nbt, sheet};

pub const CONTRIBUTOR: &str = "dndclasses:feats";
pub const HEAVY_WEAPONS_TAG: &str = "dndclasses:heavy_weapons";
pub const HEAVY_SPEED: f64 = 1.0;
pub const LUCK_POINTS: i32 = 3;
pub const MOBILE_SPEED: f64 = 0.10;
pub const TOUGH_ID: &str = "dndclasses:feat_tough";
pub const MOBILE_ID: &str = "dndclasses:feat_mobile";

pub const FAST_TICKS: u64 = 5;
pub const POWER_ATTACK_DAMAGE: f32 = 5.0;
pub const POWER_ATTACK_FUMBLE: i32 = 4;
pub const CLEAVE_COOLDOWN_TICKS: i32 = 100;
pub const HIT_AND_RUN_TICKS: u64 = 40;
pub const BOLT_RANGE: f64 = 3.0;
pub const BOLT_COOLDOWN_TICKS: u64 = 200;
pub const BOLT_DAMAGE: f32 = 2.0;
pub const ALERT_TICKS: i32 = 60;
pub const ALERT_COOLDOWN_TICKS: u64 = 600;
pub const ALERT_RANGE: f64 = 32.0;
pub const SENTINEL_SLOW_TICKS: i32 = 20;
pub const SENTINEL_SLOW_AMPLIFIER: i32 = 2;
pub const GUARDIAN_RANGE: f64 = 4.0;
pub const GUARDIAN_TICKS: u64 = 60;
pub const GUARDIAN_RESTRAIN_TICKS: i32 = 20;

/// Registered by the shared key list (`client::keys::FEAT_TOGGLE`).
pub const TOGGLE_KEY_ID: &str = crate::client::keys::FEAT_TOGGLE;
pub const TOGGLE_KEY_LABEL: &str = "key.dnd-classes.feat-toggle";

macro_rules! feats {
    ($($v:ident = $id:literal, $name:literal, $s1:literal, $s2:literal, $desc:literal;)*) => {
        /// The feats every class can take. `icon` is the cell in `textures/gui/feats.png` (the ordinal).
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Feat { $($v),* }

        impl Feat {
            pub const ALL: &'static [Feat] = &[$(Feat::$v),*];

            pub fn id(self) -> &'static str {
                match self { $(Feat::$v => $id),* }
            }

            pub fn display_name(self) -> &'static str {
                match self { $(Feat::$v => $name),* }
            }

            /// Two short lines for the picker card.
            pub fn summary(self) -> (&'static str, &'static str) {
                match self { $(Feat::$v => ($s1, $s2)),* }
            }

            /// The full rules text.
            pub fn description(self) -> &'static str {
                match self { $(Feat::$v => $desc),* }
            }
        }
    };
}

feats! {
    GreatWeaponMaster = "great_weapon_master", "Great Weapon Master", "Heavy weapons: +5 dmg,", "fumble 1-4 (N). Cleave.",
        "Power Attack (toggle with N): with a heavy weapon (axe, trident, greataxe, waraxe or any melee weapon with attack speed 1.0 or less) your attack rolls fumble on 1-4 and full-strength hits deal +5 damage. Cleave: a critical hit or a kill with a heavy weapon readies your next swing at once.";
    Sharpshooter = "sharpshooter", "Sharpshooter", "Steady Aim (N): x1.4. Long", "Shot x1.25. Past shields.",
        "Steady Aim (toggle with N): fully drawn bow shots and crossbow shots deal x1.4 damage but spread 2.5 times wider. Long Shot: your arrows deal x1.25 to anything hit 24 or more blocks from where they were loosed. Past cover: shields don't stop your arrows.";
    Lucky = "lucky", "Lucky", "3 luck points reroll", "your failed d20s.",
        "You have 3 luck points. A failed check, a failed save or a fumbled attack of yours spends one to roll the d20 again; the second roll stands. They come back on a long rest (at dawn when rests are off).";
    Tough = "tough", "Tough", "+1 max health per", "class level.",
        "Your maximum health goes up by 1 for each class level you have (+6 at level 6, +10 at level 10).";
    Mobile = "mobile", "Mobile", "+10% speed. Sprint past", "webs. Hit and run.",
        "+10% movement speed. While sprinting, cobwebs, berry bushes, powder snow, soul sand and honey don't slow you. A mob you hit in melee has disadvantage on its melee attacks against you for 2 s.";
    WarCaster = "war_caster", "War Caster", "Advantage on CON saves.", "Bolt mobs that close in.",
        "Advantage on CON saves. Somatic hands: a Warlock's fireballs also work with a weapon or shield in hand. Opportunity bolt: a hostile mob that targets you and comes within 3 blocks is hit by a free Magic Missile dart (2 force damage), once every 10 s.";
    Alert = "alert", "Alert", "Speed and Haste when a", "fight starts. Keen watch.",
        "First to act: when a hostile mob first targets you or a boss fight you're in starts, you get Speed I and Haste I for 3 s (once per 30 s). Your camp watch rolls have advantage. Attacks against you never get advantage from your being Blinded.";
    Sentinel = "sentinel", "Sentinel", "Hits slow mobs. Punish", "foes that hurt friends.",
        "Hold the line: mobs you hit in melee get Slowness III for 1 s. Guardian: when a hostile mob within 4 blocks of you hurts someone else, your next melee hit on it within 3 s has advantage and Restrains it for 1 s.";
    Resilient = "resilient", "Resilient", "+1 to an ability and", "proficiency in its saves.",
        "+1 to one ability (up to 20) and proficiency in its saving throws. You can take it once for each ability.";
}

impl Feat {
    pub fn icon(self) -> usize {
        Feat::ALL.iter().position(|f| *f == self).unwrap_or(0)
    }

    /// Resilient: taken once per ability.
    pub fn per_ability(self) -> bool {
        self == Feat::Resilient
    }

    /// Whether N (Power Attack / Steady Aim) does anything for it.
    pub fn has_toggle(self) -> bool {
        matches!(self, Feat::GreatWeaponMaster | Feat::Sharpshooter)
    }

    pub fn by_id(text: &str) -> Option<Feat> {
        let lower = text.to_ascii_lowercase().replace(' ', "_");
        Feat::ALL
            .iter()
            .copied()
            .find(|f| f.id() == lower || format!("{f:?}").eq_ignore_ascii_case(text))
    }
}

/// How a feat was paid for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatSource {
    /// The level 6 slot (or an admin grant).
    Free,
    /// Ability points.
    Asi,
}

/// A feat a player took, with Resilient's ability.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatChoice {
    pub feat: Feat,
    pub ability: Option<Ability>,
    pub source: FeatSource,
}

impl FeatChoice {
    /// "Resilient (CON)" or the feat's name.
    pub fn label(&self) -> String {
        match self.ability {
            Some(a) => format!("{} ({})", self.feat.display_name(), a.short_key()),
            None => self.feat.display_name().to_string(),
        }
    }

    pub fn paid_with(&self) -> &'static str {
        if self.source == FeatSource::Asi {
            "2 ability points"
        } else {
            "the level 6 feat"
        }
    }

    pub fn matches(&self, other: Feat, ability: Option<Ability>) -> bool {
        self.feat == other && (!other.per_ability() || ability.is_none() || self.ability == ability)
    }

    pub fn to_nbt(&self) -> Compound {
        let mut n = Compound::new();
        crate::core::nbt::put_string(&mut n, "id", self.feat.id());
        if let Some(a) = self.ability {
            crate::core::nbt::put_string(&mut n, "ability", a.short_key());
        }
        crate::core::nbt::put_string(
            &mut n,
            "source",
            if self.source == FeatSource::Asi {
                "asi"
            } else {
                "free"
            },
        );
        n
    }

    pub fn from_nbt(n: &Compound) -> Option<FeatChoice> {
        let feat = Feat::by_id(&crate::core::nbt::string(n, "id")?)?;
        let ability = crate::core::nbt::string(n, "ability").and_then(|a| ability_by_id(&a));
        if feat.per_ability() && ability.is_none() {
            return None;
        }
        let source = if crate::core::nbt::string(n, "source").as_deref() == Some("asi") {
            FeatSource::Asi
        } else {
            FeatSource::Free
        };
        Some(FeatChoice {
            feat,
            ability: if feat.per_ability() { ability } else { None },
            source,
        })
    }
}

// ---------------------------------------------------------------- contracts with systems / classes

/// The feats of a player's current class (Java `Progression.current(player).feats`).
pub type FeatsSource = fn(&mut dyn ServerHost, u128) -> Vec<FeatChoice>;
/// The level-up picker chose a feat (Java `Progression.chooseFeat`).
pub type ChooseFeat = fn(&mut dyn ServerHost, PlayerRef, Feat, Option<Ability>);
/// War Caster's opportunity bolt: one Magic Missile dart (the classes package's `MagicMissiles.fire`).
pub type BoltFn = fn(&mut dyn ServerHost, PlayerRef, EntityRef, f32);
/// Whether a boss fight is going on near the player (Alert).
pub type BossFightNear = fn(&mut dyn ServerHost, PlayerRef) -> bool;

// TODO(merge): systems — `set_feats_source(progression::feats_of)`, `set_choose_feat(progression::choose_feat)`;
// rests call `refill_luck` after a long rest. TODO(merge): classes — `set_bolt(magic_missiles::fire_one)`.
// The entities package sets `set_boss_fight_near` (`entities::interop::register`).
static SOURCE: RwLock<Option<FeatsSource>> = RwLock::new(None);
static CHOOSE: RwLock<Option<ChooseFeat>> = RwLock::new(None);
static BOLT: RwLock<Option<BoltFn>> = RwLock::new(None);
static BOSS_FIGHT: RwLock<Option<BossFightNear>> = RwLock::new(None);

pub fn set_feats_source(f: FeatsSource) {
    if let Ok(mut s) = SOURCE.write() {
        *s = Some(f);
    }
}

pub fn set_choose_feat(f: ChooseFeat) {
    if let Ok(mut s) = CHOOSE.write() {
        *s = Some(f);
    }
}

pub fn set_bolt(f: BoltFn) {
    if let Ok(mut s) = BOLT.write() {
        *s = Some(f);
    }
}

pub fn set_boss_fight_near(f: BossFightNear) {
    if let Ok(mut s) = BOSS_FIGHT.write() {
        *s = Some(f);
    }
}

/// The feats of the player's current class (none without a class).
pub fn feats_of(host: &mut dyn ServerHost, player: u128) -> Vec<FeatChoice> {
    if sheet::class_of(host, player) == DndClass::None {
        return Vec::new();
    }
    SOURCE
        .read()
        .ok()
        .and_then(|s| *s)
        .map(|f| f(host, player))
        .unwrap_or_default()
}

pub fn has(host: &mut dyn ServerHost, player: u128, feat: Feat) -> bool {
    feats_of(host, player).iter().any(|c| c.feat == feat)
}

/// Players' feats as of the last refresh (once a second), for host-less hooks (damage, blind spots).
static CACHED: Mutex<Option<HashMap<u32, HashSet<Feat>>>> = Mutex::new(None);

fn cached_has(entity: u32, feat: Feat) -> bool {
    CACHED.lock().ok().is_some_and(|c| {
        c.as_ref()
            .is_some_and(|c| c.get(&entity).is_some_and(|s| s.contains(&feat)))
    })
}

/// Great Weapon Master's heavy weapons: the item tag.
// TODO(horizon-api): Java also counted any melee weapon with attack speed 1.0 or less; no route reads an item's
// default attribute modifiers, so only `#dndclasses:heavy_weapons` counts.
pub fn is_heavy(host: &dyn mod_api::Host, stack: &mod_api::ItemStack) -> bool {
    item_in_tag(host, stack, HEAVY_WEAPONS_TAG)
}

fn main_hand(host: &dyn mod_api::Host, player: PlayerRef) -> Option<mod_api::ItemStack> {
    host.living(player.entity())
        .and_then(|l| l.hand_item(host, mod_api::Hand::Main))
}

fn heavy_in_hand(host: &dyn mod_api::Host, player: PlayerRef) -> bool {
    main_hand(host, player).is_some_and(|s| is_heavy(host, &s))
}

/// War Caster's somatic hands: a weapon or a shield.
// TODO(horizon-api): Java checked "has attack damage"; without an attribute read this uses the vanilla tags.
pub fn is_weapon_or_shield(host: &dyn mod_api::Host, stack: &mod_api::ItemStack) -> bool {
    stack.item().id(host) == "minecraft:shield"
        || [
            "minecraft:swords",
            "minecraft:axes",
            "minecraft:spears",
            HEAVY_WEAPONS_TAG,
        ]
        .iter()
        .any(|t| item_in_tag(host, stack, t))
        || stack.item().id(host) == "minecraft:trident"
}

/// Whether a Warlock can throw a fireball with what's in the main hand.
pub fn casting_hand_free(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    match main_hand(host, player) {
        None => true,
        Some(s) => has(host, player.uuid(), Feat::WarCaster) && is_weapon_or_shield(host, &s),
    }
}

// ---------------------------------------------------------------- per-player state

/// `{Toggle:1b, LuckUsed:n, LuckDay:d}`, copied on respawn.
pub static STATE: AttachmentType<Compound> = AttachmentType {
    namespace: "dndclasses",
    name: "feat_state",
    default: Compound::new,
    codec: Some(mod_api::AttachmentCodec {
        encode: sheet::encode_raw,
        decode: sheet::decode_raw,
    }),
    copy_on_death: true,
    sync: false,
};

fn state(host: &mut dyn ServerHost, player: u128) -> Compound {
    STATE.get(host, Holder::Player(player)).unwrap_or_default()
}

fn put_state(host: &mut dyn ServerHost, player: u128, c: Compound) {
    let _ = STATE.set(host, Holder::Player(player), c);
}

fn day(host: &mut dyn ServerHost, player: PlayerRef) -> i64 {
    player
        .entity()
        .level(host)
        .and_then(|l| l.day_time(host))
        .unwrap_or(0)
        / 24000
}

/// Power Attack / Steady Aim (N). Off until turned on.
pub fn toggle_on(host: &mut dyn ServerHost, player: u128) -> bool {
    nbt::bool_or(&state(host, player), "Toggle", false)
}

pub fn set_toggle(host: &mut dyn ServerHost, player: u128, on: bool) {
    let mut s = state(host, player);
    nbt::put_bool(&mut s, "Toggle", on);
    put_state(host, player, s);
}

pub fn luck_points(host: &mut dyn ServerHost, player: u128) -> i32 {
    (LUCK_POINTS - crate::core::nbt::int_or(&state(host, player), "LuckUsed", 0)).max(0)
}

fn spend_luck(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let mut s = state(host, player.uuid());
    let used = crate::core::nbt::int_or(&s, "LuckUsed", 0);
    if used >= LUCK_POINTS {
        return false;
    }
    crate::core::nbt::put_int(&mut s, "LuckUsed", used + 1);
    if nbt::long(&s, "LuckDay").is_none() {
        let d = day(host, player);
        nbt::put_long(&mut s, "LuckDay", d);
    }
    put_state(host, player.uuid(), s);
    true
}

/// Lucky's points back (long rest, or dawn with rests off). Whether any came back.
pub fn refill_luck(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let mut s = state(host, player.uuid());
    let any = crate::core::nbt::int_or(&s, "LuckUsed", 0) > 0;
    crate::core::nbt::put_int(&mut s, "LuckUsed", 0);
    let d = day(host, player);
    nbt::put_long(&mut s, "LuckDay", d);
    put_state(host, player.uuid(), s);
    any
}

/// A long rest finished (called by the systems package's rests).
pub fn after_long_rest(host: &mut dyn ServerHost, player: PlayerRef) {
    if has(host, player.uuid(), Feat::Lucky) && refill_luck(host, player) {
        let text = Label::literal(format!("Lucky: your luck points are back ({LUCK_POINTS})."));
        let _ = player.tell(host, conditions::effects::colored(text.to_text(), "gold"));
    }
}

/// Whether rests are on (the systems package's game rule); with them off, luck returns at dawn.
pub type RestsOn = fn(&mut dyn ServerHost) -> bool;
static RESTS_ON: RwLock<Option<RestsOn>> = RwLock::new(None);

// TODO(merge): systems — `d20::feats::set_rests_on(rules::rests)`.
pub fn set_rests_on(f: RestsOn) {
    if let Ok(mut r) = RESTS_ON.write() {
        *r = Some(f);
    }
}

// ---------------------------------------------------------------- attributes

fn set_modifier(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    attribute: &str,
    id: &str,
    amount: f64,
    op: AttributeOperation,
) {
    let Some(l) = host.living(player.entity()) else {
        return;
    };
    let Ok(ident) = Identifier::parse(id) else {
        return;
    };
    let current = l
        .attribute_modifiers(host, attribute)
        .and_then(|m| m.into_iter().find(|m| m.id == ident));
    if current
        .as_ref()
        .is_some_and(|m| (m.amount - amount).abs() < 1e-9)
        || current.is_none() && amount == 0.0
    {
        return;
    }
    if current.is_some() {
        l.remove_attribute_modifier(host, attribute, &ident);
    }
    if amount != 0.0 {
        l.add_attribute_modifier(
            host,
            attribute,
            AttributeModifier::new(ident, amount, op),
            ModifierLifetime::Transient,
        );
    }
}

/// Puts Tough's health and Mobile's speed on the player to match their current class's feats and level.
pub fn refresh(host: &mut dyn ServerHost, player: PlayerRef) {
    let feats = feats_of(host, player.uuid());
    let has = |f: Feat| feats.iter().any(|c| c.feat == f);
    let tough = if has(Feat::Tough) {
        f64::from(sheet::level_of(host, player.uuid()))
    } else {
        0.0
    };
    let mobile = if has(Feat::Mobile) { MOBILE_SPEED } else { 0.0 };
    set_modifier(
        host,
        player,
        "minecraft:max_health",
        TOUGH_ID,
        tough,
        AttributeOperation::AddValue,
    );
    set_modifier(
        host,
        player,
        "minecraft:movement_speed",
        MOBILE_ID,
        mobile,
        AttributeOperation::AddMultipliedBase,
    );
    // TODO(horizon-api): Java clamped health down to the new max; vanilla clamps it on the next health change.
    if let Ok(mut c) = CACHED.lock() {
        c.get_or_insert_with(HashMap::new)
            .insert(player.entity().id(), feats.iter().map(|c| c.feat).collect());
    }
}

// ---------------------------------------------------------------- sheet

fn contribute(host: &mut dyn ServerHost, player: PlayerRef, c: &mut super::Contribution) {
    for choice in feats_of(host, player.uuid()) {
        let source = choice.label();
        match choice.feat {
            Feat::Resilient => {
                if let Some(a) = choice.ability {
                    c.add(a, 1, &source);
                    c.save_proficiency(a, Proficiency::Proficient, &source);
                }
            }
            Feat::WarCaster => {
                c.advantage(RollFilter::Save(Ability::Con), "CON saves", &source);
            }
            Feat::Alert => {
                c.advantage(
                    RollFilter::Check(Skill::Perception).and(RollFilter::tag("watch")),
                    "camp watch",
                    &source,
                );
            }
            f => {
                let (a, b) = f.summary();
                c.feature(&format!("{a} {b}"), &format!("Feat: {source}"));
            }
        }
    }
}

// ---------------------------------------------------------------- effects

static BOLT_READY: Mutex<Option<HashMap<u128, u64>>> = Mutex::new(None);
static ALERT_READY: Mutex<Option<HashMap<u128, u64>>> = Mutex::new(None);
static TARGETED_BY: Mutex<Option<HashMap<u128, HashSet<u32>>>> = Mutex::new(None);
static IN_BOSS_FIGHT: Mutex<Option<HashMap<u128, bool>>> = Mutex::new(None);
/// (mob id, player entity id) to the tick the hit-and-run disadvantage ends.
static HIT_AND_RUN: Mutex<Option<HashMap<(u32, u32), u64>>> = Mutex::new(None);
/// (mob id, sentinel uuid) to the tick the Guardian mark ends.
static GUARDIAN: Mutex<Option<HashMap<(u32, u128), u64>>> = Mutex::new(None);
/// Hostile hits on others (mob id, victim id), queued by the damage hook for the next tick.
static HURT_OTHERS: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());

fn map_get<K: std::hash::Hash + Eq, V: Copy>(m: &Mutex<Option<HashMap<K, V>>>, k: &K) -> Option<V> {
    m.lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|g| g.get(k).copied()))
}

fn map_put<K: std::hash::Hash + Eq, V>(m: &Mutex<Option<HashMap<K, V>>>, k: K, v: V) -> Option<V> {
    m.lock()
        .ok()
        .and_then(|mut g| g.get_or_insert_with(HashMap::new).insert(k, v))
}

fn guardian_marked(mob: u32, sentinel: u128) -> bool {
    map_get(&GUARDIAN, &(mob, sentinel)).is_some_and(|t| t > sheet::now_ticks())
}

fn is_monster(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    let kind = e.kind(host).map(|k| k.id(host)).unwrap_or_default();
    host.mob(e).is_some() && host.entity_type_is_enemy(&kind)
}

pub(crate) fn register(r: &mut dyn Registrar) {
    sheet::register(CONTRIBUTOR, false, contribute);
    register_payloads(r);
    // Power Attack: attack rolls with a heavy weapon fumble on 1-4, and full-strength hits deal +5.
    dice::register_fumble_range(|host, roller, kind| {
        let Some(p) = roller.player_ref(host) else {
            return 1;
        };
        let on = kind == RollKind::Attack
            && has(host, p.uuid(), Feat::GreatWeaponMaster)
            && toggle_on(host, p.uuid())
            && heavy_in_hand(host, p);
        if on { POWER_ATTACK_FUMBLE } else { 1 }
    });
    attacks::register_damage_bonus(|host, p, target| {
        if has(host, p.uuid(), Feat::GreatWeaponMaster)
            && toggle_on(host, p.uuid())
            && heavy_in_hand(host, p)
        {
            log(format!(
                "[Feats] {} Power Attack +{POWER_ATTACK_DAMAGE} on {}",
                Creature::player(p).name(host),
                target.name(host).unwrap_or_default()
            ));
            POWER_ATTACK_DAMAGE
        } else {
            0.0
        }
    });
    // Lucky: registered after Dark One's Own Luck so that one spends first.
    dice::register_reroll(|host, player, kind, _| {
        if !matches!(kind, RollKind::Check | RollKind::Save | RollKind::Attack)
            || !has(host, player, Feat::Lucky)
        {
            return None;
        }
        let p = host.player(player)?;
        if !spend_luck(host, p) {
            return None;
        }
        let left = luck_points(host, player);
        let text = Label::literal(format!("Lucky: you roll again ({left} left)"));
        let _ = p.action_bar(host, conditions::effects::colored(text.to_text(), "gold"));
        if let (Some(l), Some(pos)) = (p.entity().level(host), p.entity().position(host)) {
            l.play_sound(
                host,
                "minecraft:block.amethyst_block.chime",
                pos,
                SoundSource::Players,
                0.8,
                1.6,
            );
        }
        Some(format!("Lucky ({left} left)"))
    });
    // Sentinel's Guardian: advantage on the next melee hit on a mob that hurt someone else.
    attacks::register_mode(|host, p, target| {
        if has(host, p.uuid(), Feat::Sentinel) && guardian_marked(target.id(), p.uuid()) {
            Advantage::Advantage
        } else {
            Advantage::Normal
        }
    });
    attacks::on_after_attack(after_attack);
    // Mobile's hit and run: a mob you hit has disadvantage against you.
    conditions::effects::register_mob_attack_mode("mobile", |attacker, target| {
        let marked =
            map_get(&HIT_AND_RUN, &(attacker, target)).is_some_and(|t| t > sheet::now_ticks());
        if marked && cached_has(target, Feat::Mobile) {
            Advantage::Disadvantage
        } else {
            Advantage::Normal
        }
    });
    // Alert: no blind spots.
    conditions::effects::register_no_blind_spots(|target| cached_has(target, Feat::Alert));
}

/// After a melee swing lands: Mobile's mark, Sentinel's slow and Guardian strike, Great Weapon Master's Cleave.
fn after_attack(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    target: EntityRef,
    critical: bool,
    _full: bool,
) {
    let feats: HashSet<Feat> = feats_of(host, player.uuid())
        .into_iter()
        .map(|c| c.feat)
        .collect();
    if feats.contains(&Feat::Mobile) {
        map_put(
            &HIT_AND_RUN,
            (target.id(), player.entity().id()),
            sheet::now_ticks() + HIT_AND_RUN_TICKS,
        );
    }
    if feats.contains(&Feat::Sentinel) {
        if let (Some(l), Some(slow)) = (host.living(target), host.effect_key("minecraft:slowness"))
        {
            l.add_effect(
                host,
                &ActiveEffect::new(
                    slow,
                    SENTINEL_SLOW_TICKS,
                    SENTINEL_SLOW_AMPLIFIER,
                    false,
                    true,
                    true,
                ),
            );
        }
        if guardian_marked(target.id(), player.uuid()) {
            if let Ok(mut g) = GUARDIAN.lock()
                && let Some(g) = g.as_mut()
            {
                g.remove(&(target.id(), player.uuid()));
            }
            let t = Creature::of(host, target);
            conditions::of(t, Condition::Restrained)
                .source(host, Some(player.entity()))
                .ticks(GUARDIAN_RESTRAIN_TICKS)
                .apply(host);
            log(format!(
                "[Feats] {} Sentinel guardian strike: {} restrained",
                Creature::player(player).name(host),
                t.name(host)
            ));
        }
    }
    if feats.contains(&Feat::GreatWeaponMaster) && heavy_in_hand(host, player) {
        let kill = host.living(target).and_then(|l| l.alive(host)) != Some(true);
        if critical || kill {
            // TODO(horizon-api): no route sets a player's attack strength ticker (Java `setLastAttackedTicks`),
            // so Cleave can't ready the next swing; the client is still told.
            send_cleave(host, player);
            log(format!(
                "[Feats] {} Cleave ({}) -> swing ready",
                Creature::player(player).name(host),
                if critical { "critical" } else { "kill" }
            ));
            let _ = player.action_bar(
                host,
                conditions::effects::colored(Label::literal("Cleave!").to_text(), "gold"),
            );
        }
    }
}

/// From the damage hook (no host): a hostile mob hurt someone; Sentinels near it mark it next tick.
pub fn hurt_by(attacker: u32, victim: u32) {
    if attacker != victim
        && let Ok(mut v) = HURT_OTHERS.lock()
    {
        v.push((attacker, victim));
    }
}

pub(crate) fn tick(host: &mut dyn ServerHost) {
    let now = sheet::now_ticks();
    let hurt: Vec<(u32, u32)> = HURT_OTHERS
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default();
    for (mob, victim) in hurt {
        mark_guardians(host, mob, victim, now);
    }
    if now.is_multiple_of(20) {
        for p in host.players().server_players() {
            second_tick(host, p);
        }
    }
    if !now.is_multiple_of(FAST_TICKS) {
        return;
    }
    for p in host.players().server_players() {
        let feats: HashSet<Feat> = feats_of(host, p.uuid())
            .into_iter()
            .map(|c| c.feat)
            .collect();
        if feats.contains(&Feat::WarCaster) {
            opportunity_bolt(host, p, now);
        }
        if feats.contains(&Feat::Alert) {
            first_to_act(host, p, now);
        }
    }
    tick_guardian_marks(host, now);
}

fn second_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    // Also catches a class change: the new class's feats' health and speed.
    refresh(host, player);
    if has(host, player.uuid(), Feat::Lucky) {
        let rests = RESTS_ON
            .read()
            .ok()
            .and_then(|r| *r)
            .is_none_or(|f| f(host));
        let luck_day = nbt::long(&state(host, player.uuid()), "LuckDay");
        let today = day(host, player);
        if !rests && luck_day.is_some_and(|d| d != today) && refill_luck(host, player) {
            let text = Label::literal(format!(
                "Lucky: your luck returns with the dawn ({LUCK_POINTS} points)."
            ));
            let _ = player.action_bar(host, conditions::effects::colored(text.to_text(), "gold"));
        }
    }
}

fn mark_guardians(host: &mut dyn ServerHost, mob: u32, victim: u32, now: u64) {
    let Some(m) = host.entity(mob) else { return };
    if !is_monster(host, m) {
        return;
    }
    if let Some(v) = host.entity(victim)
        && is_monster(host, v)
    {
        return;
    }
    let Some(at) = m.position(host) else { return };
    for p in host.players().server_players() {
        if p.entity().id() == victim
            || p.is_spectator(host).unwrap_or(false)
            || !Creature::player(p).alive(host)
        {
            continue;
        }
        if p.entity()
            .distance_to_sqr(host, at)
            .is_none_or(|d| d > GUARDIAN_RANGE * GUARDIAN_RANGE)
            || !has(host, p.uuid(), Feat::Sentinel)
        {
            continue;
        }
        let old = map_put(&GUARDIAN, (mob, p.uuid()), now + GUARDIAN_TICKS);
        if old.is_none_or(|t| t <= now) {
            log(format!(
                "[Feats] {} Sentinel: {mob} hurt {victim}, marked",
                Creature::player(p).name(host)
            ));
        }
    }
}

fn tick_guardian_marks(host: &mut dyn ServerHost, now: u64) {
    let marked: Vec<u32> = match GUARDIAN.lock() {
        Ok(mut g) => {
            let Some(g) = g.as_mut() else { return };
            g.retain(|_, t| *t > now);
            g.keys()
                .map(|(m, _)| *m)
                .collect::<HashSet<_>>()
                .into_iter()
                .collect()
        }
        Err(_) => return,
    };
    // Red dust around marked mobs.
    // TODO(horizon-api): `dust` needs colour parameters on ParticleOptions; marks are tracked without particles.
    let _ = (host, marked);
    if let Ok(mut h) = HIT_AND_RUN.lock()
        && let Some(h) = h.as_mut()
    {
        h.retain(|_, t| *t > now);
    }
}

fn hostiles_targeting(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    range: f64,
) -> Vec<(EntityRef, f64)> {
    let me = player.entity();
    let (Some(level), Some([x, y, z])) = (me.level(host), me.position(host)) else {
        return Vec::new();
    };
    let Some(nearby) = level.entities_in(
        host,
        [x - range, y - range, z - range],
        [x + range, y + range, z + range],
    ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in nearby {
        let Some(mob) = host.mob(e) else { continue };
        if mob.target(host).is_some_and(|t| t.entity() == me)
            && is_monster(host, e)
            && host.living(e).and_then(|l| l.alive(host)) == Some(true)
        {
            let d = e.distance_to_sqr(host, [x, y, z]).unwrap_or(f64::MAX);
            out.push((e, d));
        }
    }
    out
}

fn opportunity_bolt(host: &mut dyn ServerHost, player: PlayerRef, now: u64) {
    if map_get(&BOLT_READY, &player.uuid()).is_some_and(|t| now < t)
        || !Creature::player(player).alive(host)
        || player.is_spectator(host).unwrap_or(false)
    {
        return;
    }
    let closest = hostiles_targeting(host, player, BOLT_RANGE)
        .into_iter()
        .filter(|(_, d)| *d <= BOLT_RANGE * BOLT_RANGE)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    let (Some((mob, _)), Some(fire)) = (closest, BOLT.read().ok().and_then(|b| *b)) else {
        return;
    };
    map_put(&BOLT_READY, player.uuid(), now + BOLT_COOLDOWN_TICKS);
    log(format!(
        "[Feats] {} War Caster opportunity bolt -> {} ({BOLT_DAMAGE} damage)",
        Creature::player(player).name(host),
        mob.name(host).unwrap_or_default()
    ));
    fire(host, player, mob, BOLT_DAMAGE);
}

fn first_to_act(host: &mut dyn ServerHost, player: PlayerRef, now: u64) {
    let id = player.uuid();
    let targeting: HashSet<u32> = hostiles_targeting(host, player, ALERT_RANGE)
        .into_iter()
        .map(|(e, _)| e.id())
        .collect();
    let before = map_put(&TARGETED_BY, id, targeting.clone());
    let new_target = targeting
        .iter()
        .any(|m| before.as_ref().is_none_or(|b| !b.contains(m)));
    let fight = BOSS_FIGHT
        .read()
        .ok()
        .and_then(|b| *b)
        .is_some_and(|f| f(host, player));
    let was = map_put(&IN_BOSS_FIGHT, id, fight);
    let fight_started = fight && was != Some(true);
    if !new_target && !fight_started || map_get(&ALERT_READY, &id).is_some_and(|t| now < t) {
        return;
    }
    map_put(&ALERT_READY, id, now + ALERT_COOLDOWN_TICKS);
    if let Some(l) = host.living(player.entity()) {
        for e in ["minecraft:speed", "minecraft:haste"] {
            if let Some(k) = host.effect_key(e) {
                l.add_effect(
                    host,
                    &ActiveEffect::new(k, ALERT_TICKS, 0, false, true, true),
                );
            }
        }
    }
    let _ = player.action_bar(
        host,
        conditions::effects::colored(Label::literal("Alert: first to act!").to_text(), "yellow"),
    );
    log(format!(
        "[Feats] {} Alert: first to act ({})",
        Creature::player(player).name(host),
        if fight_started {
            "boss fight"
        } else {
            "targeted"
        }
    ));
}

pub fn forget(player: u128) {
    for m in [&TARGETED_BY as &dyn Forget, &IN_BOSS_FIGHT] {
        m.forget(player);
    }
}

trait Forget {
    fn forget(&self, player: u128);
}

impl<V> Forget for Mutex<Option<HashMap<u128, V>>> {
    fn forget(&self, player: u128) {
        if let Ok(mut g) = self.lock()
            && let Some(g) = g.as_mut()
        {
            g.remove(&player);
        }
    }
}

pub(crate) fn server_stopped() {
    for m in [&BOLT_READY, &ALERT_READY] {
        if let Ok(mut g) = m.lock() {
            *g = None;
        }
    }
    if let Ok(mut g) = TARGETED_BY.lock() {
        *g = None;
    }
    if let Ok(mut g) = IN_BOSS_FIGHT.lock() {
        *g = None;
    }
    if let Ok(mut g) = HIT_AND_RUN.lock() {
        *g = None;
    }
    if let Ok(mut g) = GUARDIAN.lock() {
        *g = None;
    }
    if let Ok(mut g) = CACHED.lock() {
        *g = None;
    }
}

// ---------------------------------------------------------------- packets and the N key

pub const CHOOSE_PAYLOAD: &str = "dndclasses:choose_feat";
pub const TOGGLE_PAYLOAD: &str = "dndclasses:feat_toggle";
pub const CLEAVE_PAYLOAD: &str = "dndclasses:feat_cleave";

#[derive(PayloadCodec, Clone, Debug)]
pub struct ChooseFeatPacket {
    pub feat: String,
    pub ability: String,
}

#[derive(PayloadCodec, Clone, Debug)]
pub struct Empty {
    pub nothing: VarInt,
}

static CHOOSE_TOKEN: OnceLock<ToServer<ChooseFeatPacket>> = OnceLock::new();
static TOGGLE_TOKEN: OnceLock<ToServer<Empty>> = OnceLock::new();
static CLEAVE_TOKEN: OnceLock<ToClient<Empty>> = OnceLock::new();

fn register_payloads(r: &mut dyn Registrar) {
    let mut payloads = r.payload_handlers();
    let view = payloads.registrar("1");
    let choose = view.optional().play_to_server_typed::<ChooseFeatPacket>(
        PayloadId(CHOOSE_PAYLOAD.into()),
        |v, cx| {
            let player = cx.player().map_err(|e| format!("{e:?}"))?;
            let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
            let Some(feat) = Feat::by_id(&v.feat) else {
                log(format!(
                    "[Feats] {:x} sent an unknown feat {}",
                    player.uuid(),
                    v.feat
                ));
                return Ok(());
            };
            let ability = if v.ability.is_empty() {
                None
            } else {
                ability_by_id(&v.ability)
            };
            if let Some(f) = CHOOSE.read().ok().and_then(|c| *c) {
                f(host, player, feat, ability);
            }
            Ok(())
        },
    );
    let _ = CHOOSE_TOKEN.set(choose);
    let toggle =
        view.optional()
            .play_to_server_typed::<Empty>(PayloadId(TOGGLE_PAYLOAD.into()), |_, cx| {
                let player = cx.player().map_err(|e| format!("{e:?}"))?;
                let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
                toggle(host, player);
                Ok(())
            });
    let _ = TOGGLE_TOKEN.set(toggle);
    let cleave =
        view.optional()
            .play_to_client_typed::<Empty>(PayloadId(CLEAVE_PAYLOAD.into()), |_, _| {
                // TODO(horizon-api): the client resets its own attack strength ticker for Cleave; no client route either.
                Ok(())
            });
    let _ = CLEAVE_TOKEN.set(cleave);
}

/// N: flips Power Attack and Steady Aim together.
pub fn toggle(host: &mut dyn ServerHost, player: PlayerRef) {
    let gwm = has(host, player.uuid(), Feat::GreatWeaponMaster);
    let sharp = has(host, player.uuid(), Feat::Sharpshooter);
    if !gwm && !sharp {
        let text = Label::literal(
            "N toggles Power Attack (Great Weapon Master) and Steady Aim (Sharpshooter); you have neither feat.",
        );
        let _ = player.action_bar(host, conditions::effects::colored(text.to_text(), "gray"));
        return;
    }
    let on = !toggle_on(host, player.uuid());
    set_toggle(host, player.uuid(), on);
    let name = match (gwm, sharp) {
        (true, true) => "Power Attack and Steady Aim",
        (true, false) => "Power Attack",
        _ => "Steady Aim",
    };
    let text = Label::literal(format!("{name}: {}", if on { "on" } else { "off" }));
    let _ = player.action_bar(
        host,
        conditions::effects::colored(text.to_text(), if on { "gold" } else { "gray" }),
    );
}

fn send_cleave(host: &mut dyn ServerHost, player: PlayerRef) {
    if let Some(t) = CLEAVE_TOKEN.get() {
        let _ = t.send(host, player, &Empty { nothing: VarInt(0) });
    }
}

/// Client: N sends the toggle.
pub(crate) fn client_tick(host: &mut dyn ClientHost) {
    if host.consume_click(MOD_ID, TOGGLE_KEY_ID)
        && let Some(t) = TOGGLE_TOKEN.get()
    {
        let _ = t.send(host, &Empty { nothing: VarInt(0) });
    }
}

/// Client: the picker sends the chosen feat (Resilient with its ability).
pub fn send_choice(host: &mut dyn ClientHost, feat: Feat, ability: Option<Ability>) {
    if let Some(t) = CHOOSE_TOKEN.get() {
        let _ = t.send(
            host,
            &ChooseFeatPacket {
                feat: feat.id().into(),
                ability: ability
                    .map(|a| a.short_key().to_string())
                    .unwrap_or_default(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feat_ids_round_trip() {
        for f in Feat::ALL {
            assert_eq!(Feat::by_id(f.id()), Some(*f));
        }
        assert_eq!(
            Feat::by_id("GREAT_WEAPON_MASTER"),
            Some(Feat::GreatWeaponMaster)
        );
        assert_eq!(Feat::Resilient.icon(), 8);
    }

    #[test]
    fn choice_nbt_round_trip() {
        let c = FeatChoice {
            feat: Feat::Resilient,
            ability: Some(Ability::Con),
            source: FeatSource::Asi,
        };
        assert_eq!(FeatChoice::from_nbt(&c.to_nbt()), Some(c.clone()));
        assert_eq!(c.label(), "Resilient (CON)");
        let bad = FeatChoice {
            feat: Feat::Resilient,
            ability: None,
            source: FeatSource::Free,
        };
        assert_eq!(FeatChoice::from_nbt(&bad.to_nbt()), None);
    }
}
