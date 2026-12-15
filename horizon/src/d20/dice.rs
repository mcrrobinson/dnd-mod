//! The d20 itself (Java `D20`, `Advantage`, `RollKind`): roll one die (two with advantage or
//! disadvantage), add a modifier and beat a DC. A natural 20 always succeeds and a natural 1 always
//! fails. Most callers go through `d20::checks` / `d20::saves`, which fill the modifier and advantage
//! from the character sheet; [`RollBuilder`] is the raw builder for anything else (death saves, DM
//! flat rolls, attacks).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};

use mod_api::ServerHost;

use crate::core::Ability;

use super::Creature;
use super::label::Label;

/// What a d20 roll is for. Decides which sheet bonuses and advantage filters apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RollKind {
    /// Ability or skill check against a DC.
    Check,
    Save,
    Attack,
    /// Death saving throw (flat d20 vs 10).
    Death,
    /// Lore check on a creature.
    Study,
    /// A plain d20 with no sheet bonus (DM "flat" rolls).
    Flat,
}

impl RollKind {
    pub const ALL: [RollKind; 6] = [
        RollKind::Check,
        RollKind::Save,
        RollKind::Attack,
        RollKind::Death,
        RollKind::Study,
        RollKind::Flat,
    ];

    pub fn ordinal(self) -> i32 {
        Self::ALL.iter().position(|k| *k == self).unwrap_or(0) as i32
    }

    pub fn from_ordinal(n: i32) -> RollKind {
        Self::ALL
            .get(n as usize)
            .copied()
            .unwrap_or(RollKind::Check)
    }
}

/// Advantage rolls 2d20 and keeps the higher, disadvantage keeps the lower.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Advantage {
    #[default]
    Normal,
    Advantage,
    Disadvantage,
}

impl Advantage {
    /// 5e: any amount of advantage and disadvantage together cancel to a straight roll.
    pub fn resolve(advantages: u32, disadvantages: u32) -> Advantage {
        match (advantages > 0, disadvantages > 0) {
            (true, false) => Advantage::Advantage,
            (false, true) => Advantage::Disadvantage,
            _ => Advantage::Normal,
        }
    }

    pub fn ordinal(self) -> i32 {
        match self {
            Advantage::Normal => 0,
            Advantage::Advantage => 1,
            Advantage::Disadvantage => 2,
        }
    }

    pub fn from_ordinal(n: i32) -> Advantage {
        match n {
            1 => Advantage::Advantage,
            2 => Advantage::Disadvantage,
            _ => Advantage::Normal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    Success,
    Failure,
    /// Natural 20 (or the top of an extended crit range).
    Critical,
    /// Natural 1.
    Fumble,
}

impl Outcome {
    /// The HUD colour for this outcome (the dice HUD and the save lane), RGB.
    pub fn color(self) -> u32 {
        match self {
            Outcome::Success => 0x55FF55,
            Outcome::Failure => 0xFF6655,
            Outcome::Critical => 0xFFD23F,
            Outcome::Fumble => 0xC02030,
        }
    }

    /// `dndclasses:dice.<outcome>` sound event id.
    pub fn sound(self) -> &'static str {
        match self {
            Outcome::Success => "dndclasses:dice.success",
            Outcome::Failure => "dndclasses:dice.failure",
            Outcome::Critical => "dndclasses:dice.critical",
            Outcome::Fumble => "dndclasses:dice.fumble",
        }
    }

    pub fn succeeded(self) -> bool {
        matches!(self, Outcome::Success | Outcome::Critical)
    }

    pub fn id(self) -> &'static str {
        match self {
            Outcome::Success => "success",
            Outcome::Failure => "failure",
            Outcome::Critical => "critical",
            Outcome::Fumble => "fumble",
        }
    }

    pub fn translation_key(self) -> String {
        format!("skill.dndclasses.outcome.{}", self.id())
    }

