//! Registers the Underdark level (Java: the data-pack `dimension/underdark.json` and
//! `dimension_type/underdark.json`). The terrain itself is data: `worldgen/noise_settings/underdark.json`, the
//! five biomes and their features, converted by the assets package. A data pack's own dimension or dimension
//! type JSON for `dndclasses:underdark` replaces the matching half of this registration.

use super::{
    BOTTOM_Y, DARKLAKE, FAERZRESS_HOLLOWS, FUNGAL_FOREST, GREY_REACHES, MYCELIAL_CAVERNS, TOP_Y,
};
use mod_api::{BiomePoint, BiomeSourceKind, DimensionSettings, Registrar};

/// One biome's climate ranges in the Underdark's multi-noise source (continentalness, erosion, weirdness and
/// depth are all 0, offset 0), as the Java dimension JSON lists them.
fn point(biome: &str, temperature: (f32, f32), humidity: (f32, f32)) -> BiomePoint {
    BiomePoint {
        biome: biome.into(),
        temperature,
        humidity,
        continentalness: (0.0, 0.0),
        erosion: (0.0, 0.0),
        depth: (0.0, 0.0),
        weirdness: (0.0, 0.0),
        offset: 0.0,
    }
}

/// The biome points, cut at the climate noises' quantiles so each region gets about a fifth of the ground.
pub fn biome_points() -> Vec<BiomePoint> {
    vec![
        point(FUNGAL_FOREST, (-0.1378, 0.1378), (-0.0633, 2.0)),
        point(MYCELIAL_CAVERNS, (0.1378, 2.0), (-0.0633, 2.0)),
        point(DARKLAKE, (-2.0, -0.1378), (-0.0633, 2.0)),
        point(FAERZRESS_HOLLOWS, (-2.0, 0.0), (-2.0, -0.0633)),
        point(GREY_REACHES, (0.0, 2.0), (-2.0, -0.0633)),
    ]
}

pub fn settings() -> DimensionSettings {
    let height = TOP_Y - BOTTOM_Y + 1;
    DimensionSettings {
        min_y: BOTTOM_Y,
        height,
        logical_height: height,
        has_skylight: false,
        has_ceiling: true,
        noise_settings: "dndclasses:underdark".into(),
        biome: FUNGAL_FOREST.into(),
        biome_source: BiomeSourceKind::Points,
        biome_points: biome_points(),
        // Java: "fixed_time": 18000 (always midnight).
        // TODO(horizon-api): DimensionSettings can fix the time but not choose which time; the mod's night
        // checks (GameTime.UNDERDARK_TIME, systems package) must treat the Underdark as midnight themselves.
        has_fixed_time: true,
        day_cycle: "none".into(),
        coordinate_scale: 1.0,
        ambient_light: 0.05,
        infiniburn: "#minecraft:infiniburn_overworld".into(),
        monster_spawn_light_level: (0, 7),
        monster_spawn_block_light_limit: 0,
        // No sky, sun or clouds. TODO(horizon-api): the Java's client effects `dndclasses:underdark` (darkened
        // lightmap, the Darklake's close mist) have no dimension-effects route; the biome fog still applies.
        skybox: "none".into(),
        respawn_anchor_works: false,
        // Not natural: nether portals don't spawn piglins; not piglin-safe: piglins zombify.
        nether_portal_spawns_piglin: false,
        piglins_zombify: true,
        can_start_raid: false,
        sky_light_level: 0.0,
        bed_can_sleep: "always".into(),
        bed_can_set_spawn: "always".into(),
        ..DimensionSettings::default()
    }
}

pub fn register(registrar: &mut dyn Registrar) {
    registrar.register_dimension("underdark", settings());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_matches_the_java_dimension_type() {
        let s = settings();
        assert_eq!((s.min_y, s.height, s.logical_height), (-256, 192, 192));
        assert_eq!(s.min_y % 16, 0);
        assert_eq!(s.height % 16, 0);
        assert_eq!(s.biome_points.len(), 5);
    }
}
