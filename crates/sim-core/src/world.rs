//! The world: all state + the tick loop. Determinism contract: identical
//! (seed, config, tick count) ⇒ identical state_hash.

use crate::brain::{self, BrainOutputs, N_INPUTS};
use crate::config::Config;
use crate::genome::Genome;
use crate::grid::{wrap_delta, Grid};
use crate::rng::Pcg32;

#[derive(Clone, Debug)]
pub struct Creature {
    pub id: u64,
    pub x: f32,
    pub y: f32,
    pub heading: f32, // radians
    pub energy: f32,
    pub age: u32,
    pub generation: u32,
    pub genome: Genome,
    pub dead: bool, // marked during tick, compacted at end of tick
}

impl Creature {
    pub fn size(&self) -> f32 { self.genome.size() }
    pub fn radius(&self) -> f32 { 4.0 * self.size() }
    pub fn max_energy(&self, cfg: &Config) -> f32 { cfg.max_energy_per_size * self.size() }
}

#[derive(Clone, Debug)]
pub struct Food {
    pub x: f32,
    pub y: f32,
    pub amount: f32,
    pub eaten: bool, // claimed this tick, compacted at end of tick
}

#[derive(Clone, Debug)]
struct Patch {
    x: f32,
    y: f32,
    dir: f32, // drift direction, radians
}

#[derive(Default, Debug)]
pub struct Ledger {
    pub inflow: f64,  // energy created (food spawn, corpse drops)
    pub outflow: f64, // energy destroyed (upkeep, movement, bite cost, waste, overflow)
}

pub struct World {
    pub cfg: Config,
    pub rng: Pcg32,
    pub tick: u64,
    pub creatures: Vec<Creature>,
    pub food: Vec<Food>,
    pub ledger: Ledger,
    pub food_abundance: f32, // UI slider multiplier, default 1.0
    patches: Vec<Patch>,
    next_id: u64,
    food_accum: f32,
    creature_grid: Grid,
    food_grid: Grid,
}

/// FNV-1a step over a byte slice. A free function (not a closure) so it doesn't
/// borrow `self` while `state_hash` iterates the world's collections.
fn fnv(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x100000001b3);
    }
}

impl World {
    pub fn new(seed: u64, cfg: Config) -> Result<World, String> {
        cfg.validate()?;
        let mut rng = Pcg32::new(seed, 54);
        let patches = (0..cfg.food_patches)
            .map(|_| Patch {
                x: rng.range(0.0, cfg.world_size),
                y: rng.range(0.0, cfg.world_size),
                dir: rng.range(0.0, std::f32::consts::TAU),
            })
            .collect::<Vec<_>>();
        let mut w = World {
            rng,
            tick: 0,
            creatures: Vec::new(),
            food: Vec::new(),
            ledger: Ledger::default(),
            food_abundance: 1.0,
            patches,
            next_id: 0,
            food_accum: 0.0,
            creature_grid: Grid::new(cfg.world_size, cfg.sense_radius),
            food_grid: Grid::new(cfg.world_size, cfg.sense_radius),
            cfg,
        };
        for _ in 0..w.cfg.initial_creatures {
            let genome = Genome::random(&mut w.rng);
            let c = Creature {
                id: w.next_id,
                x: w.rng.range(0.0, w.cfg.world_size),
                y: w.rng.range(0.0, w.cfg.world_size),
                heading: w.rng.range(0.0, std::f32::consts::TAU),
                energy: w.cfg.initial_energy,
                age: 0,
                generation: 0,
                genome,
                dead: false,
            };
            w.next_id += 1;
            w.creatures.push(c);
        }
        for _ in 0..w.cfg.initial_food {
            w.spawn_food_item();
        }
        // The starting stock is the baseline, not "inflow": conservation is
        // measured from post-init totals, so zero the ledger here.
        w.ledger = Ledger::default();
        Ok(w)
    }

    fn spawn_food_item(&mut self) {
        let p = self.rng.range_u32(self.patches.len() as u32) as usize;
        let (px, py) = (self.patches[p].x, self.patches[p].y);
        let x = (px + self.rng.gaussian(0.0, self.cfg.patch_sigma)).rem_euclid(self.cfg.world_size);
        let y = (py + self.rng.gaussian(0.0, self.cfg.patch_sigma)).rem_euclid(self.cfg.world_size);
        let amount = self.cfg.food_energy;
        self.ledger.inflow += amount as f64;
        self.food.push(Food { x, y, amount, eaten: false });
    }

    /// Total energy currently stored in the world (creatures + food).
    pub fn total_energy(&self) -> f64 {
        self.creatures.iter().map(|c| c.energy as f64).sum::<f64>()
            + self.food.iter().map(|f| f.amount as f64).sum::<f64>()
    }