    pub fn ordinal(self) -> i32 {
        match self {
            Outcome::Success => 0,
            Outcome::Failure => 1,
            Outcome::Critical => 2,
            Outcome::Fumble => 3,
        }
    }

    pub fn from_ordinal(n: i32) -> Outcome {
        match n {
            1 => Outcome::Failure,
            2 => Outcome::Critical,
            3 => Outcome::Fumble,
            _ => Outcome::Success,
        }
    }
}

/// Where the client draws a roll.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Display {
    /// The big panel under the crosshair.
    #[default]
    Main,
    /// The compact saving-throw rows beside the crosshair.
    SaveLane,
    /// Logged but never sent (non-player and passive rolls).
    Silent,
}

impl Display {
    pub fn ordinal(self) -> i32 {
        match self {
            Display::Main => 0,
            Display::SaveLane => 1,
            Display::Silent => 2,
        }
    }

    pub fn from_ordinal(n: i32) -> Display {
        match n {
            1 => Display::SaveLane,
            2 => Display::Silent,
            _ => Display::Main,
        }
    }
}

/// Roll flag: show the player their total but not the DC or the outcome (secret DM rolls).
pub const FLAG_SECRET: i32 = 1;

/// Labels of the original checks.
pub const LOCKPICKING: &str = "skill.dndclasses.lockpicking";
pub const PERSUASION: &str = "skill.dndclasses.persuasion";
pub const ATTACK: &str = "skill.dndclasses.attack";
pub const DISARM: &str = "skill.dndclasses.disarm";
pub const REMOVE_CURSE: &str = "skill.dndclasses.remove_curse";

/// A named part of the modifier, shown on the HUD ("+2 assist"). Already included in `modifier`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bonus {
    pub label: Label,
    pub amount: i32,
}

/// A rolled d20 (Java `D20.Roll`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Roll {
    /// Shown as the HUD title.
    pub label: Label,
    /// The ability behind the roll, or None (attacks, flat rolls).
    pub ability: Option<Ability>,
    pub kind: RollKind,
    /// The die that counts (0 for an auto-fail).
    pub natural: i32,
    /// The other die with advantage or disadvantage (dropped), 0 for a single die.
    pub natural2: i32,
    pub mode: Advantage,
    /// How many natural 1s were rerolled (Halfling Lucky).
    pub rerolled: i32,
    /// Everything added to the natural, bonuses included.
    pub modifier: i32,
    pub bonuses: Vec<Bonus>,
    /// 0 for rolls without a target number (attack rolls).
    pub dc: i32,
    pub outcome: Outcome,
    pub display: Display,
    pub flags: i32,
}

impl Roll {
    pub fn total(&self) -> i32 {
        self.natural + self.modifier
    }

    pub fn secret(&self) -> bool {
        self.flags & FLAG_SECRET != 0
    }

    pub fn succeeded(&self) -> bool {
        self.outcome.succeeded()
    }

    pub fn with_display(mut self, display: Display) -> Roll {
        self.display = display;
        self
    }

    /// `[D20] <name> <label> <natural>[ (<other> adv|dis)][ [rerolled 1]] <+mod> = <total>[ vs DC <dc>] -> <OUTCOME>`.
    pub fn log_line(&self, name: &str) -> String {
        let mut line = format!(
            "[D20] {} {} {}",
            name,
            self.label.key_or_text(),
            self.natural
        );
        if self.natural2 > 0 {
            let word = if self.mode == Advantage::Advantage {
                "adv"
            } else {
                "dis"
            };
            line.push_str(&format!(" ({} {})", self.natural2, word));
        }
        if self.rerolled > 0 {
            line.push_str(" [rerolled 1]");
        }
        line.push_str(&format!(" {:+} = {}", self.modifier, self.total()));
        if self.dc > 0 {
            line.push_str(&format!(" vs DC {}", self.dc));
        }
        line.push_str(&format!(" -> {}", self.outcome.id().to_ascii_uppercase()));
        line
    }
}

// ---------------------------------------------------------------- randomness

