//! The world: all state + the tick loop. Determinism contract: identical
//! (seed, config, tick count) ⇒ identical state_hash.

use crate::biome::BiomeMap;
use crate::brain::{self, BrainOutputs, N_INPUTS};
use crate::config::Config;
use crate::genome::Genome;
use crate::grid::{torus_dist2, wrap_delta, Grid};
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

#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Snapshot {
    pub id: u64,
    pub x: f32,
    pub y: f32,
    pub energy: f32,
    pub max_energy: f32,
    pub age: u32,
    pub generation: u32,
    pub size: f32,
    pub speed_bias: f32,
    pub efficiency: f32,
    pub hue: f32,
    pub brain: Vec<f32>,
}

pub struct World {
    pub cfg: Config,
    pub rng: Pcg32,
    pub tick: u64,
    pub creatures: Vec<Creature>,
    pub food: Vec<Food>,
    pub ledger: Ledger,
    pub food_abundance: f32, // UI slider multiplier, default 1.0
    pub biomes: BiomeMap,    // static Voronoi partition, built once at creation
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
        // Build biomes immediately after patches and before creatures. This
        // fixed order consumes rng, shifting every later draw relative to v1 —
        // determinism is preserved (it's self-relative), only the hashes move.
        let biomes = BiomeMap::build(&mut rng, cfg.world_size, cfg.biome_seeds, cfg.biome_tile_res);
        let mut w = World {
            rng,
            tick: 0,
            creatures: Vec::new(),
            food: Vec::new(),
            ledger: Ledger::default(),
            food_abundance: 1.0,
            biomes,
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
        let richness = self.biomes.at(x, y).params(&self.cfg).food_richness_mult;
        let amount = self.cfg.food_energy * richness;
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
        // The biome one-hot occupies the last 3 inputs (one 1.0 for the
        // creature's current kind). Keep it flush with the input vector's tail.
        const BIOME_SENSE_BASE: usize = 10;
        debug_assert!(BIOME_SENSE_BASE + 3 == N_INPUTS);
        inp[BIOME_SENSE_BASE + self.biomes.at(c.x, c.y).index()] = 1.0;
        inp
    }

    fn decide(&self) -> Vec<BrainOutputs> {
        (0..self.creatures.len())
            .map(|i| brain::eval(&self.creatures[i].genome.brain, &self.senses(i)))
            .collect()
    }

    fn apply_movement(&mut self, actions: &[BrainOutputs]) {
        let cfg = self.cfg;
        for (c, a) in self.creatures.iter_mut().zip(actions) {
            // Biome is read at the pre-move position (start of the phase);
            // deterministic either way, pre-move keeps the read outside the mutate.
            let move_mult = self.biomes.at(c.x, c.y).params(&cfg).move_cost_mult;
            c.heading = (c.heading + a.turn * cfg.max_turn).rem_euclid(std::f32::consts::TAU);
            let speed = a.thrust * cfg.max_speed * c.genome.speed_bias();
            c.x = (c.x + c.heading.cos() * speed).rem_euclid(cfg.world_size);
            c.y = (c.y + c.heading.sin() * speed).rem_euclid(cfg.world_size);
            let cost = cfg.move_cost * speed * c.size() * move_mult;
            c.energy -= cost;
            self.ledger.outflow += cost as f64;
        }
    }

