//! Monitoring: per-biome trait aggregation and a deterministic morph count.
//!
//! `species_count` reports the number of *separated* trait clusters in the
//! population — its normalized (size, speed, efficiency) morphs. A single
//! cohesive population, even one smeared along a continuous efficiency gradient,
//! reads **1**; the count rises only when genuinely distinct morphs open a gap
//! in trait space. It is computed by a k-means-elbow over a deterministic
//! sample, with a cluster-separation gate on top of the SSE elbow: a k-way
//! split is accepted only if the k centroids are mutually far apart (min
//! pairwise distance > `SEP_THRESHOLD` in normalized [0,1]³ trait space).
//! Without that gate k-means will bisect a smooth continuum by SSE alone and
//! over-report; with it, "species detected" reads 1 for one morph.

use crate::biome::BiomeKind;
use crate::genome::{EFF_MAX, EFF_MIN, SIZE_MAX, SIZE_MIN, SPEED_MAX, SPEED_MIN};
use crate::rng::Pcg32;
use crate::world::{Creature, World};

/// Aggregate traits of the creatures currently in one biome.
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiomeStat {
    pub kind: u8,
    pub population: u32,
    pub mean_size: f32,
    pub mean_speed: f32,
    pub mean_efficiency: f32,
    pub dominant_hue: f32,
}

/// A monitoring snapshot: totals, live species count, and per-biome breakdown.
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[derive(Clone, Debug, PartialEq)]
pub struct WorldStats {
    pub tick: u64,
    pub total_population: u32,
    pub species: u32,
    pub biomes: Vec<BiomeStat>,
}

/// Salt mixed into the tick to seed the (reproducible) k-means++ RNG, so the
/// clustering is deterministic for a given tick yet varies as the world runs.
const SPECIES_RNG_SALT: u64 = 0x9E37_79B9_7F4A_7C15;
/// Upper bound on points fed to k-means; larger populations are stride-sampled.
const SAMPLE_CAP: usize = 1500;
/// Minimum SSE improvement a split must buy to justify one more cluster.
const ELBOW_MIN_IMPROVEMENT: f32 = 0.25;
/// A k-way split is real only if the closest pair of centroids is at least this
/// far apart in normalized [0,1]³ trait space. A genuine morph gap (e.g. the
/// large-grazer / small-darter body-size split) clears it; a cohesive blob —
/// even one smeared along a speed or efficiency cline, whose k-means bisection
/// still leaves centroids well under half a trait-axis apart — does not, so it
/// reads as one morph. Tuned to the reference world: converged populations and
/// spatial clines land at centroid gaps ≤ ~0.49, while a real body-size split
/// opens a gap ≥ ~0.7, so 0.55 cleanly separates the two.
const SEP_THRESHOLD: f32 = 0.55;
/// Lloyd refinement passes per k-means run.
const LLOYD_ITERS: usize = 30;
/// Largest k the elbow search considers.
const MAX_K: usize = 4;

/// Per-biome means + species count. Empty biomes report population 0 and zero
/// means. Dead creatures (marked mid-tick, compacted at tick end) are excluded.
pub fn world_stats(w: &World) -> WorldStats {
    // Running sums per biome index: [size, speed, efficiency, hue_cos, hue_sin].
    // Hue is an angle (0..1 → 0..2π); accumulate it as unit vectors so the mean
    // is a circular mean, not an arithmetic one that averages across the seam.
    let mut sums = [[0.0f64; 5]; 3];
    let mut counts = [0u32; 3];
    let mut total = 0u32;
    for c in w.creatures.iter().filter(|c| !c.dead) {
        let bi = w.biomes.at(c.x, c.y).index();
        sums[bi][0] += c.genome.size() as f64;
        sums[bi][1] += c.genome.speed_bias() as f64;
        sums[bi][2] += c.genome.efficiency() as f64;
        let theta = c.genome.hue() as f64 * std::f64::consts::TAU;
        sums[bi][3] += theta.cos();
        sums[bi][4] += theta.sin();
        counts[bi] += 1;
        total += 1;
    }
    let biomes = BiomeKind::ALL
        .iter()
        .map(|k| {
            let bi = k.index();
            let n = counts[bi];
            if n == 0 {
                BiomeStat {
                    kind: bi as u8,
                    population: 0,
                    mean_size: 0.0,
                    mean_speed: 0.0,
                    mean_efficiency: 0.0,
                    dominant_hue: 0.0,
                }
            } else {
                let nf = n as f64;
                BiomeStat {
                    kind: bi as u8,
                    population: n,
                    mean_size: (sums[bi][0] / nf) as f32,
                    mean_speed: (sums[bi][1] / nf) as f32,
                    mean_efficiency: (sums[bi][2] / nf) as f32,
                    dominant_hue: circular_mean_hue(sums[bi][3], sums[bi][4]),
                }
            }
        })
        .collect();
    WorldStats {
        tick: w.tick,
        total_population: total,
        species: species_count(w),
        biomes,
    }
}