/// SplitMix64: dice don't need vanilla's random order, only a fair, cheap stream. Seeded from the clock
/// on first use, so every server start rolls differently.
static RNG: AtomicU64 = AtomicU64::new(0);

fn next_u64() -> u64 {
    if RNG.load(Ordering::Relaxed) == 0 {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        let _ = RNG.compare_exchange(0, seed | 1, Ordering::Relaxed, Ordering::Relaxed);
    }
    let mut z = RNG
        .fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed)
        .wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A uniform integer in `0..bound` (bound > 0).
pub fn random_below(bound: u32) -> u32 {
    debug_assert!(bound > 0);
    (((next_u64() >> 32) * u64::from(bound)) >> 32) as u32
}

/// `n` dice of `sides` summed (`dice(1, 4)` is 1d4).
pub fn dice(n: u32, sides: u32) -> i32 {
    (0..n).map(|_| 1 + random_below(sides.max(1)) as i32).sum()
}

/// Rigged naturals per creature UUID for tests (`/dndclass forceroll`); used before any random roll.
static FORCED: Mutex<Option<HashMap<u128, VecDeque<i32>>>> = Mutex::new(None);

/// One natural d20: the next rigged value if any, else random.
pub fn d20(roller: u128) -> i32 {
    if let Ok(mut forced) = FORCED.lock()
        && let Some(map) = forced.as_mut()
        && let Some(queue) = map.get_mut(&roller)
        && let Some(n) = queue.pop_front()
    {
        if queue.is_empty() {
            map.remove(&roller);
        }
        return n;
    }
    1 + random_below(20) as i32
}

/// Rigs the creature's next naturals (each 1-20), in order.
pub fn force(roller: u128, naturals: &[i32]) {
    if let Ok(mut forced) = FORCED.lock() {
        forced
            .get_or_insert_with(HashMap::new)
            .entry(roller)
            .or_default()
            .extend(naturals.iter().copied());
    }
}

/// Drops any rigged rolls; returns how many were left.
pub fn clear_forced(roller: u128) -> usize {
    FORCED
        .lock()
        .ok()
        .and_then(|mut f| f.as_mut().and_then(|m| m.remove(&roller)))
        .map_or(0, |q| q.len())
}

// ---------------------------------------------------------------- hooks other packages register

/// Something that can give a failed roll a second try (the Fiend Warlock's Dark One's Own Luck). Asked
/// for each failed check or save with a DC and each fumble of a player; returning a reason uses it up.
pub type RerollFn = fn(&mut dyn ServerHost, u128, RollKind, Outcome) -> Option<String>;
/// A source of a wider fumble range (the Ill Omen curse: 1-2); returns the highest natural that fumbles.
pub type FumbleRangeFn = fn(&mut dyn ServerHost, Creature, RollKind) -> i32;

static REROLLS: RwLock<Vec<RerollFn>> = RwLock::new(Vec::new());
static FUMBLE_RANGES: RwLock<Vec<FumbleRangeFn>> = RwLock::new(Vec::new());

pub fn register_reroll(f: RerollFn) {
    if let Ok(mut v) = REROLLS.write() {
        v.push(f);
    }
}

/// Registers a fumble-range source. It gets the roll's kind, so a source can widen only attacks
/// (Great Weapon Master's Power Attack: 1-4).
pub fn register_fumble_range(f: FumbleRangeFn) {
    if let Ok(mut v) = FUMBLE_RANGES.write() {
        v.push(f);
    }
}

/// The highest natural that fumbles for this roller on this kind of roll: 1 unless a source widens it.
pub fn fumble_range(host: &mut dyn ServerHost, roller: Creature, kind: RollKind) -> i32 {
    let sources = FUMBLE_RANGES.read().map(|v| v.clone()).unwrap_or_default();
    sources
        .into_iter()
        .fold(1, |range, f| range.max(f(host, roller, kind)))
}

