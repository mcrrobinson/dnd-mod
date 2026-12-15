//! Nature and song obstacles, for Druids and Bards (Java `NatureSongObstacles`, `ThornwallType`,
//! `SingingDoorType`, `GuardianBeastType`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use mod_api::{
    EntityRef, EquipmentSlot, ItemStack, LevelRef, LivingRef, MobRef, PlayerRef, ServerHost,
    SoundSource,
};

use crate::core::DndClass;
use crate::d20::checks::Eligibility;
use crate::d20::dice::{Outcome, Roll, RollBuilder};
use crate::d20::label::Label;
use crate::d20::scores::Skill;
use crate::d20::{nbt, sheet};
use crate::items::instruments;
use crate::world::layout::random::JavaRandom;

use super::auras::Nearby;
use super::{
    At, FUMBLE_DAMAGE, Look, ObstacleState, ObstacleType, STING_DAMAGE, fx, groups, interactions,
    is_mine, is_sealed, is_sealed_mine, register_type, state_at, translation_key,
};

pub const GUARDIAN_BEAST_ID: &str = "dndclasses:guardian_beast";
pub const THORNWALL_ID: &str = "dndclasses:thornwall";
pub const SINGING_DOOR_ID: &str = "dndclasses:singing_door";

pub(crate) fn register_types() {
    register_type(Arc::new(GuardianBeast));
    register_type(Arc::new(Thornwall));
    register_type(Arc::new(SingingDoor));
}

fn bar_key(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    t: &dyn ObstacleType,
    suffix: &str,
    args: Vec<Label>,
) {
    fx::bar(
        host,
        player,
        Label::tr_args(format!("{}{suffix}", translation_key(t)), args),
    );
}

fn is_instrument(host: &dyn mod_api::Host, stack: Option<&ItemStack>) -> bool {
    stack.is_some_and(|s| instruments::SHARED_COOLDOWN.contains(&s.item().id(host).as_str()))
}

fn main_hand(host: &dyn mod_api::Host, player: PlayerRef) -> Option<ItemStack> {
    host.living(player.entity())
        .and_then(|l| l.hand_item(host, mod_api::Hand::Main))
}

// ---------------------------------------------------------------- Thornwall

/// A wall of thorned vines. A Druid parts it (Nature) for [`PART_TICKS`]. Anyone else can burn it (flint and
/// steel, a fire charge, or fire lit beside it) or cut it (shears or an axe, [`CUT_TICKS`] a block).
pub struct Thornwall;

pub const PART_TICKS: i32 = 60 * 20;
pub const THORN_BURN_SECONDS: i32 = 20;
pub const CUT_TICKS: f32 = 40.0;
pub const CUT_DAMAGE: f32 = 1.0;
pub const THORN_FUMBLE_SLOWNESS_TICKS: i32 = 60;
pub const SPREAD_CHANCE: f32 = 0.3;
pub const BURNING_ENTITY_SECONDS: i32 = 4;
pub const BURN_KEY: &str = "BurnLeft";

fn leaves(host: &mut dyn ServerHost, at: At, count: i32) {
    fx::block_burst(
        host,
        at.level,
        at.centre(),
        "minecraft:block",
        "minecraft:azalea_leaves",
        count,
        [0.3; 3],
        0.05,
    );
}

/// Whether the stack cuts thorns: shears or an axe.
pub fn cuts(host: &dyn mod_api::Host, held: Option<&ItemStack>) -> bool {
    held.is_some_and(|s| {
        s.item().id(host) == "minecraft:shears"
            || crate::d20::item_in_tag(host, s, "minecraft:axes")
    })
}

impl Thornwall {
    /// Sets the wall burning, if it's sealed and not burning already. Returns whether it caught.
    pub fn ignite(&self, host: &mut dyn ServerHost, at: At, by: Option<PlayerRef>) -> bool {
        if !is_sealed(host, at) || groups::data_int(host, at, BURN_KEY) > 0 {
            return false;
        }
        groups::set_data_int(host, at, BURN_KEY, THORN_BURN_SECONDS);
        fx::schedule_tick(host, at, 20);
        at.sound(host, "minecraft:item.firecharge.use", 1.0, 0.8);
        let who = match by {
            Some(p) => {
                bar_key(
                    host,
                    p,
                    self,
                    ".ignited",
                    vec![Label::literal(THORN_BURN_SECONDS.to_string())],
                );
                format!(" ({})", fx::name(host, p))
            }
            None => String::new(),
        };
        fx::log(format!(
            "[Obstacle] thornwall at {:?} caught fire{who}",
            at.pos
        ));
        true
    }
}

impl ObstacleType for Thornwall {
    fn id(&self) -> &str {
        THORNWALL_ID
    }

