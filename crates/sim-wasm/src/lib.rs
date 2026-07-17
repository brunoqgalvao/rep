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

    /// Serialize render state into the internal buffer; returns its length.
    /// JS reads it via buf_ptr() + a Uint8Array view over wasm memory.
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
        self.world.inspect_at(x, y).map(|s| serde_json::to_string(&s).unwrap())
    }

    pub fn inspect(&self, id: f64) -> Option<String> {
        self.world.inspect(id as u64).map(|s| serde_json::to_string(&s).unwrap())
    }
}