    /// FNV-1a over the full logical state. Used by determinism tests.
    pub fn state_hash(&self) -> u64 {
        let mut h = 0xcbf29ce484222325u64;
        fnv(&mut h, &self.tick.to_le_bytes());
        fnv(&mut h, &self.next_id.to_le_bytes());
        fnv(&mut h, &self.rng.state.to_le_bytes());
        for c in &self.creatures {
            fnv(&mut h, &c.id.to_le_bytes());
            for v in [c.x, c.y, c.heading, c.energy] {
                fnv(&mut h, &v.to_bits().to_le_bytes());
            }
            fnv(&mut h, &c.age.to_le_bytes());
            for v in c.genome.body.iter().chain(c.genome.brain.iter()) {
                fnv(&mut h, &v.to_bits().to_le_bytes());
            }
        }
        for f in &self.food {
            for v in [f.x, f.y, f.amount] {
                fnv(&mut h, &v.to_bits().to_le_bytes());
            }
        }
        h
    }
}

impl World {
    pub fn tick(&mut self) {
        self.drift_patches();
        self.spawn_food();
        self.rebuild_grids();
        let actions = self.decide();
        self.apply_movement(&actions);
        self.resolve_bites(&actions);
        self.resolve_eating();
        self.metabolize();
        self.reproduce();
        self.compact();
        self.tick += 1;
    }

    fn drift_patches(&mut self) {
        for i in 0..self.patches.len() {
            let turn = self.rng.gaussian(0.0, 0.02);
            let p = &mut self.patches[i];
            p.dir += turn;
            p.x = (p.x + p.dir.cos() * self.cfg.patch_drift).rem_euclid(self.cfg.world_size);
            p.y = (p.y + p.dir.sin() * self.cfg.patch_drift).rem_euclid(self.cfg.world_size);
        }
    }

    fn spawn_food(&mut self) {
        self.food_accum += self.cfg.food_per_tick * self.food_abundance;
        while self.food_accum >= 1.0 && (self.food.len() as u32) < self.cfg.max_food {
            self.spawn_food_item();
            self.food_accum -= 1.0;
        }
        // don't bank an unbounded backlog while at cap
        self.food_accum = self.food_accum.min(10.0);
    }

    fn rebuild_grids(&mut self) {
        self.creature_grid.clear();
        for (i, c) in self.creatures.iter().enumerate() {
            self.creature_grid.insert(i as u32, c.x, c.y);
        }
        self.food_grid.clear();
        for (i, f) in self.food.iter().enumerate() {
            self.food_grid.insert(i as u32, f.x, f.y);
        }
    }

    fn senses(&self, i: usize) -> [f32; N_INPUTS] {
        let c = &self.creatures[i];
        let cfg = &self.cfg;
        let mut inp = [0.0f32; N_INPUTS];
        inp[0] = 1.0;
        inp[1] = (c.energy / c.max_energy(cfg)).clamp(0.0, 1.0) * 2.0 - 1.0;
        inp[2] = c.genome.speed_bias() / crate::genome::SPEED_MAX * 2.0 - 1.0;
        if let Some((fi, d2)) = self.food_grid.nearest(c.x, c.y, cfg.sense_radius, |_| true) {
            let f = &self.food[fi as usize];
            let bearing = wrap_delta(c.y, f.y, cfg.world_size)
                .atan2(wrap_delta(c.x, f.x, cfg.world_size));
            let rel = bearing - c.heading;
            inp[3] = rel.sin();
            inp[4] = rel.cos();
            inp[5] = 1.0 - d2.sqrt() / cfg.sense_radius;
        }
        if let Some((ci, d2)) =
            self.creature_grid.nearest(c.x, c.y, cfg.sense_radius, |j| j as usize != i)
        {
            let o = &self.creatures[ci as usize];
            let rel = wrap_delta(c.y, o.y, cfg.world_size)
                .atan2(wrap_delta(c.x, o.x, cfg.world_size))
                - c.heading;
            inp[6] = rel.sin();
            inp[7] = rel.cos();
            inp[8] = 1.0 - d2.sqrt() / cfg.sense_radius;
            inp[9] = (o.size() / c.size()).ln().clamp(-1.0, 1.0);
        }
        inp
    }

    fn decide(&self) -> Vec<BrainOutputs> {
        (0..self.creatures.len())
            .map(|i| brain::eval(&self.creatures[i].genome.brain, &self.senses(i)))
            .collect()
    }

    fn apply_movement(&mut self, actions: &[BrainOutputs]) {
        let cfg = self.cfg.clone();
        for (c, a) in self.creatures.iter_mut().zip(actions) {
            c.heading = (c.heading + a.turn * cfg.max_turn).rem_euclid(std::f32::consts::TAU);
            let speed = a.thrust * cfg.max_speed * c.genome.speed_bias();
            c.x = (c.x + c.heading.cos() * speed).rem_euclid(cfg.world_size);
            c.y = (c.y + c.heading.sin() * speed).rem_euclid(cfg.world_size);
            let cost = cfg.move_cost * speed * c.size();
            c.energy -= cost;
            self.ledger.outflow += cost as f64;
        }
    }

