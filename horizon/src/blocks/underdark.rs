//! Underdark blocks (Java `Blocks/underdark/`): the spidersilk curtain that slows all but web
//! walkers, the duergar brazier that burns what stands on it, the chain cage, and the ripplebark
//! and barrelstalk you can harvest. Lichen, fungi, faerzress and web bridges are decorative.
//!
//! - Rift veil and rift anchor: handed to `world::underdark::travel::{veil_contact, use_anchor}`.
//! - Zurkhwood and nightlight spores grow configured features (TODO(horizon-api), see GAPS).

use std::sync::OnceLock;

use mod_api::{
    BlockKey, BlockState, Direction, EntityInsideEvent, EntityWrite, Flow, Hand, InsideEffect,
    InteractionResult, IsPathfindableEvent, IsValidBonemealTargetEvent, LevelHost, LevelRandomHost,
    LevelSide, LevelTicksHost, LevelWriteHost, MayPlaceOnEvent, OnDestroyedByPlayerEvent,
    PerformBonemealEvent, PistonPushReactionEvent, PushReaction, RandomTickEvent, ServerHost,
    SoundSource, StateForPlacementEvent, Text, TickBlockEvent, UpdateShapeEvent, UseItemOnEvent,
    UseWithoutItemEvent,
};

use crate::world::underdark::captives;

use super::{
    action_bar, dim_id, dir_name, horizontal_facing, is_air, is_block, notify_all,
    notify_listeners, opposite, parse_dir, prop, prop_in_string, prop_int, step, with,
};

pub const SPIDERSILK_CURTAIN: &str = "dndclasses:spidersilk_curtain";
pub const DUERGAR_BRAZIER: &str = "dndclasses:duergar_brazier";
pub const CHAIN_CAGE: &str = "dndclasses:chain_cage";
pub const RIPPLEBARK: &str = "dndclasses:ripplebark";
pub const BARRELSTALK: &str = "dndclasses:barrelstalk";
pub const RIFT_VEIL: &str = "dndclasses:rift_veil";
pub const RIFT_ANCHOR: &str = "dndclasses:rift_anchor";

/// Java `SpidersilkCurtainBlock.SLOW`.
pub const CURTAIN_SLOW: [f64; 3] = [0.66, 0.75, 0.66];
pub const BURN_DAMAGE: f32 = 1.0;
pub const BURN_INTERVAL_TICKS: i64 = 20;
pub const LOCK_DC: i32 = 12;
pub const RIPPLEBARK_MAX_AGE: i32 = 2;
pub const RIPPLEBARK_GROW_ODDS: i32 = 5;
pub const BARRELSTALK_REFILL_TICKS: i32 = 6000;

static RIPPLEBARK_KEY: OnceLock<BlockKey> = OnceLock::new();

pub fn register(r: &mut dyn mod_api::Registrar) {
    super::want_item(r, RIPPLEBARK);
    super::want_item(r, "minecraft:potion");
    super::want_item(r, "minecraft:water_bucket");
    super::on_block(r, SPIDERSILK_CURTAIN, SpidersilkCurtain);
    super::on_block(r, DUERGAR_BRAZIER, DuergarBrazier);
    super::on_block(r, CHAIN_CAGE, ChainCage);
    let ripplebark = r.block_key(RIPPLEBARK);
    let _ = RIPPLEBARK_KEY.set(ripplebark);
    r.block_part(ripplebark, Ripplebark);
    super::on_block(r, BARRELSTALK, Barrelstalk);
    super::on_block(r, RIFT_VEIL, RiftVeil);
    super::on_block(r, RIFT_ANCHOR, RiftAnchor);
}

fn pos_of(p: mod_api::BlockPos) -> [i32; 3] {
    [p.x, p.y, p.z]
}

// ---- spidersilk curtain ------------------------------------------------------------------

/// `#dndclasses:web_walkers`: spiders and the drow faction.
/// TODO(horizon-api): entity type tags aren't readable from the level host; the drow kinds are
/// matched by id (`entities::underdark::drow::KINDS`).
pub fn web_walker(kind: &str) -> bool {
    matches!(kind, "minecraft:spider" | "minecraft:cave_spider")
        || crate::entities::underdark::drow::is_drow_kind(kind)
}

struct SpidersilkCurtain;

#[mod_api::horizon_part]
impl mod_api::BlockPart for SpidersilkCurtain {
    fn entity_inside(&self, _level: &mut dyn LevelRandomHost, event: &mut EntityInsideEvent<'_>) {
        if !web_walker(event.kind) {
            event
                .effects
                .run_before(InsideEffect::Freeze, EntityWrite::StuckIn(CURTAIN_SLOW));
        }
    }
}