    fn look(&self) -> Look {
        Look::solid("minecraft:azalea_leaves")
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::Nature)
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Druid {
            Eligibility::Primary
        } else {
            Eligibility::None
        }
    }

    /// Cut by hand (shears or an axe), see [`Thornwall::break_speed`].
    fn breakable(&self) -> bool {
        true
    }

    /// Shears or an axe cut a block in [`CUT_TICKS`] ticks (break progress = speed / hardness / 30 a tick).
    fn break_speed(
        &self,
        host: &dyn mod_api::Host,
        held: Option<&ItemStack>,
        _vanilla: f32,
    ) -> f32 {
        if cuts(host, held) {
            self.hardness() * 30.0 / CUT_TICKS
        } else {
            0.0
        }
    }

    fn solve(&self, host: &mut dyn ServerHost, at: At, _solver: PlayerRef) -> bool {
        groups::open_for(host, at, PART_TICKS) > 0
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        fx::hurt(
            host,
            player.entity(),
            "minecraft:sweet_berry_bush",
            STING_DAMAGE,
        );
        at.sound(
            host,
            "minecraft:block.sweet_berry_bush.pick_berries",
            1.0,
            0.6,
        );
    }

    /// A natural 1: the vines lash and snag you. No alarm: it's only a hedge.
    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        fx::hurt(
            host,
            player.entity(),
            "minecraft:sweet_berry_bush",
            FUMBLE_DAMAGE,
        );
        fx::effect(
            host,
            player.entity(),
            "minecraft:slowness",
            THORN_FUMBLE_SLOWNESS_TICKS,
            1,
        );
        at.sound(
            host,
            "minecraft:block.sweet_berry_bush.pick_berries",
            1.0,
            0.4,
        );
    }

    fn alarms_on_fumble(&self) -> bool {
        false
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        leaves(host, at, 8);
        if first {
            at.sound(host, "minecraft:block.azalea_leaves.break", 1.2, 0.7);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        leaves(host, at, 6);
        if first {
            at.sound(host, "minecraft:block.azalea_leaves.place", 1.2, 0.6);
        }
    }

    fn progress_keys(&self) -> Vec<&'static str> {
        vec![BURN_KEY]
    }

    fn neighbor_changed(&self, host: &mut dyn ServerHost, at: At, changed: &str) {
        if matches!(
            changed,
            "minecraft:fire" | "minecraft:soul_fire" | "minecraft:lava"
        ) {
            self.ignite(host, at, None);
        }
    }

    /// Once a second while it burns: flames, fire round it, burning whoever's in it; then it's gone.
    fn scheduled_tick(&self, host: &mut dyn ServerHost, at: At) {
        let left = groups::data_int(host, at, BURN_KEY);
        if left <= 0 {
            return;
        }
        let group = groups::group(host, at);
        if state_at(host, at) != Some(ObstacleState::Sealed) {
            // This block was cut or the wall parted: burn on from a block still standing, or stop
            if let Some(standing) = group.iter().find(|p| {
                is_sealed(
                    host,
                    At {
                        level: at.level,
                        pos: **p,
                    },
                )
            }) {
                fx::schedule_tick(
                    host,
                    At {
                        level: at.level,
                        pos: *standing,
                    },
                    1,
                );
                return;
            }
            groups::set_data_int(host, at, BURN_KEY, 0);
            return;
        }
        let mut lo = [f64::MAX; 3];
        let mut hi = [f64::MIN; 3];
        for &block in &group {
            let c = fx::centre(block);
            fx::burst(host, at.level, c, "minecraft:flame", 6, [0.4; 3], 0.01);
            fx::burst(
                host,
                at.level,
                [c[0], c[1] + 0.3, c[2]],
                "minecraft:large_smoke",
                1,
                [0.3, 0.2, 0.3],
                0.01,
            );
            for d in fx::DIRECTIONS {
                let side = fx::offset(block, d);
                if fx::rand_float(host, at.level) < SPREAD_CHANCE / 6.0
                    && at.level.block(host, side).is_some_and(|b| {
                        matches!(b.id(host).as_str(), "minecraft:air" | "minecraft:cave_air")
                    })
                    && let Some(fire) = fx::block_state(host, "minecraft:fire")
                {
                    // TODO(horizon-api): no `AbstractFireBlock.getState` / `canPlaceAt`; plain fire, placed only
                    // where it has a block under it.
                    let below = [side[0], side[1] - 1, side[2]];
                    if at
                        .level
                        .block_face_sturdy(
                            host,
                            below,
                            mod_api::BlockFace::Up,
                            mod_api::SupportType::Full,
                        )
                        .unwrap_or(false)
                    {
                        let _ = at
                            .level
                            .set_block(host, side, fire, crate::blocks::notify_all());
                    }
                }
            }
            let (blo, bhi) = fx::block_box(block, 0.5);
            for i in 0..3 {
                lo[i] = lo[i].min(blo[i]);
                hi[i] = hi[i].max(bhi[i]);
            }
        }
        if !group.is_empty() {
            for e in at.level.entities_in(host, lo, hi).unwrap_or_default() {
                if host.living(e).is_some() && crate::d20::Creature::of(host, e).alive(host) {
                    e.set_remaining_fire_ticks(host, BURNING_ENTITY_SECONDS * 20);
                }
            }
        }
        if left % 5 == 0 {
            at.sound(host, "minecraft:block.fire.ambient", 1.5, 0.8);
        }
        let left = left - 1;
        if left > 0 {
            groups::set_data_int(host, at, BURN_KEY, left);
            fx::schedule_tick(host, at, 20);
            return;
        }
        // Burnt away: open for good (the fallback: no class XP) until the obstacle is reset
        groups::set_data_int(host, at, BURN_KEY, 0);
        groups::set_reseal_ticks(host, at, 0);
        groups::open(host, at);
        at.sound(host, "minecraft:block.fire.extinguish", 1.0, 0.8);
        fx::log(format!("[Obstacle] thornwall at {:?} burnt away", at.pos));
    }

    /// Cuts one sealed block open: it stays cut (no regrow timer of its own).
    fn break_override(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) -> bool {
        super::set_block_state(host, at, ObstacleState::Open);
        groups::edit(host, at, |f| f.reseal_ticks = 0);
        fx::hurt(
            host,
            player.entity(),
            "minecraft:sweet_berry_bush",
            CUT_DAMAGE,
        );
        if let Some(l) = host.living(player.entity()) {
            let _ = l.hurt_and_break(host, EquipmentSlot::MainHand, 1);
        }
        leaves(host, at, 12);
        at.sound(host, "minecraft:entity.sheep.shear", 1.0, 0.8);
        let health = host
            .living(player.entity())
            .and_then(|l| l.health(host))
            .unwrap_or(0.0);
        fx::log(format!(
            "[Obstacle] {} cut thornwall at {:?}: health {health}",
            fx::name(host, player),
            at.pos
        ));
        true
    }

    /// Flint and steel or a fire charge on the wall sets it burning.
    fn use_item(
        &self,
        host: &mut dyn ServerHost,
        at: At,
        player: PlayerRef,
        held: &ItemStack,
    ) -> bool {
        let id = held.item().id(host);
        if id != "minecraft:flint_and_steel" && id != "minecraft:fire_charge" {
            return false;
        }
        if self.ignite(host, at, Some(player)) && !fx::creative(host, player) {
            if id == "minecraft:fire_charge" {
                fx::take(host, player, |h, s| {
                    s.item().id(h) == "minecraft:fire_charge"
                });
            } else if let Some(l) = host.living(player.entity()) {
                let _ = l.hurt_and_break(host, EquipmentSlot::MainHand, 1);
            }
        }
        true
    }
}

