//! The rune-pillar puzzle (Java `PuzzleState`, `PuzzleRooms`, `RuneBlock`). The room's ward holds the
//! answer and progress; the rune blocks call in here when turned or studied, and the ward ticks it.
//!
//! - Every pillar right: the exit seal opens at once, the room counts as cleared and everyone in it gets the
//!   cleared-room class XP.
//! - All four pillars turned within `ATTEMPT_WINDOW` ticks of each other, then left alone for `SETTLE_TICKS`,
//!   and still wrong: the flame vents burn everyone in the room (4 + 2 per tier over I, Dex save for half)
//!   and the pillars shuffle. The answer stays the same.
//! - Sneak-use a rune with an empty hand: one Investigation or Arcana check per player per reset, against the
//!   trap DC, to read the defaced mural.
//! - When the dungeon resets the puzzle is unsolved again: the exit reseals, the pillars shuffle and the
//!   lectern gets its book back.

use std::collections::{BTreeSet, HashMap};
use std::sync::{LazyLock, Mutex};

use mod_api::{Compound, InteractionResult, LevelRef, PlayerRef, ServerHost, SoundSource, Tag, Text, UseItemOnEvent, UseWithoutItemEvent};

use super::state::{self, DungeonState, RoomRole, RoomState};
use super::ward::{self, Ward, positions, put_positions, tag_pos, pos_tag};
use super::access;
use crate::core::{Ability, nbt};
use crate::quest::util::{self, Color, PlayerId, TextExt, tr};

pub const RUNE_BLOCK: &str = "dndclasses:rune_block";
pub const FLAME_VENT: &str = "dndclasses:flame_vent";
pub const PILLARS: usize = 4;
/// A solution slot any glyph satisfies.
pub const FREE: i32 = -1;
/// All four pillars turned within 5 s of each other counts as an answer...
pub const ATTEMPT_WINDOW: i64 = 100;
/// ...once nobody has turned one for 2 s.
pub const SETTLE_TICKS: i64 = 40;
/// Turns older than this are forgotten.
const FORGET_TICKS: i64 = 200;
pub const BURN_TICKS: i64 = 30;
pub const FIRE_SECONDS: i32 = 3;

pub const GLYPHS: [&str; 6] = ["sun", "moon", "eye", "flame", "crown", "skull"];

pub fn glyph_id(index: i32) -> &'static str {
    GLYPHS[index.rem_euclid(6) as usize]
}

pub fn glyph_text(index: i32) -> Text {
    tr(format!("puzzle.dndclasses.glyph.{}", glyph_id(index)), vec![])
}

/// A puzzle room's answer and progress, kept in the room's ward.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PuzzleState {
    pub solution: [i32; PILLARS],
    pub defaced: usize,
    pub pillars: Vec<[i32; 3]>,
    pub seal: Vec<[i32; 3]>,
    pub vents: Vec<[i32; 3]>,
    pub lectern: Option<[i32; 3]>,
    pub solved: bool,
    pub resets_seen: i32,
    pub wrong_answers: i32,
    pub studied: BTreeSet<PlayerId>,
}

impl PuzzleState {
    pub fn matches(&self, glyphs: &[i32; PILLARS]) -> bool {
        (0..PILLARS).all(|i| self.solution[i] == FREE || glyphs[i] == self.solution[i])
    }

    pub fn defaced_glyph(&self) -> i32 {
        self.solution[self.defaced.min(PILLARS - 1)]
    }

    pub fn pillar_at(&self, pos: [i32; 3]) -> Option<usize> {
        self.pillars.iter().position(|p| *p == pos)
    }

    /// Glyphs to start the pillars on (or shuffle them to): random, but never already the answer.
    pub fn shuffled(&self, mut next_int: impl FnMut(i32) -> i32) -> [i32; PILLARS] {
        loop {
            let mut glyphs = [0; PILLARS];
            for g in &mut glyphs {
                *g = next_int(6);
            }
            if !self.matches(&glyphs) {
                return glyphs;
            }
        }
    }

