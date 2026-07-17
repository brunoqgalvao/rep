use sim_core::config::Config;
use sim_core::world::World;

fn main() {
    let seed = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(42);
    let ticks: u64 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(30_000);
    let mut w = World::new(seed, Config::default()).unwrap();
    println!("tick,pop,food,mean_energy,mean_size,mean_speed,max_gen");
    for t in 0..=ticks {
        if t % 1_000 == 0 {
            let n = w.creatures.len().max(1) as f32;
            let mean_e = w.creatures.iter().map(|c| c.energy).sum::<f32>() / n;
            let mean_s = w.creatures.iter().map(|c| c.size()).sum::<f32>() / n;
            let mean_v = w.creatures.iter().map(|c| c.genome.speed_bias()).sum::<f32>() / n;
            let max_g = w.creatures.iter().map(|c| c.generation).max().unwrap_or(0);
            println!(
                "{t},{},{},{mean_e:.1},{mean_s:.2},{mean_v:.2},{max_g}",
                w.creatures.len(),
                w.food.len()
            );
            if w.creatures.is_empty() {
                println!("EXTINCT at {t}");
                break;
            }
        }
        w.tick();
    }
}