// ---- duergar brazier ---------------------------------------------------------------------

/// `#dndclasses:brazier_immune` (the duergar clans), matched by name for the same reason as
/// [`web_walker`].
pub fn brazier_immune(kind: &str) -> bool {
    kind.starts_with("dndclasses:duergar")
}

/// Java `DuergarBrazierBlock.onEntityCollision`: once a second, on the world clock, standing in
/// the coals.
pub fn brazier_burns_now(game_time: i64, entity_y: f64, block_y: i32) -> bool {
    game_time % BURN_INTERVAL_TICKS == 0 && entity_y >= block_y as f64 + 0.5
}

struct DuergarBrazier;

#[mod_api::horizon_part]
impl mod_api::BlockPart for DuergarBrazier {
    /// TODO(horizon-api): `EntityWrite::Hurt` takes no damage type (Java `inFire`) and the level
    /// host can't tell a fire-immune entity.
    fn entity_inside(&self, level: &mut dyn LevelRandomHost, event: &mut EntityInsideEvent<'_>) {
        if level.is_client_side() || brazier_immune(event.kind) {
            return;
        }
        let Some(entity) = level.swept_entity() else {
            return;
        };
        let Some(time) = super::game_time(event.dimension) else {
            return;
        };
        if entity.living && brazier_burns_now(time, entity.position[1], event.pos.y) {
            event.effects.run_after(
                InsideEffect::Extinguish,
                EntityWrite::Hurt {
                    source: None,
                    amount: BURN_DAMAGE,
                },
            );
        }
    }
}

// ---- chain cage --------------------------------------------------------------------------

struct ChainCage;

fn is_empty_hand(stack: Option<&mod_api::ItemStack>) -> bool {
    stack.is_none_or(|s| s.count() == 0)
}

/// Set `open` (and clear `locked` when `unlock`) on the cage and on matching cages stacked up to
/// two above and below it (Java `ChainCageBlock.setStack`).
fn set_stack(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    pos: [i32; 3],
    text: &str,
    open: bool,
    unlock: bool,
) {
    let facing = prop_in_string(text, "facing");
    let gate = |host: &mut dyn ServerHost, at: [i32; 3], current: &str| {
        let mut s = current.replace(&format!("open={}", !open), &format!("open={open}"));
        if unlock {
            s = s.replace("locked=true", "locked=false");
        }
        if let Some(state) = host.block_state_id(&s) {
            let _ = level.set_block(host, at, state, notify_all());
        }
    };
    gate(host, pos, text);
    for way in [Direction::Up, Direction::Down] {
        let mut at = pos;
        for _ in 0..2 {
            at = step(at, way);
            let Some(other) = level
                .block_state(host, at)
                .and_then(|s| host.block_state_string(s))
            else {
                break;
            };
            if !other.starts_with(CHAIN_CAGE) || prop_in_string(&other, "facing") != facing {
                break;
            }
            gate(host, at, &other);
        }
    }
}

fn cage_sound(host: &mut dyn ServerHost, level: mod_api::LevelRef, pos: [i32; 3], open: bool) {
    let at = super::centre(pos);
    let door = if open {
        "minecraft:block.iron_door.open"
    } else {
        "minecraft:block.iron_door.close"
    };
    level.play_sound(host, door, at, SoundSource::Blocks, 1.0, 0.8);
    level.play_sound(
        host,
        "minecraft:block.chain.place",
        at,
        SoundSource::Blocks,
        0.8,
        0.9,
    );
}

