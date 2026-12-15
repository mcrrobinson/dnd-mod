//! Class-gated obstacles (Java `classes/Obstacles`): an Arcane Seal, a Holy Ward, a Collapsed Passage... Each kind
//! is an [`ObstacleType`]; its blocks share the `state` property (`sealed` in the way, `open` with no collision)
//! and the `dndclasses:obstacle` block entity, whose saved compound holds `Tier`, `Critical`, `ResealTicks`,
//! `OpenedAt`, `GroupSeed` and the per-type `Data`. Touching blocks of one type and seed form a group
//! ([`groups`]) that opens and reseals together. Right-clicking one rolls the type's check ([`interactions`]).
//!
//! Registered here: the framework and the Arcane Seals ([`arcane_seal`]). The other kinds register through
//! [`register_type`] from their own packages before `blocks` runs.

pub mod arcane_seal;
pub mod auras;
pub mod codex;
pub mod command;
pub mod craft;
pub mod divine;
pub mod fx;
pub mod groups;
pub mod hidden;
pub mod hint;
pub mod index;
pub mod interactions;
pub mod nature;
pub mod physical;
pub mod placer;
pub mod sleepers;
pub mod text;
pub mod traps;

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use mod_api::{
    Block, BlockProperties, BlockShapes, BlockStateProperty, HostBlockStates, ItemStack, LevelRef,
    ParticleKey, ParticleOptions, PlayerRef, Registrar, ServerHost, SoundSource, StateLight,
};

use crate::core::DndClass;
use crate::d20::checks::Eligibility;
use crate::d20::dice::{Roll, RollBuilder};
use crate::d20::scores::Skill;

/// Obsidian's hardness: about 9.4 seconds per block with a diamond pickaxe.
pub const SEAL_HARDNESS: f32 = 50.0;
/// Out of reach of TNT, creepers and withers.
pub const BLAST_RESISTANCE: f32 = 3_600_000.0;
/// A failed check's usual sting (damage).
pub const STING_DAMAGE: f32 = 2.0;
/// A natural 1's usual sting (damage).
pub const FUMBLE_DAMAGE: f32 = 4.0;
/// The shared block entity type.
pub const BLOCK_ENTITY_ID: &str = "dndclasses:obstacle";
/// The block-state property every obstacle block has.
pub const STATE_PROPERTY: &str = "state";

/// How hard an obstacle is: its DC and the class XP its solver earns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tier {
    Easy,
    Medium,
    Hard,
    VeryHard,
}

impl Tier {
    pub const ALL: [Tier; 4] = [Tier::Easy, Tier::Medium, Tier::Hard, Tier::VeryHard];

    pub fn dc(self) -> i32 {
        match self {
            Tier::Easy => 10,
            Tier::Medium => 13,
            Tier::Hard => 15,
            Tier::VeryHard => 18,
        }
    }

    pub fn xp(self) -> i32 {
        match self {
            Tier::Easy => 5,
            Tier::Medium => 10,
            Tier::Hard => 15,
            Tier::VeryHard => 25,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Tier::Easy => "easy",
            Tier::Medium => "medium",
            Tier::Hard => "hard",
            Tier::VeryHard => "very_hard",
        }
    }

    pub fn translation_key(self) -> String {
        format!("obstacle.dndclasses.tier.{}", self.id())
    }

    pub fn by_name(name: &str, fallback: Tier) -> Tier {
        Tier::ALL
            .into_iter()
            .find(|t| {
                t.id().eq_ignore_ascii_case(name)
                    || t.id()
                        .replace('_', "")
                        .eq_ignore_ascii_case(&name.replace('_', ""))
            })
            .unwrap_or(fallback)
    }
}

/// An obstacle block is SEALED (in the way) until someone gets past it, then OPEN.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObstacleState {
    Sealed,
    Open,
}

impl ObstacleState {
    pub fn id(self) -> &'static str {
        match self {
            ObstacleState::Sealed => "sealed",
            ObstacleState::Open => "open",
        }
    }

    pub fn by_id(id: &str) -> Option<ObstacleState> {
        match id {
            "sealed" => Some(ObstacleState::Sealed),
            "open" => Some(ObstacleState::Open),
            _ => None,
        }
    }
}

/// Where an obstacle block is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct At {
    pub level: LevelRef,
    pub pos: [i32; 3],
}