// ---------------------------------------------------------------- Singing Door

/// A stone face door with note blocks (its keys) within [`KEY_RANGE`] blocks. A Bard holding an instrument rolls
/// Performance; anyone with an empty hand hears a phrase of [`TUNE_LENGTH`] notes and can play it back.
pub struct SingingDoor;

pub const KEY_RANGE: i32 = 4;
pub const MAX_KEYS: usize = 8;
pub const TUNE_LENGTH: usize = 4;
pub const NOTE_GAP_TICKS: i64 = 12;
pub const NOTE_TIMEOUT_TICKS: i64 = 200;
pub const BOUND_BONUS: i32 = 2;
pub const TUNE_KEY: &str = "Tune";

#[derive(Default)]
struct Song {
    /// Notes the doors are singing: (level, key, game time).
    playing: Vec<(LevelRef, [i32; 3], i64)>,
    /// Door (its first block) to (index into its phrase, game time of the last note).
    progress: HashMap<(LevelRef, [i32; 3]), (usize, i64)>,
}

static SONG: Mutex<Option<Song>> = Mutex::new(None);

fn song<R>(f: impl FnOnce(&mut Song) -> R) -> R {
    let mut g = SONG.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Song::default))
}

/// Key order: x, then z, then y.
fn order(p: &[i32; 3]) -> (i32, i32, i32) {
    (p[0], p[2], p[1])
}

/// The door's first block (lowest x, z, y): where its tune lives.
pub fn first(group: &[[i32; 3]]) -> Option<[i32; 3]> {
    group.iter().copied().min_by_key(order)
}

/// Java `BlockPos.asLong`.
pub fn pos_as_long(p: [i32; 3]) -> i64 {
    ((i64::from(p[0]) & 0x3FF_FFFF) << 38)
        | ((i64::from(p[2]) & 0x3FF_FFFF) << 12)
        | (i64::from(p[1]) & 0xFFF)
}

/// The phrase for a door with `key_count` keys, from its group seed and first block (Java `Random.create`).
pub fn make_tune(group_seed: i64, first: [i32; 3], key_count: i32) -> Vec<i32> {
    let mut random = JavaRandom::new(group_seed ^ pos_as_long(first));
    let mut tune: Vec<i32> = (0..TUNE_LENGTH)
        .map(|_| random.next_int_bound(key_count))
        .collect();
    if tune.iter().all(|i| *i == tune[0]) {
        tune[TUNE_LENGTH - 1] = (tune[0] + 1) % key_count;
    }
    tune
}