#[mod_api::horizon_part]
impl mod_api::BlockPart for ChainCage {
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let facing = horizontal_facing(event.context.yaw);
        with(level, event.state, "facing", dir_name(facing)).map(Some)
    }

    /// Java `onUse`: creative players toggle the lock (sneaking, empty hand) or the gate; a locked,
    /// shut cage must be picked; otherwise the gate swings. Opening frees captives.
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let level = host.level(&dim_id(click.dimension))?;
        let player = host.player(click.player)?;
        let text = host.block_state_string(event.state)?;
        let open = prop_in_string(&text, "open").as_deref() == Some("true");
        let locked = prop_in_string(&text, "locked").as_deref() == Some("true");
        if super::is_creative(host, player) {
            let sneaking = player.entity().is_shift_key_down(host).unwrap_or(false);
            if sneaking && is_empty_hand(click.stack) {
                let flipped =
                    text.replace(&format!("locked={locked}"), &format!("locked={}", !locked));
                if let Some(state) = host.block_state_id(&flipped) {
                    let _ = level.set_block(host, click.pos, state, notify_all());
                }
                let key = if locked {
                    "block.dndclasses.chain_cage.unlocked_now"
                } else {
                    "block.dndclasses.chain_cage.locked_now"
                };
                action_bar(host, click.player, Text::translate(key, vec![]));
                return Some(InteractionResult::Success);
            }
        } else if locked && !open {
            if click.hand != Hand::Main {
                return Some(InteractionResult::Fail);
            }
            if crate::d20::lockpicking::pick_lock(
                host,
                player,
                level,
                click.pos,
                LOCK_DC,
                "block.dndclasses.chain_cage.locked",
            ) {
                set_stack(host, level, click.pos, &text, true, true);
                cage_sound(host, level, click.pos, true);
                captives::free_near(host, level, click.pos, Some(player));
            }
            return Some(InteractionResult::Consume);
        }
        set_stack(host, level, click.pos, &text, !open, false);
        cage_sound(host, level, click.pos, !open);
        if !open {
            captives::free_near(host, level, click.pos, Some(player));
        }
        Some(InteractionResult::Success)
    }

    /// Breaking a cage frees its captives too, for whoever broke it (Java `onBreak`).
    fn on_destroyed_by_player(
        &self,
        host: &mut dyn ServerHost,
        event: &mut OnDestroyedByPlayerEvent<'_>,
    ) -> Option<bool> {
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        captives::free_near(host, level, event.pos, Some(player));
        None
    }

    /// Mobs path through an open cage only (Java `canPathfindThrough`).
    fn is_pathfindable(&self, host: &dyn mod_api::Host, event: &mut IsPathfindableEvent) {
        event.pathfindable = host
            .block_state_string(event.state)
            .and_then(|s| prop_in_string(&s, "open"))
            .as_deref()
            == Some("true");
    }
}

// ---- ripplebark --------------------------------------------------------------------------

/// Java `RipplebarkBlock.canHang`: a support block that isn't magma.
/// TODO(horizon-api): the level host has no `isSideSolidFullSquare`; any non-air support counts.
fn can_hang(level: &dyn LevelHost, pos: [i32; 3], wall: Direction) -> bool {
    level.block_state(step(pos, wall)).is_some_and(|s| {
        !is_air(level, s)
            && !is_block(level, s, "minecraft:magma_block")
            && !is_block(level, s, RIPPLEBARK)
    })
}

/// The horizontal directions placement tries, in Java's `getPlacementDirections` spirit: the wall
/// clicked, then the way the player looks, then the rest.
pub fn hang_order(clicked: Direction, looking: Direction) -> Vec<Direction> {
    let mut order = Vec::with_capacity(4);
    if !matches!(clicked, Direction::Up | Direction::Down) {
        order.push(opposite(clicked));
    }
    for d in [
        looking,
        Direction::North,
        Direction::East,
        Direction::South,
        Direction::West,
    ] {
        if !order.contains(&d) {
            order.push(d);
        }
    }
    order
}

fn set_age(level: &mut dyn LevelWriteHost, pos: [i32; 3], state: BlockState, age: i32) {
    if let Some(next) = with(level, state, "age", &age.to_string()) {
        level.set_block(pos, next, notify_listeners());
    }
}

struct Ripplebark;

