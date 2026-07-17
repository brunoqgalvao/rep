use sim_core::config::Config;
use sim_core::world::World;

#[test]
fn energy_is_conserved() {
    let mut w = World::new(42, Config::default()).unwrap();
    let start = w.total_energy();
    for _ in 0..2_000 {
        w.tick();
    }
    let end = w.total_energy();
    let expected = start + w.ledger.inflow - w.ledger.outflow;
    // f32 ops on f64 books: allow rounding proportional to turnover
    let tol = 1.0 + (w.ledger.inflow + w.ledger.outflow) * 1e-4;
    assert!(
        (end - expected).abs() < tol,
        "leak: end={end} expected={expected} tol={tol}"
    );
}

#[test]
fn determinism_2k_ticks() {
    let mut a = World::new(123, Config::default()).unwrap();
    let mut b = World::new(123, Config::default()).unwrap();
    for _ in 0..2_000 {
        a.tick();
        b.tick();
    }
    assert_eq!(a.state_hash(), b.state_hash());
}

#[test]
fn population_survives_reference_world() {
    // Not a tuning guarantee — a smoke test that the default config isn't
    // degenerate (instant extinction or unbounded explosion) over a short run.
    let mut w = World::new(42, Config::default()).unwrap();
    for _ in 0..3_000 {
        w.tick();
    }
    assert!(!w.creatures.is_empty(), "extinct in 3k ticks — retune defaults");
    assert!(w.creatures.len() < 60_000, "population explosion — retune defaults");
}

#[test]
#[ignore] // slow: run with cargo test --release -- --ignored
fn determinism_50k_ticks() {
    let mut a = World::new(7, Config::default()).unwrap();
    let mut b = World::new(7, Config::default()).unwrap();
    for _ in 0..50_000 {
        a.tick();
        b.tick();
    }
    assert_eq!(a.state_hash(), b.state_hash());
}
