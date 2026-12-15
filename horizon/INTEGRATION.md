# Stub → real call map

Each package replaces its own `TODO(merge)` stubs with these calls (from the systems integration pass). Delete the
row once done.

| Package | Stub | Call |
|-|-|-|
| d20 | `sheet.rs:98/304`, `traps.rs:45`, `feats.rs:191/350`, `conditions/ticker.rs:26` | already provided by `systems/integration.rs`; delete the comments |
| magic | `attunement.rs` level / subclass / table | `progression::current(..).level()`, `ClassProgress::has_subclass`, `progression::actions::at_attunement_table` |
| magic | `attunement.rs`, `identify.rs`, `wondrous/mod.rs`, `wondrous/boss.rs` long-rest hooks | `rest::add_after_rest` (check `RestKind::Long`) |
| magic | `wondrous/boss.rs` party / conditions | `party::nearby_members`; d20 conditions |
| magic | `wondrous/rod.rs` | `obstacles::interactions::is_protected` |
| items | `potions.rs`, `staffs.rs`, `instruments.rs` class | `lifecycle::class_of` (or keep the `CHARACTER` read) |
| items | `misc.rs` conditions | d20 conditions |
| quest | `contracts.rs` party / XP | `party::members` / `same_party`; `progression::add_xp` |
| quest | `mod.rs` party leave | `party::command::add_leave_listener` |
| entities | `stubs.rs` party | `party::members_loaded(uuid)` (needs no host) |
| entities | `stubs.rs` downed / dm | `downed::is_downed_now(uuid)`; `dm::is_dm` |
