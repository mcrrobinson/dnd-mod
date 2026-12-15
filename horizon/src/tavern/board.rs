//! The bounty board (Java `BountyBoardBlock` and `BountyBoardBlockEntity`): three notices a day, one of
//! them sometimes a rumour of a quest. Click a notice to take it, sneak-click to read the board, click
//! with a finished notice to claim it. Hostile players can read but not take or claim.

use mod_api::{
    AttachmentCodec, AttachmentType, BlockPart, BlockState, BlockUpdateFlags, Compound, Hand,
    Holder, HostBlockStates, InteractionResult, LevelRef, ServerHost, SoundSource, Tag,
    UseItemOnEvent, UseWithoutItemEvent,
};

use super::bounty::{self, Bounty};
use super::{dungeon, long, notice, put_long, quest_lead};
use crate::quest::host as qh;
use crate::quest::util::{Color, PlayerId, TextExt, log_info, random_f64, random_int, tr};

pub const SLOTS: usize = 3;
pub const RUMOUR_CHANCE: f64 = 0.2;
pub const RUMOUR_SLOT: usize = SLOTS - 1;
const NOTICES: [&str; SLOTS] = ["notice_0", "notice_1", "notice_2"];

/// What a board has up today (Java `BountyBoardBlockEntity`).
#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    pub day: i64,
    pub posted: [Option<&'static Bounty>; SLOTS],
    pub rumour: bool,
}

impl Default for Board {
    fn default() -> Self {
        Board {
            day: i64::MIN,
            posted: [None; SLOTS],
            rumour: false,
        }
    }
}

impl Board {
    pub fn is_rumour(&self, slot: usize) -> bool {
        self.rumour && slot == RUMOUR_SLOT
    }

    /// A new day's notices: `drawn` fill the slots in order, except the rumour slot on a rumour day.
    pub fn post(&mut self, day: i64, drawn: &[&'static Bounty], rumour: bool) {
        self.day = day;
        self.rumour = rumour;
        for i in 0..SLOTS {
            self.posted[i] = if i < drawn.len() && !self.is_rumour(i) {
                Some(drawn[i])
            } else {
                None
            };
        }
    }

    /// Whether slot `i` shows a notice (the `notice_i` block property).
    pub fn shows(&self, i: usize) -> bool {
        self.posted[i].is_some() || self.is_rumour(i)
    }

    pub fn to_nbt(&self) -> Compound {
        let mut c = Compound::new();
        put_long(&mut c, "Day", self.day);
        let list = self
            .posted
            .iter()
            .map(|b| Tag::String(b.map_or("", |b| b.id).into()))
            .collect();
        c.insert("Posted".into(), Tag::List(list));
        c.insert("Rumour".into(), Tag::Byte(i8::from(self.rumour)));
        c
    }

    pub fn from_nbt(c: &Compound) -> Self {
        let mut board = Board {
            day: long(c, "Day").unwrap_or(i64::MIN),
            ..Board::default()
        };
        if let Some(Tag::List(list)) = c.get(&"Posted".into()) {
            for (i, t) in list.iter().take(SLOTS).enumerate() {
                if let Tag::String(s) = t {
                    board.posted[i] = Bounty::by_id(&s.to_string_lossy());
                }
            }
        }
        board.rumour = matches!(c.get(&"Rumour".into()), Some(Tag::Byte(1)));
        if board.rumour {
            board.posted[RUMOUR_SLOT] = None;
        }
        board
    }
}

/// Which notice a click hit: across the board's face from its left edge, in thirds.
pub fn slot_at(facing: &str, offset: [f64; 3]) -> usize {
    // `facing.rotateYCounterclockwise()`: the board's right as you face it.
    let right: (f64, f64) = match facing {
        "south" => (1.0, 0.0),
        "west" => (0.0, 1.0),
        "east" => (0.0, -1.0),
        _ => (-1.0, 0.0),
    };
    let across = offset[0] * right.0 + offset[2] * right.1 + 0.5;
    ((across * SLOTS as f64) as i32).clamp(0, SLOTS as i32 - 1) as usize
}

fn encode(c: &Compound) -> Result<Compound, mod_api::AttachmentError> {
    Ok(c.clone())
}

fn decode(c: &Compound) -> Result<Compound, mod_api::AttachmentError> {
    Ok(c.clone())
}

/// The board's state, kept on its block entity.
pub static BOARD: AttachmentType<Compound> = AttachmentType {
    namespace: "dndclasses",
    name: "bounty_board",
    default: Compound::new,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: false,
    sync: false,
};

fn load(host: &mut dyn ServerHost, pos: [i32; 3]) -> Board {
    BOARD
        .get_existing(host, Holder::BlockEntity(pos))
        .ok()
        .flatten()
        .map(|c| Board::from_nbt(&c))
        .unwrap_or_default()
}

fn save(host: &mut dyn ServerHost, pos: [i32; 3], board: &Board) {
    let _ = BOARD.set(host, Holder::BlockEntity(pos), board.to_nbt());
}

fn property(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3], key: &str) -> Option<String> {
    level.block_property(host, pos, key)
}