/// The note blocks within [`KEY_RANGE`] of the door, in key order (at most [`MAX_KEYS`]).
pub fn keys(host: &dyn mod_api::Host, level: LevelRef, group: &[[i32; 3]]) -> Vec<[i32; 3]> {
    if group.is_empty() {
        return Vec::new();
    }
    let mut lo = [i32::MAX; 3];
    let mut hi = [i32::MIN; 3];
    for p in group {
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    let mut keys = Vec::new();
    for x in lo[0] - KEY_RANGE..=hi[0] + KEY_RANGE {
        for y in lo[1] - KEY_RANGE..=hi[1] + KEY_RANGE {
            for z in lo[2] - KEY_RANGE..=hi[2] + KEY_RANGE {
                if level
                    .block(host, [x, y, z])
                    .is_some_and(|b| b.id(host) == "minecraft:note_block")
                {
                    keys.push([x, y, z]);
                }
            }
        }
    }
    keys.sort_by_key(order);
    keys.truncate(MAX_KEYS);
    keys
}

impl SingingDoor {
    /// The door's phrase as key indexes, made (and saved on every block) the first time it's asked for.
    fn tune(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        group: &[[i32; 3]],
        key_count: usize,
    ) -> Vec<i32> {
        let Some(first) = first(group) else {
            return Vec::new();
        };
        let Some(f) = groups::fields(host, At { level, pos: first }) else {
            return Vec::new();
        };
        let saved = nbt::ints(&f.data, TUNE_KEY);
        if !saved.is_empty() && saved.iter().all(|i| *i >= 0 && (*i as usize) < key_count) {
            return saved;
        }
        let tune = make_tune(f.group_seed, first, key_count as i32);
        for p in group {
            groups::edit(host, At { level, pos: *p }, |f| {
                nbt::put_ints(&mut f.data, TUNE_KEY, &tune)
            });
        }
        tune
    }

    /// The door sings its phrase on its keys.
    fn sing(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        let group = groups::group(host, at);
        let keys = keys(host, at.level, &group);
        if keys.len() < 2 {
            bar_key(host, player, self, ".no_keys", Vec::new());
            return;
        }
        let tune = self.tune(host, at.level, &group, keys.len());
        let now = fx::now(host, at.level);
        if song(|s| {
            s.playing
                .iter()
                .any(|(l, k, _)| *l == at.level && keys.contains(k))
        }) {
            return; // already singing
        }
        let door = first(&group).unwrap_or(at.pos);
        song(|s| s.progress.remove(&(at.level, door)));
        at.sound(host, "minecraft:block.note_block.harp", 0.6, 0.5);
        let c = at.centre();
        fx::burst(
            host,
            at.level,
            [c[0], c[1] + 0.7, c[2]],
            "minecraft:note",
            4,
            [0.4, 0.2, 0.4],
            1.0,
        );
        song(|s| {
            for (i, index) in tune.iter().enumerate() {
                s.playing.push((
                    at.level,
                    keys[*index as usize],
                    now + (i as i64 + 1) * NOTE_GAP_TICKS,
                ));
            }
        });
        bar_key(
            host,
            player,
            self,
            ".sings",
            vec![Label::literal(tune.len().to_string())],
        );
        let phrase: Vec<String> = tune
            .iter()
            .map(|i| format!("{:?}", keys[*i as usize]))
            .collect();
        fx::log(format!(
            "[Obstacle] singing door at {door:?} sings {} notes: {}",
            tune.len(),
            phrase.join(" ")
        ));
    }

    /// The sealed singing door a key belongs to (its group), or None.
    fn door_of(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        key: [i32; 3],
    ) -> Option<Vec<[i32; 3]>> {
        let r = KEY_RANGE;
        for dx in -r..=r {
            for dy in -r..=r {
                for dz in -r..=r {
                    let at = At {
                        level,
                        pos: [key[0] + dx, key[1] + dy, key[2] + dz],
                    };
                    if is_sealed_mine(host, self, at) {
                        let group = groups::group(host, at);
                        if keys(host, level, &group).contains(&key) {
                            return Some(group);
                        }
                    }
                }
            }
        }
        None
    }

    /// A player played a key of a sealed door.
    fn pressed(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        group: &[[i32; 3]],
        key: [i32; 3],
        player: PlayerRef,
    ) {
        let keys = keys(host, level, group);
        let Some(pressed) = keys.iter().position(|k| *k == key) else {
            return;
        };
        let tune = self.tune(host, level, group, keys.len());
        let Some(door) = first(group) else { return };
        let now = fx::now(host, level);
        let was = song(|s| s.progress.get(&(level, door)).copied());
        let mut index = match was {
            Some((i, last)) if now - last <= NOTE_TIMEOUT_TICKS => i,
            _ => 0,
        };
        if tune.get(index).is_some_and(|t| *t as usize == pressed) {
            index += 1;
        } else {
            index = usize::from(tune.first().is_some_and(|t| *t as usize == pressed));
            fx::sound(
                host,
                level,
                fx::centre(door),
                "minecraft:block.note_block.didgeridoo",
                SoundSource::Blocks,
                0.8,
                0.5,
            );
            bar_key(host, player, self, ".off_key", Vec::new());
        }
        fx::log(format!(
            "[Obstacle] {} played key {pressed} of the singing door at {door:?}: {index}/{}",
            fx::name(host, player),
            tune.len()
        ));
        if index >= tune.len() {
            song(|s| s.progress.remove(&(level, door)));
            // The puzzle is the fallback: no class XP
            groups::open(host, At { level, pos: door });
            bar_key(host, player, self, ".echoed", Vec::new());
            return;
        }
        song(|s| s.progress.insert((level, door), (index, now)));
    }
}

/// Plays a key as a note block would, without its pitch changing.
fn play_key(host: &mut dyn ServerHost, level: LevelRef, key: [i32; 3]) {
    if let Some(block) = host.block_key("minecraft:note_block") {
        level.block_event(host, key, block, 0, 0);
    }
    let note = level
        .block_property(host, key, "note")
        .and_then(|n| n.parse::<f64>().ok())
        .unwrap_or(0.0);
    fx::burst(
        host,
        level,
        [
            f64::from(key[0]) + 0.5,
            f64::from(key[1]) + 1.2,
            f64::from(key[2]) + 0.5,
        ],
        "minecraft:note",
        1,
        [0.0; 3],
        note / 24.0,
    );
}

/// A right or left click on a note block: a key of a sealed Singing Door plays its note (no pitch change). True
/// cancels the vanilla click.
pub fn key_used(host: &mut dyn ServerHost, player: PlayerRef, at: At) -> bool {
    if player.is_spectator(host).unwrap_or(false)
        || !at
            .level
            .block(host, at.pos)
            .is_some_and(|b| b.id(host) == "minecraft:note_block")
    {
        return false;
    }
    if fx::creative(host, player) && player.entity().is_crouching(host) == Some(true) {
        return false; // creative + sneak: edit the keys as usual
    }
    let Some(group) = SingingDoor.door_of(host, at.level, at.pos) else {
        return false;
    };
    play_key(host, at.level, at.pos);
    SingingDoor.pressed(host, at.level, &group, at.pos, player);
    true
}

impl ObstacleType for SingingDoor {
    fn id(&self) -> &str {
        SINGING_DOOR_ID
    }

    fn look(&self) -> Look {
        Look::glow("minecraft:stone", 3)
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::Performance)
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        if class == DndClass::Bard {
            Eligibility::Primary
        } else {
            Eligibility::None
        }
    }

    fn breakable(&self) -> bool {
        false
    }

    fn accepts(&self, host: &mut dyn ServerHost, held: Option<&ItemStack>) -> bool {
        held.is_none() || is_instrument(host, held)
    }

    /// An empty hand hears the tune (Bards too); only an instrument rolls.
    fn intercept(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) -> bool {
        if main_hand(host, player).is_some() {
            return false;
        }
        self.sing(host, at, player);
        true
    }

    fn roll_extras(
        &self,
        host: &mut dyn ServerHost,
        builder: RollBuilder,
        player: PlayerRef,
    ) -> RollBuilder {
        match main_hand(host, player) {
            Some(held)
                if held.item().id(host) == instruments::DOSS_LUTE
                    && crate::magic::attunement::is_active(host, player.uuid(), &held) =>
            {
                builder.bonus("obstacle.dndclasses.bound_instrument", BOUND_BONUS)
            }
            _ => builder,
        }
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, _player: PlayerRef) {
        at.sound(host, "minecraft:block.note_block.didgeridoo", 1.0, 0.5);
    }

    /// A natural 1: the face shrieks (and raises the alarm).
    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, _player: PlayerRef) {
        at.sound(host, "minecraft:entity.ghast.scream", 2.0, 0.7);
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        let c = at.centre();
        fx::burst(
            host,
            at.level,
            [c[0], c[1] + 0.3, c[2]],
            "minecraft:note",
            3,
            [0.4, 0.3, 0.4],
            1.0,
        );
        if first {
            at.sound(host, "minecraft:block.note_block.chime", 1.5, 1.0);
            at.sound(host, "minecraft:block.note_block.bell", 1.5, 1.26);
            at.sound(host, "minecraft:block.piston.contract", 0.8, 0.6);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            at.sound(host, "minecraft:block.piston.extend", 0.8, 0.6);
        }
    }

    fn server_tick(&self, host: &mut dyn ServerHost) {
        let notes = song(|s| std::mem::take(&mut s.playing));
        if notes.is_empty() {
            return;
        }
        let mut keep = Vec::new();
        for (level, key, at) in notes {
            if fx::now(host, level) < at {
                keep.push((level, key, at));
                continue;
            }
            if level
                .block(host, key)
                .is_some_and(|b| b.id(host) == "minecraft:note_block")
            {
                play_key(host, level, key);
            }
        }
        song(|s| s.playing.extend(keep));
    }
}