    pub fn to_nbt(&self) -> Compound {
        let mut c = Compound::new();
        c.insert("Solution".into(), Tag::IntArray(self.solution.to_vec()));
        nbt::put_int(&mut c, "Defaced", self.defaced as i32);
        put_positions(&mut c, "Pillars", &self.pillars);
        put_positions(&mut c, "Seal", &self.seal);
        put_positions(&mut c, "Vents", &self.vents);
        if let Some(l) = self.lectern {
            c.insert("Lectern".into(), pos_tag(l));
        }
        nbt::put_int(&mut c, "Solved", i32::from(self.solved));
        nbt::put_int(&mut c, "ResetsSeen", self.resets_seen);
        nbt::put_int(&mut c, "WrongAnswers", self.wrong_answers);
        c.insert("Studied".into(), Tag::List(self.studied.iter().map(|u| ward::uuid_tag(*u)).collect()));
        c
    }

    pub fn from_nbt(c: &Compound) -> Self {
        let solution = match c.get(&"Solution".into()) {
            Some(Tag::IntArray(a)) if a.len() == PILLARS => [a[0], a[1], a[2], a[3]],
            _ => [0, 1, 2, 3],
        };
        Self {
            solution,
            defaced: nbt::int_or(c, "Defaced", 0).clamp(0, PILLARS as i32 - 1) as usize,
            pillars: positions(c, "Pillars"),
            seal: positions(c, "Seal"),
            vents: positions(c, "Vents"),
            lectern: c.get(&"Lectern".into()).and_then(tag_pos),
            solved: nbt::int_or(c, "Solved", 0) != 0,
            resets_seen: nbt::int_or(c, "ResetsSeen", 0),
            wrong_answers: nbt::int_or(c, "WrongAnswers", 0),
            studied: match c.get(&"Studied".into()) {
                Some(Tag::List(l)) => l.iter().filter_map(ward::tag_uuid).collect(),
                _ => BTreeSet::new(),
            },
        }
    }
}

/// "sun, moon, (any), skull" for /dungeon info.
pub fn describe(glyphs: &[i32; PILLARS]) -> String {
    glyphs.iter().map(|g| if *g == FREE { "(any)".to_owned() } else { glyph_id(*g).to_owned() }).collect::<Vec<_>>().join(", ")
}

/// Not saved: when each pillar was last turned (0 = not since the last attempt), and until when the vents
/// burn after a wrong answer, by ward position.
#[derive(Default)]
struct Touches {
    touched: [i64; PILLARS],
    burn_until: i64,
}

type TouchMap = HashMap<(String, [i32; 3]), Touches>;

static TOUCHES: LazyLock<Mutex<TouchMap>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn touches<R>(dim: &str, ward: [i32; 3], f: impl FnOnce(&mut Touches) -> R) -> R {
    let mut all = TOUCHES.lock().unwrap_or_else(|e| e.into_inner());
    f(all.entry((dim.to_owned(), ward)).or_default())
}

fn last_touch(t: &Touches) -> i64 {
    t.touched.iter().copied().max().unwrap_or(0)
}

fn all_touched_within(t: &Touches, window: i64) -> bool {
    let last = last_touch(t);
    t.touched.iter().all(|&x| x != 0 && last - x <= window)
}

// ------------------------------------------------------------------ the ward's tick

/// Every ward check, whether or not anyone is inside.
#[allow(clippy::too_many_arguments)]
pub fn tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dim: &str,
    ward: &mut Ward,
    puzzle: &mut PuzzleState,
    dungeon: &DungeonState,
    _inside: &[PlayerRef],
    now: i64,
) {
    if !puzzle.pillars.iter().chain(&puzzle.seal).all(|p| access::loaded(host, level, *p)) {
        return;
    }
    let Some(ward_pos) = ward::ward_pos(dim, ward.start_key, ward.room_id) else { return };
    let room = dungeon.room(ward.room_id).cloned();
    if puzzle.resets_seen != dungeon.resets() {
        reset(host, level, dim, ward_pos, puzzle, dungeon);
    }
    if !puzzle.solved && room.as_ref().is_some_and(|r| r.state == RoomState::Cleared) {
        // Cleared from outside (/dungeon clear, the boss's death): every ward opens.
        solve(host, level, dim, ward_pos, puzzle, dungeon, false);
    }
    set_seal(host, level, puzzle, !puzzle.solved);
    light_vents(host, level, dim, ward_pos, puzzle, false, now);
    let (last, settled) = touches(dim, ward_pos, |t| (last_touch(t), all_touched_within(t, ATTEMPT_WINDOW)));
    if puzzle.solved || last == 0 {
        return;
    }
    let quiet = now - last;
    if quiet >= SETTLE_TICKS && settled {
        let right = read(host, level, puzzle).is_some_and(|g| puzzle.matches(&g));
        if right {
            solve(host, level, dim, ward_pos, puzzle, dungeon, true);
        } else {
            wrong(host, level, dim, ward_pos, puzzle, dungeon, now);
        }
    } else if quiet > FORGET_TICKS {
        touches(dim, ward_pos, |t| t.touched = [0; PILLARS]);
    }
}

