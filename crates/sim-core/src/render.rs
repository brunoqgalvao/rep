//! Render-state serializer. web/src/protocol.ts mirrors this layout byte for
//! byte — change them together or not at all.

use crate::world::World;

pub const HEADER_BYTES: usize = 16;
pub const CREATURE_STRIDE: usize = 24;
pub const FOOD_STRIDE: usize = 12;

pub fn write_render_state(w: &World, out: &mut Vec<u8>, max_creatures: usize, max_food: usize) {
    out.clear();
    let nc = w.creatures.len().min(max_creatures);
    let nf = w.food.len().min(max_food);
    let flags: u32 = if w.creatures.is_empty() { 1 } else { 0 };
    out.reserve(HEADER_BYTES + nc * CREATURE_STRIDE + nf * FOOD_STRIDE);
    out.extend_from_slice(&(w.tick as u32).to_le_bytes());
    out.extend_from_slice(&(nc as u32).to_le_bytes());
    out.extend_from_slice(&(nf as u32).to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    for c in w.creatures.iter().take(nc) {
        let frac = (c.energy / c.max_energy(&w.cfg)).clamp(0.0, 1.0);
        for v in [c.x, c.y, c.heading, c.radius(), c.genome.hue(), frac] {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    for f in w.food.iter().take(nf) {
        let frac = (f.amount / w.cfg.food_energy).clamp(0.0, 2.0);
        for v in [f.x, f.y, frac] {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::world::World;

    fn read_u32(b: &[u8], off: usize) -> u32 {
        u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
    }
    fn read_f32(b: &[u8], off: usize) -> f32 {
        f32::from_le_bytes(b[off..off + 4].try_into().unwrap())
    }

    #[test]
    fn layout_matches_counts() {
        let w = World::new(42, Config::default()).unwrap();
        let mut buf = Vec::new();
        write_render_state(&w, &mut buf, 100_000, 100_000);
        let nc = read_u32(&buf, 4) as usize;
        let nf = read_u32(&buf, 8) as usize;
        assert_eq!(nc, w.creatures.len());
        assert_eq!(nf, w.food.len());
        assert_eq!(buf.len(), HEADER_BYTES + nc * CREATURE_STRIDE + nf * FOOD_STRIDE);
        // first creature spot-check
        let c = &w.creatures[0];
        assert_eq!(read_f32(&buf, HEADER_BYTES), c.x);
        assert_eq!(read_f32(&buf, HEADER_BYTES + 4), c.y);
    }

    #[test]
    fn truncates_to_max() {
        let w = World::new(42, Config::default()).unwrap();
        let mut buf = Vec::new();
        write_render_state(&w, &mut buf, 10, 5);
        assert_eq!(read_u32(&buf, 4), 10);
        assert_eq!(read_u32(&buf, 8), 5);
        assert_eq!(buf.len(), HEADER_BYTES + 10 * CREATURE_STRIDE + 5 * FOOD_STRIDE);
    }

    #[test]
    fn extinct_flag() {
        let mut cfg = Config::default();
        cfg.initial_creatures = 1;
        let mut w = World::new(1, cfg).unwrap();
        w.creatures.clear();
        let mut buf = Vec::new();
        write_render_state(&w, &mut buf, 100, 100);
        assert_eq!(read_u32(&buf, 12) & 1, 1);
    }
}