impl At {
    pub fn centre(self) -> [f64; 3] {
        [
            f64::from(self.pos[0]) + 0.5,
            f64::from(self.pos[1]) + 0.5,
            f64::from(self.pos[2]) + 0.5,
        ]
    }

    pub fn sound(self, host: &mut dyn ServerHost, id: &str, volume: f32, pitch: f32) {
        self.level
            .play_sound(host, id, self.centre(), SoundSource::Blocks, volume, pitch);
    }

    pub fn particles(
        self,
        host: &mut dyn ServerHost,
        particle: Option<ParticleKey>,
        count: i32,
        spread: f64,
        speed: f64,
    ) {
        if let Some(p) = particle {
            self.level.send_particles(
                host,
                &ParticleOptions::simple(p),
                None,
                self.centre(),
                [spread; 3],
                speed,
                count,
            );
        }
    }
}

/// How an obstacle block looks and sounds: the parts of its declaration that differ between kinds.
#[derive(Clone, Debug)]
pub struct Look {
    /// The vanilla block whose sounds it uses.
    pub sounds: &'static str,
    /// Light while sealed and while open.
    pub light: (u8, u8),
}

impl Look {
    pub const fn solid(sounds: &'static str) -> Look {
        Look {
            sounds,
            light: (0, 0),
        }
    }

    pub const fn glow(sounds: &'static str, light: u8) -> Look {
        Look {
            sounds,
            light: (light, 0),
        }
    }
}

/// One kind of class-gated obstacle. Text keys, all under [`translation_key`]: the name, `.verb` ("dispel it"),
/// `.fallback` (what anyone else can do), `.who` (with [`ObstacleType::own_who_text`]) and the roll lines
/// `.success`, `.critical`, `.failure` and `.fumble`.
pub trait ObstacleType: Send + Sync {
    /// `dndclasses:lesser_arcane_seal`: the block, its item and the type.
    fn id(&self) -> &str;

    fn look(&self) -> Look;

    /// The kind's family (Java: its class), for look-alike variants such as the Hidden Doors.
    fn family(&self) -> &str {
        self.id()
    }

    /// The check this obstacle rolls, or None for obstacles you get past without one.
    fn skill(&self) -> Option<Skill>;

    /// The check `player` rolls (a Guardian Beast: Animal Handling for a Druid, Performance for a Bard).
    fn skill_for(&self, _host: &mut dyn ServerHost, _player: PlayerRef) -> Option<Skill> {
        self.skill()
    }

    /// Who may attempt it. The modifier always comes from the sheet; this only gates and orders solvers.
    fn eligibility(&self, class: DndClass) -> Eligibility;

    /// Whether "take your time" (sneak + right-click, out of combat) is allowed at this tier.
    fn allows_take_your_time(&self, tier: Tier) -> bool {
        tier != Tier::VeryHard
    }

    /// Whether a survival player can break it by hand as its fallback.
    fn breakable(&self) -> bool;

    fn hardness(&self) -> f32 {
        if self.breakable() {
            SEAL_HARDNESS
        } else {
            -1.0
        }
    }

    fn blast_resistance(&self) -> f32 {
        BLAST_RESISTANCE
    }

    /// Whether right-clicking it does anything (false for things you cross, like ledges).
    fn interactive(&self) -> bool {
        true
    }

    /// Whether a block in this state has collision and an outline.
    fn solid(&self, state: ObstacleState) -> bool {
        state == ObstacleState::Sealed
    }

    /// Whether the hint names who can deal with it from its own `.who` text.
    fn own_who_text(&self) -> bool {
        false
    }

    /// Whether it's still hidden from `player` (a Hidden Door): no hint, and right-clicking does nothing.
    fn hidden_from(&self, _host: &mut dyn ServerHost, _at: At, _player: PlayerRef) -> bool {
        false
    }

    /// Whether the 1-block shell round it is protected (no building in, no digging out).
    fn protects_shell(&self) -> bool {
        true
    }

    /// The HUD label of its roll (None: the skill's name).
    fn roll_label(&self) -> Option<String> {
        None
    }

    /// The item it wants in the main hand (None: an empty hand).
    fn required_item(&self) -> Option<&str> {
        None
    }

    /// Whether right-clicking with `held` in the main hand works it.
    fn accepts(&self, host: &mut dyn ServerHost, held: Option<&ItemStack>) -> bool {
        match (self.required_item(), held) {
            (None, held) => held.is_none(),
            (Some(_), None) => false,
            (Some(id), Some(stack)) => stack.item().id(host) == id,
        }
    }

