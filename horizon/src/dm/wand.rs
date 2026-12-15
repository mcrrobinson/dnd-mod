//! The DM Wand (Java `DmWand`, `DmWandItem`): the common `/dm` actions on right-click. Everything runs on the server
//! from a 64-block raycast out of the DM's eye, so the wand reaches as far as `/dm encounter spawn` does.
//!
//! - Sneak + right-click air: next mode.
//! - Encounter: right-click a block spawns the selected encounter there; sneak + right-click a block selects the
//!   next encounter.
//! - Freeze: right-click a mob or player toggles its freeze; a block toggles every mob within 16 blocks of it.
//! - Inspect: right-click a mob or player prints what the DM needs to know, to the DM only.
//! - Blink: right-click a block teleports there (mobs in the way are ignored); sneak + right-click toggles the
//!   veil.
//!
//! Non-DMs get "The wand is cold in your hand." and nothing happens. The mode and the selected encounter live in
//! the stack's custom data (`DmWandMode`, `DmWandEncounter`), so two wands can be set up differently. Clicks on
//! blocks and entities are claimed before the block or mob reacts (`right_click_block`, `entity_interact`).

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{
    BlockFace, EntityRef, Hand, HostSide, InteractionResult, ItemPart, ItemStack, LevelRef,
    PlayerRef, Registrar, ServerHost, Text, TooltipEvent, UseItemEvent,
};

use super::{encounter, freeze};
use crate::entities::common as c;
use crate::items::stack;
use crate::quest::host as qh;
use crate::quest::util::{Color, PlayerId, TextExt, lit};

pub const ITEM: &str = "dndclasses:dm_wand";
pub const RANGE: f64 = 64.0;
pub const FREEZE_AREA: f64 = 16.0;
const NBT_MODE: &str = "DmWandMode";
const NBT_ENCOUNTER: &str = "DmWandEncounter";
const DEFAULT_ENCOUNTER: &str = "dndclasses:goblin_patrol";

/// Last tick each player used the wand, so one click handled by two paths only acts once.
static LAST_USE: Mutex<Option<HashMap<PlayerId, i64>>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Encounter,
    Freeze,
    Inspect,
    Blink,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Encounter, Mode::Freeze, Mode::Inspect, Mode::Blink];

    pub fn label(self) -> &'static str {
        match self {
            Mode::Encounter => "Encounter",
            Mode::Freeze => "Freeze",
            Mode::Inspect => "Inspect",
            Mode::Blink => "Blink",
        }
    }

    pub fn color(self) -> Color {
        match self {
            Mode::Encounter => Color::Red,
            Mode::Freeze => Color::Aqua,
            Mode::Inspect => Color::Yellow,
            Mode::Blink => Color::LightPurple,
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Mode::Encounter => "block: spawn, sneak: next encounter",
            Mode::Freeze => "mob, player or block: freeze / thaw",
            Mode::Inspect => "mob or player: details",
            Mode::Blink => "block: teleport, sneak: veil",
        }
    }

    pub fn next(self) -> Mode {
        Mode::ALL[(self as usize + 1) % Mode::ALL.len()]
    }

    pub fn text(self) -> Text {
        lit(self.label()).color(self.color())
    }

    pub fn by_index(index: i32) -> Mode {
        Mode::ALL[index.rem_euclid(Mode::ALL.len() as i32) as usize]
    }
}

pub fn is_wand(host: &dyn mod_api::Host, stack: &ItemStack) -> bool {
    stack::is(host, stack, ITEM)
}

pub fn mode(stack: &ItemStack) -> Mode {
    Mode::by_index(stack::get_int(&stack::custom_data(stack), NBT_MODE).unwrap_or(0))
}

fn edit(stack: &mut ItemStack, f: impl FnOnce(&mut mod_api::Compound)) {
    let mut data = stack::custom_data(stack);
    f(&mut data);
    stack::set_custom_data(stack, data);
}

pub fn set_mode(stack: &mut ItemStack, mode: Mode) {
    edit(stack, |d| stack::put_int(d, NBT_MODE, mode as i32));
}