/// The pillars' glyphs, or None if one is missing.
fn read(host: &mut dyn ServerHost, level: LevelRef, puzzle: &PuzzleState) -> Option<[i32; PILLARS]> {
    let mut glyphs = [0; PILLARS];
    for (i, g) in glyphs.iter_mut().enumerate() {
        let p = *puzzle.pillars.get(i)?;
        if !access::is_block(host, level, p, RUNE_BLOCK) {
            return None;
        }
        *g = access::prop(host, level, p, "glyph")?.parse().ok()?;
    }
    Some(glyphs)
}

fn set_glyphs(host: &mut dyn ServerHost, level: LevelRef, puzzle: &PuzzleState, glyphs: &[i32; PILLARS]) {
    for (i, p) in puzzle.pillars.iter().enumerate().take(PILLARS) {
        if access::is_block(host, level, *p, RUNE_BLOCK) {
            access::set_prop(host, level, *p, "glyph", &glyphs[i].to_string());
        }
    }
}

fn solve(host: &mut dyn ServerHost, level: LevelRef, dim: &str, ward_pos: [i32; 3], puzzle: &mut PuzzleState, dungeon: &DungeonState, by_players: bool) {
    puzzle.solved = true;
    touches(dim, ward_pos, |t| t.touched = [0; PILLARS]);
    set_seal(host, level, puzzle, false);
    let room = dungeon.rooms_of(RoomRole::Puzzle).find(|r| puzzle.pillars.first().is_some_and(|p| r.bbox.contains(*p))).cloned();
    let Some(room) = room.filter(|_| by_players) else {
        log::info!("[Puzzle] room at {ward_pos:?} opened from outside");
        return;
    };
    let players = access::players_in(host, level, &[room.bbox]);
    let ids = access::uuids(host, &players);
    log::info!("[Puzzle] room #{} solved ({}), {} player(s) inside", room.id, describe(&puzzle.solution), ids.len());
    let centre = access::centre(room.bbox.center());
    access::sound(host, level, centre, "minecraft:block.end_portal_frame.fill", SoundSource::Blocks, 1.5, 0.8);
    access::sound(host, level, centre, "minecraft:block.beacon.deactivate", SoundSource::Blocks, 1.5, 1.2);
    for p in &puzzle.pillars {
        access::particles(host, level, "minecraft:end_rod", access::centre(*p), [0.4, 0.4, 0.4], 0.05, 12);
    }
    let current = super::get(dim, dungeon.start_key).and_then(|d| d.room(room.id).map(|r| r.state));
    if current != Some(RoomState::Cleared) {
        super::edit(dim, dungeon.start_key, |s| s.set_room_state(room.id, RoomState::Cleared));
        super::room_xp(host, &ids, dungeon.tier());
        super::on_room_cleared(host, dungeon.is_cleared(), &ids);
    }
    for p in &ids {
        crate::quest::host::action_bar(host, *p, tr("puzzle.dndclasses.solved", vec![]).color(Color::Green));
    }
}

