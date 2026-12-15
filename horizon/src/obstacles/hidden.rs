//! Hidden and locked obstacles, for Rangers and Rogues (Java `HiddenDoorType`, `LockedDoorType`, `HiddenSearch`).
//!
//! A Hidden Door looks exactly like the wall round it. Nobody can use it until it's found, and once someone has
//! found it, it's found for their whole party:
//! - Ranger, passive: within [`PASSIVE_RANGE`] blocks, passive Perception or Investigation against the tier DC
//!   ([`super::auras`]).
//! - Anyone, searching: sneak + right-click a wall with empty hands ([`search`]), or the Search key (V), through
//!   the d20 perception provider registered here.
//!
//! Who knows about it is the `Revealed` list (UUID strings) in the group's `Data`, synced to clients so the
//! crosshair hint stays quiet until you know.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use mod_api::{PlayerRef, ServerHost, SoundSource};

use crate::core::DndClass;
use crate::d20::checks::{self, Eligibility};
use crate::d20::dice::Outcome;
use crate::d20::label::Label;
use crate::d20::nbt;
use crate::d20::perception::{self, Perceivable};
use crate::d20::scores::Skill;
use crate::d20::{hud, traps};

use super::{
    At, Look, ObstacleType, Tier, by_id, fx, groups, index, interactions, is_sealed, register_type,
    translation_key, type_at,
};

pub const HIDDEN_DOOR_ID: &str = "dndclasses:hidden_door";
pub const HIDDEN_DEEPSLATE_DOOR_ID: &str = "dndclasses:hidden_deepslate_door";
pub const HIDDEN_BLACKSTONE_DOOR_ID: &str = "dndclasses:hidden_blackstone_door";
pub const LOCKED_DOOR_ID: &str = "dndclasses:locked_door";

/// How close a Ranger has to be to notice one passively.
pub const PASSIVE_RANGE: f64 = 6.0;
pub const REVEALED_KEY: &str = "Revealed";

/// How a door was found, for the log and the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Passive,
    Search,
    Party,
    Stonecunning,
}

pub struct HiddenDoor {
    pub id: &'static str,
    /// The block it passes for.
    pub lookalike: &'static str,
    pub sounds: &'static str,
}

pub static HIDDEN_DOORS: [HiddenDoor; 3] = [
    HiddenDoor {
        id: HIDDEN_DOOR_ID,
        lookalike: "minecraft:stone_bricks",
        sounds: "minecraft:stone",
    },
    HiddenDoor {
        id: HIDDEN_DEEPSLATE_DOOR_ID,
        lookalike: "minecraft:deepslate_bricks",
        sounds: "minecraft:deepslate_bricks",
    },
    HiddenDoor {
        id: HIDDEN_BLACKSTONE_DOOR_ID,
        lookalike: "minecraft:polished_blackstone_bricks",
        sounds: "minecraft:stone",
    },
];

struct DoorType(&'static HiddenDoor);

pub(crate) fn register_types() {
    for door in &HIDDEN_DOORS {
        register_type(Arc::new(DoorType(door)));
    }
    register_type(Arc::new(LockedDoor));
}

/// The Hidden Door kind of the block at `at`, if it is one.
pub fn door_at(host: &dyn mod_api::Host, at: At) -> Option<&'static HiddenDoor> {
    let id = at.level.block(host, at.pos)?.id(host);
    HIDDEN_DOORS.iter().find(|d| d.id == id)
}

/// Whether the door at `at` has been revealed to this player.
pub fn knows(host: &mut dyn ServerHost, at: At, player: u128) -> bool {
    let Some(f) = groups::fields(host, at) else {
        return false;
    };
    let id = uuid_string(player);
    nbt::strings(&f.data, REVEALED_KEY).contains(&id)
}

