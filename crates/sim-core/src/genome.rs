//! Genome = 4 body genes + 105 brain weights. Asexual reproduction with
//! gaussian jitter + rare saltation. Hue is fitness-neutral lineage dye.

use crate::brain::BRAIN_WEIGHTS;
use crate::config::Config;
use crate::rng::Pcg32;

pub const G_SIZE: usize = 0;
pub const G_SPEED: usize = 1;
pub const G_EFF: usize = 2;
pub const G_HUE: usize = 3;

pub const SIZE_MIN: f32 = 0.5;
pub const SIZE_MAX: f32 = 2.5;
pub const SPEED_MIN: f32 = 0.5;
pub const SPEED_MAX: f32 = 2.0;
// Efficiency is a metabolic throttle with a real trade-off across its whole
// range: digestion extracts amount × eff (waste dissipates), while upkeep
// scales with sqrt(eff) — thorough-but-costly vs wasteful-but-cheap. Values
// above 1.0 would create energy from nothing, so 1.0 is a hard ceiling.
pub const EFF_MIN: f32 = 0.6;
pub const EFF_MAX: f32 = 1.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Genome {
    pub body: [f32; 4],
    pub brain: [f32; BRAIN_WEIGHTS],
}

pub fn wrap_hue(h: f32) -> f32 {
    h.rem_euclid(1.0)
}

impl Genome {
    pub fn random(rng: &mut Pcg32) -> Self {
        Genome {
            body: [
                rng.range(0.8, 1.2),
                rng.range(0.8, 1.2),
                rng.range(0.7, 1.0),
                rng.next_f32(),
            ],
            brain: std::array::from_fn(|_| rng.gaussian(0.0, 0.5)),
        }
    }

    pub fn mutated(&self, rng: &mut Pcg32, cfg: &Config) -> Genome {
        let mut child = self.clone();
        child.body[G_SIZE] =
            (child.body[G_SIZE] + rng.gaussian(0.0, cfg.mutation_sigma)).clamp(SIZE_MIN, SIZE_MAX);
        child.body[G_SPEED] =
            (child.body[G_SPEED] + rng.gaussian(0.0, cfg.mutation_sigma)).clamp(SPEED_MIN, SPEED_MAX);
        child.body[G_EFF] =
            (child.body[G_EFF] + rng.gaussian(0.0, cfg.mutation_sigma)).clamp(EFF_MIN, EFF_MAX);
        child.body[G_HUE] = wrap_hue(child.body[G_HUE] + rng.gaussian(0.0, cfg.hue_sigma));
        for w in child.brain.iter_mut() {
            *w += rng.gaussian(0.0, cfg.mutation_sigma);
        }
        if rng.chance(cfg.saltation_prob) {
            let i = rng.range_u32(BRAIN_WEIGHTS as u32) as usize;
            child.brain[i] += rng.gaussian(0.0, cfg.saltation_sigma);
        }
        child
    }

    pub fn size(&self) -> f32 { self.body[G_SIZE].clamp(SIZE_MIN, SIZE_MAX) }
    pub fn speed_bias(&self) -> f32 { self.body[G_SPEED].clamp(SPEED_MIN, SPEED_MAX) }
    pub fn efficiency(&self) -> f32 { self.body[G_EFF].clamp(EFF_MIN, EFF_MAX) }
    pub fn hue(&self) -> f32 { wrap_hue(self.body[G_HUE]) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::rng::Pcg32;

    #[test]
    fn random_genome_within_clamps() {
        let mut rng = Pcg32::new(9, 54);
        for _ in 0..100 {
            let g = Genome::random(&mut rng);
            assert!((SIZE_MIN..=SIZE_MAX).contains(&g.size()));
            assert!((SPEED_MIN..=SPEED_MAX).contains(&g.speed_bias()));
            assert!((EFF_MIN..=EFF_MAX).contains(&g.efficiency()));
            assert!((0.0..1.0).contains(&g.hue()));
        }
    }

    #[test]
    fn mutation_respects_clamps_and_changes_something() {
        let cfg = Config::default();
        let mut rng = Pcg32::new(10, 54);
        let parent = Genome::random(&mut rng);
        let mut any_change = false;
        for _ in 0..50 {
            let child = parent.mutated(&mut rng, &cfg);
            assert!((SIZE_MIN..=SIZE_MAX).contains(&child.size()));
            assert!((0.0..1.0).contains(&child.hue()));
            if child.brain != parent.brain {
                any_change = true;
            }
        }
        assert!(any_change);
    }

    #[test]
    fn mutation_is_deterministic() {
        let cfg = Config::default();
        let mut r1 = Pcg32::new(11, 54);
        let mut r2 = Pcg32::new(11, 54);
        let p1 = Genome::random(&mut r1);
        let p2 = Genome::random(&mut r2);
        let c1 = p1.mutated(&mut r1, &cfg);
        let c2 = p2.mutated(&mut r2, &cfg);
        assert_eq!(c1.body, c2.body);
        assert_eq!(c1.brain, c2.brain);
    }

    #[test]
    fn hue_wraps() {
        let g = Genome { body: [1.0, 1.0, 1.0, 0.999], brain: [0.0; crate::brain::BRAIN_WEIGHTS] };
        // wrap_hue is used by mutation; test the helper directly
        assert!((wrap_hue(1.2) - 0.2).abs() < 1e-6);
        assert!((wrap_hue(-0.3) - 0.7).abs() < 1e-6);
        assert!((0.0..1.0).contains(&g.hue()));
    }
}