// ---------------------------------------------------------------- Guardian Beast

/// A chained or denning beast guarding a bridge or a den. The block is the tether post; beasts within
/// [`BIND_RADIUS`] (any mob in `#dndclasses:guardian_beasts`) are bound to it by a command tag. A Druid (Animal
/// Handling) or Bard (Performance) calms them for [`CALM_TICKS`]; killing them all opens it for good.
pub struct GuardianBeast;

pub const BEASTS_TAG: &str = "dndclasses:guardian_beasts";
pub const TAG_PREFIX: &str = "dnd_guardian.";
pub const BEASTS_KEY: &str = "Beasts";
pub const SLAIN_KEY: &str = "Slain";
pub const BIND_RADIUS: f64 = 8.0;
pub const LEASH: f64 = 6.0;
pub const WARN_RADIUS: f64 = 7.0;
pub const GUARD_RADIUS: f64 = 3.0;
pub const CALM_TICKS: i32 = 10 * 60 * 20;
pub const ASIDE: f64 = 5.0;
pub const INSTRUMENT_BONUS: i32 = 2;
pub const COMPANION_TICKS: i32 = 24000;
pub const TICK_RANGE: i32 = 48;
pub const TICK_INTERVAL: i64 = 20;
pub const GROWL_INTERVAL: i64 = 60;

/// Bards whose roll on a post was a natural 20, until the post opens.
static CRITICAL_BARDS: Mutex<Option<HashMap<u128, At>>> = Mutex::new(None);

pub fn tag_for(post: [i32; 3]) -> String {
    format!("{TAG_PREFIX}{}_{}_{}", post[0], post[1], post[2])
}

/// The post a tag names.
pub fn parse_tag(tag: &str) -> Option<[i32; 3]> {
    let mut it = tag
        .strip_prefix(TAG_PREFIX)?
        .split('_')
        .map(str::parse::<i32>);
    let pos = [it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?];
    Some(pos)
}

fn guardian_tag(host: &dyn mod_api::Host, entity: EntityRef) -> Option<String> {
    entity
        .tags(host)?
        .into_iter()
        .find(|t| t.starts_with(TAG_PREFIX))
}

/// The post a beast guards, or None.
pub fn post_of(host: &dyn mod_api::Host, entity: EntityRef) -> Option<[i32; 3]> {
    guardian_tag(host, entity).as_deref().and_then(parse_tag)
}

fn growl(host: &mut dyn ServerHost, level: LevelRef, beast: EntityRef) {
    let owlbear = beast
        .kind(host)
        .is_some_and(|k| k.id(host) == crate::entities::beasts::owlbear::ID);
    let p = fx::pos_of(host, beast);
    fx::sound(
        host,
        level,
        p,
        if owlbear {
            "minecraft:entity.polar_bear.warning"
        } else {
            "minecraft:entity.wolf.growl"
        },
        SoundSource::Hostile,
        1.0,
        0.9,
    );
    fx::burst(
        host,
        level,
        [p[0], p[1] + 1.0, p[2]],
        "minecraft:angry_villager",
        1,
        [0.2; 3],
        0.0,
    );
}