/// A UUID in Java's dashed form.
pub fn uuid_string(u: u128) -> String {
    let h = format!("{u:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

impl HiddenDoor {
    fn key(&self) -> String {
        let path = self.id.split_once(':').map_or(self.id, |(_, p)| p);
        format!("obstacle.dndclasses.{path}")
    }

    /// Still hidden from this player (not creative and not told).
    pub fn hidden_to(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) -> bool {
        !fx::creative(host, player) && !knows(host, at, player.uuid())
    }

    /// `finder` has found the door at `at`: it's revealed to them and every member of their party. The finder
    /// earns the tier's XP (once per reset). Nothing happens if they already knew.
    pub fn reveal(&self, host: &mut dyn ServerHost, at: At, finder: PlayerRef, how: How) {
        if !is_sealed(host, at) || knows(host, at, finder.uuid()) {
            return;
        }
        let mut told = vec![finder.uuid()];
        for m in crate::systems::party::members(host, finder.uuid()) {
            if !told.contains(&m) {
                told.push(m);
            }
        }
        let told_ids: Vec<String> = told.iter().map(|u| uuid_string(*u)).collect();
        for part in groups::group(host, at) {
            let p = At {
                level: at.level,
                pos: part,
            };
            groups::edit(host, p, |f| {
                let mut list = nbt::strings(&f.data, REVEALED_KEY);
                for id in &told_ids {
                    if !list.contains(id) {
                        list.push(id.clone());
                    }
                }
                nbt::put_strings(&mut f.data, REVEALED_KEY, &list);
            });
            // TODO(horizon-api): Java sent these particles to the finder alone.
            fx::block_burst(
                host,
                at.level,
                fx::centre(part),
                "minecraft:block",
                self.lookalike,
                8,
                [0.4; 3],
                0.05,
            );
        }
        let tier = groups::fields(host, at).map_or(Tier::Medium, |f| f.tier());
        let line = match how {
            How::Passive => ".noticed",
            How::Stonecunning => ".stonecunning",
            _ => ".found",
        };
        fx::bar(host, finder, Label::tr(format!("{}{line}", self.key())));
        at.sound(host, "minecraft:block.stone.hit", 1.0, 0.6);
        let me = fx::pos_of(host, finder.entity());
        fx::sound(
            host,
            at.level,
            me,
            "minecraft:block.note_block.chime",
            SoundSource::Players,
            0.6,
            1.4,
        );
        let finder_name = fx::name(host, finder);
        for id in &told {
            if *id != finder.uuid()
                && let Some(member) = host.player(*id)
                && member.entity().level(host) == Some(at.level)
            {
                fx::bar(
                    host,
                    member,
                    Label::tr_args(
                        format!("{}.party", self.key()),
                        vec![Label::literal(finder_name.clone())],
                    ),
                );
            }
        }
        let rewarded = !fx::creative(host, finder) && groups::claim_reward(host, at);
        let xp = if rewarded { tier.xp() } else { 0 };
        fx::log(format!(
            "[Obstacle] {finder_name} found the {} at {:?} ({how:?}, DC {}), revealed to {} player(s): +{xp} class XP",
            self.id,
            at.pos,
            tier.dc(),
            told.len()
        ));
        if rewarded {
            traps::add_xp(host, finder, xp);
            if let Some(t) = by_id(self.id) {
                interactions::notify_solved(host, finder, &*t, tier, at);
            }
        }
    }
}

impl ObstacleType for DoorType {
    fn id(&self) -> &str {
        self.0.id
    }

    fn family(&self) -> &str {
        HIDDEN_DOOR_ID
    }

    fn look(&self) -> Look {
        Look::solid(self.0.sounds)
    }

    /// No roll to open it: finding it is the check.
    fn skill(&self) -> Option<Skill> {
        None
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Ranger {
            Eligibility::Primary
        } else {
            Eligibility::Untrained
        }
    }

    fn own_who_text(&self) -> bool {
        true
    }

    fn breakable(&self) -> bool {
        false
    }

    fn disguised(&self) -> bool {
        true
    }

    fn protects_shell(&self) -> bool {
        false
    }

    fn hidden_from(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) -> bool {
        self.0.hidden_to(host, at, player)
    }

    /// Opening a found door earns nothing: the XP was for finding it.
    fn solve(&self, host: &mut dyn ServerHost, at: At, _solver: PlayerRef) -> bool {
        groups::open(host, at);
        false
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        fx::block_burst(
            host,
            at.level,
            at.centre(),
            "minecraft:block",
            self.0.lookalike,
            12,
            [0.4; 3],
            0.1,
        );
        if first {
            at.sound(host, "minecraft:block.piston.contract", 1.0, 0.5);
            at.sound(host, "minecraft:block.grindstone.use", 0.6, 0.5);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            at.sound(host, "minecraft:block.piston.extend", 1.0, 0.5);
        }
    }

    fn progress_keys(&self) -> Vec<&'static str> {
        vec![REVEALED_KEY]
    }
}

// ---------------------------------------------------------------- Locked Door

/// An iron door with a keyhole. Only a Rogue can pick it (Thieves' Tools, shown as Lockpicking). Anyone can tear
/// it down (hardness 50); one block brings the whole door down, with an alarm.
pub struct LockedDoor;

fn debris(host: &mut dyn ServerHost, at: At, pos: [i32; 3]) {
    fx::block_burst(
        host,
        at.level,
        fx::centre(pos),
        "minecraft:block",
        "minecraft:iron_block",
        12,
        [0.4; 3],
        0.1,
    );
}

impl ObstacleType for LockedDoor {
    fn id(&self) -> &str {
        LOCKED_DOOR_ID
    }

    fn look(&self) -> Look {
        Look::solid("minecraft:iron_block")
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::ThievesTools)
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Rogue {
            Eligibility::Primary
        } else {
            Eligibility::None
        }
    }

    fn roll_label(&self) -> Option<String> {
        Some(crate::d20::dice::LOCKPICKING.to_string())
    }

    fn breakable(&self) -> bool {
        true
    }

    fn alarms_on_fumble(&self) -> bool {
        false
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, _player: PlayerRef) {
        at.sound(host, "minecraft:block.chest.locked", 1.0, 0.8);
    }

    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, _player: PlayerRef) {
        at.sound(host, "minecraft:entity.item.break", 0.8, 1.4);
    }

    /// Tearing one block out brings the whole door down, loudly.
    fn on_broken_by_hand(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        let mut collapsed = 0;
        for part in groups::group(host, at) {
            if part != at.pos {
                debris(host, at, part);
                fx::set_air(host, at.level, part);
                collapsed += 1;
            }
        }
        debris(host, at, at.pos);
        at.sound(host, "minecraft:entity.zombie.break_wooden_door", 1.2, 0.6);
        fx::bar(
            host,
            player,
            Label::tr(format!("{}.smashed", translation_key(self))),
        );
        fx::log(format!(
            "[Obstacle] {} tore down the locked door at {:?} ({collapsed} more blocks)",
            fx::name(host, player),
            at.pos
        ));
        interactions::alarm(host, at, interactions::ALARM_RADIUS, Some(player));
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            at.sound(host, "minecraft:block.iron_door.open", 1.0, 1.0);
            at.sound(host, "minecraft:block.iron_trapdoor.open", 0.6, 1.6);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            at.sound(host, "minecraft:block.iron_door.close", 1.0, 1.0);
        }
    }
}

