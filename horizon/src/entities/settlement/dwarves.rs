//! The Mountain Dwarves of the Dwarven Fortresses (Java `MountainDwarfEntity`, `DwarfFriendGoal` and the dwarves'
//! rules of `SettlementGrudges`).
//!
//! A dwarf keeps within [`HOME_RANGE`] blocks of home, fights monsters and Rust Monsters, players Hostile with the
//! dwarves on sight, and anyone who wrongs it: who strikes a dwarf (its neighbours join in) or meddles with the
//! hoard in sight of one (chests and barrels opened, gold blocks and coin piles broken; a dwarf at home gets one
//! warning a day). It barters a gold ingot for the barter table (the better one at Honored), fights at an Exalted
//! player's side, and the fortress king carries a crown.

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityPart, EntityRef, EquipmentSlot,
    GeneralEntityTickEvent, GoalRegistrar, Hand, Holder, Identifier, ItemStack, LevelRandomHost,
    LivingIncomingDamageEvent, LivingRef, PlayerRef, ServerHost, Tag, Text,
};

use super::anger::{self, Anger, AngerOutcome};
use crate::entities::common::melee::{self, MeleeGoal};
use crate::entities::common::spec::{self, GoalList, Hit, MobSpec};
use crate::entities::common::{self as c, Brains, placed};
use crate::faction::effects as tiers;

pub const ID: &str = "dndclasses:mountain_dwarf";
pub const VARIANTS: i32 = 6;
pub const BARTER_LOOT: &str = "dndclasses:gameplay/dwarf_barter";
pub const HONORED_BARTER_LOOT: &str = "dndclasses:gameplay/dwarf_barter_honored";
pub const KIN_STOCK_LOOT: &str = "dndclasses:gameplay/dwarf_kin_stock";
pub const HOME_RANGE: i32 = 32;
pub const BARTER_COOLDOWN: i32 = 40;
pub const KING_TAG: &str = "dndclasses.role.dwarf_king";
pub const KING_HEALTH: f64 = 64.0;
/// The dwarves' faction (`FactionIds.MOUNTAIN_DWARVES`), the rules' id.
pub const FACTION: &str = crate::faction::model::ids::MOUNTAIN_DWARVES;
/// `dndclasses:treasury_coin_pile`.
pub const COIN_PILE: &str = "dndclasses:treasury_coin_pile";

const FIRST_NAMES: &[&str] = &[
    "Thorin", "Balin", "Dwalin", "Gimli", "Gloin", "Oin", "Bombur", "Bofur", "Bifur", "Dori",
    "Nori", "Ori", "Fili", "Kili", "Dain", "Thror", "Thrain", "Fundin", "Groin", "Nain", "Borin",
    "Farin", "Floi", "Frar", "Loni", "Nali", "Narvi", "Durin", "Telchar", "Hilda", "Brunhild",
    "Dagna", "Kathra", "Helga",
];
const SURNAMES: &[&str] = &[
    "Ironfoot",
    "Stonebeard",
    "Goldhand",
    "Deepdelver",
    "Anvilborn",
    "Hammerfell",
    "Coppervein",
    "Blackforge",
    "Granitebrow",
    "Firebeard",
    "Longbeard",
    "Stoneshield",
    "Runecarver",
    "Ambershard",
    "Oreheart",
    "Flintaxe",
    "Bronzebelly",
    "Deepmantle",
    "Gemcutter",
    "Ironbraid",
];

/// `instanceof Monster` but creepers (and dormant mimics): the mobs a dwarf goes for on sight.
/// TODO(horizon-api): no `Monster` filter in the target goal spec; the vanilla and mod hostiles are listed.
pub const MONSTERS: &[&str] = &[
    "minecraft:zombie",
    "minecraft:husk",
    "minecraft:drowned",
    "minecraft:zombie_villager",
    "minecraft:skeleton",
    "minecraft:stray",
    "minecraft:bogged",
    "minecraft:wither_skeleton",
    "minecraft:spider",
    "minecraft:cave_spider",
    "minecraft:witch",
    "minecraft:pillager",
    "minecraft:vindicator",
    "minecraft:evoker",
    "minecraft:ravager",
    "minecraft:vex",
    "minecraft:silverfish",
    "minecraft:endermite",
    "minecraft:blaze",
    "minecraft:piglin_brute",
    "minecraft:zoglin",
    "minecraft:slime",
    "minecraft:magma_cube",
    "minecraft:breeze",
    "dndclasses:goblin_warrior",
    "dndclasses:goblin_warlord",
    "dndclasses:kobold",
    "dndclasses:kobold_slinger",
    "dndclasses:kobold_trapmaker",
    "dndclasses:kobold_dragonshield",
    "dndclasses:orc_warrior",
    "dndclasses:orc_archer",
    "dndclasses:troll",
    "dndclasses:owlbear",
    "dndclasses:basilisk",
    "dndclasses:gelatinous_cube",
    "dndclasses:mind_flayer",
    "dndclasses:drow_warrior",
    "dndclasses:drow_mage",
    "dndclasses:drow_priestess",
    "dndclasses:drow_elite",
    "dndclasses:duergar_soldier",
    "dndclasses:duergar_arbalester",
];

#[derive(Clone, Debug, Default)]
struct Dwarf {
    loaded: bool,
    anger: Anger,
    barter_cooldown: i32,
    struck_by: Vec<u32>,
    last_target: Option<u32>,
    king: bool,
}

