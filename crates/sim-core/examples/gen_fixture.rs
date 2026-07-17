//! Writes web/tests/fixtures/render_state.{bin,json} for the TS round-trip test.
use sim_core::config::Config;
use sim_core::render::write_render_state;
use sim_core::world::World;

fn main() {
    let mut w = World::new(42, Config::default()).unwrap();
    for _ in 0..50 {
        w.tick();
    }
    assert!(!w.creatures.is_empty() && !w.food.is_empty(), "fixture world degenerate — pick another seed");
    let mut buf = Vec::new();
    write_render_state(&w, &mut buf, 65_536, 65_536);
    let dir = std::path::Path::new("web/tests/fixtures");
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("render_state.bin"), &buf).unwrap();
    let c0 = &w.creatures[0];
    let f0 = &w.food[0];
    let json = format!(
        r#"{{"tick":{},"creatureCount":{},"foodCount":{},"extinct":false,
"creature0":{{"x":{},"y":{},"heading":{},"radius":{},"hue":{},"energyFrac":{}}},
"food0":{{"x":{},"y":{},"amountFrac":{}}}}}"#,
        w.tick,
        w.creatures.len(),
        w.food.len(),
        c0.x,
        c0.y,
        c0.heading,
        c0.radius(),
        c0.genome.hue(),
        (c0.energy / c0.max_energy(&w.cfg)).clamp(0.0, 1.0),
        f0.x,
        f0.y,
        (f0.amount / w.cfg.food_energy).clamp(0.0, 2.0),
    );
    std::fs::write(dir.join("render_state.json"), json).unwrap();
    println!("fixtures written: {} bytes", buf.len());
}