fn claim_reroll(
    host: &mut dyn ServerHost,
    player: u128,
    kind: RollKind,
    outcome: Outcome,
) -> Option<String> {
    let rerolls = REROLLS.read().map(|v| v.clone()).unwrap_or_default();
    rerolls
        .into_iter()
        .find_map(|f| f(host, player, kind, outcome))
}

/// Players whose next roll is a wished natural 20 (the Deck of Many Things' Moon).
static WISH_NEXT: Mutex<Option<HashSet<u128>>> = Mutex::new(None);
/// Game time of each player's last wished roll, so effects keyed on a natural 20 can tell (Vorpal).
static LAST_WISH: Mutex<Option<HashMap<u128, i64>>> = Mutex::new(None);

/// Makes the player's next d20 roll a natural 20. A reroll source calls it from its claim, so the second
/// roll is the wished one.
pub fn wish_next(player: u128) {
    if let Ok(mut w) = WISH_NEXT.lock() {
        w.get_or_insert_with(HashSet::new).insert(player);
    }
}

fn consume_wish(host: &mut dyn ServerHost, roller: Creature) -> bool {
    let Some(uuid) = roller.uuid(host) else {
        return false;
    };
    let had = WISH_NEXT
        .lock()
        .ok()
        .and_then(|mut w| w.as_mut().map(|s| s.remove(&uuid)))
        .unwrap_or(false);
    if had && let Ok(mut last) = LAST_WISH.lock() {
        last.get_or_insert_with(HashMap::new)
            .insert(uuid, roller.game_time(host));
    }
    had
}

/// Whether the roller's d20 roll this tick was a wish rather than a real die (the Vorpal Sword's natural 20
/// checks it).
pub fn wished_this_tick(host: &mut dyn ServerHost, roller: Creature) -> bool {
    let Some(uuid) = roller.uuid(host) else {
        return false;
    };
    let now = roller.game_time(host);
    LAST_WISH
        .lock()
        .ok()
        .and_then(|l| l.as_ref().and_then(|m| m.get(&uuid).copied()))
        == Some(now)
}

// ---------------------------------------------------------------- the builder

/// A raw roll builder (Java `D20.Builder`). `checks::skill` and friends fill one in from the sheet.
#[derive(Clone, Debug)]
pub struct RollBuilder {
    roller: Creature,
    label: Label,
    ability: Option<Ability>,
    kind: RollKind,
    modifier: i32,
    bonuses: Vec<Bonus>,
    dc: i32,
    advantages: u32,
    disadvantages: u32,
    crit_range: i32,
    reroll_natural_ones: bool,
    display: Display,
    flags: i32,
    taken: i32,
}

impl RollBuilder {
    pub fn new(roller: Creature) -> Self {
        RollBuilder {
            roller,
            label: Label::literal("d20"),
            ability: None,
            kind: RollKind::Check,
            modifier: 0,
            bonuses: Vec::new(),
            dc: 0,
            advantages: 0,
            disadvantages: 0,
            crit_range: 20,
            reroll_natural_ones: false,
            display: Display::Main,
            flags: 0,
            taken: 0,
        }
    }

    pub fn roller(&self) -> Creature {
        self.roller
    }

    pub fn label(mut self, label: impl Into<Label>) -> Self {
        self.label = label.into();
        self
    }

    pub fn ability(mut self, ability: Option<Ability>) -> Self {
        self.ability = ability;
        self
    }

    pub fn kind(mut self, kind: RollKind) -> Self {
        self.kind = kind;
        self
    }

    /// The base modifier (replaces any earlier one; bonuses are kept).
    pub fn modifier(mut self, modifier: i32) -> Self {
        self.modifier = modifier;
        self
    }

    /// Adds a named bonus on top of the modifier ("+2 assist").
    pub fn bonus(mut self, label: impl Into<Label>, amount: i32) -> Self {
        self.bonuses.push(Bonus {
            label: label.into(),
            amount,
        });
        self
    }

    pub fn dc(mut self, dc: i32) -> Self {
        self.dc = dc;
        self
    }

