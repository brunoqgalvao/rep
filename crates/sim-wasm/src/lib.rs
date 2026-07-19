use sim_core::config::Config;
use sim_core::render::write_render_state;
use sim_core::world::World;
use wasm_bindgen::prelude::*;

pub const MAX_RENDER_CREATURES: usize = 65_536;
pub const MAX_RENDER_FOOD: usize = 65_536;

#[wasm_bindgen]
pub struct Sim {
    world: World,
    buf: Vec<u8>,
}

#[wasm_bindgen]
impl Sim {
    #[wasm_bindgen(constructor)]
    pub fn new(seed: u32, food_abundance: f32) -> Result<Sim, JsError> {
        console_error_panic_hook::set_once();
        let mut world =
            World::new(seed as u64, Config::default()).map_err(|e| JsError::new(&e))?;
        world.food_abundance = food_abundance.clamp(0.0, 4.0);
        Ok(Sim { world, buf: Vec::new() })
    }

    pub fn tick(&mut self, n: u32) {
        for _ in 0..n {
            self.world.tick();
        }
    }

    /// Serialize render state into the internal buffer; returns its byte length.
    ///
    /// JS-side contract (the ONLY safe read sequence):
    ///   1. let len = sim.fill_render();
    ///   2. let ptr = sim.buf_ptr();
    ///   3. let view = new Uint8Array(wasm.memory.buffer, ptr, len);
    ///   4. copy the bytes OUT immediately (e.g. view.slice() or set() into a
    ///      transferable), then stop touching `view`.
    /// There must be NO intervening wasm call between steps 1 and 4 — not even
    /// creature_count() or world_size().
    ///
    /// NEVER cache `ptr` or `memory.buffer` across frames. Any wasm call that
    /// grows linear memory (a tick allocating creatures/food can grow the Vec
    /// and the wasm heap) DETACHES the JS ArrayBuffer and may relocate the Vec:
    /// a stale pointer or a detached buffer then reads garbage or throws. Always
    /// re-fetch `wasm.memory.buffer` and call buf_ptr() fresh after every
    /// fill_render().
    pub fn fill_render(&mut self) -> u32 {
        write_render_state(&self.world, &mut self.buf, MAX_RENDER_CREATURES, MAX_RENDER_FOOD);
        self.buf.len() as u32
    }

    pub fn buf_ptr(&self) -> *const u8 {
        self.buf.as_ptr()
    }

    pub fn set_food_abundance(&mut self, v: f32) {
        self.world.food_abundance = v.clamp(0.0, 4.0);
    }

    pub fn creature_count(&self) -> u32 {
        self.world.creatures.len() as u32
    }

    pub fn world_size(&self) -> f32 {
        self.world.cfg.world_size
    }

    /// JSON snapshot of the nearest creature to (x, y), or null.
    /// ids fit in f64 exactly (they are far below 2^53).
    pub fn inspect_at(&self, x: f32, y: f32) -> Option<String> {
        self.world
            .inspect_at(x, y)
            .and_then(|s| serde_json::to_string(&s).ok())
    }

    pub fn inspect(&self, id: f64) -> Option<String> {
        self.world
            .inspect(id as u64)
            .and_then(|s| serde_json::to_string(&s).ok())
    }

    /// Tile resolution of the static biome map (`res`, so `res*res` tiles).
    pub fn biome_map_res(&self) -> u32 {
        self.world.biomes.res()
    }

    /// The biome tile map as a copy: `res*res` bytes, each a `BiomeKind` index
    /// (0..3). wasm-bindgen marshals this into a fresh JS `Uint8Array`. Static
    /// for a given world, so fetch once at init.
    pub fn biome_map(&self) -> Vec<u8> {
        self.world.biomes.tiles().to_vec()
    }

    /// Per-biome display colors, flattened RGB for kinds 0,1,2 → 9 f32
    /// (`[r0,g0,b0, r1,g1,b1, r2,g2,b2]`). Marshalled as a JS `Float32Array`.
    pub fn biome_colors(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity(9);
        for k in 0..3 {
            out.extend_from_slice(&self.world.cfg.biomes[k].color);
        }
        out
    }

    /// JSON snapshot of the world's monitoring stats (tick, total population,
    /// species count, per-biome trait means), or null on serialization failure.
    pub fn stats(&self) -> Option<String> {
        serde_json::to_string(&sim_core::stats::world_stats(&self.world)).ok()
    }
}
