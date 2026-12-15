//! The elves of the elven enclaves (Java `ElfEntity`, `ElfMerchantEntity`, `ElfWardenEntity`). Wood Elves wander
//! the platforms by day (24 blocks) and keep near home at night (8), run from monsters and from players Hostile with
//! the Sylvan Court. The Fletcher and the Speaker keep to their glade and hall (4 blocks) and trade. Wardens hunt
//! monsters within 24 blocks of home with a bow from 8-12 blocks off, drawing 30 ticks a shot, and switch to an
//! iron sword inside 3 blocks; they turn on a player who strikes an elf or breaks Sylvan Law
//! ([`super::grudges`]).

use mod_api::{
    Compound, EntityRef, EquipmentSlot, Goal, GoalContext, GoalFlags, Hand, LivingRef, ServerHost,
    Tag, Text,
};

use super::folk::{self, BRAINS, Kind, Race};
use crate::entities::common::spec::{self, MobSpec};
use crate::entities::common::{self as c};

pub const WOOD_ELF: &str = "dndclasses:wood_elf";
pub const FLETCHER: &str = "dndclasses:elf_fletcher";
pub const SPEAKER: &str = "dndclasses:elf_speaker";
pub const WARDEN: &str = "dndclasses:elf_warden";
/// Command tag on the Speaker (faction files match it as `@dndclasses.role.elf_speaker`).
pub const SPEAKER_TAG: &str = "dndclasses.role.elf_speaker";
pub const HUNT_RANGE: i32 = 24;
pub const DRAW_TICKS: i32 = 30;
/// Forest green, for the Warden's leathers.
pub const LEATHER_COLOR: i32 = 0x2F5D2A;
const MELEE_RANGE: f64 = 3.0;
const KEEP_MIN: f64 = 8.0;
const KEEP_MAX: f64 = 12.0;

const FIRST_NAMES: &[&str] = &[
    "Aelar",
    "Arannis",
    "Berrian",
    "Caelynn",
    "Carric",
    "Enna",
    "Erevan",
    "Galinndan",
    "Hadarai",
    "Heian",
    "Ivellios",
    "Keyleth",
    "Laucian",
    "Lia",
    "Mialee",
    "Naivara",
    "Quelenna",
    "Quarion",
    "Riardon",
    "Sariel",
    "Shava",
    "Soveliss",
    "Thamior",
    "Tharivol",
    "Theren",
    "Thia",
    "Valanthe",
    "Varis",
    "Adrie",
    "Birel",
];
const SURNAMES: &[&str] = &[
    "Galanodel",
    "Amakiir",
    "Holimion",
    "Ilphelkiir",
    "Liadon",
    "Meliamne",
    "Nailo",
    "Siannodel",
    "Xiloscient",
    "Amastacia",
    "Brightwood",
    "Moonwhisper",
    "Starbloom",
    "Silverfrond",
    "Evenwood",
];

pub static WOOD_ELF_KIND: Kind = Kind {
    id: WOOD_ELF,
    race: Race::Elf,
    day_range: 24,
    night_range: 8,
    hunt_range: 0,
    attack: 0.0,
};
pub static FLETCHER_KIND: Kind = Kind {
    id: FLETCHER,
    race: Race::Elf,
    day_range: 4,
    night_range: 4,
    hunt_range: 0,
    attack: 0.0,
};
pub static SPEAKER_KIND: Kind = Kind {
    id: SPEAKER,
    race: Race::Elf,
    day_range: 4,
    night_range: 4,
    hunt_range: 0,
    attack: 0.0,
};
pub static WARDEN_KIND: Kind = Kind {
    id: WARDEN,
    race: Race::Elf,
    day_range: 24,
    night_range: 8,
    hunt_range: HUNT_RANGE,
    attack: 1.0,
};

fn folk_goals() -> spec::GoalList {
    folk::folk_goals(1.4, Some((10.0, 1.3)), 0.6, Some(WOOD_ELF))
}