/// A wrong answer: the vents burn everyone in the room and the pillars shuffle.
fn wrong(host: &mut dyn ServerHost, level: LevelRef, dim: &str, ward_pos: [i32; 3], puzzle: &mut PuzzleState, dungeon: &DungeonState, now: i64) {
    puzzle.wrong_answers += 1;
    touches(dim, ward_pos, |t| {
        t.touched = [0; PILLARS];
        t.burn_until = now + BURN_TICKS;
    });
    light_vents(host, level, dim, ward_pos, puzzle, true, now);
    let tier = dungeon.tier();
    let base = 4.0 + 2.0 * (tier - 1) as f32;
    let dc = access::trap_dc(tier);
    let room = dungeon.room_at(puzzle.pillars.first().copied().unwrap_or(ward_pos)).cloned();
    let centre = access::centre(room.as_ref().map_or(ward_pos, |r| r.bbox.center()));
    access::sound(host, level, centre, "minecraft:item.firecharge.use", SoundSource::Blocks, 1.5, 0.7);
    for v in &puzzle.vents {
        let c = access::centre(*v);
        access::particles(host, level, "minecraft:flame", [c[0], c[1] + 0.7, c[2]], [0.4, 0.8, 0.4], 0.03, 30);
    }
    if let Some(room) = &room {
        let mut inner = room.bbox;
        inner.min[0] += 2;
        inner.min[2] += 2;
        inner.max[0] -= 2;
        inner.max[2] -= 2;
        for victim in access::living_in(host, level, &inner, 0.0) {
            if !access::affected(host, victim) {
                continue;
            }
            let exposure = format!("puzzle:{}", super::ward::pos_as_long(ward_pos));
            let save = access::TrapSave { ability: Ability::Dex, dc, kind: "flame", exposure: &exposure, halves_damage: true, messages: false, poison: false };
            let result = access::save(host, victim, save);
            let saved = result.succeeded();
            let damage = result.damage(base);
            access::trap_damage(host, victim, damage);
            if !saved {
                victim.set_remaining_fire_ticks(host, FIRE_SECONDS * 20);
            }
            log::info!("[Puzzle] wrong answer burns {} for {damage} ({})", victim.name(host).unwrap_or_default(), if saved { "saved, half" } else { "failed save, full" });
        }
        for p in access::players_in(host, level, &[room.bbox]) {
            crate::quest::host::action_bar(host, p.uuid(), tr("puzzle.dndclasses.wrong", vec![]).color(Color::Red));
        }
    }
    let glyphs = puzzle.shuffled(util::random_int);
    set_glyphs(host, level, puzzle, &glyphs);
    log::info!("[Puzzle] wrong answer #{}: pillars shuffled", puzzle.wrong_answers);
}

/// The dungeon was reset: unsolved, resealed, shuffled, with the riddle back on its lectern.
fn reset(host: &mut dyn ServerHost, level: LevelRef, dim: &str, ward_pos: [i32; 3], puzzle: &mut PuzzleState, dungeon: &DungeonState) {
    puzzle.solved = false;
    puzzle.studied.clear();
    puzzle.resets_seen = dungeon.resets();
    touches(dim, ward_pos, |t| t.touched = [0; PILLARS]);
    let glyphs = puzzle.shuffled(util::random_int);
    set_glyphs(host, level, puzzle, &glyphs);
    set_seal(host, level, puzzle, true);
    if let Some(lectern) = puzzle.lectern
        && access::loaded(host, level, lectern)
        && access::prop(host, level, lectern, "has_book").as_deref() == Some("false")
    {
        put_riddle(host, level, lectern, dungeon.theme, puzzle);
    }
    log::info!("[Puzzle] room at {ward_pos:?} reset with the dungeon (reset {})", dungeon.resets());
}

/// The written book on the lectern: the theme's inscription and a riddle naming the defaced glyph.
// TODO(horizon-api): no lectern book call; the book goes in with `/data merge block` and the state flag.
fn put_riddle(host: &mut dyn ServerHost, level: LevelRef, lectern: [i32; 3], theme: state::Theme, puzzle: &PuzzleState) {
    let page = |key: String| crate::quest::sync::text_to_json(&tr(&key, vec![])).to_string();
    let pages = [
        page(format!("puzzle.dndclasses.book.intro.{}", theme.id())),
        page("puzzle.dndclasses.book.rules".to_owned()),
        page(format!("puzzle.dndclasses.riddle.{}", glyph_id(puzzle.defaced_glyph()))),
    ];
    let pages: Vec<String> = pages.iter().map(|p| format!("{{raw:{p}}}")).collect();
    let dim = super::dim_of(host, level);
    let book = format!(
        "{{id:\"minecraft:written_book\",count:1,components:{{\"minecraft:written_book_content\":{{title:{{raw:\"The Warden's Riddle\"}},author:\"a nameless warden\",resolved:1b,pages:[{}]}}}}}}",
        pages.join(",")
    );
    access::set_prop(host, level, lectern, "has_book", "true");
    host.commands().run_command(&format!(
        "execute in {dim} run data merge block {} {} {} {{Book:{book},Page:0}}",
        lectern[0], lectern[1], lectern[2]
    ));
}

