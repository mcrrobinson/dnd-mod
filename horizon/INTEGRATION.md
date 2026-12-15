# Stub → real call map

Each package replaces its own `TODO(merge)` stubs with these calls (from the systems integration pass). Delete the
row once done.

| Package | Stub | Call |
|-|-|-|
| d20 | `sheet.rs:98/304`, `traps.rs:45`, `feats.rs:191/350`, `conditions/ticker.rs:26` | already provided by `systems/integration.rs`; delete the comments |
| quest | `contracts.rs` party / XP | `party::members` / `same_party`; `progression::add_xp` |
| quest | `mod.rs` party leave | `party::command::add_leave_listener` |
| entities | `stubs.rs` party | `party::members_loaded(uuid)` (needs no host) |
| entities | `stubs.rs` downed / dm | `downed::is_downed_now(uuid)`; `dm::is_dm` |