    /// Pays what an attempt costs just before the roll, or tells the player why not and returns false.
    fn pay_for_attempt(&self, _host: &mut dyn ServerHost, _at: At, _player: PlayerRef) -> bool {
        true
    }

    /// Handles the click itself instead of a roll (a Singing Door plays its tune). True when it did.
    fn intercept(&self, _host: &mut dyn ServerHost, _at: At, _player: PlayerRef) -> bool {
        false
    }

    /// Per-roll extras, such as an instrument bonus.
    fn roll_extras(
        &self,
        _host: &mut dyn ServerHost,
        builder: RollBuilder,
        _player: PlayerRef,
    ) -> RollBuilder {
        builder
    }

    /// A check on it has just been rolled, before its result plays out.
    fn on_rolled(&self, _host: &mut dyn ServerHost, _at: At, _player: PlayerRef, _roll: &Roll) {}

    fn xp(&self, tier: Tier) -> i32 {
        tier.xp()
    }

    /// True (after telling the player why) when something stops this player trying right now.
    fn blocked(&self, _host: &mut dyn ServerHost, _player: PlayerRef) -> bool {
        false
    }

    /// Gets `solver` past it after a successful check. Returns whether it earns class XP.
    fn solve(&self, host: &mut dyn ServerHost, at: At, _solver: PlayerRef) -> bool {
        groups::open(host, at) > 0
    }

    fn on_solved(&self, _host: &mut dyn ServerHost, _at: At, _solver: PlayerRef) {}

    /// A failed check's sting.
    fn on_failure(&self, _host: &mut dyn ServerHost, _at: At, _player: PlayerRef) {}

    /// A natural 1's sting. Defaults to the failure sting.
    fn on_fumble(&self, host: &mut dyn ServerHost, at: At, player: PlayerRef) {
        self.on_failure(host, at, player);
    }

    /// Whether a natural 1 raises the alarm.
    fn alarms_on_fumble(&self) -> bool {
        true
    }

    /// A survival player has just broken one sealed block of it (only if breakable).
    fn on_broken_by_hand(&self, _host: &mut dyn ServerHost, _at: At, _player: PlayerRef) {}

    /// Whether breaking a sealed block opens the whole group in place instead (a smashed Clockwork Door).
    fn opens_when_broken(&self) -> bool {
        false
    }

    /// Keys in `Data` that hold progress, cleared by [`groups::reset`].
    fn progress_keys(&self) -> Vec<&'static str> {
        Vec::new()
    }

    /// Effects when a group opens or reseals, at each block; `first` for one block of the group, for sounds.
    fn open_effects(&self, _host: &mut dyn ServerHost, _at: At, _first: bool) {}

    fn seal_effects(&self, _host: &mut dyn ServerHost, _at: At, _first: bool) {}

    /// Particle keys it needs, requested at registration.
    fn register_keys(&self, _r: &mut dyn Registrar) {}

    /// Whether it passes for an ordinary full block while sealed (a Hidden Door).
    fn disguised(&self) -> bool {
        false
    }

    /// How fast `held` breaks a sealed block of it (`vanilla`: the usual speed, 0 if it isn't
    /// [`ObstacleType::breakable`]). Asked on both sides, so it may only read the stack.
    fn break_speed(
        &self,
        _host: &dyn mod_api::Host,
        _held: Option<&ItemStack>,
        vanilla: f32,
    ) -> f32 {
        vanilla
    }

    /// A survival player breaking a sealed block: true when the type handled it and the block stays (a
    /// Thornwall is cut open instead).
    fn break_override(&self, _host: &mut dyn ServerHost, _at: At, _player: PlayerRef) -> bool {
        false
    }

    /// A right click with an item the roll doesn't take (flint and steel on a Thornwall). True when it handled it.
    fn use_item(
        &self,
        _host: &mut dyn ServerHost,
        _at: At,
        _player: PlayerRef,
        _held: &ItemStack,
    ) -> bool {
        false
    }

    /// A block next to one of its blocks changed to `changed` (a block id): fire lit beside a Thornwall.
    fn neighbor_changed(&self, _host: &mut dyn ServerHost, _at: At, _changed: &str) {}

    /// A tick scheduled with [`schedule_tick`] for one of its blocks.
    fn scheduled_tick(&self, _host: &mut dyn ServerHost, _at: At) {}

    /// An explosion is about to remove the block at `at`.
    fn on_exploded(&self, _host: &mut dyn ServerHost, _at: At) {}

    /// How often (ticks) [`ObstacleType::aura_tick`] runs, or 0 for no aura.
    fn aura_interval(&self) -> i64 {
        0
    }

    /// How far round each player [`ObstacleType::aura_tick`] asks [`auras::Nearby`] for obstacle blocks.
    fn aura_range(&self) -> i32 {
        0
    }

    /// The aura, every [`ObstacleType::aura_interval`] ticks in each level with players.
    fn aura_tick(
        &self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _players: &[PlayerRef],
        _nearby: &mut auras::Nearby,
    ) {
    }

    /// Every server tick (a Singing Door's notes).
    fn server_tick(&self, _host: &mut dyn ServerHost) {}
}

