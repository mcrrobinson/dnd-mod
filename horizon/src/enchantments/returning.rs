//! Returning (Java `Misc/Returning`, `TridentEntityMixin`, `ProjectileEntityMixin`): a thrown
//! trident goes straight back into the thrower's inventory once it hits; a snowball, egg or ender
//! pearl gives one back on impact (its normal effect still happens).

use std::sync::Mutex;

use mod_api::{Flow, ItemStack, ProjectileImpactEvent, ServerHost, Tag};

use super::RETURNING;
use crate::items::stack;

/// The thrown item a projectile carries (`Item` for thrown items, `item` for a trident).
fn carried_item(host: &mut dyn ServerHost, projectile: mod_api::EntityRef) -> Option<ItemStack> {
    let nbt = projectile.nbt(host)?;
    let tag = nbt
        .get(&"item".into())
        .or_else(|| nbt.get(&"Item".into()))?
        .clone();
    match tag {
        Tag::Compound(c) => ItemStack::from_saved_nbt(host, &c),
        _ => None,
    }
}

pub fn projectile_impact(host: &mut dyn ServerHost, event: &ProjectileImpactEvent<'_>) -> Flow {
    if event.owner == 0 {
        return Flow::Continue;
    }
    let trident = event.kind == "minecraft:trident";
    if !trident
        && !matches!(
            event.kind,
            "minecraft:snowball" | "minecraft:egg" | "minecraft:ender_pearl"
        )
    {
        return Flow::Continue;
    }
    let Some(projectile) = host.entity(event.projectile) else {
        return Flow::Continue;
    };
    let Some(item) = carried_item(host, projectile) else {
        return Flow::Continue;
    };
    if stack::enchantment_level(&item, RETURNING) == 0 {
        return Flow::Continue;
    }
    // Only to a living player who threw it, in the same world.
    let Some(owner) = host.entity(event.owner) else {
        return Flow::Continue;
    };
    let Some(uuid) = owner.known_uuid(host) else {
        return Flow::Continue;
    };
    let Some(player) = host.player(uuid) else {
        return Flow::Continue;
    };
    if host.living(owner).and_then(|l| l.alive(host)) != Some(true) {
        return Flow::Continue;
    }
    if player.entity().level(host) != projectile.level(host) {
        return Flow::Continue;
    }
    // A creative throw used nothing up: give nothing back.
    if player.is_creative(host) == Some(true) {
        return Flow::Continue;
    }
    let mut back = item;
    if !trident {
        let _ = back.set_count(1);
    }
    if trident {
        // Let the hit land (damage, channeling) first; the trident comes back at the tick's end.
        if let Ok(mut pending) = PENDING.lock()
            && !pending.iter().any(|(id, _, _)| *id == event.projectile)
        {
            pending.push((event.projectile, uuid, back));
        }
    } else {
        give_back(host, player, back);
    }
    Flow::Continue
}

static PENDING: Mutex<Vec<(u32, u128, ItemStack)>> = Mutex::new(Vec::new());

/// End of the server tick: returns the tridents that hit this tick.
pub fn server_tick_end(host: &mut dyn ServerHost) {
    let pending = match PENDING.lock() {
        Ok(mut p) if !p.is_empty() => std::mem::take(&mut *p),
        _ => return,
    };
    for (id, uuid, item) in pending {
        let (Some(projectile), Some(player)) = (host.entity(id), host.player(uuid)) else {
            continue;
        };
        if !host.entity_is_valid(projectile) {
            continue;
        }
        projectile.discard(host);
        give_back(host, player, item);
        player.play_sound(
            host,
            "minecraft:item.trident.return",
            mod_api::SoundSource::Players,
            1.0,
            1.0,
        );
    }
}

/// Into the inventory, or at the player's feet when it is full.
fn give_back(host: &mut dyn ServerHost, player: mod_api::PlayerRef, item: ItemStack) {
    if player.give_stack(host, item.clone()).is_err() {
        let _ = player.drop_stack(host, item, false);
    }
}