/// The encounter the wand spawns: the remembered one, else the goblin patrol, else the first loaded.
pub fn encounter_of(stack: &ItemStack) -> Option<std::sync::Arc<encounter::Encounter>> {
    stack::get_string(&stack::custom_data(stack), NBT_ENCOUNTER)
        .and_then(|id| encounter::get(&id))
        .or_else(|| encounter::get(DEFAULT_ENCOUNTER))
        .or_else(|| encounter::all().into_iter().next())
}

pub struct DmWandItem;

#[mod_api::horizon_part]
impl ItemPart for DmWandItem {
    /// A click on nothing within reach (blocks and entities are claimed by the hooks).
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        if let Some(player) = host.player(event.player) {
            use_wand(host, player, event.hand, event.stack.clone());
        }
        Some(InteractionResult::Success)
    }

    /// Java `DmWandItem.getName` and `appendTooltip`: "DM Wand (Freeze)" and the mode's hint.
    // TODO(horizon-api): no stack-name hook, so only the tooltip's name line carries the mode; the item has no
    // enchantment glint (its declaration has no `enchantment_glint_override`).
    fn tooltip(&self, _host: &dyn mod_api::ClientHost, event: &mut TooltipEvent<'_>) {
        let m = mode(event.stack);
        if let Some((name, _)) = event.lines.first_mut() {
            *name = name
                .clone()
                .append(lit(" (").color(Color::Gray))
                .append(m.text())
                .append(lit(")").color(Color::Gray));
        }
        let at = 1.min(event.lines.len());
        let lines = [
            lit("Dungeon Masters only").color(Color::Gold),
            lit("Sneak + right-click air: next mode").color(Color::Gray),
            lit(format!("{} - right-click {}", m.label(), m.hint())).color(Color::Gray),
        ];
        for (i, line) in lines.into_iter().enumerate() {
            event.lines.insert(at + i, (line, u32::MAX));
        }
    }
}

pub fn register(r: &mut dyn Registrar) {
    let key = r.item_key(ITEM);
    r.item_part(key, DmWandItem);
}

/// `right_click_block`: claims a wand click on a block before the block reacts (no chest opening). True when
/// claimed.
pub fn on_block_click(
    host: &mut dyn ServerHost,
    player: PlayerId,
    hand: Hand,
    stack: Option<&ItemStack>,
) -> bool {
    on_click(host, player, hand, stack)
}

/// `entity_interact`: claims a wand click on a mob before it reacts (no villager trades).
pub fn on_entity_click(
    host: &mut dyn ServerHost,
    hand: Hand,
    stack: Option<&ItemStack>,
) -> Option<InteractionResult> {
    let player = host.players().acting_player()?;
    on_click(host, player.uuid(), hand, stack).then_some(InteractionResult::Success)
}

fn on_click(
    host: &mut dyn ServerHost,
    player: PlayerId,
    hand: Hand,
    stack: Option<&ItemStack>,
) -> bool {
    let Some(stack) = stack.filter(|s| is_wand(host, s)) else {
        return false;
    };
    let Some(p) = host.player(player) else {
        return false;
    };
    if p.is_spectator(host).unwrap_or(false) {
        return false;
    }
    use_wand(host, p, hand, stack.clone());
    true
}

/// One right-click with the wand, on the server.
pub fn use_wand(host: &mut dyn ServerHost, player: PlayerRef, hand: Hand, mut stack: ItemStack) {
    let entity = player.entity();
    let now = c::game_time(host, entity);
    let uuid = player.uuid();
    let repeated = {
        let mut guard = LAST_USE.lock().unwrap_or_else(|e| e.into_inner());
        guard.get_or_insert_with(HashMap::new).insert(uuid, now) == Some(now)
    };
    if repeated {
        return;
    }
    if !super::is_dm(host, uuid) {
        qh::action_bar(
            host,
            uuid,
            lit("The wand is cold in your hand.").color(Color::Gray),
        );
        return;
    }
    let sneaking = entity.is_shift_key_down(host).unwrap_or(false);
    let hit = raycast(host, player);
    let before = stack.clone();
    match hit {
        Hit::Miss => {
            if sneaking {
                cycle_mode(host, player, &mut stack);
            } else {
                show_mode(host, player, &stack);
            }
        }
        hit => match mode(&stack) {
            Mode::Encounter => encounter_mode(host, player, &mut stack, hit, sneaking),
            Mode::Freeze => freeze_mode(host, player, hit),
            Mode::Inspect => inspect_mode(host, player, hit),
            Mode::Blink => blink_mode(host, player, sneaking),
        },
    }
    if stack != before
        && let Some(living) = host.living(entity)
    {
        let _ = living.set_hand_item(host, hand, Some(stack));
    }
}