static BRAINS: Brains<Dwarf> = Brains::new();

/// Java NBT `Variant` and the grudge, with the first-join flag (fortress dwarves arrive in chunk NBT).
#[derive(Clone, Debug, Default, PartialEq)]
struct Saved {
    initialised: bool,
    variant: i32,
    anger: Anger,
    /// Game time of the last save, for `FortressForgiveness.forgivenSince`.
    saved_at: i64,
}

static SAVED: AttachmentType<Saved> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "mountain_dwarf",
    default: Saved::default,
    codec: Some(AttachmentCodec {
        encode: |s| {
            let mut c = Compound::new();
            c.insert("Init".into(), Tag::Byte(s.initialised as i8));
            c.insert("Variant".into(), Tag::Int(s.variant));
            c.insert("SavedAt".into(), Tag::Long(s.saved_at));
            s.anger.write(&mut c);
            Ok(c)
        },
        decode: |c| {
            Ok(Saved {
                initialised: matches!(c.get(&"Init".into()), Some(Tag::Byte(1))),
                variant: match c.get(&"Variant".into()) {
                    Some(Tag::Int(v)) => *v,
                    _ => 0,
                },
                anger: Anger::read(c),
                saved_at: match c.get(&"SavedAt".into()) {
                    Some(Tag::Long(t)) => *t,
                    _ => 0,
                },
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// The fortress's `dwarf_home {pos}` (Java `setHome`), written by `world::layout::fortress`.
static DWARF_HOME: AttachmentType<Option<[i32; 3]>> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "dwarf_home",
    default: || None,
    codec: Some(AttachmentCodec {
        encode: |p| {
            let mut c = Compound::new();
            if let Some(p) = p {
                placed::put_pos(&mut c, "pos", *p);
            }
            Ok(c)
        },
        decode: |c| Ok(placed::get_pos(c, "pos")),
    }),
    copy_on_death: false,
    sync: false,
};

/// Each player's warnings (`SettlementGrudges.dailyWarning`'s persistent `DndKinTrust`): rules id to the day of
/// the last warning.
static KIN_TRUST: AttachmentType<Compound> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "kin_trust",
    default: Compound::new,
    codec: Some(AttachmentCodec {
        encode: |c| Ok(c.clone()),
        decode: |c| Ok(c.clone()),
    }),
    copy_on_death: true,
    sync: false,
};

pub fn is_dwarf(id: u32) -> bool {
    BRAINS.contains(id)
}

pub fn note_entity(id: u32, kind: &str, joined: bool) {
    if kind != ID {
        return;
    }
    if joined {
        BRAINS.with(id, |_| ());
    } else {
        BRAINS.forget(id);
    }
}

pub fn clear() {
    BRAINS.clear();
}

// ---- Spec ----

fn goals() -> GoalList {
    vec![
        (0, spec::swim()),
        // `LongDoorInteractGoal` and `GoToWalkTargetGoal` aren't in the goal spec; doors open through
        // `setCanPathThroughDoors` (set on joining).
        (5, spec::wander_far(0.6)),
        (6, spec::look_at_player(8.0)),
        (7, spec::look_around()),
    ]
}

fn targets() -> GoalList {
    vec![
        (1, spec::revenge(true)),
        // `shouldAngerAt` is checked in the tick.
        (2, spec::target_players(true)),
        (
            2,
            spec::target_species(&["dndclasses:rust_monster"], 10, true, false),
        ),
        (3, spec::target_species(MONSTERS, 5, true, false)),
    ]
}

// Attack damage lives in [`blow`]: the `wandering_trader` template has no attribute for it.
pub static SPEC: MobSpec = MobSpec {
    id: ID,
    attributes: &[
        ("minecraft:max_health", 32.0),
        ("minecraft:armor", 4.0),
        ("minecraft:knockback_resistance", 0.5),
        ("minecraft:movement_speed", 0.27),
        ("minecraft:follow_range", 24.0),
    ],
    xp: 8,
    goals,
    targets,
    keep: &["DwarfMelee"],
    on_join: Some(on_join),
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(clear),
    register: Some(|_r| {
        #[cfg(not(target_arch = "wasm32"))]
        _r.entity_part(ID, DwarfPart);
    }),
    on_hit: Some(on_hit),
    on_incoming: Some(on_incoming),
    ..MobSpec::BASE
};

pub struct DwarfPart;

#[mod_api::horizon_part]
impl EntityPart for DwarfPart {
    fn register_goals(&self, goals: &mut GoalRegistrar<'_>) {
        goals.add_goal(1, MeleeGoal::new("DwarfMelee", 1.1, true));
    }

    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        let me = event.entity;
        if !c::is_alive(host, me) {
            return;
        }
        tick(host, me);
    }
}

// ---- Joining: `initialize` and `readCustomDataFromNbt` ----

fn item(host: &dyn mod_api::Host, id: &str) -> Option<ItemStack> {
    let key = host.item_key(&Identifier::parse(id).ok()?)?;
    Some(ItemStack::of(key))
}

fn equip(host: &mut dyn ServerHost, me: EntityRef, slot: EquipmentSlot, id: &str) {
    if let Some(stack) = item(host, id) {
        let _ = LivingRef::new(me).set_equipment(host, slot, Some(stack));
    }
}

/// A random "First Surname" name.
pub fn random_name() -> String {
    format!(
        "{} {}",
        FIRST_NAMES[c::rand_int(FIRST_NAMES.len() as i32) as usize],
        SURNAMES[c::rand_int(SURNAMES.len() as i32) as usize]
    )
}

/// `equip`'s mainhand roll: netherite 5%, diamond 10%, golden 20%, iron pickaxe 15%, else an iron axe.
pub fn weapon_for(roll: f32) -> &'static str {
    if roll < 0.05 {
        "minecraft:netherite_axe"
    } else if roll < 0.15 {
        "minecraft:diamond_axe"
    } else if roll < 0.35 {
        "minecraft:golden_axe"
    } else if roll < 0.5 {
        "minecraft:iron_pickaxe"
    } else {
        "minecraft:iron_axe"
    }
}

/// `equip`'s helmet roll: iron 45%, golden 30%, chainmail 10%, none 15%.
pub fn helmet_for(roll: f32) -> Option<&'static str> {
    if roll < 0.45 {
        Some("minecraft:iron_helmet")
    } else if roll < 0.75 {
        Some("minecraft:golden_helmet")
    } else if roll < 0.85 {
        Some("minecraft:chainmail_helmet")
    } else {
        None
    }
}