/// Fills (or opens) the exit doorway with ward seals, skipping blocks someone is standing in.
fn set_seal(host: &mut dyn ServerHost, level: LevelRef, puzzle: &PuzzleState, sealed: bool) {
    for &p in &puzzle.seal {
        if sealed && access::is_air(host, level, p) && !access::occupied(host, level, p) {
            access::set(host, level, p, ward::ARCANE_SEAL);
        } else if !sealed && access::is_block(host, level, p, ward::ARCANE_SEAL) {
            access::set(host, level, p, "minecraft:air");
            access::particles(host, level, "minecraft:reverse_portal", access::centre(p), [0.3, 0.3, 0.3], 0.05, 4);
        }
    }
}

fn light_vents(host: &mut dyn ServerHost, level: LevelRef, dim: &str, ward_pos: [i32; 3], puzzle: &PuzzleState, lit: bool, now: i64) {
    if !lit && now < touches(dim, ward_pos, |t| t.burn_until) {
        return;
    }
    for &p in &puzzle.vents {
        if access::is_block(host, level, p, FLAME_VENT) {
            access::set_prop(host, level, p, "lit", if lit { "true" } else { "false" });
        }
    }
}

// ------------------------------------------------------------------ the rune block

/// The puzzle room's ward a rune at `pos` belongs to, with its puzzle.
fn ward_for(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<([i32; 3], Ward, DungeonState)> {
    let dim = super::dim_of(host, level);
    let (dungeon, room) = super::room_at(&dim, pos)?;
    if room.role != RoomRole::Puzzle {
        return None;
    }
    let ward_pos = ward::ward_pos(&dim, dungeon.start_key, room.id)?;
    let ward = ward::read(host, level, ward_pos)?;
    ward.puzzle.as_ref()?.pillar_at(pos)?;
    Some((ward_pos, ward, dungeon))
}

fn on_use(host: &mut dyn ServerHost, click: &mod_api::BlockClick<'_>, empty_hand: bool) -> Option<InteractionResult> {
    if click.hand != mod_api::Hand::Main {
        return Some(InteractionResult::Pass);
    }
    let player = host.player(click.player)?;
    if player.is_spectator(host).unwrap_or(false) {
        return Some(InteractionResult::Pass);
    }
    let level = player.level(host)?;
    let pos = click.pos;
    if player.entity().is_shift_key_down(host).unwrap_or(false) && empty_hand {
        study(host, level, pos, player);
        return Some(InteractionResult::Consume);
    }
    let found = ward_for(host, level, pos);
    if found.as_ref().is_some_and(|(_, w, _)| w.puzzle.as_ref().is_some_and(|p| p.solved)) {
        crate::quest::host::action_bar(host, click.player, tr("puzzle.dndclasses.locked", vec![]).color(Color::Gold));
        return Some(InteractionResult::Consume);
    }
    let glyph: i32 = access::prop(host, level, pos, "glyph").and_then(|g| g.parse().ok()).unwrap_or(0);
    let next = (glyph + 1) % 6;
    access::set_prop(host, level, pos, "glyph", &next.to_string());
    access::sound(host, level, access::centre(pos), "minecraft:block.grindstone.use", SoundSource::Blocks, 0.6, 1.4);
    crate::quest::host::action_bar(host, click.player, glyph_text(next).color(Color::Aqua));
    if let Some((ward_pos, mut ward, dungeon)) = found {
        on_rune_turned(host, level, pos, ward_pos, &mut ward, &dungeon);
    }
    Some(InteractionResult::Consume)
}

/// A rune has just been turned: note the turn, and solve the puzzle if every pillar is right.
fn on_rune_turned(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], ward_pos: [i32; 3], ward: &mut Ward, dungeon: &DungeonState) {
    let dim = super::dim_of(host, level);
    let Some(mut puzzle) = ward.puzzle.take() else { return };
    let now = level.game_time(host).unwrap_or(0);
    if let Some(i) = puzzle.pillar_at(pos) {
        touches(&dim, ward_pos, |t| t.touched[i] = now);
    }
    if read(host, level, &puzzle).is_some_and(|g| puzzle.matches(&g)) {
        solve(host, level, &dim, ward_pos, &mut puzzle, dungeon, true);
        ward.puzzle = Some(puzzle);
        ward::store(host, level, ward_pos, ward);
    }
}