pub fn cycle_mode(host: &mut dyn ServerHost, player: PlayerRef, stack: &mut ItemStack) {
    set_mode(stack, mode(stack).next());
    qh::sound(host, player.uuid(), "minecraft:ui.button.click", 0.4, 1.6);
    show_mode(host, player, stack);
}

fn show_mode(host: &mut dyn ServerHost, player: PlayerRef, stack: &ItemStack) {
    let m = mode(stack);
    let mut line = lit("Wand: ").color(Color::Gold).append(m.text());
    if m == Mode::Encounter {
        let name =
            encounter_of(stack).map_or_else(|| "no encounters".to_owned(), |e| e.name.clone());
        line = line.append(lit(format!(" ({name})")).color(Color::White));
    }
    line = line.append(lit(format!(" - {}", m.hint())).color(Color::Gray));
    qh::action_bar(host, player.uuid(), line);
    log::info!(
        "[DmWand] {} mode {}",
        qh::name(host, player.uuid()),
        m.label()
    );
}

/// What the wand's ray hit.
#[derive(Clone, Copy, Debug)]
pub enum Hit {
    Miss,
    /// The block hit and the face the ray entered.
    Block([i32; 3], BlockFace),
    Entity(EntityRef, [f64; 3]),
}

/// The block in front of the face hit.
pub fn beside(pos: [i32; 3], face: BlockFace) -> [i32; 3] {
    let [x, y, z] = pos;
    match face {
        BlockFace::Down => [x, y - 1, z],
        BlockFace::Up => [x, y + 1, z],
        BlockFace::North => [x, y, z - 1],
        BlockFace::South => [x, y, z + 1],
        BlockFace::West => [x - 1, y, z],
        BlockFace::East => [x + 1, y, z],
        _ => pos,
    }
}

fn block_hit(host: &dyn ServerHost, player: PlayerRef) -> Option<([i32; 3], BlockFace, [f64; 3])> {
    let hit = player.entity().pick(host, RANGE)?;
    (!hit.miss).then_some((hit.block, hit.face, hit.location))
}

/// The nearest living mob or player within 64 blocks along the DM's look, else the nearest block, else a miss.
pub fn raycast(host: &mut dyn ServerHost, player: PlayerRef) -> Hit {
    let entity = player.entity();
    let block = block_hit(host, player);
    let (Some(eye), Some(look), Some(level)) = (
        entity.eye_position(host),
        entity.view_vector(host),
        entity.level(host),
    ) else {
        return Hit::Miss;
    };
    let reach = block.map_or(RANGE, |(_, _, at)| c::dist_sq(at, eye).sqrt());
    let end = [
        eye[0] + look[0] * reach,
        eye[1] + look[1] * reach,
        eye[2] + look[2] * reach,
    ];
    let mut hits = level
        .ray_trace_entities(host, eye, end, 0.0, Some(entity))
        .unwrap_or_default();
    hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    for h in hits {
        let spectator = host
            .player(h.entity.known_uuid(host).unwrap_or(0))
            .is_some_and(|p| p.is_spectator(host).unwrap_or(false));
        if c::is_alive(host, h.entity) && host.living(h.entity).is_some() && !spectator {
            return Hit::Entity(h.entity, h.location);
        }
    }
    match block {
        Some((pos, face, _)) => Hit::Block(pos, face),
        None => Hit::Miss,
    }
}

/// Where a hit puts something: the block in front of the face hit, or the block an entity stands in.
fn ground_at(hit: Hit) -> Option<[i32; 3]> {
    match hit {
        Hit::Block(pos, face) => Some(beside(pos, face)),
        Hit::Entity(_, at) => Some(crate::dungeon::access::block_of(at)),
        Hit::Miss => None,
    }
}

