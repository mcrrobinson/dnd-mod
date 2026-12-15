//! The Kobold Snare block (Java `KoboldSnareBlock`, `KoboldSnareBlockEntity`): a loop of cord hidden under leaf
//! litter, 1/16 of a block high, with no collision. It needs a solid floor and can be waterlogged. Stepping into it
//! springs it ([`super::kobolds::spring`]). Its block entity holds who set it (Java NBT `Owner`, `PlayerSnare`,
//! `ExpiresAt`): a kobold's snare spares kobolds and falls apart after [`super::kobolds::SNARE_LIFETIME`]; a
//! player's spares them and their party, never expires and comes back to them when broken.
//!
//! Every 10 ticks, players within [`SPOT_RANGE`] who spot it (Rogues, Rangers, passive Perception
//! [`super::kobolds::SNARE_DC`]+, a Search that found it, a player snare's owner and party) see it outlined.
//!
//! Horizon's block entity tick has no level and `entity_inside` can't hurt or roll saves, so both only note the
//! position; the snare runs in [`server_tick`].
//!
//! TODO(horizon-api): no fluid-state hook for a mod block, so a waterlogged snare holds no water (it only keeps the
//! `waterlogged` property, and gives the water back when it goes).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use mod_api::{
    BlockEntityTickEvent, BlockEntityTickReply, BlockEntityTicksEvent, BlockState, CanSurviveEvent,
    Compound, Direction, EntityInsideEvent, EntityRef, Host, LevelHost, LevelRandomHost, LevelRef,
    LevelTicksHost, OnDestroyedByPlayerEvent, PlayerRef, ServerHost, StateForPlacementEvent, Text,
    UpdateShapeEvent,
};

use super::kobolds::{self, SNARE_BLOCK, SNARE_DC};
use crate::core::DndClass;
use crate::d20::perception::{self, Mark, Perceivable};
use crate::d20::scores::Skill;
use crate::items::stack;

pub const SPOT_RANGE: f64 = 6.0;
/// How long a spotter's outline lasts (refreshed every 10 ticks).
const MARK_TICKS: i32 = 12;
/// A snare not ticked for this long is in an unloaded chunk.
const FORGET_TICKS: i64 = 40;

/// What the snare's block entity saves (Java `writeNbt`/`readNbt`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnareData {
    /// The kobold or player who set it; None for one placed by a command.
    pub owner: Option<u128>,
    /// Set by a player: spares them and their party, never expires.
    pub player_snare: bool,
    /// World time it falls apart, 0 = never.
    pub expires_at: i64,
}

impl SnareData {
    pub fn decode(c: &Compound) -> SnareData {
        SnareData {
            owner: stack::get_uuid(c, "Owner"),
            player_snare: stack::get_bool(c, "PlayerSnare").unwrap_or(false),
            expires_at: stack::get_long(c, "ExpiresAt").unwrap_or(0),
        }
    }

    pub fn encode(&self, c: &mut Compound) {
        match self.owner {
            Some(u) => stack::put_uuid(c, "Owner", u),
            None => {
                c.remove(&"Owner".into());
            }
        }
        stack::put_bool(c, "PlayerSnare", self.player_snare);
        stack::put_long(c, "ExpiresAt", self.expires_at);
    }

    /// Whether it should fall apart at world time `now`.
    pub fn expired(&self, now: i64) -> bool {
        self.expires_at > 0 && now >= self.expires_at
    }
}

pub fn load(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<SnareData> {
    host.block_entity(level, pos)?
        .data(host)
        .map(|c| SnareData::decode(&c))
}

fn save(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], data: SnareData) {
    let Some(be) = host.block_entity(level, pos) else {
        return;
    };
    let Some(mut c) = be.data(host) else { return };
    data.encode(&mut c);
    let _ = be.replace_data(host, c);
}

/// `setKoboldOwner`: a kobold's snare, falling apart at `expires_at` (0 = never).
pub fn set_kobold_owner(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    kobold: u128,
    expires_at: i64,
) {
    save(
        host,
        level,
        pos,
        SnareData {
            owner: Some(kobold),
            player_snare: false,
            expires_at,
        },
    );
}

/// `setPlayerOwner`.
pub fn set_player_owner(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], player: u128) {
    save(
        host,
        level,
        pos,
        SnareData {
            owner: Some(player),
            player_snare: true,
            expires_at: 0,
        },
    );
}

fn creative_or_spectator(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    crate::entities::common::as_player(host, e)
        .is_some_and(|p| p.is_creative(host) == Some(true) || p.is_spectator(host) == Some(true))
}

