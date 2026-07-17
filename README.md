# rep — an artificial-life simulator

Creatures with evolved neural-net brains forage, hunt, and reproduce in a 2D
torus world. Every creature is a little oriented triangle driven by a
fixed-topology feed-forward net whose weights are inherited and mutated; color
is a heritable, fitness-neutral gene, so lineages read as drifting color
clusters. Energy is the only currency — metabolism, movement, and biting all
cost it, food and prey return it, and a creature that banks enough splits in
two. Predators emerge on their own once some lineage grows big enough to bite
smaller neighbors. Population booms cause famines; famines cause die-offs;
sometimes the whole world goes extinct. It runs a Rust/WASM core in a Web
Worker and draws the world with an instanced WebGL2 renderer.

The renderer comfortably pushes tens of thousands of instances, but the shipped
ecology is food-bounded: carrying capacity equilibrates around 0.5–1.5k
creatures (measured peak ~1,500 over 120k ticks at maximum food abundance).
Above ~5k creatures the simulation *tick* — the neighbor queries, not the
renderer — becomes the bottleneck. See the "Deviations from spec" note in the
plan for measured tick timings.

![The simulator running: distinct color lineages foraging across the torus world, with the HUD, live population stats, and the population sparkline](docs/screenshot.png)

## Quickstart

Prerequisites: **Rust 1.90+**, **Node 18+**, and the WASM toolchain.

```bash
rustup target add wasm32-unknown-unknown   # WASM compile target
brew install wasm-pack                      # or: cargo install wasm-pack
cd web && npm i && npm run dev              # builds the WASM, starts Vite
```

`npm run dev` runs `wasm-pack` first (compiling `sim-wasm` into
`web/src/wasm/`), then launches the Vite dev server. Open the printed URL.

**Controls** — pan by dragging, zoom with the wheel, click a creature to
inspect its genes and brain. The bottom HUD has play/pause (also the
spacebar), a speed multiplier (1×–64×), a food-abundance slider, a seed box +
restart, a live stats readout, and a population sparkline. When the world goes
extinct, a banner offers a restart with the same or a new seed.

## Architecture

Three layers, each with a single responsibility and a narrow seam to the next:

1. **`crates/sim-core`** — pure, deterministic Rust library. All the
   simulation: world, creatures, brains, genomes, evolution, food, the
   toroidal spatial-hash grid, the energy ledger, and the binary render-buffer
   writer. No `wasm-bindgen` dependency — it compiles and tests natively.
   Randomness comes only from a seeded PCG PRNG; same seed + config ⇒
   bit-identical run, which the determinism test enforces.
2. **`crates/sim-wasm`** — a thin `wasm-bindgen` shim over `sim-core`
   (`new`, `tick`, `fill_render`, `inspect_at`, `inspect`, config setters). No
   logic beyond marshalling values across the JS boundary.
3. **`web/`** — Vite + vanilla TypeScript. A **Web Worker**
   (`sim.worker.ts`) owns the WASM instance; the main thread paces it. Each
   `requestAnimationFrame`, the main thread posts the ArrayBuffer it just
   finished drawing back to the worker as a *transferable* with a request to
   run K ticks and refill it — two buffers circulate, so the renderer always
   holds one while the other is in flight, and ownership transfer *is* the
   back-pressure. The **renderer** (`renderer.ts`) draws creatures (one
   instanced call) and food (a second) in WebGL2; **`ui.ts`** is the HUD,
   sparkline, inspector, and banners; **`camera.ts`** does pan/zoom and
   screen↔world math.

The render state crosses the worker boundary as a double-buffered binary
protocol (little-endian f32s). Its layout lives in exactly two places —
`crates/sim-core/src/render.rs` (writer) and `web/src/protocol.ts` (reader) —
kept in lock-step by a fixture round-trip test.

```
sim-core (Rust, deterministic)  ──►  sim-wasm (wasm-bindgen shim)
                                            │  runs inside
                                            ▼
                                     sim.worker.ts  ──(transferable buffer)──►  main.ts
                                                                                  │
                                              renderer.ts (WebGL2) · ui.ts · camera.ts
```

## Tests

```bash
cargo test -p sim-core                      # the serious suite (native, fast)
cargo test -p sim-core --release            # same suite, optimized (skips #[ignore]d tests)
cargo test -p sim-core --release -- --ignored  # the long 50k-tick determinism test
cd web && npx vitest run                    # protocol round-trip (TypeScript)
cd web && npx tsc --noEmit                  # typecheck
cd web && npm run build                     # full production build (wasm + vite)
```

The Rust suite covers the load-bearing invariants: determinism (identical
state hash after thousands of ticks), energy conservation via the ledger,
reproduction accounting, spatial-hash correctness against brute force, and
bounded brain outputs. The TypeScript side is deliberately minimal — the
renderer and UI are verified with eyes (and a headless-browser pass), not DOM
rigging.

## Tuning

Every tuning constant lives in one file: **`crates/sim-core/src/config.rs`**
(`Config`, with a `validate()` that rejects NaN / negative / degenerate
worlds). To see how a change plays out over a long run without a browser, use
the headless balance runner, which prints per-1000-tick CSV stats
(`tick,pop,food,mean_energy,mean_size,mean_speed,max_gen`) and an `EXTINCT`
line if the world dies:

```bash
cargo run -p sim-core --release --example balance 42 30000
#                                          ^seed ^ticks
```

## Spec & plan

- Design spec: [`docs/superpowers/specs/2026-07-16-alife-simulator-design.md`](docs/superpowers/specs/2026-07-16-alife-simulator-design.md)
- Implementation plan: [`docs/superpowers/plans/2026-07-16-alife-simulator.md`](docs/superpowers/plans/2026-07-16-alife-simulator.md)
