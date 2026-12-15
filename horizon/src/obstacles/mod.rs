//! Class-gated obstacles (Java `classes/Obstacles`): an Arcane Seal, a Holy Ward, a Collapsed Passage... Each kind
//! is an [`ObstacleType`]; its blocks share the `state` property (`sealed` in the way, `open` with no collision)
//! and the `dndclasses:obstacle` block entity, whose saved compound holds `Tier`, `Critical`, `ResealTicks`,
//! `OpenedAt`, `GroupSeed` and the per-type `Data`. Touching blocks of one type and seed form a group
//! ([`groups`]) that opens and reseals together. Right-clicking one rolls the type's check ([`interactions`]).
//!
//! Registered here: the framework and the Arcane Seals ([`arcane_seal`]). The other kinds register through
//! [`register_type`] from their own packages before `blocks` runs.

pub mod arcane_seal;
pub mod groups;
pub mod interactions;
pub mod text;

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, RwLock};

use mod_api::{
    Block, BlockProperties, BlockShapes, BlockStateProperty, ItemStack, LevelRef, ParticleKey, ParticleOptions, PlayerRef, Registrar,
    ServerHost, SoundSource, StateLight,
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
        Tier::ALL.into_iter().find(|t| t.id().eq_ignore_ascii_case(name) || t.id().replace('_', "").eq_ignore_ascii_case(&name.replace('_', ""))).unwrap_or(fallback)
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
        [f64::from(self.pos[0]) + 0.5, f64::from(self.pos[1]) + 0.5, f64::from(self.pos[2]) + 0.5]
    }

    pub fn sound(self, host: &mut dyn ServerHost, id: &str, volume: f32, pitch: f32) {
        self.level.play_sound(host, id, self.centre(), SoundSource::Blocks, volume, pitch);
    }

    pub fn particles(self, host: &mut dyn ServerHost, particle: Option<ParticleKey>, count: i32, spread: f64, speed: f64) {
        if let Some(p) = particle {
            self.level.send_particles(host, &ParticleOptions::simple(p), None, self.centre(), [spread; 3], speed, count);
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
        Look { sounds, light: (0, 0) }
    }

    pub const fn glow(sounds: &'static str, light: u8) -> Look {
        Look { sounds, light: (light, 0) }
    }
}

/// One kind of class-gated obstacle. Text keys, all under [`translation_key`]: the name, `.verb` ("dispel it"),
/// `.fallback` (what anyone else can do), `.who` (with [`ObstacleType::own_who_text`]) and the roll lines
/// `.success`, `.critical`, `.failure` and `.fumble`.
pub trait ObstacleType: Send + Sync {
    /// `dndclasses:lesser_arcane_seal`: the block, its item and the type.
    fn id(&self) -> &str;