#[mod_api::horizon_part]
impl mod_api::BlockPart for Ripplebark {
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let p = event.context.pos;
        let pos = [p.x, p.y, p.z];
        for wall in hang_order(event.context.face, horizontal_facing(event.context.yaw)) {
            if can_hang(level, pos, wall) {
                return Some(with(level, event.state, "facing", dir_name(wall)));
            }
        }
        Some(None)
    }

    fn update_shape(
        &self,
        level: &mut dyn LevelTicksHost,
        event: &mut UpdateShapeEvent,
    ) -> Option<BlockState> {
        let facing = parse_dir(&prop(level, event.state, "facing")?)?;
        if event.direction == facing && !can_hang(level, pos_of(event.pos), facing) {
            return super::air(level);
        }
        None
    }

    fn random_tick(&self, level: &mut dyn LevelWriteHost, event: &mut RandomTickEvent) -> Flow {
        let age = prop_int(level, event.state, "age").unwrap_or(RIPPLEBARK_MAX_AGE);
        if age < RIPPLEBARK_MAX_AGE && super::next_int(level, RIPPLEBARK_GROW_ODDS) == Some(0) {
            set_age(level, pos_of(event.pos), event.state, age + 1);
        }
        Flow::Cancel
    }

    /// Pick a ripe one: 1-2 ripplebark, back to age 0 (Java `onUse`).
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let text = host.block_state_string(event.state)?;
        let age: i32 = prop_in_string(&text, "age")?.parse().ok()?;
        if age < RIPPLEBARK_MAX_AGE {
            return Some(InteractionResult::Pass);
        }
        let pos = event.click.pos;
        let level = host.level(&dim_id(event.click.dimension))?;
        let count = 1 + super::level_next_int(host, level, 2).unwrap_or(0);
        if let Some(mut drop) = super::new_stack(RIPPLEBARK) {
            let _ = drop.set_count(count as u32);
            let _ = level.pop_resource(host, pos, drop);
        }
        let pitch = 0.7 + super::level_next_float(host, level).unwrap_or(0.0) * 0.3;
        level.play_sound(
            host,
            "minecraft:block.sweet_berry_bush.pick_berries",
            super::centre(pos),
            SoundSource::Blocks,
            1.0,
            pitch,
        );
        if let Some(young) = host.block_state_id(&text.replace(&format!("age={age}"), "age=0")) {
            let _ = level.set_block(host, pos, young, notify_listeners());
        }
        Some(InteractionResult::Success)
    }

    fn is_valid_bonemeal_target(
        &self,
        level: LevelSide,
        event: &mut IsValidBonemealTargetEvent,
    ) -> Option<bool> {
        let (LevelSide::Server(level) | LevelSide::Client(level)) = level;
        Some(prop_int(level, event.state, "age").unwrap_or(RIPPLEBARK_MAX_AGE) < RIPPLEBARK_MAX_AGE)
    }

    fn perform_bonemeal(&self, level: &mut dyn LevelWriteHost, event: &mut PerformBonemealEvent) {
        let age = prop_int(level, event.state, "age").unwrap_or(RIPPLEBARK_MAX_AGE);
        if age < RIPPLEBARK_MAX_AGE {
            set_age(level, pos_of(event.pos), event.state, age + 1);
        }
    }

    fn is_pathfindable(&self, _host: &dyn mod_api::Host, event: &mut IsPathfindableEvent) {
        event.pathfindable = false;
    }
}

// ---- barrelstalk -------------------------------------------------------------------------

/// Java `BarrelstalkBlock.canPlantOnTop`.
pub const BARRELSTALK_SOIL: [&str; 7] = [
    "dndclasses:fungal_loam",
    "minecraft:mycelium",
    "minecraft:gravel",
    "minecraft:clay",
    "minecraft:moss_block",
    "minecraft:deepslate",
    "minecraft:tuff",
];

/// Set `filled` on both halves from the lower one (Java `setFilled`).
fn set_filled_halves(
    host: &mut dyn ServerHost,
    level: mod_api::LevelRef,
    lower: [i32; 3],
    filled: bool,
) {
    for at in [lower, step(lower, Direction::Up)] {
        let Some(text) = level
            .block_state(host, at)
            .and_then(|s| host.block_state_string(s))
        else {
            continue;
        };
        if !text.starts_with(BARRELSTALK) {
            continue;
        }
        if let Some(state) = host.block_state_id(
            &text.replace(&format!("filled={}", !filled), &format!("filled={filled}")),
        ) {
            let _ = level.set_block(host, at, state, notify_listeners());
        }
    }
}

struct Barrelstalk;

#[mod_api::horizon_part]
impl mod_api::BlockPart for Barrelstalk {
    fn may_place_on(&self, level: &dyn LevelHost, event: &mut MayPlaceOnEvent) -> Option<bool> {
        let ground = level.state_block(event.ground)?;
        if BARRELSTALK_SOIL.contains(&ground) {
            return Some(true);
        }
        Some(
            level
                .block_in_tag(event.ground.block(), "minecraft:dirt")
                .unwrap_or(false),
        )
    }

