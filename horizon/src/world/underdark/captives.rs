//! Captives (Java `Captives`): surface folk the drow, the duergar and the mind flayers keep in their pens.
//! Any mob can be one: worldgen writes the `captive` attachment (`entities::underdark::drow::CAPTIVE`) and
//! `NoAI` (`world::underdark::piece`).
//!
//! - A captive has no AI and never despawns. Drow don't attack it.
//! - Opening its Chain Cage (a picked lock, or by hand once it's unlocked) or breaking the cage frees every
//!   captive within `CAGE_REACH` blocks of it (across; a block and a half up or down). A freed captive thanks
//!   you, gets its AI back, walks off and is gone `WALK_OFF_TICKS` ticks later.
//! - The rescuer gains `REPUTATION` with the captive's faction (`Source::Rescue`).
//!
//! TODO(horizon-api): no forced pose, so captives don't kneel (Java `EntityPose.CROUCHING`; GAPS.md).

use std::collections::HashSet;
use std::sync::Mutex;

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityRef, Holder, LevelRef, PlayerRef, ServerHost,
    SoundSource, Tag, Text,
};

use crate::dungeon::access;
use crate::entities::common as c;
use crate::entities::underdark::drow::{CAPTIVE, is_captive};
use crate::items::colored;

/// How far from an opened cage captives are freed.
pub const CAGE_REACH: f64 = 2.5;
/// Reputation with the captive's faction for freeing it.
pub const REPUTATION: i32 = 40;
/// A freed captive is gone this long after (60 s).
pub const WALK_OFF_TICKS: i64 = 1200;
/// How far a freed captive heads off at a time.
const WALK_OFF_RANGE: i32 = 16;
const WALK_OFF_UP: i32 = 4;