fn attack(host: &mut dyn ServerHost, beast: MobRef, player: PlayerRef) {
    // TODO(horizon-api): no `Angerable.setAngryAt` / `chooseRandomAngerTime`; the target alone is set.
    if let Some(l) = host.living(player.entity()) {
        beast.set_target(host, Some(l));
    }
}

fn step_aside(host: &mut dyn ServerHost, beast: MobRef, post: [i32; 3]) {
    let c = [
        f64::from(post[0]) + 0.5,
        f64::from(post[1]),
        f64::from(post[2]) + 0.5,
    ];
    let p = fx::pos_of(host, beast.entity());
    let mut away = [p[0] - c[0], p[2] - c[2]];
    let len = (away[0] * away[0] + away[1] * away[1]).sqrt();
    if len < 0.1 {
        away = [1.0, 0.0];
    } else {
        away = [away[0] / len, away[1] / len];
    }
    beast.move_to(
        host,
        [c[0] + away[0] * ASIDE, p[1], c[2] + away[1] * ASIDE],
        1.0,
    );
}

fn calm(host: &mut dyn ServerHost, beast: MobRef, post: [i32; 3]) {
    beast.set_target(host, None);
    // TODO(horizon-api): no `Angerable.stopAnger`.
    step_aside(host, beast, post);
}

impl GuardianBeast {
    /// The living beasts bound to the post's group, binding nearby ones first if it has none yet.
    pub fn beasts(&self, host: &mut dyn ServerHost, at: At) -> Vec<MobRef> {
        let Some(f) = groups::fields(host, at) else {
            return Vec::new();
        };
        let list = if nbt::compound(&f.data, BEASTS_KEY).is_some()
            || f.data.contains_key(&BEASTS_KEY.into())
        {
            beast_uuids(&f.data)
        } else {
            self.bind(host, at);
            groups::fields(host, at)
                .map(|f| beast_uuids(&f.data))
                .unwrap_or_default()
        };
        let mut out = Vec::new();
        for u in list {
            let Some(e) = host.entity_by_uuid(mod_api::EntityUuid(u)) else {
                continue;
            };
            if crate::d20::Creature::of(host, e).alive(host)
                && post_of(host, e).is_some()
                && let Some(m) = host.mob(e)
            {
                out.push(m);
            }
        }
        out
    }

    /// Binds the guardian beasts round the post's group to it. Returns how many.
    pub fn bind(&self, host: &mut dyn ServerHost, at: At) -> usize {
        let group = groups::group(host, at);
        let Some(&post) = group.first() else { return 0 };
        let own: Vec<String> = group.iter().map(|p| tag_for(*p)).collect();
        let tag = tag_for(post);
        let c = fx::centre(post);
        let r = BIND_RADIUS;
        let mut uuids = Vec::new();
        let candidates = at
            .level
            .entities_in(
                host,
                [c[0] - r - 0.5, c[1] - r - 0.5, c[2] - r - 0.5],
                [c[0] + r + 0.5, c[1] + r + 0.5, c[2] + r + 0.5],
            )
            .unwrap_or_default();
        for e in candidates {
            if host.mob(e).is_none() || !crate::d20::Creature::of(host, e).alive(host) {
                continue;
            }
            let Some(kind) = e.kind(host).map(|k| k.id(host)) else {
                continue;
            };
            if !host.entity_type_in_tag(&kind, BEASTS_TAG)
                || crate::classes::bard::companion_owner(host, e).is_some()
            {
                continue;
            }
            if host
                .living(e)
                .and_then(|l| l.is_tamed(host))
                .unwrap_or(false)
            {
                continue;
            }
            let old = guardian_tag(host, e);
            if let Some(old) = &old {
                if !own.contains(old) {
                    continue; // another post's beast
                }
                e.remove_tag(host, old);
            }
            e.add_tag(host, &tag);
            if let Some(m) = host.mob(e) {
                m.set_persistence_required(host);
            }
            if let Some(u) = e.uuid(host) {
                uuids.push(u);
            }
        }
        if uuids.is_empty() {
            return 0;
        }
        for p in &group {
            groups::edit(
                host,
                At {
                    level: at.level,
                    pos: *p,
                },
                |f| {
                    put_beast_uuids(&mut f.data, &uuids);
                    f.data.remove(&SLAIN_KEY.into());
                },
            );
        }
        fx::log(format!(
            "[Obstacle] guardian post at {post:?} bound {} beasts",
            uuids.len()
        ));
        uuids.len()
    }

    fn tick_post(&self, host: &mut dyn ServerHost, at: At, sealed: bool, time: i64) {
        let beasts = self.beasts(host, at);
        if beasts.is_empty() {
            return;
        }
        let c = at.centre();
        if !sealed {
            // Calm: no players as targets, and out of the way
            for beast in beasts {
                let targets_player = beast
                    .target(host)
                    .and_then(|t| t.entity().uuid(host))
                    .is_some_and(|u| host.player(u).is_some());
                if targets_player {
                    calm(host, beast, at.pos);
                } else if fx::dist_sq(fx::pos_of(host, beast.entity()), c) < (ASIDE - 2.0).powi(2) {
                    step_aside(host, beast, at.pos);
                }
            }
            return;
        }
        let guardable: Vec<(PlayerRef, f64)> = fx::players(host, at.level)
            .into_iter()
            .filter_map(|p| {
                if !fx::affected(host, p) {
                    return None;
                }
                let d = fx::dist_sq(fx::pos_of(host, p.entity()), c);
                Some((p, d))
            })
            .collect();
        let closest = |r: f64| {
            guardable
                .iter()
                .filter(|(_, d)| *d <= r * r)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(p, _)| *p)
        };
        let intruder = closest(GUARD_RADIUS);
        let near = if intruder.is_some() {
            None
        } else {
            closest(WARN_RADIUS)
        };
        let growling = time % GROWL_INTERVAL == 0;
        for beast in beasts {
            let target = beast.target(host).map(|t| t.entity());
            if let Some(intruder) = intruder
                && target != Some(intruder.entity())
            {
                attack(host, beast, intruder);
                growl(host, at.level, beast.entity());
            } else if let Some(near) = near
                && target.is_none()
            {
                let p = fx::pos_of(host, near.entity());
                beast.look_at(host, [p[0], p[1] + 1.6, p[2]]);
                if growling {
                    growl(host, at.level, beast.entity());
                }
            }
            if beast.target(host).is_none()
                && fx::dist_sq(fx::pos_of(host, beast.entity()), c) > LEASH * LEASH
            {
                beast.move_to(host, c, 1.0);
            }
        }
    }
}