fn shown(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3], i: usize) -> bool {
    property(host, level, pos, NOTICES[i]).as_deref() != Some("false")
}

fn set_shown(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], flags: &[(usize, bool)]) {
    let Some(mut state) = level.block_state(host, pos) else {
        return;
    };
    for &(i, on) in flags {
        state = with(host, state, NOTICES[i], on).unwrap_or(state);
    }
    let _ = level.set_block(
        host,
        pos,
        state,
        BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
    );
}

fn with(host: &dyn ServerHost, state: BlockState, key: &str, on: bool) -> Option<BlockState> {
    state
        .with(&host.block_states(), key, if on { "true" } else { "false" })
        .ok()
}

/// Posts a new day's notices if the day turned (Java `refresh`).
fn refresh(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Board {
    let mut board = load(host, pos);
    let today = qh::day(host);
    if board.day == today {
        return board;
    }
    let registered: Vec<_> = [
        bounty::DungeonTheme::Crypt,
        bounty::DungeonTheme::GoblinWarren,
        bounty::DungeonTheme::DwarvenRuin,
    ]
    .into_iter()
    .filter(|t| dungeon::is_registered(host, *t))
    .collect();
    let drawn = bounty::draw(random_int, SLOTS, |b| {
        b.theme().is_none_or(|t| registered.contains(&t))
    });
    let rumour = quest_lead::any_rumours() && random_f64() < RUMOUR_CHANCE;
    board.post(today, &drawn, rumour);
    let flags: Vec<_> = (0..SLOTS).map(|i| (i, board.shows(i))).collect();
    set_shown(host, level, pos, &flags);
    save(host, pos, &board);
    board
}

/// A board placed by hand starts bare until the next day (Java `startBare`). The block placement hook
/// calls this. TODO(horizon-api): the block part's `on_place` doesn't tell a player placement from a
/// structure's, so a board placed by hand gets the day's notices at once.
pub fn start_bare(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
    let board = Board {
        day: qh::day(host),
        ..Board::default()
    };
    set_shown(host, level, pos, &[(0, false), (1, false), (2, false)]);
    save(host, pos, &board);
}

/// Hostile with a local faction that pays bounties (or any such faction outside their settlements).
fn shuns(host: &mut dyn ServerHost, player: PlayerId, level: LevelRef, pos: [i32; 3]) -> bool {
    let (mut local, mut any) = (Vec::new(), Vec::new());
    for f in crate::faction::all() {
        if f.bounty_minor == 0 && f.bounty_major == 0 {
            continue;
        }
        if crate::faction::in_settlement(host, &f, level, pos) {
            local.push(f.clone());
        }
        any.push(f);
    }
    let chosen = if local.is_empty() { any } else { local };
    chosen.iter().any(|f| {
        crate::faction::tier_with(host, player, f) == crate::faction::ReputationTier::Hostile
    })
}

fn page_turn(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
    let at = [
        pos[0] as f64 + 0.5,
        pos[1] as f64 + 0.5,
        pos[2] as f64 + 0.5,
    ];
    let _ = level.play_sound(
        host,
        "minecraft:item.book.page_turn",
        at,
        SoundSource::Blocks,
        1.0,
        1.0,
    );
}

fn on_use(host: &mut dyn ServerHost, click: &mod_api::BlockClick<'_>) -> Option<InteractionResult> {
    let player = click.player;
    let p = qh::player(host, player)?;
    let level = p.level(host)?;
    let pos = click.pos;
    let center = [
        pos[0] as f64 + 0.5,
        pos[1] as f64 + 0.5,
        pos[2] as f64 + 0.5,
    ];
    let board = refresh(host, level, pos);
    let held = click
        .stack
        .and_then(|s| notice::bounty_of(host, s).map(|_| s.clone()));
    let sneaking = p.entity().is_shift_key_down(host).unwrap_or(false);
    // Hostile players can still read the board (sneak), but can't take or hand in notices.
    let takes_or_claims = held.is_some() || (click.hand == Hand::Main && !sneaking);
    if takes_or_claims && shuns(host, player, level, pos) {
        qh::action_bar(
            host,
            player,
            tr("bounty.dndclasses.shunned", vec![]).color(Color::Red),
        );
        let _ = level.play_sound(
            host,
            "minecraft:entity.villager.no",
            center,
            SoundSource::Blocks,
            1.0,
            1.0,
        );
        return Some(InteractionResult::Consume);
    }
    if let Some(stack) = held {
        let slot = super::hand_slot(host, p, click.hand)?;
        notice::claim(host, player, slot, stack, level, center);
        return Some(InteractionResult::Consume);
    }
    if click.hand != Hand::Main {
        return Some(InteractionResult::Pass);
    }
    if sneaking {
        read(host, player, level, pos, &board);
        return Some(InteractionResult::Consume);
    }
    let facing = property(host, level, pos, "facing").unwrap_or_else(|| "north".to_owned());
    let hit = click.hit.point;
    let slot = slot_at(
        &facing,
        [hit[0] - center[0], hit[1] - center[1], hit[2] - center[2]],
    );
    if board.is_rumour(slot) && shown(host, level, pos, slot) {
        take_rumour(host, player, level, pos, slot);
        return Some(InteractionResult::Consume);
    }
    let Some(bounty) = board.posted[slot].filter(|_| shown(host, level, pos, slot)) else {
        qh::action_bar(
            host,
            player,
            tr("bounty.dndclasses.taken_already", vec![]).color(Color::Gray),
        );
        return Some(InteractionResult::Consume);
    };
    let mut stack = notice::create(host, bounty)?;
    // A dungeon clearance needs a dungeon to send them to; if there's none, the notice stays up.
    if bounty.is_dungeon() && !dungeon::bind_taken(host, player, level, pos, &mut stack, bounty) {
        return Some(InteractionResult::Consume);
    }
    set_shown(host, level, pos, &[(slot, false)]);
    qh::give_stack(host, player, stack);
    qh::tell(
        host,
        player,
        tr("bounty.dndclasses.take", vec![bounty.title()]).color(Color::Gold),
    );
    qh::tell(
        host,
        player,
        bounty.description().color(Color::Gray).italic(),
    );
    page_turn(host, level, pos);
    Some(InteractionResult::Consume)
}

fn take_rumour(
    host: &mut dyn ServerHost,
    player: PlayerId,
    level: LevelRef,
    pos: [i32; 3],
    slot: usize,
) {
    let Some(quest) = quest_lead::pick(host, player) else {
        qh::action_bar(
            host,
            player,
            tr("bounty.dndclasses.rumour.nothing", vec![]).color(Color::Gray),
        );
        return;
    };
    set_shown(host, level, pos, &[(slot, false)]);
    if let Some(lead) = quest_lead::create(host, &quest.id, Some(quest.title.clone())) {
        qh::give_stack(host, player, lead);
    }
    log_info(
        "Quests",
        format!("{} took a rumour of {}", qh::name(host, player), quest.id),
    );
    qh::tell(
        host,
        player,
        tr("bounty.dndclasses.rumour.take", vec![quest.title.clone()]).color(Color::Gold),
    );
    qh::tell(
        host,
        player,
        tr("bounty.dndclasses.rumour.hint", vec![])
            .color(Color::Gray)
            .italic(),
    );
    page_turn(host, level, pos);
}

fn read(
    host: &mut dyn ServerHost,
    player: PlayerId,
    level: LevelRef,
    pos: [i32; 3],
    board: &Board,
) {
    qh::tell(
        host,
        player,
        tr("bounty.dndclasses.board", vec![]).color(Color::Gold),
    );
    for i in 0..SLOTS {
        let where_ = tr(format!("bounty.dndclasses.slot.{i}"), vec![]);
        let up = shown(host, level, pos, i);
        let line = if board.is_rumour(i) && up {
            tr("bounty.dndclasses.board.rumour", vec![where_]).color(Color::LightPurple)
        } else {
            match board.posted[i].filter(|_| up) {
                None => tr("bounty.dndclasses.board.taken", vec![where_]).color(Color::DarkGray),
                Some(b) => tr(
                    "bounty.dndclasses.board.entry",
                    vec![where_, b.title(), b.description(), notice::reward_text(b)],
                )
                .color(Color::Yellow),
            }
        };
        qh::tell(host, player, line);
    }
}

/// The board block: both empty-handed and item-in-hand clicks.
pub struct BoardPart;

#[mod_api::horizon_part]
impl BlockPart for BoardPart {
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        on_use(host, event.click)
    }

    fn use_item_on(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        on_use(host, event.click)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posting_skips_the_rumour_slot() {
        let drawn = bounty::draw(|_| 0, 3, |_| true);
        let mut board = Board::default();
        board.post(5, &drawn, true);
        assert_eq!(board.posted[0].unwrap().id, "goblin_trouble");
        assert_eq!(board.posted[1].unwrap().id, "goblin_warlord");
        assert!(board.posted[2].is_none());
        assert!(board.is_rumour(2) && board.shows(2));
        board.post(6, &drawn[..1], false);
        assert!(board.shows(0) && !board.shows(1) && !board.shows(2));
    }

    #[test]
    fn board_round_trips() {
        let mut board = Board::default();
        board.post(12, &bounty::draw(|_| 0, 3, |_| true), true);
        assert_eq!(Board::from_nbt(&board.to_nbt()), board);
        assert_eq!(Board::from_nbt(&Compound::new()).day, i64::MIN);
    }

    #[test]
    fn click_position_picks_the_third() {
        // Facing north (front looks north), the board's left edge is east (+x).
        assert_eq!(slot_at("north", [0.4, 0.0, 0.0]), 0);
        assert_eq!(slot_at("north", [0.0, 0.0, 0.0]), 1);
        assert_eq!(slot_at("north", [-0.4, 0.0, 0.0]), 2);
        assert_eq!(slot_at("south", [-0.4, 0.0, 0.0]), 0);
        assert_eq!(slot_at("east", [0.0, 0.0, 0.4]), 0);
        assert_eq!(slot_at("west", [0.0, 0.0, -0.4]), 0);
        assert_eq!(slot_at("north", [-9.0, 0.0, 0.0]), 2);
    }
}