pub fn translation_key(t: &dyn ObstacleType) -> String {
    let (ns, path) = t.id().split_once(':').unwrap_or(("dndclasses", t.id()));
    format!("obstacle.{ns}.{path}")
}

static TYPES: RwLock<Vec<Arc<dyn ObstacleType>>> = RwLock::new(Vec::new());

/// Registers a kind; call before the `blocks` hook (from `Hooks::register` or earlier).
pub fn register_type(t: Arc<dyn ObstacleType>) {
    if let Ok(mut v) = TYPES.write()
        && !v.iter().any(|o| o.id() == t.id())
    {
        v.push(t);
    }
}

pub fn all() -> Vec<Arc<dyn ObstacleType>> {
    TYPES.read().map(|v| v.clone()).unwrap_or_default()
}

pub fn by_id(id: &str) -> Option<Arc<dyn ObstacleType>> {
    TYPES.read().ok()?.iter().find(|t| t.id() == id).cloned()
}

/// The obstacle type of the block at `at`, if it's one.
pub fn type_at(host: &dyn mod_api::Host, at: At) -> Option<Arc<dyn ObstacleType>> {
    let block = at.level.block(host, at.pos)?;
    by_id(&block.id(host))
}

pub fn state_at(host: &dyn mod_api::Host, at: At) -> Option<ObstacleState> {
    at.level
        .block_property(host, at.pos, STATE_PROPERTY)
        .as_deref()
        .and_then(ObstacleState::by_id)
}

/// Whether the block at `at` is a sealed obstacle block.
pub fn is_sealed(host: &dyn mod_api::Host, at: At) -> bool {
    type_at(host, at).is_some() && state_at(host, at) == Some(ObstacleState::Sealed)
}

/// Whether the block at `at` is a block of `t` (any state).
pub fn is_mine(host: &dyn mod_api::Host, t: &dyn ObstacleType, at: At) -> bool {
    at.level
        .block(host, at.pos)
        .is_some_and(|b| b.id(host) == t.id())
}

/// Whether the block at `at` is a sealed block of `t`.
pub fn is_sealed_mine(host: &dyn mod_api::Host, t: &dyn ObstacleType, at: At) -> bool {
    is_mine(host, t, at) && state_at(host, at) == Some(ObstacleState::Sealed)
}

/// Whether any of `candidates` that `pred` accepts is a sealed block of `t` (Java `sealedAmong`).
pub fn sealed_among(
    host: &dyn mod_api::Host,
    t: &dyn ObstacleType,
    level: LevelRef,
    candidates: &[[i32; 3]],
    mut pred: impl FnMut([i32; 3]) -> bool,
) -> bool {
    candidates
        .iter()
        .any(|p| pred(*p) && is_sealed_mine(host, t, At { level, pos: *p }))
}

/// Sets one block's state (not its group's). True when it changed.
pub fn set_block_state(host: &mut dyn ServerHost, at: At, state: ObstacleState) -> bool {
    let Some(current) = at.level.block_state(host, at.pos) else {
        return false;
    };
    let Ok(next) = current.with(&host.block_states(), STATE_PROPERTY, state.id()) else {
        return false;
    };
    next != current
        && at.level.set_block(
            host,
            at.pos,
            next,
            mod_api::BlockUpdateFlags::NEIGHBORS | mod_api::BlockUpdateFlags::CLIENTS,
        ) == Ok(true)
}

