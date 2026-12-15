//! The class system's payloads (Java `ClassPackets`, the race and character-creation ids). Class,
//! race and mana reach the client through synced attachments; these carry the requests and the
//! moments that aren't state.

use std::sync::OnceLock;

use mod_api::{
    IPayloadContext, PayloadCodec, PayloadId, PlayerRef, Registrar, ServerHost, ToClient, ToServer,
    VarInt,
};

/// The power-up key was pressed (Java `C2S_POWERUP_EFFECTS_REQUEST_PACKET_ID`). The value is unused.
pub const POWER_UP: &str = "dndclasses:power_up";
/// The power fired (Java `S2C_POWERUP_EFFECTS_PACKET_ID`): client effects such as the music sting.
pub const POWERUP_EFFECTS: &str = "dndclasses:powerup_effects";
/// Race, ancestry and class from the character-creation / picker screen.
pub const CHARACTER_PICK: &str = "dndclasses:character_pick";
/// The server's answer to a join, respawn or pick (Java class/race query and approve packets).
pub const CHARACTER_STATE: &str = "dndclasses:character_state";

/// The Downed player is holding (true) or let go of (false) the power-up key (Java `downed_give_up`).
pub const DOWNED_GIVE_UP: &str = "dndclasses:downed_give_up";
/// The entity id of the Downed player the client holds use on, -1 when it stops (Java
/// `downed_help_hold`).
pub const DOWNED_HELP_HOLD: &str = "dndclasses:downed_help_hold";

/// Open the Attunement Table screen (Java `open_attunement`).
pub const OPEN_ATTUNEMENT: &str = "dndclasses:open_attunement";

/// What the attunement screen asks for, with a node, subclass or entity id, or an ability's short
/// key (Java `unlock_skill`, `equip_skill`, `rank_up_skill`, `bestiary_unlock`, `choose_subclass`,
/// `ability_increase`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillAction {
    Unlock,
    Equip,
    RankUp,
    BestiaryUnlock,
    ChooseSubclass,
    IncreaseAbility,
}

impl SkillAction {
    pub const ALL: [SkillAction; 6] = [
        SkillAction::Unlock,
        SkillAction::Equip,
        SkillAction::RankUp,
        SkillAction::BestiaryUnlock,
        SkillAction::ChooseSubclass,
        SkillAction::IncreaseAbility,
    ];

    pub fn id(self) -> &'static str {
        match self {
            SkillAction::Unlock => "dndclasses:unlock_skill",
            SkillAction::Equip => "dndclasses:equip_skill",
            SkillAction::RankUp => "dndclasses:rank_up_skill",
            SkillAction::BestiaryUnlock => "dndclasses:bestiary_unlock",
            SkillAction::ChooseSubclass => "dndclasses:choose_subclass",
            SkillAction::IncreaseAbility => "dndclasses:ability_increase",
        }
    }

    fn run(self, host: &mut dyn ServerHost, player: PlayerRef, id: &str) {
        use super::progression::actions;
        let _ = match self {
            SkillAction::Unlock => actions::unlock(host, player, id, false),
            SkillAction::Equip => actions::equip(host, player, id, false),
            SkillAction::RankUp => actions::rank_up(host, player, id, false),
            SkillAction::BestiaryUnlock => actions::unlock_bestiary(host, player, id, false),
            SkillAction::ChooseSubclass => actions::choose_subclass(host, player, id, false),
            SkillAction::IncreaseAbility => crate::d20::scores::ability_by_id(id)
                .is_some_and(|a| actions::increase_ability(host, player, a, false)),
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PayloadCodec)]
pub struct CharacterPick {
    pub race: VarInt,
    pub ancestry: VarInt,
    pub class: VarInt,
}

/// What the client needs to decide which picker to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PayloadCodec)]
pub struct CharacterState {
    pub class: VarInt,
    pub race: VarInt,
    pub ancestry: VarInt,
    /// Races are on and the player has none: open the race picker.
    pub race_prompt: bool,
}

static POWER_UP_TOKEN: OnceLock<ToServer<bool>> = OnceLock::new();
static POWERUP_EFFECTS_TOKEN: OnceLock<ToClient<bool>> = OnceLock::new();
static CHARACTER_PICK_TOKEN: OnceLock<ToServer<CharacterPick>> = OnceLock::new();
static CHARACTER_STATE_TOKEN: OnceLock<ToClient<CharacterState>> = OnceLock::new();
static GIVE_UP_TOKEN: OnceLock<ToServer<bool>> = OnceLock::new();
static HELP_HOLD_TOKEN: OnceLock<ToServer<VarInt>> = OnceLock::new();
static OPEN_ATTUNEMENT_TOKEN: OnceLock<ToClient<bool>> = OnceLock::new();
static SKILL_TOKENS: OnceLock<Vec<(SkillAction, ToServer<String>)>> = OnceLock::new();