/// Number of distinct trait clusters (1..=MAX_K), 0 if the world is empty.
/// k-means-elbow on a deterministic sample of normalized (size, speed, eff).
pub fn species_count(w: &World) -> u32 {
    let pts = sample_traits(w);
    elbow(&pts, w.tick ^ SPECIES_RNG_SALT)
}

/// Map a creature's traits into the unit cube via each gene's clamp range, so
/// all three axes contribute comparably to Euclidean distance.
fn normalize(c: &Creature) -> [f32; 3] {
    [
        (c.genome.size() - SIZE_MIN) / (SIZE_MAX - SIZE_MIN),
        (c.genome.speed_bias() - SPEED_MIN) / (SPEED_MAX - SPEED_MIN),
        (c.genome.efficiency() - EFF_MIN) / (EFF_MAX - EFF_MIN),
    ]
}

/// Deterministic trait sample: all live creatures if the population fits under
/// the cap, else an evenly strided subsample (fixed creature order ⇒ stable).
fn sample_traits(w: &World) -> Vec<[f32; 3]> {
    let live: Vec<&Creature> = w.creatures.iter().filter(|c| !c.dead).collect();
    let n = live.len();
    let stride = if n <= SAMPLE_CAP {
        1
    } else {
        n.div_ceil(SAMPLE_CAP)
    };
    live.iter().step_by(stride).map(|c| normalize(c)).collect()
}