// ---------------------------------------------------------------- searching walls

pub const SEARCH_COOLDOWN_TICKS: i64 = 100;
pub const SEARCH_RADIUS: i32 = 3;
pub const SEARCH_LABEL: &str = "skill.dndclasses.search_wall";

/// Full blocks that do something on a plain right-click, so sneak + right-click isn't a search on them.
const USABLE: &[&str] = &[
    "minecraft:crafting_table",
    "minecraft:cartography_table",
    "minecraft:smithing_table",
    "minecraft:loom",
    "minecraft:note_block",
    "minecraft:respawn_anchor",
    "minecraft:redstone_ore",
    "minecraft:deepslate_redstone_ore",
    "minecraft:fletching_table",
    "minecraft:tnt",
];

/// Player to the game time they may search again.
static NEXT: Mutex<Option<HashMap<u128, i64>>> = Mutex::new(None);

pub fn forget(player: u128) {
    if let Ok(mut m) = NEXT.lock()
        && let Some(m) = m.as_mut()
    {
        m.remove(&player);
    }
}

/// Sneak + right-click on the side of a plain full block with both hands empty. True when it was a search.
pub fn search_on_use(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    at: At,
    face: [i32; 3],
    held: Option<&mod_api::ItemStack>,
) -> bool {
    if held.is_some()
        || player.entity().is_crouching(host) != Some(true)
        || player.is_spectator(host).unwrap_or(false)
        || fx::creative(host, player)
    {
        return false;
    }
    let off_empty = host
        .living(player.entity())
        .and_then(|l| l.hand_item(host, mod_api::Hand::Off))
        .is_none();
    // A wall: a side face, not the floor or the ceiling
    if !off_empty || face[1] != 0 || !is_wall(host, at, player) {
        return false;
    }
    search(host, at, player);
    true
}

/// A plain full block, or a hidden door this player doesn't know about (which looks like one).
fn is_wall(host: &mut dyn ServerHost, at: At, player: PlayerRef) -> bool {
    if let Some(t) = type_at(host, at) {
        return t.hidden_from(host, at, player);
    }
    let Some(block) = at.level.block(host, at.pos) else {
        return false;
    };
    let id = block.id(host);
    if USABLE.contains(&id.as_str()) || host.block_entity(at.level, at.pos).is_some() {
        return false;
    }
    // TODO(horizon-api): no `BlockState.isFullCube`; a block whose collision fills the cell counts.
    let (lo, hi) = fx::block_box(at.pos, 0.0);
    at.level
        .collision_boxes(host, [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]])
        .is_some_and(|b| {
            b.len() == 1
                && (0..3)
                    .all(|i| (b[0][i] - lo[i]).abs() < 1e-6 && (b[0][i + 3] - hi[i]).abs() < 1e-6)
        })
}

