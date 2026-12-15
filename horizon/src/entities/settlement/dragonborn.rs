//! The Dragonborn of the Dragon Temples (Java `DragonbornEntity`, `DragonbornTemplarEntity`,
//! `DragonbornElderEntity`). A scale colour (red, white, blue, bronze, gold) sets their ancestry; they roam 20
//! blocks from home by day and 12 at night. Templars guard the temple (16 / 10): they hunt monsters within 24
//! blocks of home with an iron sword or a trident and breathe at what they fight within 5 blocks, a 60° cone of
//! their colour's breath for 5 damage (DEX DC 12 halves) every 10 s. The Elder keeps to the sanctum, trades and
//! gives quests.

use mod_api::{EntityRef, EquipmentSlot, LivingRef, ServerHost, Text};

use super::folk::{self, BRAINS, Kind, Race};
use crate::core::Ability;
use crate::d20;
use crate::entities::common::spec::MobSpec;
use crate::entities::common::{self as c};
use crate::races::DragonAncestry;

pub const ELDER: &str = "dndclasses:dragonborn_elder";
pub const TEMPLAR: &str = "dndclasses:dragonborn_templar";
/// Command tag on the Elder: the quest-giver role (`@dndclasses.role.dragonborn_elder`).
pub const ELDER_TAG: &str = "dndclasses.role.dragonborn_elder";
pub const HUNT_RANGE: i32 = 24;
pub const BREATH_RANGE: f64 = 5.0;
pub const BREATH_DAMAGE: f32 = 5.0;
pub const BREATH_COOLDOWN: i64 = 10 * 20;
pub const BREATH_DC: i32 = 12;
const SAVE_LABEL: &str = "save.dndclasses.templar_breath";
const SAVE_TAG: &str = "templar_breath";

const FIRST_NAMES: &[&str] = &[
    "Arjhan", "Balasar", "Bharash", "Donaar", "Ghesh", "Heskan", "Kriv", "Medrash", "Mehen",
    "Nadarr", "Pandjed", "Patrin", "Rhogar", "Shamash", "Shedinn", "Tarhun", "Torinn", "Akra",
    "Biri", "Daar", "Farideh", "Harann", "Havilar", "Jheri", "Kava", "Korinn", "Mishann", "Nala",
    "Perra", "Raiann", "Sora", "Surina", "Thava", "Uadjit",
];
const CLANS: &[&str] = &[
    "Clethtinthiallor",
    "Daardendrian",
    "Delmirev",
    "Drachedandion",
    "Fenkenkabradon",
    "Kepeshkmolik",
    "Kerrhylon",
    "Kimbatuul",
    "Linxakasendalor",
    "Myastan",
    "Nemmonis",
    "Norixius",
    "Ophinshtalajiir",
    "Prexijandilin",
    "Shestendeliath",
    "Turnuroth",
    "Verthisathurgiesh",
    "Yarjerit",
];

pub static ELDER_KIND: Kind = Kind {
    id: ELDER,
    race: Race::Dragonborn,
    day_range: 4,
    night_range: 4,
    hunt_range: 0,
    attack: 4.0,
};
pub static TEMPLAR_KIND: Kind = Kind {
    id: TEMPLAR,
    race: Race::Dragonborn,
    day_range: 16,
    night_range: 10,
    hunt_range: HUNT_RANGE,
    attack: 6.0,
};

pub static ELDER_SPEC: MobSpec = MobSpec {
    id: ELDER,
    attributes: &[
        ("minecraft:max_health", 40.0),
        ("minecraft:movement_speed", 0.22),
        ("minecraft:follow_range", 16.0),
    ],
    xp: 5,
    goals: || folk::folk_goals(1.3, None, 0.5, None),
    targets: Vec::new,
    keep: &["SettlementFleePlayers"],
    on_join: Some(folk::on_join),
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(folk::clear),
    register: Some(|r| folk::register_part(r, &ELDER_KIND)),
    on_hit: Some(folk::on_hit),
    on_incoming: Some(folk::on_incoming),
    ..MobSpec::BASE
};

pub static TEMPLAR_SPEC: MobSpec = MobSpec {
    id: TEMPLAR,
    attributes: &[
        ("minecraft:max_health", 34.0),
        ("minecraft:armor", 4.0),
        ("minecraft:movement_speed", 0.27),
        ("minecraft:knockback_resistance", 0.3),
        ("minecraft:follow_range", HUNT_RANGE as f64),
    ],
    xp: 10,
    goals: || folk::guard_goals(0.5),
    targets: || folk::guard_targets(&folk::monsters()),
    keep: &["DragonbornMelee"],
    on_join: Some(folk::on_join),
    forget: Some(|id| BRAINS.forget(id)),
    clear: Some(folk::clear),
    register: Some(|r| folk::register_part(r, &TEMPLAR_KIND)),
    on_hit: Some(folk::on_hit),
    on_incoming: Some(folk::on_incoming),
    ..MobSpec::BASE
};