fn is_king(host: &mut dyn ServerHost, me: EntityRef) -> bool {
    me.tags(host)
        .unwrap_or_default()
        .iter()
        .any(|t| t == KING_TAG)
}

fn on_join(host: &mut dyn ServerHost, me: EntityRef, _fresh: bool) {
    let mut saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    let king = is_king(host, me);
    if !saved.initialised {
        saved.initialised = true;
        saved.variant = c::rand_int(VARIANTS);
        let name = random_name();
        if king {
            // `crown()`: the fortress put down the tag and the regalia; the name and health are the dwarf's.
            let _ = me.set_custom_name(host, Some(Text::literal(format!("King {name}"))));
            let l = LivingRef::new(me);
            l.set_attribute_base(host, "minecraft:max_health", KING_HEALTH);
            l.set_health(host, KING_HEALTH as f32);
        } else {
            let _ = me.set_custom_name(host, Some(Text::literal(name)));
            // TODO(horizon-api): no `setEquipmentDropChance`; the template's chances apply.
            equip(host, me, EquipmentSlot::MainHand, weapon_for(c::rand_f32()));
            if let Some(helmet) = helmet_for(c::rand_f32()) {
                equip(host, me, EquipmentSlot::Head, helmet);
            }
            if c::rand_f32() < 0.2 {
                equip(host, me, EquipmentSlot::Chest, "minecraft:iron_chestplate");
            }
        }
        let _ = SAVED.set(host, Holder::Entity(me.id()), saved.clone());
    }
    let home = DWARF_HOME
        .get(host, Holder::Entity(me.id()))
        .ok()
        .flatten()
        .or_else(|| placed::home(host, me).pos)
        .or_else(|| me.block_position(host));
    if let Some(h) = home {
        placed::restrict(host, me, h, HOME_RANGE);
    }
    if let Some(mob) = host.mob(me) {
        mob.set_persistence_required(host);
        mob.set_can_open_doors(host, true);
        mob.set_can_pass_doors(host, true);
    }
    // `FortressForgiveness`: a grudge held when last saved, against a player the fortress has forgiven since.
    if let (Some(u), Some(pos)) = (saved.anger.angry_at, me.block_position(host))
        && super::grudges::forgiven_since(host, pos, u, saved.saved_at)
    {
        saved.anger.stop();
        let _ = SAVED.set(host, Holder::Entity(me.id()), saved.clone());
    }
    BRAINS.with(me.id(), |d| {
        d.loaded = true;
        d.anger = saved.anger;
        d.king = king;
    });
}

fn save(host: &mut dyn ServerHost, me: EntityRef) {
    let mut saved = SAVED.get(host, Holder::Entity(me.id())).unwrap_or_default();
    saved.anger = BRAINS.read(me.id(), |d| d.anger);
    saved.saved_at = c::game_time(host, me);
    let _ = SAVED.set(host, Holder::Entity(me.id()), saved);
}

// ---- Damage ----

fn on_incoming(_level: &mut dyn LevelRandomHost, e: &mut LivingIncomingDamageEvent<'_>) {
    // Dwarves don't hurt each other (a stray swing in a crowd).
    if e.entity > 0
        && is_dwarf(e.entity as u32)
        && e.source.causing > 0
        && is_dwarf(e.source.causing as u32)
    {
        e.cancelled = true;
    }
}

fn on_hit(hit: Hit<'_>) {
    if hit.attacker != 0 && is_dwarf(hit.victim) {
        BRAINS.with(hit.victim, |d| d.struck_by.push(hit.attacker));
    }
}

// ---- Hostility ----

/// `shouldAngerAt`: a grudge, or Hostile with the dwarves (`SettlementGuard.attacksOnSight`).
pub fn should_anger_at(host: &mut dyn ServerHost, dwarf: EntityRef, player: PlayerRef) -> bool {
    if c::is_untouchable_player(host, player.entity()) {
        return false;
    }
    if BRAINS.read(dwarf.id(), |d| d.anger.at(player.uuid())) {
        return true;
    }
    let peaceful = dwarf
        .level(host)
        .and_then(|l| l.difficulty(host))
        .is_some_and(|d| d == "peaceful");
    !peaceful && tiers::attacks_on_sight(tiers::tier_with_entity(host, player.uuid(), dwarf))
}

