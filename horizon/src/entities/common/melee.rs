//! A `MeleeAttackGoal` whose blow the mob's own part delivers, for mobs that override
//! `tryAttack` or the reach (`getSquaredMaxAttackDistance`): goals can't hurt other entities,
//! so the goal queues the strike and the part's tick calls [`take_strike`] and lands it.

use mod_api::{Goal, GoalContext, GoalFlags};

use crate::entities::common::{self as c, Brains};

#[derive(Clone, Debug, Default)]
struct State {
    next_attack: i64,
    strike: Option<u32>,
}

static STATE: Brains<State> = Brains::new();

/// The 1.19.4 default reach: (2 × width)² + the target's width.
pub fn vanilla_reach(width: f64, target_width: f64) -> f64 {
    (width * 2.0) * (width * 2.0) + target_width
}

pub struct MeleeGoal {
    pub name: &'static str,
    pub speed: f64,
    /// Keeps chasing a target it can't see (`pauseWhenMobIdle` false).
    pub follow_unseen: bool,
    /// Squared reach from the mob's and target's widths.
    pub reach: fn(f64, f64) -> f64,
    /// Ticks between blows (vanilla 20).
    pub interval: i64,
    /// Extra condition to run (the mob isn't stunned, felled, ...).
    pub can_fight: fn(u32) -> bool,
    repath: i32,
}

impl MeleeGoal {
    pub const fn new(name: &'static str, speed: f64, follow_unseen: bool) -> Self {
        Self {
            name,
            speed,
            follow_unseen,
            reach: vanilla_reach,
            interval: 20,
            can_fight: |_| true,
            repath: 0,
        }
    }
}

/// The target the goal swung at since the last call, if any.
pub fn take_strike(mob: u32) -> Option<u32> {
    STATE.with(mob, |s| s.strike.take())
}

pub fn forget(mob: u32) {
    STATE.forget(mob);
}

pub fn clear() {
    STATE.clear();
}

impl Goal for MeleeGoal {
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn name(&self) -> &'static str {
        self.name
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob();
        let host = cx.host();
        (self.can_fight)(mob.entity().id())
            && mob
                .target(host)
                .is_some_and(|t| t.alive(host).unwrap_or(false))
    }
    fn can_continue(&mut self, cx: &mut GoalContext<'_>) -> bool {
        self.can_use(cx)
    }
    fn start(&mut self, _cx: &mut GoalContext<'_>) {
        self.repath = 0;
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation();
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        let mob = cx.mob();
        let me = mob.entity();
        let host = cx.host();
        let Some(target) = mob.target(host) else {
            return;
        };
        let t = target.entity();
        let (Some(a), Some(b)) = (me.position(host), t.position(host)) else {
            return;
        };
        let w = me.dimensions(host).map(|d| d[0]).unwrap_or(0.6);
        let tw = t.dimensions(host).map(|d| d[0]).unwrap_or(0.6);
        let d = c::dist_sq(a, b);
        let seen = mob.living().has_line_of_sight(host, t).unwrap_or(false);
        let now = me.level(host).and_then(|l| l.game_time(host)).unwrap_or(0);
        if let Some(eye) = t.eye_position(cx.host()) {
            cx.look_at(eye);
        }
        self.repath -= 1;
        if (seen || self.follow_unseen) && self.repath <= 0 {
            self.repath = 4 + (d.sqrt() as i32).min(10);
            cx.move_to(b, self.speed);
        }
        let reach = (self.reach)(w, tw);
        let interval = self.interval;
        STATE.with(me.id(), |s| {
            if d <= reach && now >= s.next_attack && seen {
                s.next_attack = now + interval;
                s.strike = Some(t.id());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_reach_matches_1_19_4() {
        assert!((vanilla_reach(0.6, 0.6) - 2.04).abs() < 1e-9);
    }
}