    fn look(&self) -> Look;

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
        if self.breakable() { SEAL_HARDNESS } else { -1.0 }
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
    fn roll_extras(&self, _host: &mut dyn ServerHost, builder: RollBuilder, _player: PlayerRef) -> RollBuilder {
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
    at.level.block_property(host, at.pos, STATE_PROPERTY).as_deref().and_then(ObstacleState::by_id)
}

/// Whether the block at `at` is a sealed obstacle block.
pub fn is_sealed(host: &dyn mod_api::Host, at: At) -> bool {
    type_at(host, at).is_some() && state_at(host, at) == Some(ObstacleState::Sealed)
}

fn shapes(solid_sealed: bool, solid_open: bool) -> BlockShapes {
    let full = vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
    let mut values = BTreeMap::new();
    values.insert("sealed".to_string(), if solid_sealed { full.clone() } else { Vec::new() });
    values.insert("open".to_string(), if solid_open { full } else { Vec::new() });
    BlockShapes { properties: vec![STATE_PROPERTY.into()], values, default: None }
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
    b.state_properties.insert(STATE_PROPERTY.into(), BlockStateProperty::Enum { values: vec!["sealed".into(), "open".into()] });
    b.default_state.insert(STATE_PROPERTY.into(), "sealed".into());
    let mut light = BTreeMap::new();
    light.insert("sealed".to_string(), look.light.0);
    light.insert("open".to_string(), look.light.1);
    b.state_light = Some(StateLight { properties: vec![STATE_PROPERTY.into()], values: light, ..StateLight::default() });
    let solid = shapes(t.solid(ObstacleState::Sealed), t.solid(ObstacleState::Open));
    b.shapes = Some(solid.clone());
    b.collision_shapes = Some(solid);
    // TODO(horizon-api): per-entity collision (`ObstacleType.collides`, a Fire Curtain letting fire-proof players
    // through) needs a live predicate; `collision_context_shapes` only splits by entity kind.
    // TODO(horizon-api): no empty camera-collision shape, side culling between same-state neighbours, or
    // disguised ambient-occlusion override for a mod block.
    b
}

// ---------------------------------------------------------------- hooks

static PARTICLES: OnceLock<BTreeMap<&'static str, ParticleKey>> = OnceLock::new();

pub(crate) fn particle(id: &str) -> Option<ParticleKey> {
    PARTICLES.get().and_then(|m| m.get(id).copied())
}

/// From `Hooks::register`: the built-in kinds, the shared block entity type, particles.
pub fn register(r: &mut dyn Registrar) {
    arcane_seal::register_types();
    let types = all();
    let ids: Vec<String> = types.iter().map(|t| t.id().to_string()).collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let _ = r.block_entity_type(BLOCK_ENTITY_ID).blocks(&refs).build();
    let mut particles = BTreeMap::new();
    for id in ["minecraft:witch", "minecraft:enchant", "minecraft:portal"] {
        particles.insert(id, r.particle_key(id));
    }
    let _ = PARTICLES.set(particles);
    for t in &types {
        t.register_keys(r);
    }
}

/// From `Hooks::blocks`: every registered kind's block (with its item).
pub fn blocks(out: &mut Vec<Block>) {
    for t in all() {
        out.push(declaration(&*t));
    }
}

/// A server right click on a block. True cancels the vanilla use.
pub fn on_use(host: &mut dyn ServerHost, player: u128, pos: [i32; 3], face: [i32; 3], main_hand: bool, held: Option<&ItemStack>) -> bool {
    let Some(p) = host.player(player) else { return false };
    let Some(level) = p.entity().level(host) else { return false };
    let at = At { level, pos };
    if type_at(host, at).is_some() {
        return interactions::on_use(host, p, at, main_hand, held);
    }
    // Placing against a block: refused inside a sealed obstacle's protected shell.
    held.is_some_and(|stack| interactions::refuse_placement(host, p, At { level, pos: [pos[0] + face[0], pos[1] + face[1], pos[2] + face[2]] }, stack))
}

/// The acting player breaking a block. True cancels the break.
pub fn on_break(host: &mut dyn ServerHost, pos: [i32; 3]) -> bool {
    let Some(p) = host.players().acting_player() else { return false };
    let Some(level) = p.entity().level(host) else { return false };
    interactions::on_break(host, p, At { level, pos })
}

pub fn server_tick(host: &mut dyn ServerHost) {
    interactions::tick(host);
    groups::tick(host);
}

pub fn player_logged_out(player: u128) {
    interactions::forget(player);
}

pub fn server_stopped() {
    interactions::server_stopped();
    groups::server_stopped();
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
        arcane_seal::register_types();
        let t = by_id("dndclasses:greater_arcane_seal").unwrap();
        let b = declaration(&*t);
        assert_eq!(b.properties.hardness, Some(-1.0));
        assert_eq!(b.default_state.get(STATE_PROPERTY).map(String::as_str), Some("sealed"));
        let shapes = b.collision_shapes.unwrap();
        assert!(shapes.values["open"].is_empty());
        assert_eq!(shapes.values["sealed"].len(), 1);
        assert_eq!(translation_key(&*t), "obstacle.dndclasses.greater_arcane_seal");
    }
}