/// `hasGrudgeAgainst`: struck by the player, or [`should_anger_at`].
/// TODO(horizon-api): the Java also counted a player who struck another dwarf in the last 10 s
/// (`getAttacking` / `getLastAttackTime`); no read, so only the struck dwarf's neighbours are provoked.
pub fn has_grudge_against(host: &mut dyn ServerHost, dwarf: EntityRef, player: PlayerRef) -> bool {
    LivingRef::new(dwarf)
        .last_attacker(host)
        .is_some_and(|a| a.id() == player.entity().id())
        || should_anger_at(host, dwarf, player)
}

/// `SettlementGuard.provoke`: turns on `player`, with a vindicator's shout if it wasn't angry at them already.
pub fn provoke(host: &mut dyn ServerHost, dwarf: EntityRef, player: PlayerRef) {
    let mut a = BRAINS.read(dwarf.id(), |d| d.anger);
    let shout = !should_anger_at(host, dwarf, player);
    anger::provoke(host, dwarf, &mut a, player);
    if shout {
        c::sound(
            host,
            dwarf,
            "minecraft:entity.vindicator.ambient",
            1.0,
            pitch(),
        );
    }
    BRAINS.with(dwarf.id(), |d| d.anger = a);
    save(host, dwarf);
}

/// `SettlementGrudges.forgive` for a dwarf: drops its grudge against `player`. True if it held one.
pub fn forgive(host: &mut dyn ServerHost, dwarf: EntityRef, player: PlayerRef) -> bool {
    let targeting = host
        .mob(dwarf)
        .and_then(|m| m.target(host))
        .is_some_and(|t| t.entity().id() == player.entity().id());
    if !should_anger_at(host, dwarf, player) && !targeting {
        return false;
    }
    let mut a = BRAINS.read(dwarf.id(), |d| d.anger);
    anger::stop(host, dwarf, &mut a);
    BRAINS.with(dwarf.id(), |d| d.anger = a);
    save(host, dwarf);
    true
}

/// `getSoundPitch`: a dwarf's voice is 0.7 of a villager's.
fn pitch() -> f32 {
    (1.0 + (c::rand_f32() - c::rand_f32()) * 0.2) * 0.7
}

fn set_target(host: &mut dyn ServerHost, me: EntityRef, target: Option<EntityRef>) {
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, target.map(LivingRef::new));
    }
}

fn target_of(host: &mut dyn ServerHost, me: EntityRef) -> Option<EntityRef> {
    host.mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity())
        .filter(|t| c::is_alive(host, *t))
}

// ---- The tick (`mobTick`) ----

fn tick(host: &mut dyn ServerHost, me: EntityRef) {
    if !BRAINS.read(me.id(), |d| d.loaded) {
        on_join(host, me, false);
    }
    let age = me.tick_count(host).unwrap_or(0) as i64;
    BRAINS.with(me.id(), |d| {
        if d.barter_cooldown > 0 {
            d.barter_cooldown -= 1;
        }
    });

    // Struck by a player: the dwarf and its neighbours (`RevengeGoal.setGroupRevenge`) hold a grudge.
    let struck = BRAINS.with(me.id(), |d| std::mem::take(&mut d.struck_by));
    for attacker in struck {
        if let Some(player) = host.entity(attacker).and_then(|a| c::as_player(host, a))
            && !c::is_untouchable_player(host, player.entity())
        {
            provoke(host, me, player);
        }
    }

    // The grudge (`tickAngerLogic(world, true)`).
    let mut a = BRAINS.read(me.id(), |d| d.anger);
    let before = a;
    if anger::tick(host, me, &mut a) == AngerOutcome::Stopped {
        set_target(host, me, None);
    }
    BRAINS.with(me.id(), |d| d.anger = a);
    if a.angry_at != before.angry_at || (a.time == 0) != (before.time == 0) {
        save(host, me);
    }

    // `setTarget`: a player only with a grudge; dropped when the grudge is gone.
    let target = target_of(host, me);
    let last = BRAINS.with(me.id(), |d| {
        std::mem::replace(&mut d.last_target, target.map(|t| t.id()))
    });
    if let Some(t) = target
        && (last != Some(t.id()) || age % 20 == 0)
        && let Some(player) = c::as_player(host, t)
        && !has_grudge_against(host, me, player)
    {
        set_target(host, me, None);
        BRAINS.with(me.id(), |d| d.last_target = None);
    }

    if age % 5 == 0 && target_of(host, me).is_none() {
        friend_tick(host, me);
    }

    if let Some(victim) = melee::take_strike(me.id()).and_then(|id| host.entity(id)) {
        let damage = blow(&mainhand_id(host, me));
        LivingRef::new(me).swing(host, Hand::Main, false);
        let _ = victim.hurt(host, "minecraft:mob_attack", damage, Some(me), Some(me));
    }
}

fn mainhand_id(host: &mut dyn ServerHost, me: EntityRef) -> String {
    LivingRef::new(me)
        .equipment(host, EquipmentSlot::MainHand)
        .map(|s| crate::items::stack::item_id(host, &s))
        .unwrap_or_default()
}

/// A blow: the attack damage attribute (1) plus the weapon's modifier.
pub fn blow(item: &str) -> f32 {
    let bonus = match item {
        "minecraft:iron_pickaxe" => 3.0,
        other => super::orcs::weapon_bonus(other),
    };
    1.0 + bonus
}