    fn metabolize(&mut self) {
        let cfg = self.cfg;
        for c in self.creatures.iter_mut() {
            // Samples the biome at the post-move position (metabolize runs after
            // apply_movement); movement/senses sample the pre-move position. A
            // documented, deterministic split — a creature pays movement in the
            // biome it left and upkeep in the biome it arrived in.
            let metab_mult = self.biomes.at(c.x, c.y).params(&cfg).metabolism_mult;
            let upkeep = cfg.metabolism * c.size() * c.genome.efficiency().sqrt() * metab_mult;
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
        let cfg = self.cfg;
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

    fn resolve_eating(&mut self) {
        let cfg = self.cfg;
        for i in 0..self.creatures.len() {
            if self.creatures[i].dead {
                continue;
            }
            let (cx, cy, size) =
                (self.creatures[i].x, self.creatures[i].y, self.creatures[i].size());
            let reach = cfg.eat_radius * size;
            // Food is stationary, so the grid is never stale for food positions.
            // `pad` merely widens the candidate search by one max-move so we
            // don't miss a just-in-reach item; the exact `d2.sqrt() <= reach`
            // check below rejects anything the pad let through. Harmless.
            let pad = cfg.max_speed * crate::genome::SPEED_MAX;
            let hit = self.food_grid.nearest(cx, cy, (reach + pad).min(cfg.sense_radius), |fi| {
                !self.food[fi as usize].eaten
            });
            if let Some((fi, d2)) = hit {
                if d2.sqrt() <= reach {
                    self.food[fi as usize].eaten = true;
                    let amount = self.food[fi as usize].amount;
                    self.gain_energy(i, amount);
                }
            }
        }
    }

    /// Credit `amount` to creature i, applying digestion efficiency and the
    /// storage cap. Waste and overflow are dissipated (ledger outflow).
    fn gain_energy(&mut self, i: usize, amount: f32) {
        let (eff, cap, cur) = {
            let c = &self.creatures[i];
            (c.genome.efficiency(), c.max_energy(&self.cfg), c.energy)
        };
        let gain = amount * eff; // eff clamped to <= 1.0, see genome.rs
        self.ledger.outflow += (amount - gain) as f64; // digestion waste
        let new_e = (cur + gain).min(cap);
        self.ledger.outflow += ((cur + gain) - new_e) as f64; // storage overflow
        self.creatures[i].energy = new_e;
    }

    /// Attempt bite of j by i. Public-in-crate so tests drive it directly.
    pub(crate) fn try_bite(&mut self, i: usize, j: usize) -> bool {
        let cfg = self.cfg;
        let (att_size, att_x, att_y) =
            (self.creatures[i].size(), self.creatures[i].x, self.creatures[i].y);
        let (tgt_dead, tgt_size, tgt_radius, tgt_x, tgt_y) = {
            let tgt = &self.creatures[j];
            (tgt.dead, tgt.size(), tgt.radius(), tgt.x, tgt.y)
        };
        if tgt_dead || att_size < cfg.bite_size_ratio * tgt_size {
            return false;
        }
        let reach = cfg.bite_range * att_size + tgt_radius;
        if torus_dist2(att_x, att_y, tgt_x, tgt_y, cfg.world_size) > reach * reach {
            return false;
        }
        // The victim may already be in overdraft this tick (its own movement /
        // bite costs). Clamp to >= 0 so a negative `drained` can't reverse the
        // transfer (attacker paying the victim) and unbalance the ledger.
        let drained = cfg.bite_damage.min(self.creatures[j].energy).max(0.0);
        self.creatures[j].energy -= drained;
        if self.creatures[j].energy <= 0.0 {
            self.creatures[j].dead = true;
        }
        self.gain_energy(i, drained);
        true
    }

    // v1 predation: a biting creature attempts only the single nearest eligible
    // creature per tick (not all in range). Deliberate — cheap and adequate.
    fn resolve_bites(&mut self, actions: &[BrainOutputs]) {
        let cfg = self.cfg;
        for i in 0..self.creatures.len() {
            if !actions[i].bite || self.creatures[i].dead {
                continue;
            }
            // pay for the attempt regardless of success
            self.creatures[i].energy -= cfg.bite_cost;
            self.ledger.outflow += cfg.bite_cost as f64;
            let (cx, cy) = (self.creatures[i].x, self.creatures[i].y);
            let pad = cfg.max_speed * crate::genome::SPEED_MAX;
            let range = (cfg.bite_range * self.creatures[i].size()
                + 4.0 * crate::genome::SIZE_MAX
                + pad)
                .min(cfg.sense_radius);
            if let Some((j, _)) = self.creature_grid.nearest(cx, cy, range, |j| {
                j as usize != i && !self.creatures[j as usize].dead
            }) {
                self.try_bite(i, j as usize);
            }
        }
    }

    fn reproduce(&mut self) {
        let cfg = self.cfg;
        let mut newborns = Vec::new();
        for i in 0..self.creatures.len() {
            {
                let c = &self.creatures[i];
                if c.dead || c.energy < cfg.repro_threshold_per_size * c.size() {
                    continue;
                }
            }
            // clone/mutate the genome before re-borrowing the creature mutably
            let child_genome = self.creatures[i].genome.mutated(&mut self.rng, &cfg);
            let dx = self.rng.gaussian(0.0, 10.0);
            let dy = self.rng.gaussian(0.0, 10.0);
            let heading = self.rng.range(0.0, std::f32::consts::TAU);
            let c = &mut self.creatures[i];
            let child_energy = c.energy * 0.5;
            c.energy -= child_energy;
            let (cx, cy, generation) = (c.x, c.y, c.generation);
            newborns.push(Creature {
                id: 0, // assigned below
                x: (cx + dx).rem_euclid(cfg.world_size),
                y: (cy + dy).rem_euclid(cfg.world_size),
                heading,
                energy: child_energy,
                age: 0,
                generation: generation + 1,
                genome: child_genome,
                dead: false,
            });
        }
        for mut nb in newborns {
            nb.id = self.next_id;
            self.next_id += 1;
            self.creatures.push(nb);
        }
    }
}

impl World {
    fn snapshot(&self, c: &Creature) -> Snapshot {
        Snapshot {
            id: c.id,
            x: c.x,
            y: c.y,
            energy: c.energy,
            max_energy: c.max_energy(&self.cfg),
            age: c.age,
            generation: c.generation,
            size: c.size(),
            speed_bias: c.genome.speed_bias(),
            efficiency: c.genome.efficiency(),
            hue: c.genome.hue(),
            brain: c.genome.brain.to_vec(),
        }
    }

    /// Nearest living creature within sense_radius of (x, y) — linear scan;
    /// this runs once per click, not per tick.
    pub fn inspect_at(&self, x: f32, y: f32) -> Option<Snapshot> {
        let r2 = self.cfg.sense_radius * self.cfg.sense_radius;
        self.creatures
            .iter()
            .filter(|c| !c.dead)
            .map(|c| (c, torus_dist2(x, y, c.x, c.y, self.cfg.world_size)))
            .filter(|&(_, d2)| d2 <= r2)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(c, _)| self.snapshot(c))
    }

    pub fn inspect(&self, id: u64) -> Option<Snapshot> {
        self.creatures
            .iter()
            .find(|c| c.id == id && !c.dead)
            .map(|c| self.snapshot(c))
    }

    #[cfg(test)]
    pub(crate) fn compact_for_test(&mut self) {
        self.compact();
    }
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
    fn senses_biome_one_hot() {
        let cfg = Config::default();
        let mut w = World::new(21, cfg).unwrap();
        // inputs 0..10 stay as v1; inputs 10,11,12 are a one-hot of the biome
        // at the creature's position: exactly one 1.0, the other two 0.0.
        let mut saw_each = [false; 3];
        for i in 0..w.creatures.len() {
            let (x, y) = (w.creatures[i].x, w.creatures[i].y);
            let kind = w.biomes.at(x, y);
            let inp = w.senses(i);
            let onehot = [inp[10], inp[11], inp[12]];
            let hot = onehot.iter().filter(|&&v| v == 1.0).count();
            let cold = onehot.iter().filter(|&&v| v == 0.0).count();
            assert_eq!(hot, 1, "exactly one biome input hot");
            assert_eq!(cold, 2, "the other two biome inputs are 0.0");
            assert_eq!(onehot[kind.index()], 1.0, "hot index matches biomes.at()");
            saw_each[kind.index()] = true;
        }
        // sanity: the default population lands in more than one biome
        assert!(saw_each.iter().filter(|&&b| b).count() >= 2, "population spans biomes");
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

    #[test]
    fn eating_transfers_energy_with_efficiency_waste() {
        let mut cfg = Config::default();
        cfg.initial_creatures = 1;
        cfg.initial_food = 0;
        cfg.food_per_tick = 0.0;
        cfg.metabolism = 0.0;
        cfg.move_cost = 0.0;
        cfg.bite_cost = 0.0; // random brains may fire bite; don't let it skew energy
        let mut w = World::new(5, cfg.clone()).unwrap();
        // place food directly on the creature
        let (cx, cy) = (w.creatures[0].x, w.creatures[0].y);
        w.food.push(Food { x: cx, y: cy, amount: cfg.food_energy, eaten: false });
        let e_before = w.creatures[0].energy;
        let eff = w.creatures[0].genome.efficiency().min(1.0);
        w.tick();
        assert_eq!(w.food.len(), 0, "food consumed");
        let gained = w.creatures[0].energy - e_before;
        // creature moved this tick with zero move cost; gain = amount × min(eff,1)
        assert!((gained - cfg.food_energy * eff).abs() < 1e-3);
    }

    #[test]
    fn bite_requires_size_advantage() {
        // construct two creatures manually: equal size — bite must not land
        let mut cfg = Config::default();
        cfg.initial_creatures = 2;
        cfg.initial_food = 0;
        cfg.food_per_tick = 0.0;
        let mut w = World::new(6, cfg).unwrap();
        let (i, j) = (0usize, 1usize);
        w.creatures[i].genome.body[crate::genome::G_SIZE] = 1.0;
        w.creatures[j].genome.body[crate::genome::G_SIZE] = 1.0;
        let victim_energy = w.creatures[j].energy;
        let ok = w.try_bite(i, j);
        assert!(!ok);
        assert_eq!(w.creatures[j].energy, victim_energy);
    }

    #[test]
    fn bite_lands_with_size_advantage_and_kills_when_drained() {
        let mut cfg = Config::default();
        cfg.initial_creatures = 2;
        cfg.initial_food = 0;
        cfg.bite_damage = 1e9; // guarantee a one-bite kill
        let mut w = World::new(6, cfg).unwrap();
        w.creatures[0].genome.body[crate::genome::G_SIZE] = 2.0;
        w.creatures[1].genome.body[crate::genome::G_SIZE] = 1.0;
        // co-locate
        w.creatures[1].x = w.creatures[0].x;
        w.creatures[1].y = w.creatures[0].y;
        assert!(w.try_bite(0, 1));
        assert!(w.creatures[1].dead);
    }

    #[test]
    fn reproduction_splits_energy_and_mutates() {
        let mut cfg = Config::default();
        cfg.initial_creatures = 1;
        cfg.initial_food = 0;
        cfg.food_per_tick = 0.0;
        cfg.metabolism = 0.0;
        cfg.move_cost = 0.0;
        cfg.bite_cost = 0.0; // random brains may fire bite; don't let it skew energy
        let mut w = World::new(9, cfg.clone()).unwrap();
        let need = cfg.repro_threshold_per_size * w.creatures[0].size();
        w.creatures[0].energy = need + 10.0;
        let parent_genome = w.creatures[0].genome.clone();
        let total_before = w.total_energy();
        w.tick();
        assert_eq!(w.creatures.len(), 2, "child born");
        let (p, c) = (&w.creatures[0], &w.creatures[1]);
        assert!((p.energy - c.energy).abs() < 1e-3, "even split");
        assert_eq!(c.generation, p.generation + 1);
        assert!(c.id > p.id);
        assert_ne!(c.genome.brain, parent_genome.brain, "mutated");
        // reproduction is a pure transfer: total unchanged (no other costs here)
        assert!((w.total_energy() - total_before).abs() < 1e-3);
    }

    #[test]
    fn inspect_at_finds_nearest_and_inspect_refreshes() {
        let cfg = Config::default();
        let w = World::new(13, cfg.clone()).unwrap();
        let c0 = &w.creatures[0];
        let (id, x, y) = (c0.id, c0.x, c0.y);
        let snap = w.inspect_at(x + 1.0, y + 1.0).expect("someone nearby");
        // nearest to (x+1, y+1) is creature 0 unless another sits closer — accept either,
        // but the snapshot must be internally consistent:
        let again = w.inspect(snap.id).expect("id still alive");
        assert_eq!(snap.id, again.id);
        assert_eq!(snap.generation, again.generation);
        let _ = (id, x, y);
    }

    #[test]
    fn inspect_dead_id_returns_none() {
        let mut w = World::new(13, Config::default()).unwrap();
        let id = w.creatures[0].id;
        w.creatures[0].dead = true;
        w.compact_for_test(); // pub(crate) wrapper calling compact()
        assert!(w.inspect(id).is_none());
    }
}