// ------------------------------------------------------------ encounter

fn encounter_mode(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    stack: &mut ItemStack,
    hit: Hit,
    sneaking: bool,
) {
    let uuid = player.uuid();
    if sneaking {
        let all = encounter::all();
        if all.is_empty() {
            qh::action_bar(host, uuid, lit("No encounters loaded.").color(Color::Red));
            return;
        }
        let current = encounter_of(stack);
        let index = current.and_then(|cur| all.iter().position(|e| e.id == cur.id));
        let next = &all[index.map_or(0, |i| (i + 1) % all.len())];
        let id = next.id.clone();
        edit(stack, |d| stack::put_string(d, NBT_ENCOUNTER, &id));
        qh::sound(host, uuid, "minecraft:ui.button.click", 0.4, 1.2);
        show_mode(host, player, stack);
        return;
    }
    let Some(enc) = encounter_of(stack) else {
        qh::action_bar(host, uuid, lit("No encounters loaded.").color(Color::Red));
        return;
    };
    let (Some(pos), Some(level)) = (ground_at(hit), player.entity().level(host)) else {
        return;
    };
    let text = super::command::spawn_encounter(host, level, &enc, pos, false);
    qh::tell(host, uuid, lit(text).color(Color::Gold));
}

// ------------------------------------------------------------ freeze

fn freeze_mode(host: &mut dyn ServerHost, player: PlayerRef, hit: Hit) {
    let uuid = player.uuid();
    match hit {
        Hit::Entity(target, _) => {
            if !freeze::freezable(host, target) {
                qh::action_bar(host, uuid, lit("That can't be frozen.").color(Color::Gray));
                return;
            }
            let on = !freeze::is_frozen(host, target);
            if on {
                freeze::freeze(host, target);
            } else {
                freeze::unfreeze(host, target);
            }
            let name = target.name(host).unwrap_or_default();
            qh::action_bar(
                host,
                uuid,
                lit(format!("{}{name}", if on { "Froze " } else { "Unfroze " })).color(Color::Aqua),
            );
        }
        Hit::Block(center, _) => {
            let Some(level) = player.entity().level(host) else {
                return;
            };
            let middle = crate::dungeon::access::centre(center);
            let changed = freeze_area(host, level, middle);
            let (on, n) = changed;
            qh::action_bar(
                host,
                uuid,
                lit(format!(
                    "{}{n} {} within {} blocks",
                    if on { "Froze " } else { "Unfroze " },
                    if n == 1 { "creature" } else { "creatures" },
                    FREEZE_AREA as i32
                ))
                .color(Color::Aqua),
            );
        }
        Hit::Miss => {}
    }
}

/// Any mob within 16 blocks still moving: freeze the lot. All already frozen: let them go. Answers (froze, count).
fn freeze_area(host: &mut dyn ServerHost, level: LevelRef, middle: [f64; 3]) -> (bool, usize) {
    let r = FREEZE_AREA;
    let mobs: Vec<EntityRef> = level
        .entities_in(
            host,
            [middle[0] - r, middle[1] - r, middle[2] - r],
            [middle[0] + r, middle[1] + r, middle[2] + r],
        )
        .unwrap_or_default()
        .into_iter()
        .filter(|e| {
            host.mob(*e).is_some()
                && c::is_alive(host, *e)
                && c::dist_sq(c::pos(host, *e), middle) <= r * r
        })
        .collect();
    let on = mobs.iter().any(|m| !freeze::is_frozen(host, *m));
    let changed = mobs
        .into_iter()
        .filter(|m| {
            if on {
                freeze::freeze(host, *m)
            } else {
                freeze::unfreeze(host, *m)
            }
        })
        .count();
    (on, changed)
}

// ------------------------------------------------------------ inspect

fn inspect_mode(host: &mut dyn ServerHost, player: PlayerRef, hit: Hit) {
    let Hit::Entity(target, _) = hit else {
        qh::action_bar(
            host,
            player.uuid(),
            lit("Inspect needs a mob or player.").color(Color::Gray),
        );
        return;
    };
    for line in inspect(host, target) {
        qh::tell(host, player.uuid(), line);
    }
}