macro_rules! elf_spec {
    ($name:ident, $kind:ident, $xp:expr, $goals:expr, $targets:expr, [$($attr:expr),*]) => {
        pub static $name: MobSpec = MobSpec {
            id: $kind.id,
            attributes: &[$($attr),*],
            xp: $xp,
            goals: $goals,
            targets: $targets,
            keep: &["SettlementFleePlayers", "ElfWardenAttack"],
            on_join: Some(folk::on_join),
            forget: Some(|id| BRAINS.forget(id)),
            clear: Some(folk::clear),
            register: Some(|r| folk::register_part(r, &$kind)),
            on_hit: Some(folk::on_hit),
            on_incoming: Some(folk::on_incoming),
            ..MobSpec::BASE
        };
    };
}

elf_spec!(
    WOOD_ELF_SPEC,
    WOOD_ELF_KIND,
    5,
    folk_goals,
    Vec::new,
    [
        ("minecraft:max_health", 18.0),
        ("minecraft:movement_speed", 0.3),
        ("minecraft:follow_range", 24.0)
    ]
);
elf_spec!(
    FLETCHER_SPEC,
    FLETCHER_KIND,
    5,
    folk_goals,
    Vec::new,
    [
        ("minecraft:max_health", 20.0),
        ("minecraft:movement_speed", 0.28),
        ("minecraft:follow_range", 16.0)
    ]
);
elf_spec!(
    SPEAKER_SPEC,
    SPEAKER_KIND,
    5,
    folk_goals,
    Vec::new,
    [
        ("minecraft:max_health", 30.0),
        ("minecraft:movement_speed", 0.25),
        ("minecraft:follow_range", 16.0)
    ]
);
elf_spec!(
    WARDEN_SPEC,
    WARDEN_KIND,
    8,
    || folk::guard_goals(0.6),
    || folk::guard_targets(&folk::monsters()),
    [
        ("minecraft:max_health", 24.0),
        ("minecraft:armor", 2.0),
        ("minecraft:movement_speed", 0.32),
        ("minecraft:follow_range", HUNT_RANGE as f64)
    ]
);

pub fn random_name() -> String {
    format!("{} {}", folk::pick(FIRST_NAMES), folk::pick(SURNAMES))
}

/// `initialize`: the merchants' titles, role and wares in hand; the Warden's bow and leathers.
pub fn initialize(host: &mut dyn ServerHost, me: EntityRef, kind: &Kind, name: &str) {
    match kind.id {
        SPEAKER | FLETCHER => {
            let speaker = kind.id == SPEAKER;
            let key = if speaker {
                "entity.dndclasses.elf_speaker.named"
            } else {
                "entity.dndclasses.elf_fletcher.named"
            };
            let _ = me.set_custom_name(host, Some(Text::translate(key, vec![Text::literal(name)])));
            if speaker {
                let _ = me.add_tag(host, SPEAKER_TAG);
            }
            folk::equip(
                host,
                me,
                EquipmentSlot::MainHand,
                if speaker {
                    "minecraft:book"
                } else {
                    "minecraft:arrow"
                },
            );
        }
        WARDEN => {
            // TODO(horizon-api): the bow's 30% Power I and the leathers' forest-green dye (`LEATHER_COLOR`) need
            // enchantment and dyed-colour components on a stack built in code.
            folk::equip(host, me, EquipmentSlot::MainHand, "minecraft:bow");
            folk::equip(
                host,
                me,
                EquipmentSlot::Chest,
                "minecraft:leather_chestplate",
            );
            folk::equip(host, me, EquipmentSlot::Feet, "minecraft:leather_boots");
        }
        _ => {}
    }
}