/// Rolls a search of the wall at `at`: every Hidden Door within [`SEARCH_RADIUS`] whose DC the total meets is
/// revealed (a natural 20 finds them all, a natural 1 nothing). The roll shows either way.
pub fn search(host: &mut dyn ServerHost, at: At, player: PlayerRef) {
    let now = fx::now(host, at.level);
    let next = NEXT
        .lock()
        .ok()
        .and_then(|m| m.as_ref().and_then(|m| m.get(&player.uuid()).copied()));
    if let Some(next) = next
        && now < next
    {
        fx::bar(
            host,
            player,
            Label::tr_args(
                "obstacle.dndclasses.search.wait",
                vec![Label::literal(((next - now + 19) / 20).to_string())],
            ),
        );
        return;
    }
    if let Ok(mut m) = NEXT.lock() {
        m.get_or_insert_with(HashMap::new)
            .insert(player.uuid(), now + SEARCH_COOLDOWN_TICKS);
    }
    let roll = checks::skill(host, player, Skill::Investigation, 0, &["search"])
        .label(Label::tr(SEARCH_LABEL))
        .roll(host);
    let mut found = 0;
    for near in index::within(host, at.level, at.pos, SEARCH_RADIUS) {
        let p = At {
            level: at.level,
            pos: near,
        };
        let Some(door) = door_at(host, p) else {
            continue;
        };
        if !is_sealed(host, p) || !door.hidden_to(host, p, player) {
            continue;
        }
        let tier = groups::fields(host, p).map_or(Tier::Medium, |f| f.tier());
        let spotted = roll.outcome == Outcome::Critical
            || roll.outcome != Outcome::Fumble && roll.total() >= tier.dc();
        fx::log(format!(
            "[Obstacle] {} searches the wall at {:?}: {} total {} vs DC {} -> {}",
            fx::name(host, player),
            at.pos,
            door.id,
            roll.total(),
            tier.dc(),
            if spotted { "found" } else { "missed" }
        ));
        if spotted {
            door.reveal(host, p, player, How::Search);
            found += 1;
        }
    }
    if found == 0 {
        fx::log(format!(
            "[Obstacle] {} searches the wall at {:?}: {} total {}, nothing found",
            fx::name(host, player),
            at.pos,
            roll.natural,
            roll.total()
        ));
    }
    at.sound(host, "minecraft:block.stone.hit", 0.6, 1.0);
    hud::show(
        host,
        player,
        &roll,
        Label::tr(if found > 0 {
            "obstacle.dndclasses.search.found"
        } else {
            "obstacle.dndclasses.search.nothing"
        }),
    );
}

// ---------------------------------------------------------------- the Search key (d20 perception)

/// A hidden door block, for a Search (V): Investigation at its tier's DC (Java `ObstacleBlockEntity` as
/// `Perceivable`).
struct DoorSpot {
    at: At,
    dc: i32,
    door: &'static HiddenDoor,
}

impl Perceivable for DoorSpot {
    fn perception_dc(&self) -> i32 {
        self.dc
    }

    fn perception_skill(&self) -> Skill {
        Skill::Investigation
    }

    fn perception_pos(&self, _host: &mut dyn ServerHost) -> Option<[f64; 3]> {
        Some(self.at.centre())
    }

    fn hidden_from(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        player.entity().level(host) == Some(self.at.level)
            && is_sealed(host, self.at)
            && self.door.hidden_to(host, self.at, player)
    }

    fn perceive(&self, host: &mut dyn ServerHost, player: PlayerRef, searched: bool) {
        self.door.reveal(
            host,
            self.at,
            player,
            if searched { How::Search } else { How::Passive },
        );
    }

    fn describe(&self) -> String {
        format!("{} at {:?}", self.door.id, self.at.pos)
    }
}

fn perceivables(
    host: &mut dyn ServerHost,
    centre: [f64; 3],
    range: f64,
) -> Vec<Arc<dyn Perceivable>> {
    let mut out: Vec<Arc<dyn Perceivable>> = Vec::new();
    for level in host.levels().list_levels() {
        for pos in index::within(host, level, fx::block_of(centre), range.ceil() as i32) {
            let at = At { level, pos };
            if let Some(door) = door_at(host, at)
                && is_sealed(host, at)
            {
                let dc = groups::fields(host, at)
                    .map_or(Tier::Medium, |f| f.tier())
                    .dc();
                out.push(Arc::new(DoorSpot { at, dc, door }));
            }
        }
    }
    out
}

pub(crate) fn register() {
    perception::register_provider(perceivables);
}

pub(crate) fn tick(_host: &mut dyn ServerHost) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_strings_match_java() {
        assert_eq!(
            uuid_string(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef),
            "01234567-89ab-cdef-0123-456789abcdef"
        );
    }
}
