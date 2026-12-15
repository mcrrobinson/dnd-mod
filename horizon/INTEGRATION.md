# Stub → real call map

Each package replaces its own `TODO(merge)` stubs with these calls (from the systems integration pass). Delete the
row once done.

| Package | Stub | Call |
|-|-|-|
| d20 | `sheet.rs:98/304`, `traps.rs:45`, `feats.rs:191/350`, `conditions/ticker.rs:26` | already provided by `systems/integration.rs`; delete the comments |
| classes | `common.rs` rank | `progression::current(h,u).rank(&tree::root(class).id)` or `specials::root_rank(&progress)` |
| classes | `common.rs` has_passive | `progression::has_passive(h,u,id)` |
| classes | `common.rs` has_subclass | `progression::current(h,u).has_subclass(id)` |
| classes | `common.rs` class_level | `progression::current(h,u).level()` |
| classes | `common.rs` same_party / nearby_party_members | `party::same_party(h,a,b)` / `party::nearby_members(h, PlayerRef, r)` |
| classes | `cleric.rs` triage | `party::synergies::triage_ticks(h, healer, target, ticks)` |
| classes | `fighter.rs` downed | `downed::is_downed_now(u)` |
| classes | `bard.rs` bestiary / party | `progression::current(..).bestiary` / `bestiary_rank`; `party::same_party` |
| classes | `artificer.rs` XP | `progression::add_xp` |
| classes | `mod.rs` power_up | power key falls back to `classes::special_for`; `classes::power_up` is unused (delete or keep) |
| races | `mod.rs` ancestry | `lifecycle::ancestry_of` |
| races | `mod.rs` downed | `downed::is_downed_now` |
| races | `breath.rs` | d20 `conditions::can_act` / saves |
| quest | `contracts.rs` party / XP | `party::members` / `same_party`; `progression::add_xp` |
| quest | `mod.rs` party leave | `party::command::add_leave_listener` |
| entities | `stubs.rs` party | `party::members_loaded(uuid)` (needs no host) |
| entities | `stubs.rs` downed / dm | `downed::is_downed_now(uuid)`; `dm::is_dm` |