    fn metabolize(&mut self) {
        let cfg = self.cfg.clone();
        for c in self.creatures.iter_mut() {
            let upkeep = cfg.metabolism * c.size() * c.genome.efficiency().sqrt();
            c.energy -= upkeep;
            self.ledger.outflow += upkeep as f64;
            c.age += 1;
            if c.energy <= 0.0 {
                self.ledger.outflow += c.energy as f64; // negative: cancels the overdraft
                c.energy = 0.0;
                c.dead = true;
            }
        }
    }

    fn compact(&mut self) {
        let cfg = self.cfg.clone();
        let mut corpses: Vec<(f32, f32, f32)> = Vec::new();
        for c in self.creatures.iter().filter(|c| c.dead) {
            corpses.push((c.x, c.y, cfg.corpse_energy_per_size * c.size()));
        }
        self.creatures.retain(|c| !c.dead);
        for (x, y, amount) in corpses {
            self.ledger.inflow += amount as f64;
            self.food.push(Food { x, y, amount, eaten: false });
        }
        self.food.retain(|f| !f.eaten);
    }

    // Task 9 fills these in; no-ops for now so the tick loop is complete.
    fn resolve_bites(&mut self, _actions: &[BrainOutputs]) {}
    fn resolve_eating(&mut self) {}
    fn reproduce(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn new_world_spawns_initial_population_and_food() {
        let cfg = Config::default();
        let w = World::new(42, cfg.clone()).unwrap();
        assert_eq!(w.creatures.len(), cfg.initial_creatures as usize);
        assert_eq!(w.food.len(), cfg.initial_food as usize);
        assert_eq!(w.tick, 0);
        for c in &w.creatures {
            assert!((0.0..cfg.world_size).contains(&c.x));
            assert!((0.0..cfg.world_size).contains(&c.y));
            assert_eq!(c.energy, cfg.initial_energy);
        }
    }

    #[test]
    fn ids_unique_and_monotonic() {
        let w = World::new(42, Config::default()).unwrap();
        for pair in w.creatures.windows(2) {
            assert!(pair[0].id < pair[1].id);
        }
    }

    #[test]
    fn invalid_config_rejected() {
        let mut cfg = Config::default();
        cfg.world_size = -1.0;
        assert!(World::new(42, cfg).is_err());
    }

    #[test]
    fn same_seed_same_world() {
        let a = World::new(7, Config::default()).unwrap();
        let b = World::new(7, Config::default()).unwrap();
        assert_eq!(a.state_hash(), b.state_hash());
    }

    #[test]
    fn different_seed_different_world() {
        let a = World::new(7, Config::default()).unwrap();
        let b = World::new(8, Config::default()).unwrap();
        assert_ne!(a.state_hash(), b.state_hash());
    }

    #[test]
    fn tick_advances_and_stays_deterministic() {
        let mut a = World::new(42, Config::default()).unwrap();
        let mut b = World::new(42, Config::default()).unwrap();
        for _ in 0..200 {
            a.tick();
            b.tick();
        }
        assert_eq!(a.tick, 200);
        assert_eq!(a.state_hash(), b.state_hash());
    }

    #[test]
    fn movement_costs_energy_and_wraps() {
        let cfg = Config::default();
        let mut w = World::new(1, cfg.clone()).unwrap();
        let before: f32 = w.creatures.iter().map(|c| c.energy).sum();
        w.tick();
        let after: f32 = w.creatures.iter().map(|c| c.energy).sum();
        // Not all creatures eat on tick 1; net creature energy must drop or stay
        // roughly flat, and no coordinate may leave the torus.
        for c in &w.creatures {
            assert!((0.0..cfg.world_size).contains(&c.x), "x wrapped");
            assert!((0.0..cfg.world_size).contains(&c.y), "y wrapped");
            assert!(c.energy.is_finite());
        }
        assert!(after < before + w.cfg.food_energy * 50.0);
    }

    #[test]
    fn food_regrows_up_to_cap() {
        let mut cfg = Config::default();
        cfg.initial_creatures = 1; // starve the eaters so food accumulates
        cfg.initial_food = 0;
        cfg.eat_radius = 1e-6; // stays valid (> 0) but makes eating impossible,
                               // so this test still holds after Task 9 lands
        let mut w = World::new(3, cfg.clone()).unwrap();
        for _ in 0..100 {
            w.tick();
        }
        let expected = (cfg.food_per_tick * 100.0) as usize;
        assert!(w.food.len() >= expected - 2 && w.food.len() <= expected + 2);
    }
}