fn shapes(solid_sealed: bool, solid_open: bool) -> BlockShapes {
    let full = vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
    let mut values = BTreeMap::new();
    values.insert(
        "sealed".to_string(),
        if solid_sealed {
            full.clone()
        } else {
            Vec::new()
        },
    );
    values.insert(
        "open".to_string(),
        if solid_open { full } else { Vec::new() },
    );
    BlockShapes {
        properties: vec![STATE_PROPERTY.into()],
        values,
        default: None,
    }
}

/// The block declaration of one obstacle kind.
pub fn declaration(t: &dyn ObstacleType) -> Block {
    let look = t.look();
    let mut b = Block::new(t.id(), "minecraft:stone");
    b.properties = BlockProperties {
        hardness: Some(t.hardness()),
        explosion_resistance: Some(t.blast_resistance()),
        sounds: Some(look.sounds.to_string()),
        requires_tool: Some(false),
        occludes: Some(false),
        ..BlockProperties::default()
    };
    b.state_properties.insert(
        STATE_PROPERTY.into(),
        BlockStateProperty::Enum {
            values: vec!["sealed".into(), "open".into()],
        },
    );
    b.default_state
        .insert(STATE_PROPERTY.into(), "sealed".into());
    let mut light = BTreeMap::new();
    light.insert("sealed".to_string(), look.light.0);
    light.insert("open".to_string(), look.light.1);
    b.state_light = Some(StateLight {
        properties: vec![STATE_PROPERTY.into()],
        values: light,
        ..StateLight::default()
    });
    let solid = shapes(t.solid(ObstacleState::Sealed), t.solid(ObstacleState::Open));
    b.shapes = Some(solid.clone());
    b.collision_shapes = Some(solid);
    // Per-entity collision (a Fire Curtain letting those it can't burn through) is done with player collision
    // exclusions (`craft::FireCurtain::server_tick`); fire-immune mobs are still stopped (GAPS.md).
    // TODO(horizon-api): no empty camera-collision shape, side culling between same-state neighbours, or
    // disguised ambient-occlusion override for a mod block.
    b
}

// ---------------------------------------------------------------- hooks

pub(crate) fn particle(id: &str) -> Option<ParticleKey> {
    fx::particle(id)
}

/// Every obstacle block's part: neighbour changes, explosions, and the shared block entity (index, client sync).
struct ObstaclePart;

#[mod_api::horizon_part]
impl mod_api::BlockPart for ObstaclePart {
    fn neighbor_changed(
        &self,
        _level: &mut dyn mod_api::LevelTicksHost,
        event: &mut mod_api::NeighborChangedEvent,
    ) {
        let dimension = crate::blocks::dim_id(event.dimension);
        fx::queue_neighbor(
            dimension,
            [event.pos.x, event.pos.y, event.pos.z],
            event.changed,
        );
    }

    fn on_block_exploded(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::OnBlockExplodedEvent<'_>,
    ) {
        let Some(level) = host.level(event.explosion.dimension) else {
            return;
        };
        let at = At {
            level,
            pos: [event.pos.x, event.pos.y, event.pos.z],
        };
        if let Some(t) = type_at(host, at) {
            t.on_exploded(host, at);
        }
    }
}

#[mod_api::horizon_part]
impl mod_api::BlockEntityPart for ObstaclePart {
    fn block_entity_ticks(
        &self,
        _host: &dyn mod_api::Host,
        event: &mut mod_api::BlockEntityTicksEvent<'_>,
    ) {
        if by_id(event.block).is_some() {
            event.ticks = true;
        }
    }

    /// Notes the block for the index (Java `ObstacleBlockEntity.setWorld`); the work happens in the server tick,
    /// as the block entity is out of the world during this call.
    fn block_entity_tick(
        &self,
        _host: &mut dyn ServerHost,
        event: &mut mod_api::BlockEntityTickEvent<'_>,
    ) {
        index::note_ticking(event.pos);
        *event.reply = mod_api::BlockEntityTickReply::Unchanged;
    }

    /// Clients get the whole saved compound, for the crosshair hint (tier, who has found a hidden door).
    fn block_entity_update_tag(
        &self,
        event: &mut mod_api::BlockEntityUpdateTagEvent<'_>,
    ) -> Option<mod_api::Compound> {
        Some(event.entity.nbt.clone())
    }
}