fn beast_uuids(data: &mod_api::Compound) -> Vec<u128> {
    nbt::strings(data, BEASTS_KEY)
        .iter()
        .filter_map(|s| u128::from_str_radix(&s.replace('-', ""), 16).ok())
        .collect()
}

fn put_beast_uuids(data: &mut mod_api::Compound, uuids: &[u128]) {
    let list: Vec<String> = uuids
        .iter()
        .map(|u| super::hidden::uuid_string(*u))
        .collect();
    nbt::put_strings(data, BEASTS_KEY, &list);
}

impl ObstacleType for GuardianBeast {
    fn id(&self) -> &str {
        GUARDIAN_BEAST_ID
    }

    fn look(&self) -> Look {
        Look::solid("minecraft:iron_chain")
    }

    fn skill(&self) -> Option<Skill> {
        Some(Skill::AnimalHandling)
    }

    fn skill_for(&self, host: &mut dyn ServerHost, player: PlayerRef) -> Option<Skill> {
        Some(if sheet::class_of(host, player.uuid()) == DndClass::Bard {
            Skill::Performance
        } else {
            Skill::AnimalHandling
        })
    }

    fn eligibility(&self, class: DndClass) -> Eligibility {
        match class {
            DndClass::Druid | DndClass::Bard => Eligibility::Primary,
            _ => Eligibility::None,
        }
    }

    fn breakable(&self) -> bool {
        false
    }

    fn solid(&self, _state: ObstacleState) -> bool {
        true
    }

    fn accepts(&self, host: &mut dyn ServerHost, held: Option<&ItemStack>) -> bool {
        held.is_none() || is_instrument(host, held)
    }

    fn roll_extras(
        &self,
        host: &mut dyn ServerHost,
        builder: RollBuilder,
        player: PlayerRef,
    ) -> RollBuilder {
        let held = main_hand(host, player);
        if sheet::class_of(host, player.uuid()) == DndClass::Bard
            && is_instrument(host, held.as_ref())
        {
            builder.bonus("obstacle.dndclasses.instrument", INSTRUMENT_BONUS)
        } else {
            builder
        }
    }

    fn intercept(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) -> bool {
        if self.beasts(host, at).is_empty() {
            bar_key(host, player, self, ".no_beast", Vec::new());
            return true;
        }
        false
    }

    fn solve(&self, host: &mut dyn ServerHost, at: At, _solver: PlayerRef) -> bool {
        groups::open_for(host, at, CALM_TICKS) > 0
    }

    fn on_rolled(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef, roll: &Roll) {
        let bard = sheet::class_of(host, player.uuid()) == DndClass::Bard;
        if let Ok(mut m) = CRITICAL_BARDS.lock() {
            let m = m.get_or_insert_with(HashMap::new);
            if roll.outcome == Outcome::Critical && bard {
                m.insert(player.uuid(), at);
            } else {
                m.remove(&player.uuid());
            }
        }
    }

    fn on_solved(&self, host: &mut dyn ServerHost, at: At, solver: PlayerRef) {
        let critical = CRITICAL_BARDS
            .lock()
            .ok()
            .and_then(|mut m| m.as_mut().and_then(|m| m.remove(&solver.uuid())))
            .is_some();
        for beast in self.beasts(host, at) {
            calm(host, beast, at.pos);
            let p = fx::pos_of(host, beast.entity());
            fx::burst(
                host,
                at.level,
                [p[0], p[1] + 1.0, p[2]],
                "minecraft:heart",
                5,
                [0.4, 0.3, 0.4],
                0.0,
            );
            let owlbear = beast
                .entity()
                .kind(host)
                .is_some_and(|k| k.id(host) == crate::entities::beasts::owlbear::ID);
            if critical && owlbear {
                if let Some(tag) = guardian_tag(host, beast.entity()) {
                    beast.entity().remove_tag(host, &tag);
                }
                // Java `BardCompanions.adoptFor(owlbear, solver, COMPANION_TICKS)`; Horizon's adoption has no
                // duration, so the owlbear stays a companion.
                crate::classes::bard::adopt(
                    host,
                    beast.living(),
                    solver.uuid(),
                    crate::entities::beasts::owlbear::ID,
                );
                let _ = player_message(
                    host,
                    solver,
                    Label::tr(format!("{}.companion", translation_key(self))),
                );
                fx::log(format!(
                    "[Obstacle] {} won an owlbear companion at {:?}",
                    fx::name(host, solver),
                    at.pos
                ));
            }
        }
    }

    fn on_failure(&self, host: &mut dyn ServerHost, at: At, _player: PlayerRef) {
        for beast in self.beasts(host, at) {
            growl(host, at.level, beast.entity());
        }
    }