/// `DwarfFriendGoal` (`FactionAllyGoal`): an Exalted player's foe within [`tiers::DWARF_ALLY_RANGE`] (whoever
/// hurt them, or a mob going for them) becomes the dwarf's.
fn friend_tick(host: &mut dyn ServerHost, me: EntityRef) {
    let range = tiers::DWARF_ALLY_RANGE;
    let p = c::pos(host, me);
    for player in me
        .level(host)
        .and_then(|l| l.online_players(host))
        .unwrap_or_default()
    {
        let pe = player.entity();
        if !c::is_alive(host, pe)
            || player.is_spectator(host).unwrap_or(false)
            || c::dist_sq(c::pos(host, pe), p) > range * range
            || !tiers::dwarf_friend(tiers::tier_with_entity(host, player.uuid(), me))
        {
            continue;
        }
        if let Some(foe) = foe_of(host, me, player) {
            set_target(host, me, Some(foe));
            c::log_action(host, me, "fights at a friend's side", Some(foe));
            return;
        }
    }
}

fn is_foe(host: &mut dyn ServerHost, me: EntityRef, e: EntityRef) -> bool {
    c::is_alive(host, e)
        && e.id() != me.id()
        && c::as_player(host, e).is_none()
        && !is_dwarf(e.id())
        && e.kind(host)
            .is_none_or(|k| k.id(host) != "minecraft:creeper")
        && c::dist_sq(c::pos(host, me), c::pos(host, e))
            <= tiers::DWARF_ALLY_RANGE * tiers::DWARF_ALLY_RANGE
}

fn foe_of(host: &mut dyn ServerHost, me: EntityRef, player: PlayerRef) -> Option<EntityRef> {
    // TODO(horizon-api): no last-hurt time for a player, so a past attacker counts while it's alive and near.
    if let Some(attacker) = LivingRef::new(player.entity()).last_attacker(host)
        && is_foe(host, me, attacker)
    {
        return Some(attacker);
    }
    let (min, max) = c::box_grown(host, me, tiers::DWARF_ALLY_RANGE);
    c::living_in(host, me, min, max).into_iter().find(|&m| {
        host.mob(m)
            .and_then(|mob| mob.target(host))
            .is_some_and(|t| t.entity().id() == player.entity().id())
            && is_foe(host, me, m)
    })
}

// ---- The king's audience (Java `HomeBonuses.kingAudience`) ----

/// The in-game day a player last had an audience with a Dwarf King (Java persistent data `DndKingAudienceDay`).
static KING_AUDIENCE_DAY: AttachmentType<Option<i64>> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "king_audience_day",
    default: || None,
    codec: Some(AttachmentCodec {
        encode: |d| {
            let mut c = Compound::new();
            if let Some(day) = d {
                c.insert("DndKingAudienceDay".into(), Tag::Long(*day));
            }
            Ok(c)
        },
        decode: |c| {
            Ok(match c.get(&"DndKingAudienceDay".into()) {
                Some(Tag::Long(d)) => Some(*d),
                _ => None,
            })
        },
    }),
    copy_on_death: true,
    sync: false,
};

const KING_TOOLS: [&str; 4] = [
    "minecraft:iron_pickaxe",
    "minecraft:iron_axe",
    "minecraft:iron_shovel",
    "minecraft:iron_sword",
];

/// A Dwarf asks the Dwarf King for an audience (an empty hand): once per in-game day he grants 3 gold ingots or a
/// random iron tool enchanted at level 15. A king who is fighting or holds a grudge says no.
fn king_audience(host: &mut dyn ServerHost, king: EntityRef, player: PlayerRef) {
    use crate::quest::util::{Color, TextExt};
    if target_of(host, king).is_some() || should_anger_at(host, king, player) {
        c::sound(host, king, "minecraft:entity.villager.no", 1.0, pitch());
        return;
    }
    let today = crate::quest::host::day(host);
    let holder = Holder::Player(player.uuid());
    let king_name = Text::literal(king.name(host).unwrap_or_default());
    if KING_AUDIENCE_DAY.get(host, holder).ok().flatten() == Some(today) {
        c::sound(host, king, "minecraft:entity.villager.no", 1.0, pitch());
        let line = Text::translate("message.dndclasses.home.king_busy", vec![king_name])
            .color(Color::Gray);
        let _ = player.action_bar(host, line);
        return;
    }
    let _ = KING_AUDIENCE_DAY.set(host, holder, Some(today));
    let (id, gift) = if c::rand_int(2) == 0 {
        let gift = super::folk::item(host, "minecraft:gold_ingot").and_then(|mut s| {
            s.set_count(3).ok()?;
            Some(s)
        });
        ("minecraft:gold_ingot", gift)
    } else {
        let id = KING_TOOLS[c::rand_int(KING_TOOLS.len() as i32) as usize];
        (id, enchanted(host, king, id))
    };
    let Some(gift) = gift else {
        return;
    };
    let line = Text::translate(
        "message.dndclasses.home.king_audience",
        vec![
            king_name,
            Text::literal(gift.count().to_string()),
            crate::quest::util::item_name(id),
        ],
    )
    .color(Color::Gold);
    if player.give_stack(host, gift.clone()).is_err() {
        let _ = player.drop_stack(host, gift, false);
    }
    c::sound(host, king, "minecraft:entity.villager.yes", 1.0, pitch());
    let _ = player.tell(host, line);
    log::info!(
        "[RacialHomes] {} had an audience with the Dwarf King: {id}",
        player.name(host).unwrap_or_default()
    );
}