    /// Adds one source of advantage. Advantage and disadvantage cancel out (5e).
    pub fn advantage(mut self) -> Self {
        self.advantages += 1;
        self
    }

    pub fn disadvantage(mut self) -> Self {
        self.disadvantages += 1;
        self
    }

    pub fn advantage_if(self, condition: bool) -> Self {
        if condition { self.advantage() } else { self }
    }

    pub fn disadvantage_if(self, condition: bool) -> Self {
        if condition { self.disadvantage() } else { self }
    }

    /// Adds a source of advantage or disadvantage (Normal adds nothing).
    pub fn mode(self, mode: Advantage) -> Self {
        match mode {
            Advantage::Advantage => self.advantage(),
            Advantage::Disadvantage => self.disadvantage(),
            Advantage::Normal => self,
        }
    }

    /// The lowest natural that is a Critical (attacks: the sheet's crit range).
    pub fn crit_range(mut self, lowest: i32) -> Self {
        self.crit_range = lowest;
        self
    }

    pub fn reroll_natural_ones(mut self, reroll: bool) -> Self {
        self.reroll_natural_ones = reroll;
        self
    }

    pub fn display(mut self, display: Display) -> Self {
        self.display = display;
        self
    }

    pub fn flags(mut self, flags: i32) -> Self {
        self.flags |= flags;
        self
    }

    pub fn secret(self) -> Self {
        self.flags(FLAG_SECRET)
    }

    /// "Take" a natural instead of rolling (20 for an obstacle you take your time over). No die is
    /// rolled, advantage and rerolls don't apply, and it is never a Critical or Fumble.
    pub fn take(mut self, natural: i32) -> Self {
        self.taken = natural;
        self
    }

    fn total(&self) -> i32 {
        self.modifier + self.bonuses.iter().map(|b| b.amount).sum::<i32>()
    }

    fn make(
        &self,
        natural: i32,
        natural2: i32,
        mode: Advantage,
        rerolled: i32,
        outcome: Outcome,
    ) -> Roll {
        Roll {
            label: self.label.clone(),
            ability: self.ability,
            kind: self.kind,
            natural,
            natural2,
            mode,
            rerolled,
            modifier: self.total(),
            bonuses: self.bonuses.clone(),
            dc: self.dc,
            outcome,
            display: self.display,
            flags: self.flags,
        }
    }

    /// Rolls (not shown: pass it to `hud::show`). A failed check or save with a DC, or a fumble, may be
    /// rolled again once if a registered reroll claims it; the second roll stands.
    pub fn roll(&self, host: &mut dyn ServerHost) -> Roll {
        let mut roll = self.roll_once(host);
        if self.taken <= 0
            && !roll.succeeded()
            && (roll.dc > 0 || roll.outcome == Outcome::Fumble)
            && let Some(player) = self.roller.player
            && claim_reroll(host, player, roll.kind, roll.outcome).is_some()
        {
            roll = self.roll_once(host);
        }
        roll
    }

    fn roll_once(&self, host: &mut dyn ServerHost) -> Roll {
        if self.taken > 0 {
            let outcome = if self.dc <= 0 || self.taken + self.total() >= self.dc {
                Outcome::Success
            } else {
                Outcome::Failure
            };
            return self.make(self.taken, 0, Advantage::Normal, 0, outcome);
        }
        let fumble = fumble_range(host, self.roller, self.kind);
        if consume_wish(host, self.roller) {
            let outcome = if 20 <= fumble {
                Outcome::Fumble
            } else {
                Outcome::Critical
            };
            return self.make(20, 0, Advantage::Normal, 0, outcome);
        }
        let key = self.roller.uuid(host).unwrap_or(0);
        let mode = Advantage::resolve(self.advantages, self.disadvantages);
        let dice = DiceResult::roll(|| d20(key), mode, self.reroll_natural_ones);
        let outcome = judge(dice.natural, self.total(), self.dc, self.crit_range, fumble);
        self.make(dice.natural, dice.natural2, mode, dice.rerolled, outcome)
    }
}

