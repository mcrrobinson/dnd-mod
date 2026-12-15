//! The smallest stand-ins for other packages' APIs the mobs call, so this package builds alone.
//! Each is replaced by the real module when the branches merge (d20 now delegates to the real package).

/// The mobs' view of the d20 package: saves, conditions and grapple holds, delegated to [`crate::d20`].
pub mod d20 {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use mod_api::{EntityRef, ServerHost};

    use crate::core::Ability;
    use crate::d20::conditions::{self, Condition as D20Condition};
    use crate::d20::grapple;
    use crate::d20::{Creature, saves};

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

    /// Rolls and shows a save through `d20::saves`.
    pub fn roll_save(
        host: &mut dyn ServerHost,
        target: EntityRef,
        ability: Ability,
        dc: i32,
        cx: SaveContext<'_>,
    ) -> SaveResult {
        let creature = Creature::of(host, target);
        let mut b = saves::of(creature, ability, dc)
            .source(cx.source)
            .tags(cx.tags);
        if !cx.key.is_empty() {
            b = b.label(cx.key);
        }
        if !cx.effect_key.is_empty() {
            b = b
                .on_success(cx.effect_key)
                .on_failure(format!("{}.failure", cx.effect_key).as_str());
        }
        let r = b.roll(host);
        SaveResult {
            roll: r.roll.natural,
            total: r.roll.total(),
            succeeded: r.succeeded(),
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

    fn to_d20(c: Condition) -> D20Condition {
        match c {
            Condition::Prone => D20Condition::Prone,
            Condition::Frightened => D20Condition::Frightened,
            Condition::Restrained => D20Condition::Restrained,
            Condition::Blinded => D20Condition::Blinded,
            Condition::Stunned => D20Condition::Stunned,
            Condition::Petrified => D20Condition::Petrified,
            Condition::Poisoned => D20Condition::Poisoned,
            Condition::Charmed => D20Condition::Charmed,
            Condition::Incapacitated => D20Condition::Incapacitated,
            Condition::Paralyzed => D20Condition::Paralyzed,
        }
    }

    /// `d20::conditions::of(target, condition).source(..).key(..).ticks(..).apply(..)`.
    pub fn apply_condition(
        host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: Option<EntityRef>,
        key: &str,
        ticks: i32,
    ) {
        let creature = Creature::of(host, target);
        let _ = conditions::of(creature, to_d20(condition))
            .source(host, source)
            .key(key)
            .ticks(ticks)
            .apply(host);
    }

    /// Removes the condition `source` gave (any source when None).
    pub fn remove_condition(
        host: &mut dyn ServerHost,
        target: EntityRef,
        condition: Condition,
        source: Option<EntityRef>,
    ) {
        let creature = Creature::of(host, target);
        let uuid = source.and_then(|s| s.uuid(host));
        match uuid {
            Some(u) => {
                conditions::remove_from(host, creature, to_d20(condition), Some(u));
            }
            None => {
                conditions::remove(host, creature, to_d20(condition));
            }
        }
    }

    /// A mob holding a victim, answering through [`crate::entities::grapple_holding`] and
    /// [`crate::entities::grapple_broken`].
    struct MobHolder {
        holder: EntityRef,
    }

    impl grapple::Holder for MobHolder {
        fn is_holding(&self, _host: &mut dyn ServerHost, victim: Creature) -> bool {
            crate::entities::grapple_holding(self.holder.id(), victim.entity.id())
        }

        fn break_free(&self, _host: &mut dyn ServerHost, victim: Creature) {
            crate::entities::grapple_broken(self.holder.id(), victim.entity.id());
        }

        fn entity(&self) -> Option<EntityRef> {
            Some(self.holder)
        }
    }

    static HOLDERS: Mutex<Option<HashMap<u32, Arc<dyn grapple::Holder>>>> = Mutex::new(None);

    /// One holder per mob, so a release finds the hold it made.
    fn holder_for(holder: EntityRef) -> Arc<dyn grapple::Holder> {
        let mut guard = HOLDERS.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get_or_insert_with(HashMap::new)
            .entry(holder.id())
            .or_insert_with(|| Arc::new(MobHolder { holder }) as Arc<dyn grapple::Holder>)
            .clone()
    }

    /// `d20::grapple::hold`: the victim may struggle free with jump against `dc`.
    pub fn grapple_hold(
        host: &mut dyn ServerHost,
        victim: EntityRef,
        holder: EntityRef,
        dc: i32,
        key: &str,
    ) {
        let creature = Creature::of(host, victim);
        grapple::hold(host, creature, holder_for(holder), dc, key);
    }

    /// `d20::grapple::release`.
    pub fn grapple_release(host: &mut dyn ServerHost, victim: EntityRef, holder: EntityRef) {
        let creature = Creature::of(host, victim);
        let h = holder_for(holder);
        grapple::release(host, creature, &h);
        if let Ok(mut guard) = HOLDERS.lock()
            && let Some(map) = guard.as_mut()
        {
            map.remove(&holder.id());
        }
    }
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

    /// A Dungeon Master, who neither starts nor keeps up boss fights (`dm::guard`'s cache, since this
    /// gets a read-only host).
    pub fn is_dm(_host: &dyn Host, player: PlayerRef) -> bool {
        crate::dm::guard::is_dm(player.uuid())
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