fn dist2(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

/// Squared distance from a point to its nearest centroid.
fn nearest_d2(p: &[f32; 3], centroids: &[[f32; 3]]) -> f32 {
    centroids
        .iter()
        .map(|c| dist2(p, c))
        .fold(f32::INFINITY, f32::min)
}

/// Map circular-mean accumulators (Σcos, Σsin over hue angles) back to a hue in
/// [0,1). A near-zero resultant (antipodal hues cancel) has no meaningful
/// direction, so fall back to 0.0.
fn circular_mean_hue(cos_sum: f64, sin_sum: f64) -> f32 {
    if cos_sum.hypot(sin_sum) < 1e-9 {
        return 0.0;
    }
    (sin_sum.atan2(cos_sum) / std::f64::consts::TAU).rem_euclid(1.0) as f32
}

/// Smallest distance between any two centroids (their separation). Called only
/// with ≥ 2 centroids.
fn min_pairwise_centroid_dist(centroids: &[[f32; 3]]) -> f32 {
    let mut m = f32::INFINITY;
    for i in 0..centroids.len() {
        for j in (i + 1)..centroids.len() {
            let d = dist2(&centroids[i], &centroids[j]).sqrt();
            if d < m {
                m = d;
            }
        }
    }
    m
}

/// One k-means run (k-means++ seeding, `LLOYD_ITERS` Lloyd passes) returning the
/// final centroids and the resulting SSE (sum of squared point→centroid
/// distances). Assumes k <= n.
fn kmeans(pts: &[[f32; 3]], k: usize, rng: &mut Pcg32) -> (Vec<[f32; 3]>, f32) {
    let n = pts.len();
    // k-means++ seeding: first centroid uniform, each next weighted by squared
    // distance to the nearest chosen centroid.
    let mut centroids: Vec<[f32; 3]> = Vec::with_capacity(k);
    centroids.push(pts[rng.range_u32(n as u32) as usize]);
    let mut d2: Vec<f32> = pts.iter().map(|p| dist2(p, &centroids[0])).collect();
    while centroids.len() < k {
        let total: f32 = d2.iter().sum();
        let idx = if total <= 0.0 {
            // All remaining points coincide with a centroid: pick uniformly.
            rng.range_u32(n as u32) as usize
        } else {
            let mut t = rng.next_f32() * total;
            let mut chosen = n - 1;
            for (i, &w) in d2.iter().enumerate() {
                t -= w;
                if t <= 0.0 {
                    chosen = i;
                    break;
                }
            }
            chosen
        };
        centroids.push(pts[idx]);
        let last = centroids.len() - 1;
        for (i, p) in pts.iter().enumerate() {
            let nd = dist2(p, &centroids[last]);
            if nd < d2[i] {
                d2[i] = nd;
            }
        }
    }
    // Lloyd iterations.
    let mut assign = vec![0usize; n];
    for _ in 0..LLOYD_ITERS {
        for (i, p) in pts.iter().enumerate() {
            let mut best = 0usize;
            let mut best_d = f32::INFINITY;
            for (c, cen) in centroids.iter().enumerate() {
                let d = dist2(p, cen);
                if d < best_d {
                    best_d = d;
                    best = c;
                }
            }
            assign[i] = best;
        }
        let mut new_sum = vec![[0.0f32; 3]; k];
        let mut new_cnt = vec![0u32; k];
        for (i, p) in pts.iter().enumerate() {
            let a = assign[i];
            new_sum[a][0] += p[0];
            new_sum[a][1] += p[1];
            new_sum[a][2] += p[2];
            new_cnt[a] += 1;
        }
        for c in 0..k {
            if new_cnt[c] > 0 {
                let cf = new_cnt[c] as f32;
                centroids[c] = [
                    new_sum[c][0] / cf,
                    new_sum[c][1] / cf,
                    new_sum[c][2] / cf,
                ];
            }
            // Empty clusters keep their previous centroid.
        }
    }
    let sse = pts.iter().map(|p| nearest_d2(p, &centroids)).sum();
    (centroids, sse)
}

/// Number of separated trait clusters (morphs). Grows k from 1 only while each
/// split both cuts SSE by ≥ `ELBOW_MIN_IMPROVEMENT` (the elbow) AND yields
/// centroids that are all ≥ `SEP_THRESHOLD` apart (real separation). Either gate
/// failing stops the growth, so a smooth continuum — which the SSE elbow alone
/// would keep bisecting — reads as one morph.
fn elbow(pts: &[[f32; 3]], seed: u64) -> u32 {
    let n = pts.len();
    if n == 0 {
        return 0;
    }
    if n == 1 {
        return 1;
    }
    let k_max = MAX_K.min(n);
    let mut rng = Pcg32::new(seed, 54);
    let mut prev = f32::INFINITY;
    let mut best = 1u32;
    for k in 1..=k_max {
        let (centroids, sse) = kmeans(pts, k, &mut rng);
        if k >= 2 {
            // Once a cluster fits its points exactly (prev ~ 0), further splits
            // buy nothing — treat improvement as zero.
            let improvement = if prev <= 1e-9 { 0.0 } else { 1.0 - sse / prev };
            let separation = min_pairwise_centroid_dist(&centroids);
            if improvement < ELBOW_MIN_IMPROVEMENT || separation < SEP_THRESHOLD {
                break;
            }
            best = k as u32;
        }
        prev = sse;
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::world::World;

    #[test]
    fn per_biome_means_match_brute_force() {
        let mut cfg = Config::default();
        cfg.initial_creatures = 40;
        let w = World::new(42, cfg).unwrap();
        let stats = world_stats(&w);

        // Brute-force the same buckets independently. Hue is a circular mean
        // (atan2 of summed unit vectors), matching world_stats.
        let mut sums = [[0.0f64; 5]; 3]; // size, speed, eff, hue_cos, hue_sin
        let mut counts = [0u32; 3];
        for c in &w.creatures {
            let bi = w.biomes.at(c.x, c.y).index();
            sums[bi][0] += c.genome.size() as f64;
            sums[bi][1] += c.genome.speed_bias() as f64;
            sums[bi][2] += c.genome.efficiency() as f64;
            let theta = c.genome.hue() as f64 * std::f64::consts::TAU;
            sums[bi][3] += theta.cos();
            sums[bi][4] += theta.sin();
            counts[bi] += 1;
        }
        assert_eq!(stats.total_population, counts.iter().sum::<u32>());
        for k in 0..3 {
            let bs = &stats.biomes[k];
            assert_eq!(bs.kind as usize, k);
            assert_eq!(bs.population, counts[k]);
            if counts[k] > 0 {
                let nf = counts[k] as f64;
                assert!((bs.mean_size - (sums[k][0] / nf) as f32).abs() < 1e-5);
                assert!((bs.mean_speed - (sums[k][1] / nf) as f32).abs() < 1e-5);
                assert!((bs.mean_efficiency - (sums[k][2] / nf) as f32).abs() < 1e-5);
                let hue = circular_mean_hue(sums[k][3], sums[k][4]);
                assert!((bs.dominant_hue - hue).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn empty_biome_reports_zeros() {
        let mut cfg = Config::default();
        cfg.initial_creatures = 8;
        let mut w = World::new(7, cfg).unwrap();
        // Collapse the whole population onto one point so at least one biome
        // ends up empty.
        let (px, py) = (w.creatures[0].x, w.creatures[0].y);
        let occupied = w.biomes.at(px, py).index();
        for c in w.creatures.iter_mut() {
            c.x = px;
            c.y = py;
        }
        let stats = world_stats(&w);
        for k in 0..3 {
            let bs = &stats.biomes[k];
            if k == occupied {
                assert!(bs.population > 0);
            } else {
                assert_eq!(bs.population, 0, "biome {k} should be empty");
                assert_eq!(bs.mean_size, 0.0);
                assert_eq!(bs.mean_speed, 0.0);
                assert_eq!(bs.mean_efficiency, 0.0);
                assert_eq!(bs.dominant_hue, 0.0);
            }
        }
    }

    #[test]
    fn species_count_is_deterministic() {
        let mut w = World::new(42, Config::default()).unwrap();
        for _ in 0..300 {
            w.tick();
        }
        let a = species_count(&w);
        let b = species_count(&w);
        assert_eq!(a, b);
        // And via the full stats path.
        assert_eq!(world_stats(&w).species, a);
    }

    #[test]
    fn circular_hue_mean_handles_the_seam() {
        // Hues 0.98 and 0.02 straddle the 0/1 seam; their representative color is
        // ~0.0 (red), not the arithmetic 0.5 (cyan) that no creature has.
        let a = 0.98f64 * std::f64::consts::TAU;
        let b = 0.02f64 * std::f64::consts::TAU;
        let cos_sum = a.cos() + b.cos();
        let sin_sum = a.sin() + b.sin();
        let hue = circular_mean_hue(cos_sum, sin_sum);
        assert!(hue < 0.03 || hue > 0.97, "seam hue should be near 0, got {hue}");
        // A plain cluster of hues averages to their middle as usual.
        let c = 0.30f64 * std::f64::consts::TAU;
        let d = 0.40f64 * std::f64::consts::TAU;
        let mid = circular_mean_hue(c.cos() + d.cos(), c.sin() + d.sin());
        assert!((mid - 0.35).abs() < 1e-4, "expected ~0.35, got {mid}");
    }

    // Build a Gaussian-jittered cluster of `n` points around `center`. Gaussian
    // (not uniform) because real populations pool Gaussian-ish around an optimum
    // — and a uniform blob sits exactly on the 0.25 elbow boundary, an unstable
    // fixture; a Gaussian blob's 1→2 split buys only ~21%, cleanly reading as 1.
    fn cluster(center: [f32; 3], sigma: f32, n: usize, rng: &mut Pcg32) -> Vec<[f32; 3]> {
        (0..n)
            .map(|_| {
                [
                    (center[0] + rng.gaussian(0.0, sigma)).clamp(0.0, 1.0),
                    (center[1] + rng.gaussian(0.0, sigma)).clamp(0.0, 1.0),
                    (center[2] + rng.gaussian(0.0, sigma)).clamp(0.0, 1.0),
                ]
            })
            .collect()
    }

    #[test]
    fn elbow_finds_three_separated_clusters() {
        let mut rng = Pcg32::new(1, 54);
        let mut pts = Vec::new();
        pts.extend(cluster([0.1, 0.1, 0.1], 0.03, 60, &mut rng));
        pts.extend(cluster([0.9, 0.9, 0.1], 0.03, 60, &mut rng));
        pts.extend(cluster([0.1, 0.9, 0.9], 0.03, 60, &mut rng));
        assert_eq!(elbow(&pts, 12345), 3);
    }

    #[test]
    fn elbow_finds_one_tight_cluster() {
        let mut rng = Pcg32::new(2, 54);
        let pts = cluster([0.5, 0.5, 0.5], 0.05, 200, &mut rng);
        assert_eq!(elbow(&pts, 999), 1);
    }

    #[test]
    fn separation_gate_collapses_a_continuum() {
        // A smooth spread along one axis (no gap) is one morph. The SSE elbow
        // alone would keep bisecting it (SSE ∝ 1/k² for a continuum); the
        // separation gate — centroids never a real gap apart — collapses it to 1.
        let mut rng = Pcg32::new(8, 54);
        let pts: Vec<[f32; 3]> = (0..300).map(|_| [rng.next_f32(), 0.5, 0.5]).collect();
        assert_eq!(elbow(&pts, 55), 1);
    }

    #[test]
    fn elbow_finds_two_clusters() {
        let mut rng = Pcg32::new(3, 54);
        let mut pts = Vec::new();
        pts.extend(cluster([0.1, 0.1, 0.5], 0.03, 80, &mut rng));
        pts.extend(cluster([0.9, 0.9, 0.5], 0.03, 80, &mut rng));
        assert_eq!(elbow(&pts, 7), 2);
    }

    #[test]
    fn elbow_handles_empty_and_singleton() {
        assert_eq!(elbow(&[], 0), 0);
        assert_eq!(elbow(&[[0.3, 0.3, 0.3]], 0), 1);
    }
}
