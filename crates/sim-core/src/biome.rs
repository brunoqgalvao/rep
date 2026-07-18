//! Biomes: a static, torus-wrapped Voronoi partition of the world into three
//! kinds whose local economics reward different body plans. Seed points are
//! drawn by the world PRNG at creation and a coarse `res × res` tile map is
//! precomputed for O(1) position → biome lookup.

use crate::config::Config;
use crate::grid::torus_dist2;
use crate::rng::Pcg32;

/// Per-biome economics (energy-model multipliers) plus a display color.
#[derive(Clone, Copy, Debug)]
pub struct BiomeParams {
    pub move_cost_mult: f32,
    pub metabolism_mult: f32,
    pub food_richness_mult: f32,
    pub color: [f32; 3],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BiomeKind {
    Plains = 0,
    Forest = 1,
    Tundra = 2,
}

impl BiomeKind {
    pub const ALL: [BiomeKind; 3] = [BiomeKind::Plains, BiomeKind::Forest, BiomeKind::Tundra];

    pub fn index(self) -> usize {
        self as usize
    }

    /// The economics + display color for this biome, from `Config`.
    pub fn params(self, cfg: &Config) -> &BiomeParams {
        &cfg.biomes[self.index()]
    }
}

pub struct BiomeMap {
    res: u32,
    world: f32,
    tiles: Vec<u8>, // res*res, each entry a BiomeKind index (0..3)
}

impl BiomeMap {
    /// Draw `seeds` seed points uniformly on the torus, each tagged with a kind
    /// round-robin (`i % 3`, so all three kinds always have at least one seed),
    /// then fill a `res × res` tile map with the kind of the nearest seed
    /// (toroidal distance, measured at each tile's center).
    pub fn build(rng: &mut Pcg32, world: f32, seeds: u32, res: u32) -> BiomeMap {
        // Seed points: draw x then y per seed, nothing else, in order. Tests
        // depend on this draw order to reconstruct the seeds.
        let pts: Vec<(f32, f32, u8)> = (0..seeds)
            .map(|i| {
                let x = rng.range(0.0, world);
                let y = rng.range(0.0, world);
                (x, y, (i % 3) as u8)
            })
            .collect();
        let tile = world / res as f32;
        let mut tiles = vec![0u8; (res * res) as usize];
        for ty in 0..res {
            let cy = (ty as f32 + 0.5) * tile;
            for tx in 0..res {
                let cx = (tx as f32 + 0.5) * tile;
                let mut best_d2 = f32::INFINITY;
                let mut best_kind = 0u8;
                for &(sx, sy, k) in &pts {
                    let d2 = torus_dist2(cx, cy, sx, sy, world);
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best_kind = k;
                    }
                }
                tiles[(ty * res + tx) as usize] = best_kind;
            }
        }
        BiomeMap { res, world, tiles }
    }

    /// Biome at world position (x, y). Wraps into the torus and clamps to the
    /// tile grid, so any finite coordinate is valid.
    pub fn at(&self, x: f32, y: f32) -> BiomeKind {
        let res = self.res as usize;
        let tile = self.world / self.res as f32;
        let tx = ((x.rem_euclid(self.world) / tile) as usize).min(res - 1);
        let ty = ((y.rem_euclid(self.world) / tile) as usize).min(res - 1);
        BiomeKind::ALL[self.tiles[ty * res + tx] as usize]
    }

    pub fn tiles(&self) -> &[u8] {
        &self.tiles
    }

    pub fn res(&self) -> u32 {
        self.res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_index_and_all() {
        assert_eq!(BiomeKind::Plains.index(), 0);
        assert_eq!(BiomeKind::Forest.index(), 1);
        assert_eq!(BiomeKind::Tundra.index(), 2);
        assert_eq!(BiomeKind::ALL.len(), 3);
        for (i, k) in BiomeKind::ALL.iter().enumerate() {
            assert_eq!(k.index(), i);
        }
    }

    #[test]
    fn every_tile_valid_and_all_three_present() {
        let world = 1000.0;
        let res = 128u32;
        for seed in [1u64, 2, 3, 7, 42] {
            let mut rng = Pcg32::new(seed, 54);
            let map = BiomeMap::build(&mut rng, world, 7, res);
            assert_eq!(map.tiles().len(), (res * res) as usize);
            let mut present = [false; 3];
            for &t in map.tiles() {
                assert!((t as usize) < 3, "invalid tile kind {t}");
                present[t as usize] = true;
            }
            assert!(present.iter().all(|&p| p), "all three kinds present (seed {seed})");
        }
    }

    #[test]
    fn at_matches_brute_force_nearest_seed() {
        let world = 1000.0;
        let res = 128u32;
        let seeds = 7u32;
        let seed = 12345u64;

        let mut rng = Pcg32::new(seed, 54);
        let map = BiomeMap::build(&mut rng, world, seeds, res);

        // Reconstruct the seed points by replaying the same draw order build uses.
        let mut rng2 = Pcg32::new(seed, 54);
        let pts: Vec<(f32, f32, u8)> = (0..seeds)
            .map(|i| (rng2.range(0.0, world), rng2.range(0.0, world), (i % 3) as u8))
            .collect();

        let tile = world / res as f32;
        // A point and its tile center differ by ≤ half a tile diagonal, and each
        // seed distance changes by at most that shift, so the nearest seed is
        // preserved by the tile lookup when the winning margin exceeds a full
        // tile diagonal. Only assert on such unambiguous points.
        let threshold = 1.5 * tile * std::f32::consts::SQRT_2;

        let mut checked = 0;
        let mut probe = Pcg32::new(999, 54);
        for _ in 0..400 {
            let px = probe.range(0.0, world);
            let py = probe.range(0.0, world);
            let mut dists: Vec<(f32, u8)> = pts
                .iter()
                .map(|&(sx, sy, k)| (torus_dist2(px, py, sx, sy, world).sqrt(), k))
                .collect();
            dists.sort_by(|a, b| a.0.total_cmp(&b.0));
            if dists[1].0 - dists[0].0 > threshold {
                assert_eq!(map.at(px, py).index() as u8, dists[0].1);
                checked += 1;
            }
        }
        assert!(checked > 20, "too few unambiguous probe points ({checked})");
    }

    #[test]
    fn at_wraps_torus() {
        let world = 1000.0;
        let mut rng = Pcg32::new(4, 54);
        let map = BiomeMap::build(&mut rng, world, 7, 128);
        let mut probe = Pcg32::new(5, 54);
        for _ in 0..50 {
            let x = probe.range(0.0, world);
            let y = probe.range(0.0, world);
            assert_eq!(map.at(x, y), map.at(x + world, y));
            assert_eq!(map.at(x, y), map.at(x, y - world));
        }
    }

    #[test]
    fn build_is_deterministic() {
        let world = 1000.0;
        let mut a = Pcg32::new(77, 54);
        let mut b = Pcg32::new(77, 54);
        let ma = BiomeMap::build(&mut a, world, 7, 128);
        let mb = BiomeMap::build(&mut b, world, 7, 128);
        assert_eq!(ma.res(), mb.res());
        assert_eq!(ma.tiles(), mb.tiles());
    }
}