/// `EnchantmentHelper.enchant(random, stack, 15, false)` (the enchanting table's pool).
fn enchanted(host: &mut dyn ServerHost, me: EntityRef, id: &str) -> Option<ItemStack> {
    let tool = super::folk::item(host, id)?;
    let level = me.level(host)?;
    let pool = Identifier::parse("minecraft:in_enchanting_table").ok()?;
    match mod_api::ItemResource::of(&tool).enchant_randomly(host, level, 15, &pool) {
        Ok(Some(rolled)) => rolled.to_stack(1).or(Some(tool)),
        _ => Some(tool),
    }
}

// ---- Interaction: barter (`interactMob`) ----

/// Right-clicking a dwarf. The `wandering_trader` template's own trades never open: the click is always consumed.
pub fn interact(
    host: &mut dyn ServerHost,
    me: EntityRef,
    player: PlayerRef,
    hand: Hand,
    stack: Option<&ItemStack>,
) {
    if hand != Hand::Main {
        return;
    }
    let held = stack
        .map(|s| crate::items::stack::item_id(host, s))
        .unwrap_or_default();
    if stack.is_none() && BRAINS.read(me.id(), |d| d.king) {
        let race = crate::systems::lifecycle::active_race_of(host, player);
        if crate::world::homes::by_structure("dwarven_fortress")
            .is_some_and(|h| h.is_home_of(race.id()))
        {
            if let (Some(mob), Some(eye)) = (host.mob(me), player.entity().eye_position(host)) {
                mob.look_at(host, eye);
            }
            king_audience(host, me, player);
            return;
        }
    }
    // Exalted with the dwarves: sneak + right-click holding an unidentified magic item, and they name it free.
    if let Some(stack) = stack
        && player.entity().is_crouching(host).unwrap_or(false)
        && crate::magic::identify::is_unidentified(&*host, stack)
    {
        if let (Some(mob), Some(eye)) = (host.mob(me), player.entity().eye_position(host)) {
            mob.look_at(host, eye);
        }
        let friend = tiers::dwarf_friend(tiers::tier_with_entity(host, player.uuid(), me));
        if target_of(host, me).is_none() && friend {
            let slot = crate::magic::inv::selected(&*host, player);
            crate::magic::identify::reveal(host, player, slot, stack.clone(), "dwarf");
            c::sound(host, me, "minecraft:entity.villager.yes", 1.0, pitch());
        } else {
            let name = me.name(host).unwrap_or_default();
            let text = Text::translate(
                "entity.dndclasses.mountain_dwarf.no_identify",
                vec![Text::literal(name)],
            );
            let _ = player.action_bar(host, crate::items::colored(text, "gray"));
            c::sound(host, me, "minecraft:entity.villager.no", 1.0, pitch());
        }
        return;
    }
    if held != "minecraft:gold_ingot" {
        return;
    }
    if let (Some(mob), Some(eye)) = (host.mob(me), player.entity().eye_position(host)) {
        mob.look_at(host, eye);
    }
    let cooldown = BRAINS.read(me.id(), |d| d.barter_cooldown);
    if target_of(host, me).is_some() || should_anger_at(host, me, player) || cooldown > 0 {
        c::sound(host, me, "minecraft:entity.villager.no", 1.0, pitch());
        return;
    }
    let tier = tiers::tier_with_entity(host, player.uuid(), me);
    BRAINS.with(me.id(), |d| d.barter_cooldown = BARTER_COOLDOWN);
    if tiers::refuses_barter(tier, c::rand_int(2) == 0) {
        let name = me.name(host).unwrap_or_default();
        let text = Text::translate(
            "entity.dndclasses.mountain_dwarf.refuses",
            vec![Text::literal(name)],
        );
        let _ = player.action_bar(host, crate::items::colored(text, "red"));
        c::sound(host, me, "minecraft:entity.villager.no", 1.0, pitch());
        return;
    }
    if !player.is_creative(host).unwrap_or(false) {
        let l = LivingRef::new(player.entity());
        if let Some(stack) = l.hand_item(host, Hand::Main) {
            let _ = l.set_hand_item(host, Hand::Main, stack.shrink(1));
        }
    }
    barter(host, me, player, tier);
    crate::faction::traded(host, player.uuid(), me);
}

fn is_kin(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let race = crate::systems::lifecycle::active_race_of(host, player);
    crate::world::homes::HOMES
        .iter()
        .any(|h| h.faction == FACTION && h.gives_kin_prices(race.id()))
}