    /// A natural 1: the beasts go for you.
    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        for beast in self.beasts(host, at) {
            growl(host, at.level, beast.entity());
            attack(host, beast, player);
        }
    }

    fn open_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            at.sound(host, "minecraft:block.chain.break", 1.0, 0.8);
        }
    }

    fn seal_effects(&self, host: &mut dyn ServerHost, at: At, first: bool) {
        if first {
            at.sound(host, "minecraft:block.chain.place", 1.0, 0.8);
        }
    }

    fn progress_keys(&self) -> Vec<&'static str> {
        vec![BEASTS_KEY, SLAIN_KEY]
    }

    fn aura_interval(&self) -> i64 {
        TICK_INTERVAL
    }

    fn aura_range(&self) -> i32 {
        TICK_RANGE
    }

    /// Each post near a player, once: sealed, its beasts guard it; open, they stand aside.
    fn aura_tick(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        players: &[PlayerRef],
        nearby: &mut Nearby,
    ) {
        let time = fx::now(host, level);
        let mut seen = std::collections::HashSet::new();
        for &player in players {
            for pos in nearby.within(host, player, TICK_RANGE) {
                if !seen.insert(pos) {
                    continue;
                }
                let at = At { level, pos };
                if is_mine(host, self, at) {
                    let sealed = state_at(host, at) == Some(ObstacleState::Sealed);
                    self.tick_post(host, at, sealed, time);
                }
            }
        }
    }
}

fn player_message(host: &mut dyn ServerHost, player: PlayerRef, line: Label) -> bool {
    player.tell(host, line.to_text()).is_ok()
}

/// Right-clicking a bound beast works its post. True when it did.
pub fn use_beast(host: &mut dyn ServerHost, entity: i32) -> bool {
    let Some(player) = host.players().acting_player() else {
        return false;
    };
    let Some(e) = host.entity(entity as u32) else {
        return false;
    };
    let Some(post) = post_of(host, e) else {
        return false;
    };
    let Some(level) = e.level(host) else {
        return false;
    };
    let at = At { level, pos: post };
    if player.is_spectator(host).unwrap_or(false) || !is_sealed_mine(host, &GuardianBeast, at) {
        return false;
    }
    let held = main_hand(host, player);
    if !GuardianBeast.accepts(host, held.as_ref()) {
        return false;
    }
    interactions::use_obstacle(host, at, Arc::new(GuardianBeast), player);
    true
}

/// A bound beast died: once all of them have, the post opens for good (the fight fallback, no XP).
pub fn beast_died(host: &mut dyn ServerHost, entity: u32) {
    let Some(e) = host.entity(entity) else { return };
    let Some(post) = post_of(host, e) else { return };
    let Some(level) = e.level(host) else { return };
    let at = At { level, pos: post };
    if !is_mine(host, &GuardianBeast, at) {
        return;
    }
    let bound = groups::fields(host, at).map_or(0, |f| beast_uuids(&f.data).len()) as i32;
    let slain = groups::data_int(host, at, SLAIN_KEY) + 1;
    groups::set_data_int(host, at, SLAIN_KEY, slain);
    fx::log(format!(
        "[Obstacle] guardian beast slain at {post:?}: {slain}/{bound}"
    ));
    if slain >= bound {
        groups::set_reseal_ticks(host, at, 0);
        groups::open(host, at);
    }
}

/// Whether a calmed guardian beast may not target `target`: players, while its post is open.
pub fn blocks_target(host: &dyn mod_api::Host, mob: MobRef, target: LivingRef) -> bool {
    if !target
        .entity()
        .kind(host)
        .is_some_and(|k| k.id(host) == "minecraft:player")
    {
        return false;
    }
    let Some(post) = post_of(host, mob.entity()) else {
        return false;
    };
    let Some(level) = mob.entity().level(host) else {
        return false;
    };
    let at = At { level, pos: post };
    is_mine(host, &GuardianBeast, at) && state_at(host, at) == Some(ObstacleState::Open)
}

pub fn forget(player: u128) {
    if let Ok(mut m) = CRITICAL_BARDS.lock()
        && let Some(m) = m.as_mut()
    {
        m.remove(&player);
    }
}

pub(crate) fn server_stopped() {
    if let Ok(mut g) = SONG.lock() {
        *g = None;
    }
    if let Ok(mut m) = CRITICAL_BARDS.lock() {
        *m = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_round_trip() {
        assert_eq!(tag_for([3, -150, 5]), "dnd_guardian.3_-150_5");
        assert_eq!(parse_tag("dnd_guardian.3_150_5"), Some([3, 150, 5]));
        assert_eq!(parse_tag("dnd_guardian.x"), None);
    }

    #[test]
    fn tunes_are_never_one_note() {
        for seed in 0..50 {
            let t = make_tune(seed, [1, 64, 2], 2);
            assert_eq!(t.len(), TUNE_LENGTH);
            assert!(t.iter().any(|i| *i != t[0]));
            assert!(t.iter().all(|i| (0..2).contains(i)));
        }
    }

    #[test]
    fn pos_as_long_matches_java() {
        // BlockPos.asLong(1, 2, 3) = 1 << 38 | 3 << 12 | 2
        assert_eq!(pos_as_long([1, 2, 3]), (1 << 38) | (3 << 12) | 2);
        assert_eq!(pos_as_long([-1, -1, -1]), -1);
    }

    #[test]
    fn first_block_orders_x_z_y() {
        assert_eq!(first(&[[1, 0, 0], [0, 5, 1], [0, 2, 1]]), Some([0, 2, 1]));
    }
}