/// Sneak-use: study the murals for the defaced glyph, with the better of Arcana and Investigation.
fn study(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], player: PlayerRef) {
    let Some((ward_pos, mut ward, dungeon)) = ward_for(host, level, pos) else { return };
    let Some(mut puzzle) = ward.puzzle.take() else { return };
    let uuid = player.uuid();
    if puzzle.solved {
        crate::quest::host::action_bar(host, uuid, tr("puzzle.dndclasses.locked", vec![]).color(Color::Gold));
        return;
    }
    if !puzzle.studied.insert(uuid) {
        crate::quest::host::action_bar(host, uuid, tr("puzzle.dndclasses.study.again", vec![]).color(Color::Gray));
        return;
    }
    use crate::d20::{Label, Skill, checks, sheet};
    let dc = access::trap_dc(dungeon.tier());
    let skill = if sheet::check_bonus(host, player, Skill::Arcana) > sheet::check_bonus(host, player, Skill::Investigation) {
        Skill::Arcana
    } else {
        Skill::Investigation
    };
    let roll = checks::skill(host, player, skill, dc, &["puzzle"]).roll(host);
    let success = roll.succeeded();
    let glyph_key = format!("puzzle.dndclasses.glyph.{}", glyph_id(puzzle.defaced_glyph()));
    let label = if success {
        Label::tr_args("puzzle.dndclasses.study.success", vec![Label::tr(glyph_key)])
    } else {
        Label::tr("puzzle.dndclasses.study.failure")
    };
    crate::d20::log(roll.log_line(&crate::quest::host::name(host, uuid)));
    crate::d20::hud::show(host, player, &roll, label);
    let detail = if success {
        tr("puzzle.dndclasses.study.success", vec![glyph_text(puzzle.defaced_glyph())])
    } else {
        tr("puzzle.dndclasses.study.failure", vec![])
    };
    crate::quest::host::action_bar(host, uuid, detail.color(if success { Color::Aqua } else { Color::Gray }));
    log::info!("[Puzzle] {} studies the murals with {skill:?}: {}", crate::quest::host::name(host, uuid), if success { glyph_id(puzzle.defaced_glyph()) } else { "fails" });
    ward.puzzle = Some(puzzle);
    ward::store(host, level, ward_pos, &ward);
}

struct RunePart;

#[mod_api::horizon_part]
impl mod_api::BlockPart for RunePart {
    fn use_without_item(&self, host: &mut dyn ServerHost, event: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        on_use(host, event.click, true)
    }

    fn use_item_on(&self, host: &mut dyn ServerHost, event: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        on_use(host, event.click, false)
    }
}

pub fn register(r: &mut dyn mod_api::Registrar) {
    let rune = r.block_key(RUNE_BLOCK);
    r.block_part(rune, RunePart);
}

/// `/dungeon puzzle prime|solve`: turns every rune one short of the answer (or of a wrong one), so one use
/// on each pillar reaches it. Returns the targets.
pub fn prime(host: &mut dyn ServerHost, level: LevelRef, puzzle: &PuzzleState, right: bool) -> [i32; PILLARS] {
    let mut targets = puzzle.solution;
    for t in &mut targets {
        if *t == FREE {
            *t = 0;
        }
    }
    if !right {
        let k = usize::from(puzzle.solution[0] == FREE);
        targets[k] = (targets[k] + 1) % 6;
    }
    let mut glyphs = [0; PILLARS];
    for i in 0..PILLARS {
        glyphs[i] = (targets[i] - 1).rem_euclid(6);
    }
    set_glyphs(host, level, puzzle, &glyphs);
    targets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_and_shuffling() {
        let p = PuzzleState { solution: [2, FREE, 4, 0], ..Default::default() };
        assert!(p.matches(&[2, 5, 4, 0]));
        assert!(!p.matches(&[2, 5, 4, 1]));
        let mut n = 0;
        let g = p.shuffled(|_| {
            n += 1;
            [2, 3, 4, 0, 1, 1, 1, 1][(n - 1) % 8]
        });
        assert_eq!(g, [1, 1, 1, 1]);
        assert_eq!(describe(&p.solution), "eye, (any), crown, sun");
    }

    #[test]
    fn puzzle_round_trips() {
        let mut p = PuzzleState { solution: [1, 2, 3, 4], defaced: 2, pillars: vec![[1, 2, 3]], lectern: Some([5, 6, 7]), ..Default::default() };
        p.studied.insert(99);
        p.solved = true;
        assert_eq!(PuzzleState::from_nbt(&p.to_nbt()), p);
    }
}