fn barter(
    host: &mut dyn ServerHost,
    me: EntityRef,
    player: PlayerRef,
    tier: crate::faction::model::ReputationTier,
) {
    let Some(level) = me.level(host) else {
        return;
    };
    let at = c::pos(host, me);
    let table = if tiers::honored_barter(tier) {
        HONORED_BARTER_LOOT
    } else {
        BARTER_LOOT
    };
    let roll = |host: &mut dyn ServerHost, table: &str| {
        level
            .roll_loot(host, table, at, None, Some(me))
            .ok()
            .flatten()
            .unwrap_or_default()
    };
    // Kin (Dwarves) get the rarer of two rolls (Java `KinPrices.barter`): the lower entry weight wins.
    let mut loot = roll(host, table);
    if is_kin(host, player) {
        let second = roll(host, table);
        let weights = barter_weights(table);
        let (a, b) = (
            rarest_weight(host, &loot, &weights),
            rarest_weight(host, &second, &weights),
        );
        log::info!(
            "[KinPrices] Kin barter: weight {a} vs {b}, kept the {}",
            if b < a { "second" } else { "first" }
        );
        if b < a {
            loot = second;
        }
    }
    if c::rand_f32() < tiers::second_barter_roll_chance(tier) {
        loot.extend(roll(host, table));
    }
    if is_kin(host, player) {
        loot.extend(roll(host, KIN_STOCK_LOOT));
    }
    LivingRef::new(me).swing(host, Hand::Off, false);
    // `LookTargetUtil.give`: tossed towards the player's chest.
    let eye = [at[0], c::eye_y(host, me) - 0.3, at[2]];
    let to = c::pos(host, player.entity());
    let d = [to[0] - eye[0], to[1] + 1.0 - eye[1], to[2] - eye[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1.0e-6);
    let motion = [d[0] / len * 0.3, d[1] / len * 0.3 + 0.1, d[2] / len * 0.3];
    for stack in loot {
        let _ = level.spawn_item_with_motion(host, eye[0], eye[1], eye[2], stack, motion, 10);
    }
    c::sound(host, me, "minecraft:entity.villager.yes", 1.0, pitch());
    let y = c::eye_y(host, me) + 0.3;
    c::particles(
        host,
        me,
        "minecraft:happy_villager",
        [at[0], y, at[2]],
        5,
        [0.3, 0.2, 0.3],
        0.0,
    );
}

// ---- The hoard (`SettlementGrudges.DwarfRules`) ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offence {
    Open,
    Break,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Grudge,
    Warning,
    Trusted,
}

/// `DwarfRules.protects`: chests and barrels, and broken gold blocks and coin piles.
pub fn protects(block: &str, offence: Offence) -> bool {
    matches!(
        block,
        "minecraft:chest" | "minecraft:trapped_chest" | "minecraft:barrel"
    ) || offence == Offence::Break && matches!(block, "minecraft:gold_block" | COIN_PILE)
}

fn block_id(state: &str) -> &str {
    state.split('[').next().unwrap_or(state)
}

/// `SettlementGrudges.offence` for the dwarves: `player` opened or broke `block` at `pos`.
pub fn offence(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pos: [i32; 3],
    block: &str,
    offence: Offence,
) {
    if c::is_untouchable_player(host, player.entity()) || !protects(block_id(block), offence) {
        return;
    }
    let barrel = block_id(block) == "minecraft:barrel";
    witness_with(host, player, pos, offence, barrel);
}

/// `MountainDwarfEntity.witness`: the dwarves who see `player` take offence at a break at `pos` (the Clockwork
/// Door smashed, a hoard robbed).
pub fn witness(host: &mut dyn ServerHost, player: PlayerRef, pos: [i32; 3]) {
    if c::is_untouchable_player(host, player.entity()) {
        return;
    }
    witness_with(host, player, pos, Offence::Break, false);
}

/// `GuardRules.witnesses`: living dwarves within the tier's witness range of `pos` who can see `player`.
fn witnesses(host: &mut dyn ServerHost, player: PlayerRef, pos: [i32; 3]) -> Vec<EntityRef> {
    let tier = crate::faction::effects::tier_with_id(host, player.uuid(), FACTION);
    let range = tiers::witness_range(tier);
    let Some(level) = player.entity().level(host) else {
        return Vec::new();
    };
    let min = [
        pos[0] as f64 - range,
        pos[1] as f64 - range,
        pos[2] as f64 - range,
    ];
    let max = [
        pos[0] as f64 + 1.0 + range,
        pos[1] as f64 + 1.0 + range,
        pos[2] as f64 + 1.0 + range,
    ];
    level
        .entities_in(host, min, max)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| {
            is_dwarf(e.id())
                && c::is_alive(host, *e)
                && LivingRef::new(*e)
                    .has_line_of_sight(host, player.entity())
                    .unwrap_or(false)
        })
        .collect()
}

fn witness_with(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pos: [i32; 3],
    offence: Offence,
    barrel: bool,
) {
    let seen = witnesses(host, player, pos);
    if seen.is_empty() {
        return;
    }
    let name = player.entity().name(host).unwrap_or_default();
    if crate::dm::is_dm(host, player.uuid()) {
        log::info!("[Grudges] {FACTION} {offence:?} at {pos:?} by {name}: DM mode, ignored");
        return;
    }
    let verdict = judge(host, player, offence, barrel);
    log::info!(
        "[Grudges] {FACTION} {offence:?} at {pos:?} by {name}: {} witness(es), {verdict:?}",
        seen.len()
    );
    match verdict {
        Verdict::Trusted => {}
        Verdict::Warning => {
            for &dwarf in &seen {
                if let (Some(mob), Some(eye)) =
                    (host.mob(dwarf), player.entity().eye_position(host))
                {
                    mob.look_at(host, eye);
                }
                c::sound(host, dwarf, "minecraft:entity.vindicator.ambient", 1.0, 0.5);
            }
            let text = Text::translate("message.dndclasses.home.dwarf_warning", vec![]);
            let _ = player.action_bar(host, crate::items::colored(text, "gold"));
        }
        Verdict::Grudge => {
            for &dwarf in &seen {
                provoke(host, dwarf, player);
            }
            crate::faction::theft_witnessed(
                host,
                player.uuid(),
                seen[0],
                crate::classes::server_tick_count(),
            );
        }
    }
}

