//! The Tieflings of the Brimstone Sanctums (Java `TieflingEntity`, `TieflingExileEntity`,
//! `TieflingPactbrokerEntity`). They keep within 16 blocks of home day and night, are fire immune (the entity
//! type's), and Hellish Rebuke sets alight whoever strikes one in melee. Exiles keep the sanctum: they hunt
//! monsters (never piglins, endermen or creepers) within 24 blocks of home with a golden sword or an iron axe and
//! throw a small fireball at anything 6-16 blocks off every 4 s. The Pactbroker trades and gives quests.

use mod_api::{Compound, EntityRef, EquipmentSlot, Hand, LivingRef, ServerHost, Text};

use super::folk::{self, BRAINS, Kind, Race};
use crate::entities::common::spec::{Hit, MobSpec};
use crate::entities::common::{self as c, Brains};

pub const EXILE: &str = "dndclasses:tiefling_exile";
pub const PACTBROKER: &str = "dndclasses:tiefling_pactbroker";
/// The quest-giver role, matched by the faction file as `@dndclasses.role.tiefling_pactbroker`.
pub const ROLE_TAG: &str = "dndclasses.role.tiefling_pactbroker";
/// Hellish Rebuke: a melee attacker burns for this long.
pub const REBUKE_FIRE_SECONDS: i32 = 4;
pub const HUNT_RANGE: i32 = 24;
pub const FIREBALL_MIN: f64 = 6.0;
pub const FIREBALL_MAX: f64 = 16.0;
pub const FIREBALL_COOLDOWN: i64 = 4 * 20;

const INFERNAL_NAMES: &[&str] = &[
    "Akmenos", "Amnon", "Barakas", "Damakos", "Ekemon", "Iados", "Kairon", "Leucis", "Melech",
    "Mordai", "Morthos", "Pelaios", "Skamos", "Therai", "Akta", "Anakis", "Bryseis", "Criella",
    "Damaia", "Ea", "Kallista", "Lerissa", "Makaria", "Nemeia", "Orianna", "Phelaia", "Rieta",
];
const VIRTUE_NAMES: &[&str] = &[
    "Ash", "Carrion", "Despair", "Hope", "Ire", "Mercy", "Penance", "Quiet", "Sorrow", "Torment",
    "Vigil", "Weary",
];

/// `TieflingExileEntity.hunts`: monsters, but not creepers, endermen or piglins of either kind.
const PREY_EXCLUDED: &[&str] = &[
    "minecraft:piglin_brute",
    "minecraft:enderman",
    "minecraft:zombified_piglin",
    "minecraft:piglin",
];

pub static EXILE_KIND: Kind = Kind {
    id: EXILE,
    race: Race::Tiefling,
    day_range: 16,
    night_range: 16,
    hunt_range: HUNT_RANGE,
    attack: 5.0,
};
pub static PACTBROKER_KIND: Kind = Kind {
    id: PACTBROKER,
    race: Race::Tiefling,
    day_range: 16,
    night_range: 16,
    hunt_range: 0,
    attack: 4.0,
};

fn prey() -> Vec<&'static str> {
    folk::monsters()
        .into_iter()
        .filter(|m| !PREY_EXCLUDED.contains(m))
        .collect()
}

pub static EXILE_SPEC: MobSpec = MobSpec {
    id: EXILE,
    attributes: &[
        ("minecraft:max_health", 26.0),
        ("minecraft:armor", 2.0),
        ("minecraft:movement_speed", 0.28),
        ("minecraft:follow_range", HUNT_RANGE as f64),
    ],
    xp: 8,
    goals: || folk::guard_goals(0.5),
    targets: || folk::guard_targets(&prey()),
    keep: &["TieflingMelee"],
    on_join: Some(folk::on_join),
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(folk::clear),
    register: Some(|r| folk::register_part(r, &EXILE_KIND)),
    on_hit: Some(folk::on_hit),
    on_incoming: Some(folk::on_incoming),
    ..MobSpec::BASE
};

pub static PACTBROKER_SPEC: MobSpec = MobSpec {
    id: PACTBROKER,
    attributes: &[
        ("minecraft:max_health", 30.0),
        ("minecraft:movement_speed", 0.23),
        ("minecraft:follow_range", 16.0),
    ],
    xp: 5,
    goals: || folk::folk_goals(1.3, None, 0.5, None),
    targets: Vec::new,
    keep: &["SettlementFleePlayers"],
    on_join: Some(folk::on_join),
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(folk::clear),
    register: Some(|r| folk::register_part(r, &PACTBROKER_KIND)),
    on_hit: Some(folk::on_hit),
    on_incoming: Some(folk::on_incoming),
    ..MobSpec::BASE
};

/// Melee attackers waiting for their Hellish Rebuke (the damage hook can't touch the world).
static REBUKES: Brains<Vec<u32>> = Brains::new();

pub fn random_name() -> String {
    let names = if c::rand_int(3) == 0 {
        VIRTUE_NAMES
    } else {
        INFERNAL_NAMES
    };
    folk::pick(names).to_owned()
}