/// The Warden's fight state (`WardenAttackGoal`'s fields).
#[derive(Clone, Copy, Debug, Default)]
pub struct WardenState {
    pub cooldown: i32,
    pub see_ticks: i32,
    pub clockwise: bool,
    pub strafe_ticks: i32,
    /// Ticks the bow has been drawn, or None.
    pub drawing: Option<i32>,
}

/// Claims movement and looking while the Warden has a target; the part's tick fights (it needs the world to
/// shoot and swing).
pub struct WardenAttack;

impl Goal for WardenAttack {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        "ElfWardenAttack"
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        mob.target(host)
            .is_some_and(|t| t.alive(host).unwrap_or(false))
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
        BRAINS.with(cx.mob().entity().id(), |n| {
            n.warden.see_ticks = 0;
            n.warden.drawing = None;
            n.warden.cooldown = n.warden.cooldown.max(0);
        });
    }
}

pub fn tick(host: &mut dyn ServerHost, me: EntityRef, kind: &Kind) {
    if kind.id != WARDEN {
        return;
    }
    let Some(target) = folk::target_of(host, me) else {
        if BRAINS.with(me.id(), |n| std::mem::take(&mut n.warden.drawing).is_some()) {
            let _ = LivingRef::new(me).release_using_item(host);
        }
        wield(host, me, false);
        return;
    };
    warden_fight(host, me, kind, target);
}

/// `wield`: the bow, or (in melee) the sword.
fn wield(host: &mut dyn ServerHost, me: EntityRef, melee: bool) {
    let want = if melee {
        "minecraft:iron_sword"
    } else {
        "minecraft:bow"
    };
    if folk::mainhand_id(host, me) != want {
        folk::equip(host, me, EquipmentSlot::MainHand, want);
    }
}

/// `WardenAttackGoal.tick`.
fn warden_fight(host: &mut dyn ServerHost, me: EntityRef, kind: &Kind, target: EntityRef) {
    let Some(mob) = host.mob(me) else {
        return;
    };
    let (mp, tp) = (c::pos(host, me), c::pos(host, target));
    let distance = c::dist_sq(mp, tp);
    let sees = LivingRef::new(me)
        .has_line_of_sight(host, target)
        .unwrap_or(false);
    let mut s = BRAINS.read(me.id(), |n| n.warden);
    if sees != (s.see_ticks > 0) {
        s.see_ticks = 0;
    }
    s.see_ticks += if sees { 1 } else { -1 };
    if s.cooldown > 0 {
        s.cooldown -= 1;
    }
    if let Some(eye) = target.eye_position(host) {
        mob.look_at(host, eye);
    }
    if distance < MELEE_RANGE * MELEE_RANGE {
        if s.drawing.take().is_some() {
            let _ = LivingRef::new(me).release_using_item(host);
        }
        wield(host, me, true);
        mob.move_to(host, tp, 1.2);
        let w = c::width(host, me);
        let reach = w * 2.0 * w * 2.0 + c::width(host, target);
        if s.cooldown <= 0 && distance <= reach + 1.0 {
            folk::strike(host, me, kind, target, Hand::Main);
            s.cooldown = 20;
        }
        BRAINS.with(me.id(), |n| n.warden = s);
        return;
    }
    wield(host, me, false);
    if distance > KEEP_MAX * KEEP_MAX || s.see_ticks < 20 {
        mob.move_to(host, tp, 1.0);
        s.strafe_ticks = 0;
    } else {
        s.strafe_ticks += 1;
        if s.strafe_ticks >= 20 {
            if c::rand_f32() < 0.3 {
                s.clockwise = !s.clockwise;
            }
            s.strafe_ticks = 0;
        }
        // TODO(horizon-api): no `MoveControl.strafeTo`; a short step sideways (and back when too close) stands in.
        let (dx, dz) = (tp[0] - mp[0], tp[2] - mp[2]);
        let len = (dx * dx + dz * dz).sqrt().max(1.0e-3);
        let (fx, fz) = (dx / len, dz / len);
        let side = if s.clockwise { 1.0 } else { -1.0 };
        let back = if distance < KEEP_MIN * KEEP_MIN {
            -1.5
        } else {
            0.0
        };
        let to = [
            mp[0] - fz * side * 1.5 + fx * back,
            mp[1],
            mp[2] + fx * side * 1.5 + fz * back,
        ];
        mob.move_to(host, to, 0.5);
    }
    match s.drawing {
        Some(drawn) => {
            if !sees && s.see_ticks < -60 {
                s.drawing = None;
                let _ = LivingRef::new(me).release_using_item(host);
            } else if sees && drawn >= DRAW_TICKS {
                s.drawing = None;
                let _ = LivingRef::new(me).release_using_item(host);
                shoot(host, me, target);
                s.cooldown = 20;
            } else {
                s.drawing = Some(drawn + 1);
            }
        }
        None if s.cooldown <= 0
            && s.see_ticks >= -60
            && folk::mainhand_id(host, me) == "minecraft:bow" =>
        {
            let _ = LivingRef::new(me).start_using_item(host, Hand::Main);
            s.drawing = Some(0);
        }
        None => {}
    }
    BRAINS.with(me.id(), |n| n.warden = s);
}