/// From `Hooks::register`: the built-in kinds, the shared block entity type, particles, side systems.
pub fn register(r: &mut dyn Registrar) {
    register_types();
    let types = all();
    let ids: Vec<String> = types.iter().map(|t| t.id().to_string()).collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let kind = r.block_entity_type(BLOCK_ENTITY_ID).blocks(&refs).build();
    if let Err(e) = r.block_entity_part(&kind, ObstaclePart) {
        log::warn!("[dndclasses] obstacle block entity part refused: {e:?}");
    }
    for id in &ids {
        let key = r.block_key(id);
        r.block_part(key, ObstaclePart);
    }
    fx::register(r);
    for t in &types {
        t.register_keys(r);
    }
    interactions::connect_party();
    crate::client::guidebook::set_codex(codex::guidebook_blocks);
    hidden::register();
    sleepers::register();
}

/// Every built-in kind, in the Java registration order.
pub fn register_types() {
    arcane_seal::register_types();
    physical::register_types();
    divine::register_types();
    hidden::register_types();
    nature::register_types();
    craft::register_types();
}

/// From `Hooks::blocks`: every registered kind's block (with its item).
pub fn blocks(out: &mut Vec<Block>) {
    register_types();
    for t in all() {
        out.push(declaration(&*t));
    }
}

/// A server right click on a block, before lockpicking: a container glued shut by an Alchemical Seal. True cancels.
pub fn before_use(host: &mut dyn ServerHost, player: u128, pos: [i32; 3], main_hand: bool) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    let Some(level) = p.entity().level(host) else {
        return false;
    };
    main_hand && craft::glued_shut(host, p, At { level, pos })
}

/// A server right click on a block. True cancels the vanilla use.
pub fn on_use(
    host: &mut dyn ServerHost,
    player: u128,
    pos: [i32; 3],
    face: [i32; 3],
    main_hand: bool,
    held: Option<&ItemStack>,
) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    let Some(level) = p.entity().level(host) else {
        return false;
    };
    let at = At { level, pos };
    if let Some(t) = type_at(host, at) {
        if let Some(stack) = held
            && state_at(host, at) == Some(ObstacleState::Sealed)
            && !p.is_spectator(host).unwrap_or(false)
            && t.use_item(host, at, p, stack)
        {
            return true;
        }
        if !t.interactive() {
            return false;
        }
        if interactions::on_use(host, p, at, main_hand, held) {
            return true;
        }
    }
    if traps::on_use(host, p, level, pos, main_hand, held) {
        return true;
    }
    if main_hand && nature::key_used(host, p, at) {
        return true;
    }
    main_hand && hidden::search_on_use(host, p, at, face, held)
}

/// A left click on a block by the acting player (a Singing Door's key). True cancels it.
pub fn left_click(host: &mut dyn ServerHost, pos: [i32; 3]) -> bool {
    let Some(p) = host.players().acting_player() else {
        return false;
    };
    let Some(level) = p.entity().level(host) else {
        return false;
    };
    nature::key_used(host, p, At { level, pos })
}

/// A player placing a block: refused inside a sealed obstacle's protected shell. True cancels it.
pub fn on_place(
    host: &mut dyn ServerHost,
    placer: Option<mod_api::EntityRef>,
    pos: [i32; 3],
) -> bool {
    let Some(entity) = placer else { return false };
    let Some(uuid) = entity.uuid(host) else {
        return false;
    };
    let Some(p) = host.player(uuid) else {
        return false;
    };
    let Some(level) = entity.level(host) else {
        return false;
    };
    interactions::refuse_placement(host, p, At { level, pos })
}

/// How fast a player breaks a block (both sides). Sealed obstacle blocks use their type's speed.
pub fn break_speed(
    host: &dyn mod_api::Host,
    player: Option<mod_api::EntityRef>,
    level: Option<LevelRef>,
    pos: [i32; 3],
    speed: &mut f32,
) {
    let Some(level) = level else { return };
    let at = At { level, pos };
    let Some(t) = type_at(host, at) else { return };
    if state_at(host, at) != Some(ObstacleState::Sealed) {
        return;
    }
    let held = player
        .and_then(|e| host.living(e))
        .and_then(|l| l.hand_item(host, mod_api::Hand::Main));
    let vanilla = if t.breakable() { *speed } else { 0.0 };
    *speed = t.break_speed(host, held.as_ref(), vanilla);
}