/// When the captive was freed (game time), while it walks off (Java NBT `CaptiveFreedAt`).
static FREED_AT: AttachmentType<i64> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "captive_freed_at",
    default: || 0,
    codec: Some(AttachmentCodec {
        encode: |v| {
            let mut c = Compound::new();
            c.insert("time".into(), Tag::Long(*v));
            Ok(c)
        },
        decode: |c| match c.get(&"time".into()) {
            Some(Tag::Long(t)) => Ok(*t),
            _ => Ok(0),
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// Captives and freed captives in loaded levels, by entity id (Java ticks them from a mixin on every mob).
static TRACKED: Mutex<Option<HashSet<u32>>> = Mutex::new(None);

fn tracked<R>(f: impl FnOnce(&mut HashSet<u32>) -> R) -> R {
    f(TRACKED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashSet::new))
}

fn freed_at(host: &mut dyn ServerHost, e: EntityRef) -> i64 {
    FREED_AT.get(host, Holder::Entity(e.id())).unwrap_or(0)
}

/// From `entity_join_level`: follows captives and freed ones.
pub fn entity_joined(host: &mut dyn ServerHost, entity: u32) {
    let Some(e) = host.entity(entity) else {
        return;
    };
    if host.mob(e).is_some() && (is_captive(host, e) || freed_at(host, e) > 0) {
        tracked(|t| t.insert(entity));
    }
}

/// From `entity_leave_level`.
pub fn entity_left(entity: u32) {
    tracked(|t| t.remove(&entity));
}

/// A cage at `cage` was opened or broken: frees the captives within `CAGE_REACH` blocks of it, for
/// `rescuer` (None: nobody gains reputation). Returns how many were freed (Java `Captives.freeNear`).
pub fn free_near(
    host: &mut dyn ServerHost,
    level: LevelRef,
    cage: [i32; 3],
    rescuer: Option<PlayerRef>,
) -> usize {
    let at = [
        f64::from(cage[0]) + 0.5,
        f64::from(cage[1]),
        f64::from(cage[2]) + 0.5,
    ];
    let min = [
        f64::from(cage[0]) - CAGE_REACH,
        f64::from(cage[1]) - 1.5,
        f64::from(cage[2]) - CAGE_REACH,
    ];
    let max = [
        f64::from(cage[0]) + 1.0 + CAGE_REACH,
        f64::from(cage[1]) + 2.5,
        f64::from(cage[2]) + 1.0 + CAGE_REACH,
    ];
    let mut freed = 0;
    for e in level.entities_in(host, min, max).unwrap_or_default() {
        if host.mob(e).is_none() || !is_captive(host, e) {
            continue;
        }
        let Some(p) = e.position(host) else { continue };
        if (p[0] - at[0]).powi(2) + (p[2] - at[2]).powi(2) <= CAGE_REACH * CAGE_REACH {
            free(host, level, e, rescuer);
            freed += 1;
        }
    }
    freed
}

/// Frees `mob`: thanks, reputation, and it walks off (Java `Captives.free`).
pub fn free(
    host: &mut dyn ServerHost,
    level: LevelRef,
    mob: EntityRef,
    rescuer: Option<PlayerRef>,
) {
    if !is_captive(host, mob) {
        return;
    }
    let now = level.game_time(host).unwrap_or(0);
    let _ = CAPTIVE.set(host, Holder::Entity(mob.id()), false);
    let _ = FREED_AT.set(host, Holder::Entity(mob.id()), now.max(1));
    tracked(|t| t.insert(mob.id()));
    if let Some(m) = host.mob(mob) {
        m.set_no_ai(host, false);
    }
    let at = mob.position(host).unwrap_or_default();
    access::sound(
        host,
        level,
        at,
        "minecraft:entity.villager.celebrate",
        SoundSource::Neutral,
        1.0,
        1.0,
    );
    let faction = crate::quest::host::LiveEntity::of(host, mob)
        .and_then(|facts| crate::faction::faction_of(&facts));
    let name = mob.name(host).unwrap_or_default();
    if let Some(player) = rescuer {
        let thanks = Text::translate(
            "message.dndclasses.captive.thanks",
            vec![Text::literal(name.as_str())],
        );
        let _ = player.tell(host, colored(thanks, "green"));
        if let Some(f) = &faction {
            crate::faction::add(
                host,
                player.uuid(),
                &f.id,
                REPUTATION,
                crate::faction::reputation::Source::Rescue,
            );
        }
    }
    log::info!(
        "[Captive] {name} freed by {} ({})",
        rescuer
            .and_then(|p| p.name(host))
            .unwrap_or_else(|| "nobody".into()),
        faction.map_or_else(
            || "no faction".to_owned(),
            |f| format!("+{REPUTATION} {}", f.id)
        )
    );
    let from = rescuer.and_then(|p| p.entity().position(host));
    walk_off(host, level, mob, from);
}

/// Every tick (Java `Captives.tick`): keeps a captive still, or walks a freed one off and away.
pub fn server_tick(host: &mut dyn ServerHost) {
    let ids: Vec<u32> = tracked(|t| t.iter().copied().collect());
    for id in ids {
        let Some(mob) = host.entity(id).filter(|e| c::is_alive(host, *e)) else {
            tracked(|t| t.remove(&id));
            continue;
        };
        tick(host, mob);
    }
}

fn tick(host: &mut dyn ServerHost, mob: EntityRef) {
    let Some(m) = host.mob(mob) else { return };
    if is_captive(host, mob) {
        if m.no_ai(host) == Some(false) {
            m.set_no_ai(host, true);
        }
        return;
    }
    let freed = freed_at(host, mob);
    let Some(level) = mob.level(host) else { return };
    if freed <= 0 {
        tracked(|t| t.remove(&mob.id()));
        return;
    }
    let since = level.game_time(host).unwrap_or(0) - freed;
    if !(0..WALK_OFF_TICKS).contains(&since) {
        let at = mob.position(host).unwrap_or_default();
        let body = mob
            .bounding_box(host)
            .map_or(at[1], |b| (b[0][1] + b[1][1]) * 0.5);
        access::particles(
            host,
            level,
            "minecraft:poof",
            [at[0], body, at[2]],
            [0.3, 0.5, 0.3],
            0.02,
            12,
        );
        log::info!(
            "[Captive] {} has gone home",
            mob.name(host).unwrap_or_default()
        );
        tracked(|t| t.remove(&mob.id()));
        mob.discard(host);
    } else if since % 40 == 20 && m.is_done(host).unwrap_or(false) {
        walk_off(host, level, mob, None);
    }
}

/// A spot up to `WALK_OFF_RANGE` blocks off, `WALK_OFF_UP` up or down, away from `from` if given.
/// TODO(horizon-api): no `NoPenaltyTargeting`; a random standing spot (in a half-turn away from `from`)
/// stands in (GAPS.md).
fn walk_off_spot(
    host: &mut dyn ServerHost,
    level: LevelRef,
    mob: EntityRef,
    from: Option<[f64; 3]>,
) -> Option<[f64; 3]> {
    let p = mob.position(host)?;
    let range = f64::from(WALK_OFF_RANGE);
    for _ in 0..10 {
        let angle = match from {
            Some(f) => {
                let away = (p[2] - f[2]).atan2(p[0] - f[0]);
                away + (f64::from(c::rand_f32()) - 0.5) * std::f64::consts::PI
            }
            None => f64::from(c::rand_f32()) * std::f64::consts::TAU,
        };
        let d = 1.0 + f64::from(c::rand_f32()) * (range - 1.0);
        let spot = [
            p[0] + angle.cos() * d,
            p[1] + f64::from(c::rand_int(2 * WALK_OFF_UP + 1) - WALK_OFF_UP),
            p[2] + angle.sin() * d,
        ];
        if let Some(found) = c::standing_room(
            host,
            level,
            spot,
            0.0,
            1.5,
            6,
            WALK_OFF_UP,
            WALK_OFF_UP,
            0.3,
            1.9,
        ) {
            return Some(found);
        }
    }
    None
}

/// Sets `mob` walking off, away from `from` if given. Its home moves with it, so the folk's keep-near-home
/// goals lead it away from the pen, not back in.
fn walk_off(host: &mut dyn ServerHost, level: LevelRef, mob: EntityRef, from: Option<[f64; 3]>) {
    let Some(target) = walk_off_spot(host, level, mob, from) else {
        return;
    };
    let home = [
        target[0].floor() as i32,
        target[1].floor() as i32,
        target[2].floor() as i32,
    ];
    let kind = mob.kind(host).map(|k| k.id(host)).unwrap_or_default();
    if crate::entities::settlement::folk::is_npc(mob.id()) {
        c::placed::set_home(host, mob, home, Some(WALK_OFF_RANGE));
    } else if kind == "dndclasses:mountain_dwarf" {
        c::placed::set_home(host, mob, home, None);
    } else {
        c::placed::restrict(host, mob, home, WALK_OFF_RANGE);
    }
    if let Some(m) = host.mob(mob) {
        m.move_to(host, target, 1.0);
    }
}
