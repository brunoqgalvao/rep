//! Every tuning constant in one place. Defaults are the "reference world";
//! the balance example (Task 12) is how you re-tune them.

use crate::biome::BiomeParams;

#[derive(Clone, Copy, Debug)]
pub struct Config {
    // world
    pub world_size: f32,           // side length of the square torus, world units
    pub initial_creatures: u32,
    pub initial_food: u32,
    // food
    pub food_patches: u32,         // number of gaussian patches
    pub patch_sigma: f32,          // gaussian spread of a patch
    pub patch_drift: f32,          // patch drift speed, units/tick
    pub food_energy: f32,          // energy per food item
    pub food_per_tick: f32,        // items spawned per tick at abundance 1.0
    pub max_food: u32,
    // senses & actions
    pub sense_radius: f32,
    pub eat_radius: f32,           // scaled by creature size
    pub bite_range: f32,           // scaled by attacker size
    pub bite_size_ratio: f32,      // attacker must be >= ratio × target size
    pub bite_damage: f32,          // energy drained per landed bite
    pub bite_cost: f32,            // dissipated per bite attempt
    // energy model
    pub metabolism: f32,           // base upkeep per tick, × size × sqrt(efficiency)
    pub move_cost: f32,            // × speed × size per tick
    pub max_speed: f32,            // world units/tick at thrust 1, × speed_bias
    pub max_turn: f32,             // radians/tick at |turn| 1
    pub max_energy_per_size: f32,  // storage cap = this × size
    pub repro_threshold_per_size: f32, // reproduce when energy >= this × size
    pub initial_energy: f32,
    pub corpse_energy_per_size: f32,   // corpse food amount = this × size
    // mutation
    pub mutation_sigma: f32,
    pub saltation_prob: f32,
    pub saltation_sigma: f32,
    pub hue_sigma: f32,
    // biomes
    pub biome_seeds: u32,        // number of Voronoi seed points on the torus
    pub biome_tile_res: u32,     // tile-map resolution (res × res u8 lookup)
    pub biomes: [BiomeParams; 3], // per-kind economics + display color (index by BiomeKind)
}

impl Default for Config {
    fn default() -> Self {
        Config {
            // Larger, sparser world + slower creatures ⇒ each biome region is
            // large relative to a creature's lifetime movement, so migration
            // (gene flow) is low enough for local trait adaptation. Food rate is
            // NOT scaled with area (a denser, well-fed world converges to one
            // small-fast grazer); the moderate density keeps competition up and
            // a living population ~350-900. See reference_world_speciates().
            world_size: 6144.0,
            initial_creatures: 300,
            initial_food: 5000,
            food_patches: 20,
            patch_sigma: 250.0,
            patch_drift: 0.05,
            food_energy: 30.0,
            food_per_tick: 3.0,
            max_food: 35_000,
            sense_radius: 160.0,
            eat_radius: 8.0,
            bite_range: 12.0,
            bite_size_ratio: 1.25,
            bite_damage: 40.0,
            bite_cost: 2.0,
            metabolism: 0.15,
            move_cost: 0.05,
            max_speed: 2.0,
            max_turn: 0.3,
            max_energy_per_size: 200.0,
            repro_threshold_per_size: 150.0,
            initial_energy: 80.0,
            corpse_energy_per_size: 25.0,
            mutation_sigma: 0.08,
            saltation_prob: 0.01,
            saltation_sigma: 0.5,
            hue_sigma: 0.008,
            // 3 seeds ⇒ one large Voronoi region per kind, so a creature can
            // live its whole life in one biome (larger regions relative to
            // lifetime movement is the strongest gene-flow lever). Multipliers
            // below are the Chunk-B tuning result: cheap-move + food-rich Plains
            // lets large-bodied grazers win, very expensive-move Forest forces
            // small darters, harsh-metabolism Tundra punishes large bodies. The
            // strongest emergent split is SIZE (Plains ~2× Forest) with a
            // secondary Forest speed split. See reference_world_speciates().
            biome_seeds: 3,
            biome_tile_res: 128,
            biomes: [
                // Plains: cheap running, rich food → large-bodied grazers
                BiomeParams {
                    move_cost_mult: 0.25,
                    metabolism_mult: 1.0,
                    food_richness_mult: 1.6,
                    color: [0.20, 0.60, 0.50], // teal-green
                },
                // Forest: running very costly, leaner food → small, slow residents
                BiomeParams {
                    move_cost_mult: 5.0,
                    metabolism_mult: 1.0,
                    food_richness_mult: 1.1,
                    color: [0.10, 0.40, 0.15], // deep green
                },
                // Tundra: high metabolic drain → punishes large bodies
                BiomeParams {
                    move_cost_mult: 1.0,
                    metabolism_mult: 2.0,
                    food_richness_mult: 1.6,
                    color: [0.70, 0.85, 0.95], // pale blue
                },
            ],
        }
    }
}