fn on_server(
    cx: &mut dyn IPayloadContext,
    f: impl FnOnce(&mut dyn ServerHost, PlayerRef),
) -> Result<(), String> {
    let player = cx.player().map_err(|e| format!("{e:?}"))?;
    let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
    f(host, player);
    Ok(())
}

pub fn register(r: &mut dyn Registrar) {
    let mut handlers = r.payload_handlers();
    let mut view = handlers.registrar("1");
    let _ = POWER_UP_TOKEN.set(view.play_to_server_typed::<bool>(
        PayloadId(POWER_UP.into()),
        |_, cx| {
            on_server(cx, |host, player| {
                super::specials::power_up(host, player);
            })
        },
    ));
    let _ = POWERUP_EFFECTS_TOKEN.set(view.play_to_client_typed::<bool>(
        PayloadId(POWERUP_EFFECTS.into()),
        |_, _| {
            crate::client::events::special_fired();
            Ok(())
        },
    ));
    let _ = CHARACTER_PICK_TOKEN.set(view.play_to_server_typed::<CharacterPick>(
        PayloadId(CHARACTER_PICK.into()),
        |pick, cx| {
            on_server(cx, |host, player| {
                super::lifecycle::on_character_pick(
                    host,
                    player,
                    pick.race.0,
                    pick.ancestry.0,
                    pick.class.0,
                )
            })
        },
    ));
    let _ = CHARACTER_STATE_TOKEN.set(view.play_to_client_typed::<CharacterState>(
        PayloadId(CHARACTER_STATE.into()),
        |state, _| {
            crate::client::picker::on_state(state);
            Ok(())
        },
    ));
    let _ = GIVE_UP_TOKEN.set(view.play_to_server_typed::<bool>(
        PayloadId(DOWNED_GIVE_UP.into()),
        |holding, cx| {
            on_server(cx, |_, player| {
                super::downed::set_giving_up(player.uuid(), holding)
            })
        },
    ));
    let _ = HELP_HOLD_TOKEN.set(view.play_to_server_typed::<VarInt>(
        PayloadId(DOWNED_HELP_HOLD.into()),
        |target, cx| {
            on_server(cx, |host, player| {
                super::downed::stabilise::set_holding(host, player, target.0)
            })
        },
    ));
    let _ = OPEN_ATTUNEMENT_TOKEN.set(view.play_to_client_typed::<bool>(
        PayloadId(OPEN_ATTUNEMENT.into()),
        |_, _| {
            crate::client::events::open_attunement();
            Ok(())
        },
    ));
    let mut skill_tokens = Vec::new();
    for action in SkillAction::ALL {
        let token = view
            .play_to_server_typed::<String>(PayloadId(action.id().into()), move |id, cx| {
                on_server(cx, |host, player| action.run(host, player, &id))
            });
        skill_tokens.push((action, token));
    }
    let _ = SKILL_TOKENS.set(skill_tokens);
}

/// Server: open the Attunement Table screen on the player's client.
pub fn send_open_attunement(host: &mut dyn ServerHost, player: PlayerRef) {
    if let Some(token) = OPEN_ATTUNEMENT_TOKEN.get() {
        let _ = token.send(host, player, &true);
    }
}

/// Client: ask the server to unlock, equip, rank up... `id`.
pub fn send_skill_action(host: &mut dyn mod_api::ClientHost, action: SkillAction, id: &str) {
    if let Some((_, token)) = SKILL_TOKENS
        .get()
        .and_then(|t| t.iter().find(|(a, _)| *a == action))
    {
        let _ = token.send(host, &id.to_owned());
    }
}

/// Client: holding (or letting go of) the give-up key while Downed.
pub fn send_give_up(host: &mut dyn mod_api::ClientHost, holding: bool) {
    if let Some(token) = GIVE_UP_TOKEN.get() {
        let _ = token.send(host, &holding);
    }
}

/// Client: the Downed player we hold use on (entity id), or -1.
pub fn send_help_hold(host: &mut dyn mod_api::ClientHost, target: i32) {
    if let Some(token) = HELP_HOLD_TOKEN.get() {
        let _ = token.send(host, &VarInt(target));
    }
}

/// Client: ask the server to fire the power-up.
pub fn send_power_up(host: &mut dyn mod_api::ClientHost) {
    if let Some(token) = POWER_UP_TOKEN.get() {
        let _ = token.send(host, &true);
    }
}

/// Client: send a character pick.
pub fn send_character_pick(host: &mut dyn mod_api::ClientHost, pick: CharacterPick) {
    if let Some(token) = CHARACTER_PICK_TOKEN.get() {
        let _ = token.send(host, &pick);
    }
}

pub fn send_powerup_effects(host: &mut dyn ServerHost, player: PlayerRef) {
    if let Some(token) = POWERUP_EFFECTS_TOKEN.get() {
        let _ = token.send(host, player, &true);
    }
}

pub fn send_character_state(host: &mut dyn ServerHost, player: PlayerRef, state: CharacterState) {
    if let Some(token) = CHARACTER_STATE_TOKEN.get() {
        let _ = token.send(host, player, &state);
    }
}
