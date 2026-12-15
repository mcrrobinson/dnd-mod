//! The smallest stand-ins for other packages' APIs the mobs call, so this package builds alone.
//! Each is replaced by the real module when the branches merge.

/// TODO(merge): d20 — `d20::saves`, `d20::conditions`, `d20::grapple`.
pub mod d20 {
    use mod_api::{EntityRef, ServerHost};

    use crate::core::Ability;

    /// What a save is for (Java `MobSaveInfo.Entry` + `SavingThrow` builder): the lang keys the
    /// lane shows and the tags advantage filters read.
    #[derive(Clone, Copy, Debug)]
    pub struct SaveContext<'a> {
        /// `save.dndclasses.owlbear_hug`.
        pub key: &'a str,
        /// `save.dndclasses.effect.owlbear_hug` (`.failure` appended on a failure).
        pub effect_key: &'a str,
        pub source: Option<EntityRef>,
        pub tags: &'a [&'a str],
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct SaveResult {
        pub roll: i32,
        pub total: i32,
        pub succeeded: bool,
    }

    /// TODO(merge): d20 — `d20::saves::roll_save`. Until then a plain d20 against the DC with no
    /// modifier, from the mobs' random, so the mobs' grabs and shoves still resolve.
    pub fn roll_save(
        host: &mut dyn ServerHost,
        target: EntityRef,
        _ability: Ability,
        dc: i32,
        _cx: SaveContext<'_>,
    ) -> SaveResult {
        let _ = (host, target);
        let roll = crate::entities::common::rand_int(20) + 1;
        SaveResult {
            roll,
            total: roll,
            succeeded: roll >= dc,
        }
    }

    /// Java `Condition` in sync-bit order.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Condition {
        Prone,
        Frightened,
        Restrained,
        Blinded,
        Stunned,
        Petrified,
        Poisoned,
        Charmed,
        Incapacitated,
        Paralyzed,
    }

    /// TODO(merge): d20 — `d20::conditions::apply(host, target, condition, source, key, ticks)`.
    pub fn apply_condition(
        _host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: Option<EntityRef>,
        key: &str,
        ticks: i32,
    ) {
        log::debug!(
            "[dndclasses] condition {condition:?} on {} from {:?} ({key}, {ticks} ticks): d20 not merged",
            target.id(),
            source.map(EntityRef::id)
        );
    }

    /// TODO(merge): d20 — `d20::conditions::remove(host, target, condition, source)`.
    pub fn remove_condition(
        _host: &mut dyn ServerHost,
        _target: EntityRef,
        _condition: Condition,
        _source: Option<EntityRef>,
    ) {
    }

    /// TODO(merge): d20 — `d20::grapple::hold(host, victim, holder, dc, lang_key)` (Java
    /// `Grapple.hold`): the victim may struggle free with jump against `dc`; when it does the d20
    /// package calls back [`crate::entities::grapple_broken`].
    pub fn grapple_hold(
        _host: &mut dyn ServerHost,
        _victim: EntityRef,
        _holder: EntityRef,
        _dc: i32,
        _key: &str,
    ) {
    }

    /// TODO(merge): d20 — `d20::grapple::release(host, victim, holder)`.
    pub fn grapple_release(_host: &mut dyn ServerHost, _victim: EntityRef, _holder: EntityRef) {}
}

/// TODO(merge): systems — `systems::party`.
pub mod systems {
    use mod_api::{Host, PlayerRef};

    /// TODO(merge): systems — `systems::party::members(host, player)`: the player's party,
    /// themselves included. Until then everyone is their own party.
    pub fn party_members(_host: &dyn Host, player: PlayerRef) -> Vec<PlayerRef> {
        vec![player]
    }

    /// TODO(merge): systems — `systems::downed::is(host, player)`: the player is Downed
    /// (crawling, making death saves). Until then nobody is.
    pub fn is_downed(_host: &dyn Host, _player: PlayerRef) -> bool {
        false
    }

    /// TODO(merge): dm — `dm::is_dm(host, player)`: a Dungeon Master, who neither starts nor
    /// keeps up boss fights. Until then nobody is.
    pub fn is_dm(_host: &dyn Host, _player: PlayerRef) -> bool {
        false
    }
}

pub mod faction {
    use mod_api::{EntityRef, Host, PlayerRef};

    /// TODO(merge): faction — `faction::tier_effects::goblin_may_target(host, goblin, player,
    /// engaged)` (Java `TierEffects.goblinMayTarget`): Hostile standing, provoked, or Unfriendly and
    /// engaged or within parley range. Until then every player is fair game.
    pub fn goblin_may_target(
        _host: &dyn Host,
        _goblin: EntityRef,
        _player: PlayerRef,
        _engaged: bool,
    ) -> bool {
        true
    }
}