impl Config {
    pub fn validate(&self) -> Result<(), String> {
        let positives: &[(f32, &str)] = &[
            (self.world_size, "world_size"),
            (self.patch_sigma, "patch_sigma"),
            (self.food_energy, "food_energy"),
            (self.sense_radius, "sense_radius"),
            (self.eat_radius, "eat_radius"),
            (self.bite_range, "bite_range"),
            (self.bite_size_ratio, "bite_size_ratio"),
            (self.max_speed, "max_speed"),
            (self.max_turn, "max_turn"),
            (self.max_energy_per_size, "max_energy_per_size"),
            (self.repro_threshold_per_size, "repro_threshold_per_size"),
            (self.initial_energy, "initial_energy"),
        ];
        for (v, name) in positives {
            if !(v.is_finite() && *v > 0.0) {
                return Err(format!("{name} must be finite and > 0, got {v}"));
            }
        }
        let non_negatives: &[(f32, &str)] = &[
            (self.patch_drift, "patch_drift"),
            (self.food_per_tick, "food_per_tick"),
            (self.bite_damage, "bite_damage"),
            (self.bite_cost, "bite_cost"),
            (self.metabolism, "metabolism"),
            (self.move_cost, "move_cost"),
            (self.corpse_energy_per_size, "corpse_energy_per_size"),
            (self.mutation_sigma, "mutation_sigma"),
            (self.saltation_prob, "saltation_prob"),
            (self.saltation_sigma, "saltation_sigma"),
            (self.hue_sigma, "hue_sigma"),
        ];
        for (v, name) in non_negatives {
            if !(v.is_finite() && *v >= 0.0) {
                return Err(format!("{name} must be finite and >= 0, got {v}"));
            }
        }
        if self.initial_creatures == 0 {
            return Err("initial_creatures must be > 0".into());
        }
        if self.food_patches == 0 {
            return Err("food_patches must be > 0".into());
        }
        if self.sense_radius * 2.0 > self.world_size {
            return Err("world_size must be > 2 × sense_radius".into());
        }
        for (i, b) in self.biomes.iter().enumerate() {
            let mults: &[(f32, &str)] = &[
                (b.move_cost_mult, "move_cost_mult"),
                (b.metabolism_mult, "metabolism_mult"),
                (b.food_richness_mult, "food_richness_mult"),
            ];
            for (v, name) in mults {
                if !(v.is_finite() && *v > 0.0) {
                    return Err(format!("biomes[{i}].{name} must be finite and > 0, got {v}"));
                }
            }
        }
        if self.biome_seeds < 3 {
            return Err(format!("biome_seeds must be >= 3, got {}", self.biome_seeds));
        }
        if !(8..=1024).contains(&self.biome_tile_res) {
            return Err(format!(
                "biome_tile_res must be in 8..=1024, got {}",
                self.biome_tile_res
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        assert!(Config::default().validate().is_ok());
    }

    #[test]
    fn rejects_nonpositive_world() {
        let mut c = Config::default();
        c.world_size = 0.0;
        assert!(c.validate().is_err());
    }

    #[test]
    fn rejects_nan() {
        let mut c = Config::default();
        c.metabolism = f32::NAN;
        assert!(c.validate().is_err());
    }

    #[test]
    fn rejects_zero_population() {
        let mut c = Config::default();
        c.initial_creatures = 0;
        assert!(c.validate().is_err());
    }

    #[test]
    fn rejects_bad_biome_mult() {
        let mut c = Config::default();
        c.biomes[1].move_cost_mult = 0.0;
        assert!(c.validate().is_err());
        let mut c = Config::default();
        c.biomes[2].metabolism_mult = f32::NAN;
        assert!(c.validate().is_err());
    }

    #[test]
    fn rejects_too_few_biome_seeds() {
        let mut c = Config::default();
        c.biome_seeds = 2;
        assert!(c.validate().is_err());
    }

    #[test]
    fn rejects_bad_biome_res() {
        let mut c = Config::default();
        c.biome_tile_res = 4;
        assert!(c.validate().is_err());
        let mut c = Config::default();
        c.biome_tile_res = 2048;
        assert!(c.validate().is_err());
    }
}
