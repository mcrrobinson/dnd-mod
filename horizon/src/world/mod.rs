//! Worldgen: the mod's structures, built in code (Java `world/gen`), and the Underdark (Java
//! `world/underdark`). `layout` holds the pure layout code; `glue` registers it with Horizon.

pub mod commands;
pub mod glue;
pub mod homes;
pub mod layout;
pub mod moonwell;
pub mod sanctum_refuge;
pub mod spawns;
pub mod traps;
pub mod underdark;

pub use glue::register;