pub fn random_name() -> String {
    format!("{} {}", folk::pick(FIRST_NAMES), folk::pick(CLANS))
}

/// `ancestryOf`: 0 red and 4 gold breathe fire, 1 white frost, 2 blue and 3 bronze lightning.
pub fn ancestry_of(variant: i32) -> DragonAncestry {
    match variant.rem_euclid(5) {
        1 => DragonAncestry::Frost,
        2 | 3 => DragonAncestry::Storm,
        _ => DragonAncestry::Ember,
    }
}

pub fn initialize(host: &mut dyn ServerHost, me: EntityRef, kind: &Kind, name: &str) {
    match kind.id {
        ELDER => {
            let title = Text::translate(
                "entity.dndclasses.dragonborn_elder.named",
                vec![Text::literal(name)],
            );
            let _ = me.set_custom_name(host, Some(title));
            let _ = me.add_tag(host, ELDER_TAG);
            folk::equip(host, me, EquipmentSlot::MainHand, "minecraft:blaze_rod");
        }
        TEMPLAR => {
            let weapon = if c::rand_f32() < 0.7 {
                "minecraft:iron_sword"
            } else {
                "minecraft:trident"
            };
            folk::equip(host, me, EquipmentSlot::MainHand, weapon);
            folk::equip(
                host,
                me,
                EquipmentSlot::Chest,
                "minecraft:chainmail_chestplate",
            );
        }
        _ => {}
    }
}

pub fn tick(host: &mut dyn ServerHost, me: EntityRef, kind: &Kind) {
    if kind.id != TEMPLAR {
        return;
    }
    let Some(target) = folk::target_of(host, me) else {
        return;
    };
    let age = me.tick_count(host).unwrap_or(0) as i64;
    if age >= BRAINS.read(me.id(), |n| n.special_ready)
        && c::dist_sq(c::pos(host, me), c::pos(host, target)) <= BREATH_RANGE * BREATH_RANGE
        && LivingRef::new(me)
            .has_line_of_sight(host, target)
            .unwrap_or(false)
    {
        BRAINS.with(me.id(), |n| n.special_ready = age + BREATH_COOLDOWN);
        breathe(host, me, target);
    }
}

fn damage_type(ancestry: DragonAncestry) -> &'static str {
    match ancestry {
        DragonAncestry::Frost => "dndclasses:frost_breath",
        DragonAncestry::Storm => "dndclasses:dragonborn_lightning",
        _ => "dndclasses:dragonborn_fire",
    }
}

/// `breathHits`: what it's fighting, monsters, and players it's angry with; never a Dragonborn.
fn breath_hits(host: &mut dyn ServerHost, me: EntityRef, e: EntityRef, target: EntityRef) -> bool {
    if e.id() == me.id() || !c::is_alive(host, e) || folk::race_of(e.id()) == Some(Race::Dragonborn)
    {
        return false;
    }
    if e.id() == target.id() || c::is_monster(host, e) {
        return true;
    }
    match c::as_player(host, e) {
        Some(p) => {
            !p.is_creative(host).unwrap_or(false)
                && !p.is_spectator(host).unwrap_or(false)
                && folk::should_anger_at(host, me, p)
        }
        None => false,
    }
}