fn detail(label: &str, value: impl Into<String>) -> Text {
    lit(label)
        .color(Color::Gray)
        .append(lit(value.into()).color(Color::White))
}

fn hp(host: &dyn ServerHost, e: EntityRef) -> String {
    let living = host.living(e);
    let health = living.and_then(|l| l.health(host)).unwrap_or(0.0);
    let max = living.and_then(|l| l.max_health(host)).unwrap_or(0.0);
    format!("{health:.1}/{max:.1}")
}

/// What Inspect prints about an entity: one header and a few detail lines.
pub fn inspect(host: &mut dyn ServerHost, entity: EntityRef) -> Vec<Text> {
    let kind = entity
        .kind(host)
        .map(|k| k.id(host).to_string())
        .unwrap_or_default();
    let name = entity.name(host).unwrap_or_default();
    let mut lines = vec![
        lit("== ")
            .color(Color::Gold)
            .append(lit(name))
            .append(lit(format!(" ({kind}) ==")).color(Color::Gold)),
    ];
    let player = entity.known_uuid(host).and_then(|u| host.player(u));
    match player {
        Some(p) => inspect_player(host, p, &mut lines),
        None if host.living(entity).is_some() => inspect_mob(host, entity, &mut lines),
        None => {}
    }
    lines
}

fn inspect_mob(host: &mut dyn ServerHost, living: EntityRef, lines: &mut Vec<Text>) {
    let mut line = detail("HP ", hp(host, living));
    if let Some(mob) = host.mob(living) {
        let target = mob
            .target(host)
            .and_then(|t| t.entity().name(host))
            .unwrap_or_else(|| "none".to_owned());
        line = line.append(detail(" | target ", target));
    }
    line = line.append(detail(
        " | frozen ",
        if freeze::is_frozen(host, living) {
            "yes"
        } else {
            "no"
        },
    ));
    let mut tags = living.tags(host).unwrap_or_default();
    let encounter = tags
        .iter()
        .find_map(|t| t.strip_prefix(super::command::ENCOUNTER_TAG_PREFIX))
        .map_or_else(|| "none".to_owned(), |n| format!("#{n}"));
    line = line.append(detail(" | encounter ", encounter));
    lines.push(line);
    let faction =
        qh::LiveEntity::of(host, living).and_then(|facts| crate::faction::faction_of(&facts));
    if let Some(f) = faction {
        let name = host.text_string(&f.display_name()).unwrap_or_default();
        lines.push(detail("Faction ", name));
    }
    tags.sort();
    lines.push(detail(
        "Tags ",
        if tags.is_empty() {
            "none".to_owned()
        } else {
            tags.join(", ")
        },
    ));
}

fn inspect_player(host: &mut dyn ServerHost, target: PlayerRef, lines: &mut Vec<Text>) {
    use crate::core::{DndClass, DndRace};
    use crate::systems::{class_info, lifecycle, progression};
    let uuid = target.uuid();
    let class = progression::class_of(host, uuid);
    let mut line = if class == DndClass::None {
        detail("Class ", "No class")
    } else {
        let level = progression::current(host, uuid).level();
        detail("Class ", format!("{} {level}", progression::name(class)))
    };
    if class != DndClass::None
        && let Some(info) = class_info::class(class)
    {
        let role = host
            .text_string(&crate::quest::util::tr(info.role.translation_key(), vec![]))
            .unwrap_or_default();
        line = line.append(detail(" | role ", role));
    }
    let race = lifecycle::race_of(host, uuid);
    if race != DndRace::None
        && let Some(info) = class_info::race(race)
    {
        line = line.append(detail(" | race ", info.name.clone()));
    }
    line = line.append(detail(" | HP ", hp(host, target.entity())));
    line = line.append(detail(
        " | frozen ",
        if freeze::is_frozen(host, target.entity()) {
            "yes"
        } else {
            "no"
        },
    ));
    lines.push(line);

    let factions = crate::faction::all();
    if factions.is_empty() {
        lines.push(detail("Rep ", "no factions"));
    } else {
        let mut rep = lit("Rep ").color(Color::Gray);
        for (i, f) in factions.iter().enumerate() {
            if i > 0 {
                rep = rep.append(lit(", ").color(Color::Gray));
            }
            let value = crate::faction::value(host, uuid, f);
            let tier = crate::faction::tier(host, uuid, f);
            rep = rep
                .append(f.display_name().color(Color::White))
                .append(lit(" "))
                .append(tier.display_name())
                .append(lit(format!(" ({value})")).color(Color::Gray));
        }
        lines.push(rep);
    }

    let instances: Vec<(String, usize)> = crate::quest::with_manager(host, |m, _| {
        m.instances_of(uuid)
            .into_iter()
            .map(|q| (q.quest.clone(), q.stage))
            .collect()
    });
    let quests: Vec<String> = instances
        .into_iter()
        .map(|(id, stage)| match crate::quest::get(&id) {
            Some(q) => {
                let title = host.text_string(&q.title).unwrap_or(id);
                format!("{title} (stage {}/{})", stage + 1, q.stages.len())
            }
            None => id,
        })
        .collect();
    lines.push(detail(
        "Quests ",
        if quests.is_empty() {
            "none".to_owned()
        } else {
            quests.join(", ")
        },
    ));
}