/// `KoboldSnareBlockEntity.spares`: stepping in it does nothing to creative and spectator players, kobolds in a
/// kobold's snare, and the owner and their party in a player's.
pub fn spares(host: &mut dyn ServerHost, data: SnareData, e: EntityRef) -> bool {
    if creative_or_spectator(host, e) {
        return true;
    }
    if !data.player_snare {
        return kobolds::is_kobold(e.id());
    }
    let Some(owner) = data.owner else {
        return false;
    };
    let Some(uuid) = e.known_uuid(host) else {
        return false;
    };
    if uuid == owner {
        return true;
    }
    crate::entities::common::as_player(host, e).is_some()
        && crate::systems::party::same_party(host, uuid, owner)
}

// ---- registration ----------------------------------------------------------------------------

/// The snare's block entity type, block part and Search provider (from `kobolds::register_blocks`).
pub fn register(r: &mut dyn mod_api::Registrar) {
    let kind = r
        .block_entity_type(SNARE_BLOCK)
        .blocks(&[SNARE_BLOCK])
        .build();
    let _ = r.block_entity_part(&kind, SnareTicker);
    crate::blocks::on_block(r, SNARE_BLOCK, SnareBlock);
    crate::blocks::want_item(r, SNARE_BLOCK);
    perception::register_provider(provider);
}

/// Positions whose block entity ticked since the last server tick.
static TICKED: Mutex<Vec<[i32; 3]>> = Mutex::new(Vec::new());
/// Living things that walked into a snare: (dimension, pos, entity id).
static INSIDE: Mutex<Vec<(String, [i32; 3], i32)>> = Mutex::new(Vec::new());
/// Snares in loaded chunks and the world time they last ticked.
type BySnare<V> = Mutex<Option<HashMap<(String, [i32; 3]), V>>>;

static KNOWN: BySnare<i64> = Mutex::new(None);

/// Who has spotted or searched out each snare (not saved, as in the Java).
#[derive(Default)]
struct Seen {
    spotted: HashSet<u128>,
    searched: HashSet<u128>,
}

static SEEN: BySnare<Seen> = Mutex::new(None);

fn seen<R>(dim: &str, pos: [i32; 3], f: impl FnOnce(&mut Seen) -> R) -> R {
    let mut all = SEEN.lock().unwrap();
    f(all
        .get_or_insert_with(HashMap::new)
        .entry((dim.to_string(), pos))
        .or_default())
}

/// Forgets a snare that's gone.
pub fn forget(dim: &str, pos: [i32; 3]) {
    let key = (dim.to_string(), pos);
    if let Some(all) = SEEN.lock().unwrap().as_mut() {
        all.remove(&key);
    }
    if let Some(all) = KNOWN.lock().unwrap().as_mut() {
        all.remove(&key);
    }
}

pub fn clear() {
    TICKED.lock().unwrap().clear();
    INSIDE.lock().unwrap().clear();
    *KNOWN.lock().unwrap() = None;
    *SEEN.lock().unwrap() = None;
}

struct SnareTicker;

#[mod_api::horizon_part]
impl mod_api::BlockPart for SnareTicker {}

#[mod_api::horizon_part]
impl mod_api::BlockEntityPart for SnareTicker {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn block_entity_tick(&self, _host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        TICKED.lock().unwrap().push(event.pos);
        *event.reply = BlockEntityTickReply::Unchanged;
    }
}

struct SnareBlock;

fn at(pos: mod_api::BlockPos) -> [i32; 3] {
    [pos.x, pos.y, pos.z]
}

fn waterlogged(level: &dyn LevelHost, state: BlockState) -> bool {
    crate::blocks::prop(level, state, "waterlogged").as_deref() == Some("true")
}