/// `attack(target, pullProgress)`: an arrow at 1.6, aimed a little above the body, no pickup.
fn shoot(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    shoot_arrow(host, me, target, 1.6, 12.0, None);
    c::sound(
        host,
        me,
        "minecraft:entity.skeleton.shoot",
        1.0,
        1.0 / (c::rand_f32() * 0.4 + 0.8),
    );
    log::debug!(
        "[Elves] {} loosed at {}",
        me.name(host).unwrap_or_default(),
        target.name(host).unwrap_or_default()
    );
}

/// `ProjectileUtil.createArrowProjectile` + `setVelocity(dx, dy + flat * 0.2, dz, speed, base - difficulty * 4)`.
pub fn shoot_arrow(
    host: &mut dyn ServerHost,
    me: EntityRef,
    target: EntityRef,
    speed: f64,
    base: f64,
    damage: Option<f64>,
) {
    let Some(dimension) = me.level(host).and_then(|l| l.dimension().id(host)) else {
        return;
    };
    let p = c::pos(host, me);
    let from = [p[0], c::eye_y(host, me) - 0.1, p[2]];
    let t = c::pos(host, target);
    let ty = c::body_y(host, target, 1.0 / 3.0);
    let (dx, dz) = (t[0] - from[0], t[2] - from[2]);
    let dy = ty - from[1] + (dx * dx + dz * dz).sqrt() * 0.2;
    let difficulty = match me.level(host).and_then(|l| l.difficulty(host)) {
        Some("easy") => 1.0,
        Some("normal") => 2.0,
        Some("hard") => 3.0,
        _ => 0.0,
    };
    let divergence = base - difficulty * 4.0;
    let len = (dx * dx + dy * dy + dz * dz).sqrt().max(1.0e-9);
    let motion: Vec<Tag> = [dx, dy, dz]
        .iter()
        .map(|d| Tag::Double(((d / len + gaussian() * 0.0075 * divergence) * speed).to_bits()))
        .collect();
    let mut nbt = Compound::new();
    nbt.insert("Motion".into(), Tag::List(motion));
    nbt.insert("pickup".into(), Tag::Byte(0));
    if let Some(d) = damage {
        nbt.insert("damage".into(), Tag::Double(d.to_bits()));
    }
    if let Some(id) = host.summon(&dimension, "minecraft:arrow", from, nbt)
        && let Some(arrow) = host.entity(id).and_then(|e| host.projectile(e))
    {
        arrow.set_owner(host, Some(me));
    }
}

fn gaussian() -> f64 {
    let u1 = (c::rand_f32() as f64).max(1.0e-7);
    let u2 = c::rand_f32() as f64;
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}