/// The acting player breaking a block. True cancels the break.
pub fn on_break(host: &mut dyn ServerHost, pos: [i32; 3]) -> bool {
    let Some(p) = host.players().acting_player() else {
        return false;
    };
    let Some(level) = p.entity().level(host) else {
        return false;
    };
    let at = At { level, pos };
    if !p.is_creative(host).unwrap_or(false)
        && let Some(t) = type_at(host, at)
        && state_at(host, at) == Some(ObstacleState::Sealed)
        && t.break_override(host, at, p)
    {
        return true;
    }
    interactions::on_break(host, p, at)
}

/// `player_break_speed` (both sides): sealed obstacle blocks break at their type's speed.
pub fn player_break_speed(host: mod_api::HostSide, event: &mut mod_api::PlayerBreakSpeedEvent) {
    let host: &dyn mod_api::Host = match host {
        mod_api::HostSide::Server(h) => h,
        mod_api::HostSide::Client(h) => h,
    };
    let player = host.entity(event.player);
    let level = player.and_then(|e| e.level(host));
    break_speed(host, player, level, event.pos, &mut event.new_speed);
}

/// `entity_place`: a player placing a block in a sealed obstacle's protected shell. True cancels it.
pub fn entity_place(host: &mut dyn ServerHost, event: &mod_api::EntityPlaceEvent) -> bool {
    on_place(host, event.placer, [event.pos.x, event.pos.y, event.pos.z])
}

/// `finalize_spawn`: a spawner kept quiet by a consecrated altar. True cancels the spawn.
pub fn finalize_spawn_event(
    host: &dyn mod_api::Host,
    event: &mod_api::FinalizeSpawnEvent<'_>,
) -> bool {
    let spawner = match event.spawner {
        Some(mod_api::SpawnSource::Block(p)) => Some([p.x, p.y, p.z]),
        _ => None,
    };
    finalize_spawn(host, event.dimension, spawner)
}

/// `chunk_load`: a newly generated chunk may hold a vanilla temple's traps.
pub fn chunk_load(event: &mod_api::ChunkLoadEvent<'_>) {
    if event.new {
        traps::chunk_generated(event.dimension, event.chunk);
    }
}

/// A mob about to spawn: a consecrated Desecrated Altar keeps nearby spawners quiet. True cancels the spawn.
pub fn finalize_spawn(
    host: &dyn mod_api::Host,
    dimension: &str,
    spawner: Option<[i32; 3]>,
) -> bool {
    let (Some(pos), Some(level)) = (spawner, host.level(dimension)) else {
        return false;
    };
    divine::spawner_suppressed(host, level, pos)
}

pub fn server_tick(host: &mut dyn ServerHost) {
    index::tick(host);
    interactions::tick(host);
    groups::tick(host);
    fx::tick(host);
    auras::tick(host);
    for t in all() {
        t.server_tick(host);
    }
    hidden::tick(host);
    sleepers::tick(host);
    traps::tick(host);
}

pub fn player_logged_out(player: u128) {
    interactions::forget(player);
    hidden::forget(player);
    nature::forget(player);
    traps::forget(player);
}

pub fn server_stopped() {
    interactions::server_stopped();
    groups::server_stopped();
    index::server_stopped();
    fx::server_stopped();
    nature::server_stopped();
    sleepers::server_stopped();
    traps::server_stopped();
    divine::server_stopped();
    craft::server_stopped();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers() {
        assert_eq!(Tier::by_name("VERY_HARD", Tier::Easy), Tier::VeryHard);
        assert_eq!(Tier::by_name("veryhard", Tier::Easy), Tier::VeryHard);
        assert_eq!(Tier::by_name("nonsense", Tier::Medium), Tier::Medium);
        assert_eq!(Tier::Hard.dc(), 15);
        assert_eq!(Tier::VeryHard.xp(), 25);
    }

    #[test]
    fn declares_state_property_and_shapes() {
        register_types();
        let t = by_id("dndclasses:greater_arcane_seal").unwrap();
        let b = declaration(&*t);
        assert_eq!(b.properties.hardness, Some(-1.0));
        assert_eq!(
            b.default_state.get(STATE_PROPERTY).map(String::as_str),
            Some("sealed")
        );
        let shapes = b.collision_shapes.unwrap();
        assert!(shapes.values["open"].is_empty());
        assert_eq!(shapes.values["sealed"].len(), 1);
        assert_eq!(
            translation_key(&*t),
            "obstacle.dndclasses.greater_arcane_seal"
        );
    }
}