#[mod_api::horizon_part]
impl mod_api::BlockPart for SnareBlock {
    /// `canPlaceAt`: a solid floor below.
    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        Some(crate::blocks::lair::solid_below(level, at(event.pos)))
    }

    /// `getPlacementState`: waterlogged when set in still water.
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let pos = at(event.context.pos);
        let water = event.fluid.source
            && level
                .block_state(pos)
                .is_some_and(|s| crate::blocks::is_block(level, s, "minecraft:water"));
        let value = if water { "true" } else { "false" };
        crate::blocks::with(level, event.state, "waterlogged", value).map(Some)
    }

    /// `getStateForNeighborUpdate`: goes (leaving its water) when the floor does.
    fn update_shape(
        &self,
        level: &mut dyn LevelTicksHost,
        event: &mut UpdateShapeEvent,
    ) -> Option<BlockState> {
        let pos = at(event.pos);
        let water = waterlogged(level, event.state);
        if water {
            level.schedule_fluid_tick(pos, "minecraft:water", 5);
        }
        if event.direction != Direction::Down || crate::blocks::lair::solid_below(level, pos) {
            return None;
        }
        if water {
            level.block_state_id("minecraft:water")
        } else {
            crate::blocks::air(level)
        }
    }

    /// `onEntityCollision`: a living thing springs it (run in [`server_tick`]).
    fn entity_inside(&self, level: &mut dyn LevelRandomHost, event: &mut EntityInsideEvent<'_>) {
        if level.is_client_side() || !level.swept_entity().is_some_and(|e| e.living) {
            return;
        }
        INSIDE
            .lock()
            .unwrap()
            .push((event.dimension.to_string(), at(event.pos), event.entity));
    }

    /// `onBreak`: a player's own snare comes back to them (outside creative); a kobold's falls apart.
    fn on_destroyed_by_player(
        &self,
        host: &mut dyn ServerHost,
        event: &mut OnDestroyedByPlayerEvent<'_>,
    ) -> Option<bool> {
        let player = host.player(event.player)?;
        if crate::blocks::is_creative(host, player) {
            return None;
        }
        let level = player.entity().level(host)?;
        if load(host, level, event.pos).is_some_and(|d| d.player_snare)
            && let Some(item) = crate::blocks::new_stack(SNARE_BLOCK)
        {
            let _ = level.pop_resource(host, event.pos, item);
        }
        None
    }
}

/// `Hooks::entity_place`: a snare a player sets is theirs (`KoboldSnareBlock.onPlaced`).
pub fn entity_place(host: &mut dyn ServerHost, event: &mod_api::EntityPlaceEvent) {
    let Some(placer) = event.placer else { return };
    let Some(player) = crate::entities::common::as_player(host, placer) else {
        return;
    };
    let Some(level) = placer.level(host) else {
        return;
    };
    let pos = at(event.pos);
    if level
        .block(host, pos)
        .is_some_and(|b| b.id(host) == SNARE_BLOCK)
    {
        set_player_owner(host, level, pos, player.uuid());
    }
}

// ---- the tick ----------------------------------------------------------------------------------

/// Springs the snares walked into, and every 10 ticks lets kobold snares fall apart and shows the rest to
/// spotters (`KoboldSnareBlockEntity.tick`). From `entities::server_tick`.
pub fn server_tick(host: &mut dyn ServerHost) {
    let inside = std::mem::take(&mut *INSIDE.lock().unwrap());
    for (dim, pos, id) in inside {
        if let (Some(level), Some(victim)) = (host.level(&dim), host.entity(id as u32))
            && crate::entities::common::is_alive(host, victim)
        {
            kobolds::spring(host, level, pos, victim);
        }
    }
    let ticked = std::mem::take(&mut *TICKED.lock().unwrap());
    if ticked.is_empty() {
        return;
    }
    let levels = host.levels().list_levels();
    for pos in ticked {
        let found = levels.iter().copied().find(|l| {
            l.block(host, pos)
                .is_some_and(|b| b.id(host) == SNARE_BLOCK)
                && host.block_entity(*l, pos).is_some()
        });
        let Some(level) = found else { continue };
        let Some(dim) = level.dimension().id(host) else {
            continue;
        };
        let now = level.game_time(host).unwrap_or(0);
        {
            let mut known = KNOWN.lock().unwrap();
            let known = known.get_or_insert_with(HashMap::new);
            known.insert((dim.clone(), pos), now);
            known.retain(|_, last| now - *last <= FORGET_TICKS);
        }
        if now % 10 != 0 {
            continue;
        }
        let Some(data) = load(host, level, pos) else {
            continue;
        };
        if data.expired(now) {
            log::info!("[Kobold] snare at {pos:?} falls apart");
            let water = level
                .block_state(host, pos)
                .and_then(|s| host.block_state_string(s))
                .is_some_and(|s| s.contains("waterlogged=true"));
            let _ = level.destroy_block(host, pos, false, None, false);
            if water && let Some(state) = host.block_state_id("minecraft:water") {
                let _ = level.set_block(host, pos, state, crate::blocks::notify_all());
            }
            forget(&dim, pos);
            continue;
        }
        show_to_spotters(host, level, &dim, pos, data);
    }
}