pub fn initialize(host: &mut dyn ServerHost, me: EntityRef, kind: &Kind, name: &str) {
    match kind.id {
        EXILE => {
            let weapon = if c::rand_f32() < 0.7 {
                "minecraft:golden_sword"
            } else {
                "minecraft:iron_axe"
            };
            folk::equip(host, me, EquipmentSlot::MainHand, weapon);
        }
        PACTBROKER => {
            let title = Text::translate(
                "entity.dndclasses.tiefling_pactbroker.named",
                vec![Text::literal(name)],
            );
            let _ = me.set_custom_name(host, Some(title));
            let _ = me.add_tag(host, ROLE_TAG);
            folk::equip(host, me, EquipmentSlot::MainHand, "minecraft:writable_book");
        }
        _ => {}
    }
}

/// `afterHurt`: a melee blow (the attacker struck directly) is rebuked next tick.
pub fn on_hit(hit: Hit<'_>) {
    let melee = matches!(
        hit.damage_type,
        "minecraft:mob_attack" | "minecraft:mob_attack_no_aggro" | "minecraft:player_attack"
    );
    if melee && hit.attacker == hit.direct && folk::race_of(hit.victim) == Some(Race::Tiefling) {
        REBUKES.with(hit.victim, |r| r.push(hit.attacker));
    }
}

pub fn clear() {
    REBUKES.clear();
}

pub fn tick(host: &mut dyn ServerHost, me: EntityRef, kind: &Kind) {
    for attacker in REBUKES.with(me.id(), std::mem::take) {
        if let Some(a) = host.entity(attacker) {
            rebuke(host, me, a);
        }
    }
    if kind.id == EXILE {
        fireball_tick(host, me);
    }
}

/// Hellish Rebuke: whoever struck this Tiefling in melee bursts into flame for [`REBUKE_FIRE_SECONDS`] s.
fn rebuke(host: &mut dyn ServerHost, me: EntityRef, attacker: EntityRef) {
    if !c::is_alive(host, attacker) || attacker.fire_immune(host).unwrap_or(false) {
        return;
    }
    let _ = attacker.set_remaining_fire_ticks(host, REBUKE_FIRE_SECONDS * 20);
    let p = c::pos(host, attacker);
    let w = c::width(host, attacker);
    let h = attacker.dimensions(host).map_or(1.8, |d| d[1]);
    let y = c::body_y(host, attacker, 0.5);
    c::particles(
        host,
        me,
        "minecraft:flame",
        [p[0], y, p[2]],
        16,
        [w * 0.4, h * 0.3, w * 0.4],
        0.02,
    );
    c::sound(host, attacker, "minecraft:item.firecharge.use", 0.8, 0.9);
    log::info!(
        "[BrimstoneSanctum] {} rebuked {} (fire {REBUKE_FIRE_SECONDS} s)",
        me.name(host).unwrap_or_default(),
        attacker.name(host).unwrap_or_default()
    );
}

/// `FireballGoal`: a blaze's small fireball when the target is 6-16 blocks off, in sight and the throw is ready.
fn fireball_tick(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(target) = folk::target_of(host, me) else {
        return;
    };
    let age = me.tick_count(host).unwrap_or(0) as i64;
    if age < BRAINS.read(me.id(), |n| n.special_ready) {
        return;
    }
    let d = c::dist_sq(c::pos(host, me), c::pos(host, target));
    if d < FIREBALL_MIN * FIREBALL_MIN
        || d > FIREBALL_MAX * FIREBALL_MAX
        || !LivingRef::new(me)
            .has_line_of_sight(host, target)
            .unwrap_or(false)
    {
        return;
    }
    BRAINS.with(me.id(), |n| n.special_ready = age + FIREBALL_COOLDOWN);
    if let (Some(mob), Some(eye)) = (host.mob(me), target.eye_position(host)) {
        mob.look_at(host, eye);
    }
    let p = c::pos(host, me);
    let t = c::pos(host, target);
    let from_y = c::body_y(host, me, 0.5);
    let dir = [
        t[0] - p[0],
        c::body_y(host, target, 0.5) - from_y,
        t[2] - p[2],
    ];
    if let Some(dimension) = me.level(host).and_then(|l| l.dimension().id(host)) {
        let at = [p[0], from_y + 0.5, p[2]];
        c::summon_hurting_projectile(
            host,
            &dimension,
            "minecraft:small_fireball",
            at,
            dir,
            me,
            Compound::new(),
        );
    }
    LivingRef::new(me).swing(host, Hand::Off, false);
    c::sound(host, me, "minecraft:entity.blaze.shoot", 1.0, 1.0);
    log::info!(
        "[BrimstoneSanctum] Exile {} threw a fireball at {} ({:.1} blocks)",
        me.name(host).unwrap_or_default(),
        target.name(host).unwrap_or_default(),
        d.sqrt()
    );
}