/// Item id to entry weight in a barter table (Java `KinPrices.weights`, read from the table's JSON: the
/// loaded table doesn't expose its weights).
fn barter_weights(table: &str) -> std::collections::HashMap<String, i32> {
    let json = match table {
        HONORED_BARTER_LOOT => {
            include_str!("../../../data/dndclasses/loot_table/gameplay/dwarf_barter_honored.json")
        }
        _ => include_str!("../../../data/dndclasses/loot_table/gameplay/dwarf_barter.json"),
    };
    let mut weights = std::collections::HashMap::new();
    let Ok(value) = mod_api::serde_json::from_str::<mod_api::serde_json::Value>(json) else {
        return weights;
    };
    for pool in value["pools"].as_array().into_iter().flatten() {
        for entry in pool["entries"].as_array().into_iter().flatten() {
            if let Some(name) = entry["name"].as_str() {
                let w = entry["weight"].as_i64().unwrap_or(1) as i32;
                weights
                    .entry(name.to_owned())
                    .and_modify(|old: &mut i32| *old = (*old).min(w))
                    .or_insert(w);
            }
        }
    }
    weights
}

/// The lowest entry weight among the stacks (Java `KinPrices.weight`); unknown items count as common as can be.
fn rarest_weight(
    host: &dyn mod_api::Host,
    stacks: &[ItemStack],
    weights: &std::collections::HashMap<String, i32>,
) -> i32 {
    stacks
        .iter()
        .map(|s| weights.get(&s.item().id(host)).copied().unwrap_or(i32::MAX))
        .min()
        .unwrap_or(i32::MAX)
}

/// `DwarfRules.judge`: Honored players may open barrels; a dwarf player gets a warning a day, anyone else a grudge.
/// TODO(horizon-api): kin rooms (forge, barracks, brewhall, mine) where a dwarf player may open chests freely
/// (`RacialHomes.visitOf(...).pieceAt`) need the fortress start's pieces; `structures_at` names none (GAPS.md).
fn judge(host: &mut dyn ServerHost, player: PlayerRef, offence: Offence, barrel: bool) -> Verdict {
    if offence == Offence::Open
        && barrel
        && tiers::trusted_with_barrels(crate::faction::effects::tier_with_id(
            host,
            player.uuid(),
            FACTION,
        ))
    {
        return Verdict::Trusted;
    }
    if !is_kin(host, player) {
        return Verdict::Grudge;
    }
    daily_warning(host, player.uuid(), FACTION)
}

/// `SettlementGrudges.dailyWarning`: the first offence of the day is a warning, the next a grudge. Kept in the
/// player's `kin_trust` attachment.
pub fn daily_warning(host: &mut dyn ServerHost, player: u128, rules: &'static str) -> Verdict {
    let today = crate::systems::rest::day(host);
    let holder = Holder::Player(player);
    let mut trust = KIN_TRUST.get(host, holder).unwrap_or_default();
    let verdict = warning_verdict(&mut trust, rules, today);
    let _ = KIN_TRUST.set(host, holder, trust);
    verdict
}

/// The pure rule: warned already today is a grudge, else a warning (and today is noted).
fn warning_verdict(trust: &mut Compound, rules: &str, today: i64) -> Verdict {
    if matches!(trust.get(&rules.into()), Some(Tag::Long(day)) if *day == today) {
        return Verdict::Grudge;
    }
    trust.insert(rules.into(), Tag::Long(today));
    Verdict::Warning
}

/// `UseBlockCallback` for the hoard: a block opened (not a sneaking click with an item).
pub fn on_use_block(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pos: [i32; 3],
    sneaking_with_item: bool,
) {
    if sneaking_with_item {
        return;
    }
    let Some(level) = player.entity().level(host) else {
        return;
    };
    let block = level
        .block_state(host, pos)
        .and_then(|s| host.block_state_string(s))
        .unwrap_or_default();
    offence(host, player, pos, &block, Offence::Open);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equipment_rolls() {
        assert_eq!(weapon_for(0.0), "minecraft:netherite_axe");
        assert_eq!(weapon_for(0.1), "minecraft:diamond_axe");
        assert_eq!(weapon_for(0.3), "minecraft:golden_axe");
        assert_eq!(weapon_for(0.4), "minecraft:iron_pickaxe");
        assert_eq!(weapon_for(0.9), "minecraft:iron_axe");
        assert_eq!(helmet_for(0.9), None);
        assert_eq!(helmet_for(0.8), Some("minecraft:chainmail_helmet"));
    }

    #[test]
    fn blows() {
        assert_eq!(blow("minecraft:iron_axe"), 9.0);
        assert_eq!(blow("minecraft:iron_pickaxe"), 4.0);
        assert_eq!(blow(""), 1.0);
    }

    #[test]
    fn hoard() {
        assert!(protects("minecraft:chest", Offence::Open));
        assert!(protects("minecraft:gold_block", Offence::Break));
        assert!(!protects("minecraft:gold_block", Offence::Open));
        assert!(!protects("minecraft:stone", Offence::Break));
        assert_eq!(
            block_id("minecraft:barrel[facing=up,open=false]"),
            "minecraft:barrel"
        );
    }

    #[test]
    fn one_warning_a_day() {
        let mut trust = Compound::new();
        assert_eq!(warning_verdict(&mut trust, "test", 3), Verdict::Warning);
        assert_eq!(warning_verdict(&mut trust, "test", 3), Verdict::Grudge);
        assert_eq!(warning_verdict(&mut trust, "other", 3), Verdict::Warning);
        assert_eq!(warning_verdict(&mut trust, "test", 4), Verdict::Warning);
    }
}