/// The dice part of a roll, pure so it can be tested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiceResult {
    pub natural: i32,
    pub natural2: i32,
    pub rerolled: i32,
}

impl DiceResult {
    pub fn roll(mut die: impl FnMut() -> i32, mode: Advantage, reroll_ones: bool) -> DiceResult {
        let mut rerolled = 0;
        let mut one = || {
            let mut n = die();
            if reroll_ones && n == 1 {
                n = die();
                rerolled += 1;
            }
            n
        };
        let a = one();
        if mode == Advantage::Normal {
            return DiceResult {
                natural: a,
                natural2: 0,
                rerolled,
            };
        }
        let b = one();
        let natural = if mode == Advantage::Advantage {
            a.max(b)
        } else {
            a.min(b)
        };
        let natural2 = if natural == a { b } else { a };
        DiceResult {
            natural,
            natural2,
            rerolled,
        }
    }
}

/// Fumble, crit, then the total against the DC (no DC: a success).
pub fn judge(natural: i32, modifier: i32, dc: i32, crit_range: i32, fumble_range: i32) -> Outcome {
    if natural <= fumble_range {
        Outcome::Fumble
    } else if natural >= crit_range {
        Outcome::Critical
    } else if dc > 0 {
        if natural + modifier >= dc {
            Outcome::Success
        } else {
            Outcome::Failure
        }
    } else {
        Outcome::Success
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advantage_cancels() {
        assert_eq!(Advantage::resolve(1, 0), Advantage::Advantage);
        assert_eq!(Advantage::resolve(0, 3), Advantage::Disadvantage);
        assert_eq!(Advantage::resolve(2, 1), Advantage::Normal);
        assert_eq!(Advantage::resolve(0, 0), Advantage::Normal);
    }

    #[test]
    fn judge_rules() {
        assert_eq!(judge(1, 50, 10, 20, 1), Outcome::Fumble);
        assert_eq!(judge(20, -10, 30, 20, 1), Outcome::Critical);
        assert_eq!(judge(19, 0, 30, 19, 1), Outcome::Critical);
        assert_eq!(judge(10, 4, 14, 20, 1), Outcome::Success);
        assert_eq!(judge(10, 3, 14, 20, 1), Outcome::Failure);
        assert_eq!(judge(2, 0, 0, 20, 2), Outcome::Fumble);
        assert_eq!(judge(5, 0, 0, 20, 1), Outcome::Success);
    }

    #[test]
    fn dice_advantage_keeps_higher() {
        let mut seq = [5, 17].into_iter();
        let r = DiceResult::roll(|| seq.next().unwrap(), Advantage::Advantage, false);
        assert_eq!(
            r,
            DiceResult {
                natural: 17,
                natural2: 5,
                rerolled: 0
            }
        );
        let mut seq = [5, 17].into_iter();
        let r = DiceResult::roll(|| seq.next().unwrap(), Advantage::Disadvantage, false);
        assert_eq!(
            r,
            DiceResult {
                natural: 5,
                natural2: 17,
                rerolled: 0
            }
        );
    }

    #[test]
    fn lucky_rerolls_each_die_once() {
        let mut seq = [1, 1, 1, 9].into_iter();
        let r = DiceResult::roll(|| seq.next().unwrap(), Advantage::Advantage, true);
        assert_eq!(
            r,
            DiceResult {
                natural: 9,
                natural2: 1,
                rerolled: 2
            }
        );
    }

    #[test]
    fn forced_rolls_come_first() {
        force(42, &[20, 1]);
        assert_eq!(d20(42), 20);
        assert_eq!(d20(42), 1);
        let n = d20(42);
        assert!((1..=20).contains(&n));
        force(43, &[3, 4]);
        assert_eq!(clear_forced(43), 2);
    }

    #[test]
    fn random_is_in_range() {
        for _ in 0..1000 {
            assert!(random_below(20) < 20);
        }
        assert!((3..=12).contains(&dice(3, 4)));
    }
}
