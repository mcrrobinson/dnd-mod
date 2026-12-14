//! The d20 rules engine (Java `classes/Abilities/`, `classes/SkillChecks/`, `classes/Conditions/`,
//! `classes/Feats/`): ability scores and the character sheet, d20 rolls, saving throws, conditions and
//! skill checks. Other packages code against the API re-exported here; see PORTING.md "Shared core API".

pub mod checks;
pub mod class_features;
pub mod dice;
pub mod hud;
pub mod label;
pub mod nbt;
pub mod saves;
pub mod scores;
pub mod sheet;

use std::collections::VecDeque;
use std::sync::Mutex;

use mod_api::{ClientHost, EntityRef, Holder, Host, PlayerRef, Registrar, ServerHost};

pub use checks::roll_d20;
pub use dice::{Advantage, Display, Outcome, Roll, RollBuilder, RollKind};
pub use label::Label;
pub use saves::{SaveBuilder, SaveResult, roll_save};
pub use scores::{CharacterSheet, Contribution, Proficiency, RollFilter, RollQuery, Skill};

/// A creature a roll, save or condition is about: any entity, with the player's UUID when it is one.
/// Players are keyed by UUID in attachments (`Holder::Player`), everything else by entity id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Creature {
    pub entity: EntityRef,
    pub player: Option<u128>,
}

impl Creature {
    pub fn player(p: PlayerRef) -> Creature {
        Creature { entity: p.entity(), player: Some(p.uuid()) }
    }

    /// Any entity; finds out whether it is a player.
    pub fn of(host: &mut dyn ServerHost, entity: EntityRef) -> Creature {
        let is_player = entity.kind(host).is_some_and(|k| k.id(host) == "minecraft:player");
        let player = if is_player { entity.uuid(host) } else { None };
        Creature { entity, player }
    }

    /// From an event's entity id.
    pub fn by_id(host: &mut dyn ServerHost, id: u32) -> Option<Creature> {
        let e = host.entity(id)?;
        Some(Creature::of(host, e))
    }

    pub fn is_player(self) -> bool {
        self.player.is_some()
    }

    pub fn holder(self) -> Holder {
        match self.player {
            Some(u) => Holder::Player(u),
            None => Holder::Entity(self.entity.id()),
        }
    }

    pub fn uuid(self, host: &mut dyn ServerHost) -> Option<u128> {
        self.player.or_else(|| self.entity.uuid(host))
    }

    pub fn player_ref(self, host: &mut dyn ServerHost) -> Option<PlayerRef> {
        host.player(self.player?)
    }

    /// The level's game time (Java `world.getTime()`), 0 when the entity is gone.
    pub fn game_time(self, host: &dyn Host) -> i64 {
        self.entity.level(host).and_then(|l| l.game_time(host)).unwrap_or(0)
    }

    pub fn name(self, host: &dyn Host) -> String {
        self.entity.name(host).unwrap_or_else(|| "?".into())
    }

    pub fn alive(self, host: &dyn Host) -> bool {
        host.living(self.entity).and_then(|l| l.alive(host)).unwrap_or(false)
    }
}

// ---------------------------------------------------------------- logs

/// The last `[D20]` / `[Conditions]` lines, newest last.
// TODO(horizon-api): no logging facade in mod_api without adding the `log` crate (needs a registry lock);
// lines are kept here for `/dndclass d20log` and tests.
static LOG: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
const LOG_LINES: usize = 200;

pub fn log(line: String) {
    if let Ok(mut l) = LOG.lock() {
        if l.len() >= LOG_LINES {
            l.pop_front();
        }
        l.push_back(line);
    }
}

pub fn recent_log(n: usize) -> Vec<String> {
    LOG.lock().map(|l| l.iter().rev().take(n).rev().cloned().collect()).unwrap_or_default()
}

// ---------------------------------------------------------------- hook entry points (called from lib.rs)

pub fn register(r: &mut dyn Registrar) {
    sheet::bootstrap();
    class_features::register();
    hud::register(r);
}

pub fn register_gui_layers(layers: &mut Vec<mod_api::GuiLayer>) {
    hud::register_layers(layers);
}

pub fn server_tick(host: &mut dyn ServerHost) {
    sheet::tick();
    saves::tick(host);
}

pub fn server_stopped() {
    class_features::server_stopped();
}

pub fn player_logged_in(host: &mut dyn ServerHost, player: u128) {
    if let Some(p) = host.player(player) {
        sheet::invalidate(host, p);
    }
}

pub fn player_logged_out(player: u128) {
    sheet::forget(player);
    saves::forget(player);
}

pub fn player_respawned(host: &mut dyn ServerHost, player: u128) {
    if let Some(p) = host.player(player) {
        sheet::invalidate(host, p);
    }
}

pub fn client_tick(host: &mut dyn ClientHost) {
    sheet::client_tick(host);
    hud::client_tick(host);
}

pub fn gui_layer_draw(host: &dyn ClientHost, layer: &str, draw: &mut dyn mod_api::DrawContext) {
    hud::draw(host, layer, draw);
}
