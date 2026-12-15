//! The adventurers looking for work at an inn (Java `HirelingRoster`): three a day, each a different role,
//! picked from a seed of the inn's position and the day. The innkeeper checks every 100 ticks: on a new day
//! yesterday's unhired candidates leave and today's arrive inside its inn; candidates that wandered out are put
//! back.
//!
//! The inn is the innkeeper's `dndclasses:inn` attachment `{min, max, name}`, written by world gen
//! (`world/layout/village/inn.rs`); an innkeeper without one (a spawn egg) uses the space round it.

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, EntityPart, EntityRef,
    GeneralEntityTickEvent, Holder, ServerHost, Tag,
};

use super::entity;
use super::model::{self, Race, Role};
use crate::core::nbt;
use crate::dungeon::state::BlockBox;

pub const INNKEEPER: &str = crate::tavern::INNKEEPER;
pub const CANDIDATES: usize = 3;
pub const CHECK_TICKS: i64 = 100;

const fn raw() -> AttachmentCodec<Compound> {
    AttachmentCodec {
        encode: |c| Ok(c.clone()),
        decode: |c| Ok::<_, AttachmentError>(c.clone()),
    }
}

/// The innkeeper's inn, from world gen.
pub static INN: AttachmentType<Compound> = AttachmentType {
    namespace: "dndclasses",
    name: "inn",
    default: Compound::new,
    codec: Some(raw()),
    copy_on_death: false,
    sync: false,
};

/// The day the innkeeper last called its candidates (Java persistent data `dndHirelingRosterDay`).
pub static ROSTER_DAY: AttachmentType<Compound> = AttachmentType {
    namespace: "dndclasses",
    name: "hireling_roster",
    default: Compound::new,
    codec: Some(raw()),
    copy_on_death: false,
    sync: false,
};

fn pos(c: &Compound, key: &str) -> Option<[i32; 3]> {
    match c.get(&key.into()) {
        Some(Tag::IntArray(v)) if v.len() == 3 => Some([v[0], v[1], v[2]]),
        _ => None,
    }
}

/// The inn's box: the attachment's, else 8 blocks round the innkeeper and 3 down, 8 up (Java `innBox`).
pub fn inn_box(host: &mut dyn ServerHost, innkeeper: EntityRef) -> Option<BlockBox> {
    let c = INN
        .get(host, Holder::Entity(innkeeper.id()))
        .unwrap_or_default();
    if let (Some(min), Some(max)) = (pos(&c, "min"), pos(&c, "max")) {
        return Some(BlockBox::new(min, max));
    }
    let home = innkeeper.block_position(host)?;
    Some(BlockBox::new(
        [home[0] - 8, home[1] - 3, home[2] - 8],
        [home[0] + 8, home[1] + 8, home[2] + 8],
    ))
}

pub fn inn_name(host: &mut dyn ServerHost, innkeeper: EntityRef) -> String {
    let c = INN
        .get(host, Holder::Entity(innkeeper.id()))
        .unwrap_or_default();
    nbt::string(&c, "name").unwrap_or_else(|| "the inn".into())
}

/// A small seeded generator (Java `Random.create(seed)` in spirit; the sequence differs).
pub struct Seeded(u64);