/// `breathe`: everything the breath may hit in a 5-block, 60° cone towards the target's eyes, in clear line of
/// sight, takes 5 (a DEX save halves it) and the colour's rider: Ember burns, Frost freezes, Storm makes it glow.
fn breathe(host: &mut dyn ServerHost, me: EntityRef, target: EntityRef) {
    let (Some(eye), Some(target_eye), Some(level)) = (
        me.eye_position(host),
        target.eye_position(host),
        me.level(host),
    ) else {
        return;
    };
    let variant = BRAINS.read(me.id(), |n| n.variant);
    let ancestry = ancestry_of(variant);
    let d = [
        target_eye[0] - eye[0],
        target_eye[1] - eye[1],
        target_eye[2] - eye[2],
    ];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1.0e-6);
    let look = [d[0] / len, d[1] / len, d[2] / len];
    if let Some(mob) = host.mob(me) {
        mob.look_at(host, target_eye);
    }
    let r = BREATH_RANGE + 1.0;
    let victims: Vec<EntityRef> = c::living_in(
        host,
        me,
        [eye[0] - r, eye[1] - r, eye[2] - r],
        [eye[0] + r, eye[1] + r, eye[2] + r],
    )
    .into_iter()
    .filter(|&e| breath_hits(host, me, e, target) && in_cone(host, level, eye, look, e))
    .collect();
    for &victim in &victims {
        // TODO(horizon-api): `DragonSaves.isUnaffected` (fire/frost immunity by damage type tag) isn't readable.
        let save = d20::saves::of(d20::Creature::of(host, victim), Ability::Dex, BREATH_DC)
            .label(SAVE_LABEL)
            .exposure_entity(Some(me), SAVE_TAG, 20)
            .tags(&[SAVE_TAG, "dragon"])
            .halves_damage()
            .on_success(crate::races::breath::SAVE_EFFECT)
            .roll(host);
        if victim.hurt(
            host,
            damage_type(ancestry),
            save.damage(BREATH_DAMAGE),
            Some(me),
            Some(me),
        ) != Some(true)
        {
            continue;
        }
        match ancestry {
            DragonAncestry::Frost => {
                let _ = victim.extinguish_fire(host);
                if save.failed() {
                    c::effect(host, victim, "dndclasses:freeze", 40, 0, false, true);
                }
            }
            DragonAncestry::Storm => {
                c::effect(host, victim, "minecraft:glowing", 40, 0, false, false)
            }
            _ => {
                let current = victim.fire_ticks(host).unwrap_or(0);
                let _ = victim.set_remaining_fire_ticks(host, current.max(save.duration(80)));
            }
        }
    }
    let (sound, pitch, particle) = match ancestry {
        DragonAncestry::Frost => (
            "minecraft:entity.player.hurt_freeze",
            0.6,
            "minecraft:snowflake",
        ),
        DragonAncestry::Storm => (
            "minecraft:entity.lightning_bolt.impact",
            1.4,
            "minecraft:electric_spark",
        ),
        _ => ("minecraft:entity.blaze.shoot", 0.7, "minecraft:flame"),
    };
    c::sound(
        host,
        me,
        sound,
        if ancestry == DragonAncestry::Storm {
            0.8
        } else {
            1.0
        },
        pitch,
    );
    // TODO(horizon-api): the player Breath Weapon's cone visuals (`BreathWeapon.sendVisuals`) take a player; a
    // line of the colour's particles along the cone stands in.
    for i in 1..=5 {
        let s = i as f64;
        let at = [
            eye[0] + look[0] * s,
            eye[1] + look[1] * s,
            eye[2] + look[2] * s,
        ];
        c::particles(
            host,
            me,
            particle,
            at,
            4,
            [0.15 * s, 0.15 * s, 0.15 * s],
            0.02,
        );
    }
    log::info!(
        "[DragonTemple] Templar {} breathed {:?} at {} ({} hit)",
        me.name(host).unwrap_or_default(),
        ancestry,
        target.name(host).unwrap_or_default(),
        victims.len()
    );
}

fn in_cone(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    eye: [f64; 3],
    look: [f64; 3],
    e: EntityRef,
) -> bool {
    let (Some(bb), Some(e_eye)) = (e.bounding_box(host), e.eye_position(host)) else {
        return false;
    };
    let closest = [
        eye[0].clamp(bb[0][0], bb[1][0]),
        eye[1].clamp(bb[0][1], bb[1][1]),
        eye[2].clamp(bb[0][2], bb[1][2]),
    ];
    if c::dist_sq(closest, eye) > BREATH_RANGE * BREATH_RANGE {
        return false;
    }
    let centre = [
        (bb[0][0] + bb[1][0]) / 2.0,
        (bb[0][1] + bb[1][1]) / 2.0,
        (bb[0][2] + bb[1][2]) / 2.0,
    ];
    let aimed = crate::races::breath::within_angle(eye, look, e_eye)
        || crate::races::breath::within_angle(eye, look, centre);
    aimed && level.line_of_sight(host, eye, e_eye).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_colours() {
        assert_eq!(ancestry_of(0), DragonAncestry::Ember);
        assert_eq!(ancestry_of(1), DragonAncestry::Frost);
        assert_eq!(ancestry_of(3), DragonAncestry::Storm);
        assert_eq!(ancestry_of(4), DragonAncestry::Ember);
    }
}