    /// Fill a glass bottle or bucket with the water it holds; it refills in 5 minutes (Java `onUse`).
    fn use_item_on(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let bottle = super::stack_is(host, click.stack, "minecraft:glass_bottle");
        let bucket = super::stack_is(host, click.stack, "minecraft:bucket");
        let text = host.block_state_string(event.state)?;
        if !(bottle || bucket) || prop_in_string(&text, "filled").as_deref() != Some("true") {
            return None;
        }
        let dimension = dim_id(click.dimension);
        let level = host.level(&dimension)?;
        let player = host.player(click.player)?;
        let water = if bottle {
            super::new_stack("minecraft:potion").and_then(|mut s| {
                let mut patch = mod_api::Compound::new();
                let mut contents = mod_api::Compound::new();
                contents.insert(
                    "potion".into(),
                    mod_api::Tag::String("minecraft:water".into()),
                );
                patch.insert(
                    "minecraft:potion_contents".into(),
                    mod_api::Tag::Compound(contents),
                );
                s.apply_components(&patch).ok().map(|_| s)
            })
        } else {
            super::new_stack("minecraft:water_bucket")
        };
        if let (Some(held), Some(water)) = (click.stack, water) {
            super::exchange(host, player, click.hand, held, water);
        }
        let sound = if bottle {
            "minecraft:item.bottle.fill"
        } else {
            "minecraft:item.bucket.fill"
        };
        level.play_sound(
            host,
            sound,
            super::centre(click.pos),
            SoundSource::Blocks,
            1.0,
            0.8,
        );
        // TODO(horizon-api): `world.emitGameEvent(player, GameEvent.FLUID_PICKUP, pos)`.
        let lower = if prop_in_string(&text, "half").as_deref() == Some("upper") {
            step(click.pos, Direction::Down)
        } else {
            click.pos
        };
        set_filled_halves(host, level, lower, false);
        super::defer_tick(
            host,
            &dimension,
            lower,
            BARRELSTALK,
            BARRELSTALK_REFILL_TICKS,
        );
        Some(InteractionResult::Success)
    }

    /// The refill (Java `scheduledTick`, on the lower half).
    fn tick_block(&self, level: &mut dyn LevelWriteHost, event: &mut TickBlockEvent) -> Flow {
        if prop(level, event.state, "half").as_deref() != Some("lower")
            || super::prop_bool(level, event.state, "filled")
        {
            return Flow::Continue;
        }
        let lower = pos_of(event.pos);
        for at in [lower, step(lower, Direction::Up)] {
            let Some(state) = level.block_state(at) else {
                continue;
            };
            if is_block(level, state, BARRELSTALK)
                && let Some(full) = with(level, state, "filled", "true")
            {
                level.set_block(at, full, notify_listeners());
            }
        }
        Flow::Cancel
    }
}

// ---- rifts -------------------------------------------------------------------------------

struct RiftVeil;

#[mod_api::horizon_part]
impl mod_api::BlockPart for RiftVeil {
    /// `UnderdarkRifts.veilContact(server, pos, entity)` (the rift crossing): noted here, as this hook can't move
    /// anything, and dealt with at the end of the server tick.
    fn entity_inside(&self, _level: &mut dyn LevelRandomHost, event: &mut EntityInsideEvent<'_>) {
        crate::world::underdark::travel::veil_contact(event.entity, event.dimension);
    }

    fn piston_push_reaction(&self, _event: &mut PistonPushReactionEvent) -> Option<PushReaction> {
        Some(PushReaction::Immoveable)
    }
}

struct RiftAnchor;

#[mod_api::horizon_part]
impl mod_api::BlockPart for RiftAnchor {
    /// `UnderdarkRifts.useAnchor(player, pos)` with the main hand.
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        if click.side == mod_api::LogicalSide::Server
            && click.hand == mod_api::Hand::Main
            && let Some(player) = host.player(click.player)
        {
            crate::world::underdark::travel::use_anchor(host, player, click.pos);
        }
        Some(InteractionResult::Consume)
    }

    fn piston_push_reaction(&self, _event: &mut PistonPushReactionEvent) -> Option<PushReaction> {
        Some(PushReaction::Immoveable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walkers_and_immunes() {
        assert!(web_walker("minecraft:cave_spider"));
        assert!(web_walker("dndclasses:drow_warrior"));
        assert!(!web_walker("minecraft:zombie"));
        assert!(brazier_immune("dndclasses:duergar_soldier"));
        assert!(!brazier_immune("minecraft:player"));
    }

    #[test]
    fn brazier_burn_rhythm() {
        assert!(brazier_burns_now(40, 64.5, 64));
        assert!(!brazier_burns_now(41, 64.5, 64));
        assert!(!brazier_burns_now(40, 64.4, 64));
    }

    #[test]
    fn ripplebark_hangs_on_clicked_wall_first() {
        let order = hang_order(Direction::South, Direction::East);
        assert_eq!(order[0], Direction::North);
        assert_eq!(order[1], Direction::East);
        assert_eq!(order.len(), 4);
        assert_eq!(
            hang_order(Direction::Up, Direction::West)[0],
            Direction::West
        );
    }
}