// ------------------------------------------------------------ blink

fn blink_mode(host: &mut dyn ServerHost, player: PlayerRef, sneaking: bool) {
    let uuid = player.uuid();
    if sneaking {
        let veiled = !super::is_veiled(host, uuid);
        super::set_veiled(host, uuid, veiled);
        if veiled {
            freeze::unfreeze(host, player.entity());
        }
        super::apply_veil(host, uuid);
        let text = if veiled {
            "You draw the veil."
        } else {
            "You step out from behind the veil."
        };
        qh::action_bar(host, uuid, lit(text).color(Color::LightPurple));
        return;
    }
    // Blink goes to blocks only: a mob in the way doesn't stop the ray.
    let Some((pos, face, _)) = block_hit(host, player) else {
        qh::action_bar(
            host,
            uuid,
            lit(format!(
                "No block within {} blocks to blink to.",
                RANGE as i32
            ))
            .color(Color::Gray),
        );
        return;
    };
    let entity = player.entity();
    let Some(level) = entity.level(host) else {
        return;
    };
    let feet = standable(host, level, beside(pos, face));
    let puff = |host: &mut dyn ServerHost| {
        let at = c::pos(host, entity);
        let y = c::body_y(host, entity, 0.5);
        c::particles(
            host,
            entity,
            "minecraft:portal",
            [at[0], y, at[2]],
            20,
            [0.3, 0.6, 0.3],
            0.1,
        );
    };
    puff(host);
    entity.teleport_to(
        host,
        [
            f64::from(feet[0]) + 0.5,
            f64::from(feet[1]),
            f64::from(feet[2]) + 0.5,
        ],
        None,
    );
    entity.reset_fall_distance(host);
    puff(host);
    if !super::is_veiled(host, uuid) {
        c::sound(host, entity, "minecraft:entity.enderman.teleport", 0.6, 1.2);
    }
}

/// The first spot at or above `pos` (up to 8 blocks) with room for a player.
fn standable(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> [i32; 3] {
    let free = |p: [i32; 3]| {
        let [x, y, z] = p.map(f64::from);
        !level
            .has_collisions(host, [x, y, z, x + 1.0, y + 1.0, z + 1.0])
            .unwrap_or(true)
    };
    (0..=8)
        .map(|dy| [pos[0], pos[1] + dy, pos[2]])
        .find(|f| free(*f) && free([f[0], f[1] + 1, f[2]]))
        .unwrap_or(pos)
}

pub fn on_logout(player: PlayerId) {
    if let Some(map) = LAST_USE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        map.remove(&player);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_cycle_and_wrap() {
        assert_eq!(Mode::Blink.next(), Mode::Encounter);
        assert_eq!(Mode::by_index(5), Mode::Freeze);
        assert_eq!(Mode::by_index(-1), Mode::Blink);
    }

    #[test]
    fn beside_steps_off_the_face() {
        assert_eq!(beside([0, 64, 0], BlockFace::Up), [0, 65, 0]);
        assert_eq!(beside([0, 64, 0], BlockFace::West), [-1, 64, 0]);
    }
}
