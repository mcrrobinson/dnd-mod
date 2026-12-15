//! A settlement guard's grudge (Java `GuardAnger`, `SettlementGuard`, and the vanilla `Angerable` they build on):
//! whom the guard is angry at and for how many more ticks. Provoking a guard (a settlement's law, or a struck
//! neighbour) turns it on the player with a shout; the grudge runs 30-50 s after the last provocation and doesn't
//! run down while the guard is fighting a player.

use mod_api::{Compound, EntityRef, LivingRef, ServerHost, Tag};

use crate::entities::common as c;

/// `GuardAnger.ANGER_TIME`: 30-50 s.
pub const ANGER_MIN: i32 = 30 * 20;
pub const ANGER_MAX: i32 = 50 * 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Anger {
    pub angry_at: Option<u128>,
    pub time: i32,
}

impl Anger {
    /// `shouldAngerAt(player)`.
    pub fn at(&self, player: u128) -> bool {
        self.angry_at == Some(player) && self.time > 0
    }

    /// `chooseRandomAngerTime` against `who`.
    pub fn set(&mut self, who: u128) {
        self.angry_at = Some(who);
        self.time = ANGER_MIN + c::rand_int(ANGER_MAX - ANGER_MIN + 1);
    }

    pub fn stop(&mut self) {
        *self = Anger::default();
    }

    /// `writeAngerToNbt`: `AngerTime` and `AngryAt` (as a vanilla int-array uuid).
    pub fn write(&self, nbt: &mut Compound) {
        nbt.insert("AngerTime".into(), Tag::Int(self.time));
        if let Some(u) = self.angry_at {
            nbt.insert("AngryAt".into(), Tag::IntArray(uuid_ints(u).to_vec()));
        }
    }

    pub fn read(nbt: &Compound) -> Self {
        let time = match nbt.get(&"AngerTime".into()) {
            Some(Tag::Int(t)) => *t,
            _ => 0,
        };
        let angry_at = match nbt.get(&"AngryAt".into()) {
            Some(Tag::IntArray(v)) if v.len() == 4 => Some(ints_uuid([v[0], v[1], v[2], v[3]])),
            _ => None,
        };
        Anger { angry_at, time }
    }
}

pub fn uuid_ints(u: u128) -> [i32; 4] {
    [
        (u >> 96) as u32 as i32,
        (u >> 64) as u32 as i32,
        (u >> 32) as u32 as i32,
        u as u32 as i32,
    ]
}

pub fn ints_uuid(v: [i32; 4]) -> u128 {
    ((v[0] as u32 as u128) << 96)
        | ((v[1] as u32 as u128) << 64)
        | ((v[2] as u32 as u128) << 32)
        | (v[3] as u32 as u128)
}

/// What the tick asks of the mob after [`tick`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AngerOutcome {
    Keep,
    /// `stopAnger`: drop the target too.
    Stopped,
}

/// Vanilla `Angerable.tickAngerLogic(world, true)`, one tick of it.
pub fn tick(host: &mut dyn ServerHost, me: EntityRef, anger: &mut Anger) -> AngerOutcome {
    let target = host
        .mob(me)
        .and_then(|m| m.target(host))
        .map(|t| t.entity());
    let target_alive = target.is_some_and(|t| c::is_alive(host, t));
    if !target_alive
        && let Some(u) = anger.angry_at
        && let Some(e) = host.entity_by_uuid(mod_api::EntityUuid(u))
        && c::as_player(host, e).is_none()
        && host.mob(e).is_some()
    {
        anger.stop();
        return AngerOutcome::Stopped;
    }
    let target_uuid = target.and_then(|t| t.known_uuid(host));
    if target.is_some()
        && target_uuid != anger.angry_at
        && let Some(u) = target_uuid
    {
        anger.set(u);
    }
    let fighting_player = target.is_some_and(|t| c::as_player(host, t).is_some());
    if anger.time > 0 && !fighting_player {
        anger.time -= 1;
        if anger.time == 0 {
            anger.stop();
            return AngerOutcome::Stopped;
        }
    }
    AngerOutcome::Keep
}

/// `SettlementGuard.provoke`: the guard turns on `player`; `shout` plays if it wasn't angry at them already.
/// True when it shouted.
pub fn provoke(
    host: &mut dyn ServerHost,
    me: EntityRef,
    anger: &mut Anger,
    player: mod_api::PlayerRef,
) -> bool {
    let shout = !anger.at(player.uuid());
    anger.set(player.uuid());
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, Some(LivingRef::new(player.entity())));
    }
    shout
}

/// `stopAnger` for a mob: no grudge and no target.
pub fn stop(host: &mut dyn ServerHost, me: EntityRef, anger: &mut Anger) {
    anger.stop();
    if let Some(mob) = host.mob(me) {
        mob.set_target(host, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_round_trip() {
        let u = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210u128;
        assert_eq!(ints_uuid(uuid_ints(u)), u);
    }

    #[test]
    fn grudge_window() {
        let mut a = Anger::default();
        a.set(7);
        assert!(a.at(7) && !a.at(8));
        assert!((ANGER_MIN..=ANGER_MAX).contains(&a.time));
        let mut nbt = Compound::new();
        a.write(&mut nbt);
        assert_eq!(Anger::read(&nbt), a);
        a.stop();
        assert!(!a.at(7));
    }
}
