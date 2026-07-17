//! Toroidal spatial hash. Cell size is >= the max query radius so a 3×3
//! neighborhood always covers a query. Determinism note: `nearest` scans
//! cells in a fixed order and breaks ties by smallest index via total_cmp
//! + strict less-than, so results don't depend on insertion order.

pub fn wrap_delta(a: f32, b: f32, size: f32) -> f32 {
    let mut d = b - a;
    if d > size * 0.5 {
        d -= size;
    } else if d < -size * 0.5 {
        d += size;
    }
    d
}

pub fn torus_dist2(ax: f32, ay: f32, bx: f32, by: f32, size: f32) -> f32 {
    let dx = wrap_delta(ax, bx, size);
    let dy = wrap_delta(ay, by, size);
    dx * dx + dy * dy
}

pub struct Grid {
    cell_size: f32,
    n: usize, // cells per side
    world: f32,
    cells: Vec<Vec<(u32, f32, f32)>>,
}

impl Grid {
    /// `min_cell` is the largest radius you will query with.
    pub fn new(world: f32, min_cell: f32) -> Self {
        let n = ((world / min_cell).floor() as usize).max(1);
        Grid {
            cell_size: world / n as f32,
            n,
            world,
            cells: vec![Vec::new(); n * n],
        }
    }

    pub fn clear(&mut self) {
        for c in &mut self.cells {
            c.clear();
        }
    }

    fn cell_index(&self, x: f32, y: f32) -> (usize, usize) {
        let cx = ((x.rem_euclid(self.world) / self.cell_size) as usize).min(self.n - 1);
        let cy = ((y.rem_euclid(self.world) / self.cell_size) as usize).min(self.n - 1);
        (cx, cy)
    }

    pub fn insert(&mut self, id: u32, x: f32, y: f32) {
        let (cx, cy) = self.cell_index(x, y);
        self.cells[cy * self.n + cx].push((id, x, y));
    }

    /// Visit every `(id, x, y)` entry in the 3×3 neighborhood around (x, y),
    /// wrapping. Cells are scanned in a fixed order for determinism.
    /// Caveat: when `n < 3` (a tiny world) the wrapped 3×3 revisits some cells,
    /// so an entry may be yielded more than once. The sole caller, `nearest`,
    /// is idempotent under repeats (min by distance, ties by id), so this is
    /// harmless; any future accumulating caller must dedupe.
    pub fn for_each_entry(&self, x: f32, y: f32, mut f: impl FnMut(u32, f32, f32)) {
        let (cx, cy) = self.cell_index(x, y);
        for dy in -1isize..=1 {
            for dx in -1isize..=1 {
                let gx = (cx as isize + dx).rem_euclid(self.n as isize) as usize;
                let gy = (cy as isize + dy).rem_euclid(self.n as isize) as usize;
                for &(id, px, py) in &self.cells[gy * self.n + gx] {
                    f(id, px, py);
                }
            }
        }
    }

    /// Nearest id within `radius` passing `filter`. Returns `(id, squared
    /// distance)` — callers `.sqrt()` the distance. Ties break toward the
    /// smaller id for determinism. `radius` must be <= the `min_cell` the grid
    /// was built with so the 3×3 neighborhood covers all candidates.
    pub fn nearest(
        &self,
        x: f32,
        y: f32,
        radius: f32,
        filter: impl Fn(u32) -> bool,
    ) -> Option<(u32, f32)> {
        let mut best: Option<(u32, f32)> = None;
        let r2 = radius * radius;
        self.for_each_entry(x, y, |id, px, py| {
            if !filter(id) {
                return;
            }
            let d2 = torus_dist2(x, y, px, py, self.world);
            if d2 <= r2 {
                let better = match best {
                    None => true,
                    Some((bid, bd2)) => d2 < bd2 || (d2 == bd2 && id < bid),
                };
                if better {
                    best = Some((id, d2));
                }
            }
        });
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Pcg32;

    #[test]
    fn wrap_delta_shortest_path() {
        assert_eq!(wrap_delta(10.0, 20.0, 100.0), 10.0);
        assert_eq!(wrap_delta(95.0, 5.0, 100.0), 10.0);   // across the seam
        assert_eq!(wrap_delta(5.0, 95.0, 100.0), -10.0);
    }

    #[test]
    fn nearest_matches_brute_force() {
        let world = 1000.0;
        let radius = 100.0;
        let mut rng = Pcg32::new(21, 54);
        for _ in 0..20 {
            let pts: Vec<(f32, f32)> =
                (0..200).map(|_| (rng.range(0.0, world), rng.range(0.0, world))).collect();
            let mut grid = Grid::new(world, radius);
            for (i, &(x, y)) in pts.iter().enumerate() {
                grid.insert(i as u32, x, y);
            }
            for _ in 0..50 {
                let qx = rng.range(0.0, world);
                let qy = rng.range(0.0, world);
                let brute = pts
                    .iter()
                    .enumerate()
                    .map(|(i, &(x, y))| (i as u32, torus_dist2(qx, qy, x, y, world)))
                    .filter(|&(_, d2)| d2 <= radius * radius)
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                let fast = grid.nearest(qx, qy, radius, |_| true);
                assert_eq!(brute.map(|(i, _)| i), fast.map(|(i, _)| i));
            }
        }
    }

    #[test]
    fn nearest_respects_filter_and_returns_squared_distance() {
        let mut grid = Grid::new(100.0, 20.0);
        grid.insert(0, 50.0, 50.0);
        grid.insert(1, 52.0, 50.0);
        let hit = grid.nearest(50.0, 50.0, 20.0, |i| i != 0);
        assert_eq!(hit.map(|(i, _)| i), Some(1));
        // contract: second element is SQUARED distance — callers .sqrt() it
        assert_eq!(hit.unwrap().1, 4.0);
    }
}