/// `showToSpotters`: outlines the snare for each player near who spots it, and tells them the first time.
fn show_to_spotters(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dim: &str,
    pos: [i32; 3],
    data: SnareData,
) {
    let c = crate::blocks::centre(pos);
    for player in level.online_players(host).unwrap_or_default() {
        let e = player.entity();
        if player.is_spectator(host) == Some(true) || !crate::entities::common::is_alive(host, e) {
            continue;
        }
        let Some(p) = e.position(host) else { continue };
        if (0..3).map(|i| (p[i] - c[i]).powi(2)).sum::<f64>() > SPOT_RANGE * SPOT_RANGE {
            continue;
        }
        if !spotted_by(host, dim, pos, data, player) {
            continue;
        }
        perception::mark_block(host, player, pos, Mark::Outline, MARK_TICKS);
        if seen(dim, pos, |s| s.spotted.insert(player.uuid())) {
            let line = Text::translate("block.dndclasses.kobold_snare.spotted", vec![]);
            let _ = player.action_bar(host, line);
            log::info!(
                "[Kobold] {} spots the snare at {pos:?}",
                player.name(host).unwrap_or_default()
            );
        }
    }
}

/// `spottedBy`: Rogues and Rangers, passive Perception [`SNARE_DC`]+, a Search that found it, or the player (and
/// party) who set it.
fn spotted_by(
    host: &mut dyn ServerHost,
    dim: &str,
    pos: [i32; 3],
    data: SnareData,
    player: PlayerRef,
) -> bool {
    if seen(dim, pos, |s| s.searched.contains(&player.uuid()))
        || data.player_snare && spares(host, data, player.entity())
    {
        return true;
    }
    let class = crate::d20::sheet::class_of(host, player.uuid());
    class == DndClass::Rogue
        || class == DndClass::Ranger
        || perception::notices_passively(host, player, Skill::Perception, SNARE_DC)
}

// ---- a Search (V) ------------------------------------------------------------------------------

struct Perceived {
    level: LevelRef,
    dim: String,
    pos: [i32; 3],
}

impl Perceivable for Perceived {
    fn perception_dc(&self) -> i32 {
        SNARE_DC
    }
    fn perception_pos(&self, _host: &mut dyn ServerHost) -> Option<[f64; 3]> {
        Some(crate::blocks::centre(self.pos))
    }
    fn hidden_from(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        load(host, self.level, self.pos)
            .is_some_and(|d| !spotted_by(host, &self.dim, self.pos, d, player))
    }
    fn perceive(&self, host: &mut dyn ServerHost, player: PlayerRef, searched: bool) {
        if searched
            && seen(&self.dim, self.pos, |s| s.searched.insert(player.uuid()))
            && let Some(d) = load(host, self.level, self.pos)
        {
            show_to_spotters(host, self.level, &self.dim, self.pos, d);
        }
    }
    fn describe(&self) -> String {
        format!("kobold snare at {:?} in {}", self.pos, self.dim)
    }
}

fn provider(host: &mut dyn ServerHost, at: [f64; 3], range: f64) -> Vec<Arc<dyn Perceivable>> {
    let near: Vec<(String, [i32; 3])> = KNOWN
        .lock()
        .unwrap()
        .iter()
        .flat_map(|m| m.keys().cloned())
        .filter(|(_, p)| {
            let c = crate::blocks::centre(*p);
            (0..3).map(|i| (c[i] - at[i]).powi(2)).sum::<f64>() <= range * range
        })
        .collect();
    let mut out: Vec<Arc<dyn Perceivable>> = Vec::new();
    for (dim, pos) in near {
        if let Some(level) = host.level(&dim)
            && load(host, level, pos).is_some()
        {
            out.push(Arc::new(Perceived { level, dim, pos }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snare_data_round_trips_java_keys() {
        let data = SnareData {
            owner: Some(0x0123_4567_89ab_cdef_0011_2233_4455_6677),
            player_snare: true,
            expires_at: 0,
        };
        let mut c = Compound::new();
        data.encode(&mut c);
        assert_eq!(SnareData::decode(&c), data);
        let warren = SnareData::decode(&Compound::new());
        assert_eq!(warren, SnareData::default());
        assert!(!warren.expired(i64::MAX));
    }

    #[test]
    fn kobold_snares_fall_apart_on_time() {
        let d = SnareData {
            owner: Some(1),
            player_snare: false,
            expires_at: 1200,
        };
        assert!(!d.expired(1199));
        assert!(d.expired(1200));
    }
}