impl Seeded {
    pub fn new(seed: i64) -> Self {
        Seeded(seed as u64 ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn int(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            0
        } else {
            (self.next() % bound as u64) as i32
        }
    }
}

/// The seed of an inn's roster for a day: the inn's centre and the day.
pub fn seed(centre: [i32; 3], day: i64) -> i64 {
    crate::dungeon::ward::pos_as_long(centre)
        .wrapping_mul(31)
        .wrapping_add(day.wrapping_mul(1_000_003))
}

/// Today's candidates: three different roles, races by weight, names and skins.
pub fn pick(seed: i64) -> Vec<(Role, Race, i32, String)> {
    let mut random = Seeded::new(seed);
    let mut roles: Vec<Role> = Role::ALL.to_vec();
    let mut out = Vec::new();
    for _ in 0..CANDIDATES {
        if roles.is_empty() {
            break;
        }
        let role = roles.remove(random.int(roles.len() as i32) as usize);
        let race = Race::pick(random.int(Race::total_weight()));
        let variant = random.int(race.skins());
        let name = model::pick_name(race, |b| random.int(b));
        out.push((role, race, variant, name));
    }
    out
}

pub struct InnkeeperPart;

#[mod_api::horizon_part]
impl EntityPart for InnkeeperPart {
    fn general_entity_tick(
        &self,
        host: &mut dyn ServerHost,
        event: &mut GeneralEntityTickEvent<'_>,
    ) {
        tick(host, event.entity);
        // The innkeeper's trades (`settlement::merchant`): watching the customer, the morning restock.
        let age = event.entity.tick_count(host).unwrap_or(0) as i64;
        crate::entities::settlement::merchant::tick(host, event.entity, INNKEEPER, age);
    }
}

fn tick(host: &mut dyn ServerHost, innkeeper: EntityRef) {
    let time = crate::entities::common::game_time(host, innkeeper);
    if time.rem_euclid(CHECK_TICKS) != i64::from(innkeeper.id() % CHECK_TICKS as u32)
        || !crate::entities::common::is_alive(host, innkeeper)
    {
        return;
    }
    let day = crate::quest::host::day(host);
    let saved = ROSTER_DAY
        .get(host, Holder::Entity(innkeeper.id()))
        .unwrap_or_default();
    if crate::dungeon::state::long(&saved, "day", -1) != day {
        reroll(host, innkeeper, day);
        return;
    }
    let Some(level) = innkeeper.level(host) else {
        return;
    };
    let Some(b) = inn_box(host, innkeeper) else {
        return;
    };
    for e in candidates(host, innkeeper) {
        let at = e.block_position(host).unwrap_or_default();
        if !b.contains(at) {
            let spot = spot(
                host,
                innkeeper,
                level,
                &b,
                &mut Seeded::new(time ^ i64::from(e.id())),
            );
            let _ = e.teleport_to(host, crate::dungeon::access::centre(spot), None);
            if let Some(mob) = host.mob(e) {
                let _ = mob.stop(host);
            }
        }
    }
}

/// This innkeeper's unhired candidates that are loaded.
pub fn candidates(host: &mut dyn ServerHost, innkeeper: EntityRef) -> Vec<EntityRef> {
    let Some(uuid) = innkeeper.uuid(host) else {
        return Vec::new();
    };
    let level = innkeeper.level(host);
    entity::all()
        .into_iter()
        .filter(|(_, h, _)| h.for_hire && h.roster_inn == Some(uuid))
        .filter_map(|(id, _, _)| host.entity(id))
        .filter(|e| e.level(host) == level)
        .collect()
}

/// Sends the current candidates away and calls today's.
pub fn reroll(host: &mut dyn ServerHost, innkeeper: EntityRef, day: i64) -> Vec<EntityRef> {
    for old in candidates(host, innkeeper) {
        entity::forget(old.id());
        old.discard(host);
    }
    let (Some(level), Some(b), Some(uuid)) = (
        innkeeper.level(host),
        inn_box(host, innkeeper),
        innkeeper.uuid(host),
    ) else {
        return Vec::new();
    };
    let dim = crate::dungeon::dim_of(host, level);
    let seed = seed(b.center(), day);
    let mut random = Seeded::new(seed ^ 0x5EED);
    let mut spawned = Vec::new();
    let mut names = Vec::new();
    for (role, race, variant, name) in pick(seed) {
        let spot = spot(host, innkeeper, level, &b, &mut random);
        let mut tag = Compound::new();
        let yaw = random.int(360) as f32;
        tag.insert(
            "Rotation".into(),
            Tag::List(vec![
                Tag::Float(yaw.to_bits()),
                Tag::Float(0.0f32.to_bits()),
            ]),
        );
        let Some(id) = host.summon(&dim, entity::ID, crate::dungeon::access::centre(spot), tag)
        else {
            continue;
        };
        let Some(e) = host.entity(id) else { continue };
        entity::setup(host, e, role, race, variant, &name);
        entity::make_candidate(host, e, uuid, day, spot);
        entity::save_now(host, e);
        names.push(format!("{name} ({})", role.id()));
        spawned.push(e);
    }
    let mut c = Compound::new();
    c.insert("day".into(), Tag::Long(day));
    let _ = ROSTER_DAY.set(host, Holder::Entity(innkeeper.id()), c);
    log::info!(
        "[Hireling] {} roster for day {day}: [{}]",
        inn_name(host, innkeeper),
        names.join(", ")
    );
    spawned
}

/// A free spot to stand inside the inn, near the innkeeper's floor and not on top of it; the innkeeper's own
/// position if none is found.
fn spot(
    host: &mut dyn ServerHost,
    innkeeper: EntityRef,
    level: mod_api::LevelRef,
    b: &BlockBox,
    random: &mut Seeded,
) -> [i32; 3] {
    let base = innkeeper.block_position(host).unwrap_or_else(|| b.center());
    let size = [b.max[0] - b.min[0] + 1, b.max[2] - b.min[2] + 1];
    for _ in 0..120 {
        let x = b.min[0] + random.int(size[0]);
        let z = b.min[2] + random.int(size[1]);
        for dy in 0..=4 {
            for sign in [-1, 1] {
                let pos = [x, base[1] + dy * sign, z];
                let near = crate::dungeon::access::dist_sq(pos, base) < 4;
                if b.contains(pos) && !near && super::can_stand(host, level, pos) {
                    return pos;
                }
            }
        }
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_brings_three_different_roles() {
        let today = pick(seed([10, 64, -20], 5));
        assert_eq!(today.len(), 3);
        let mut roles: Vec<_> = today.iter().map(|c| c.0).collect();
        roles.sort_by_key(|r| r.ordinal());
        roles.dedup();
        assert_eq!(roles.len(), 3);
        assert_eq!(pick(seed([10, 64, -20], 5)), today);
        assert_ne!(pick(seed([10, 64, -20], 6)), today);
    }
}
