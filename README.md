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

![The simulator running at 64× on the default seed: three tinted biome regions (teal-green Plains, deep-green Forest, pale-blue Tundra) tiling across the torus, creatures foraging on top, and the per-biome + species-count panel top-left reading "species detected: 2" with differing mean traits per biome](docs/screenshot.png)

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
   back-pressure. The **renderer** (`renderer.ts`) draws the biome-tint background
   (a full-screen quad sampling the tile map), then food, then creatures (one
   instanced call) in WebGL2; **`ui.ts`** is the HUD, sparkline, inspector, the
   per-biome + species panel, and banners; **`camera.ts`** does pan/zoom and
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

## v2 — Biomes & speciation

v1 evolved **one** strategy on every seed: a small, fast forager. A homogeneous
world has a single niche, so directional selection drives everyone to one peak.
v2 breaks that symmetry.

**What changed:**

- **Three biomes** — `Plains`, `Forest`, `Tundra` — laid out as Voronoi cells on
  the torus (nearest of a handful of PRNG-placed seed points; a static
  128×128 tile map for O(1) lookup). Each biome has its own economics
  (`move_cost`, `metabolism`, `food_richness` multipliers) that reward
  **different body plans**: cheap-running, food-rich **Plains** favor
  large-bodied grazers; very-expensive-running **Forest** forces small, lean
  residents; harsh-metabolism **Tundra** punishes large bodies. Movement,
  metabolism, and food-spawn energy all read the local biome (every change still
  passes through the energy ledger, so conservation holds).
- **Brain biome-sense** — the net gains a 3-input one-hot "which biome am I in"
  (10→**13 inputs**, 87→**105 weights**), so habitat-linked behavior can evolve.
- **Monitoring** — a dark-blended biome-tint background (the map exported once at
  init and drawn as a torus-wrapped textured quad) and a live ~4 Hz panel:
  per-biome population and mean size/speed/efficiency, plus a top-level
  **species count** (k-means-elbow over normalized traits with a
  cluster-separation gate).

**The honest finding.** Biomes reliably create **spatial trait
differentiation** — the per-biome means separate (e.g. Plains creatures run
larger than Forest ones), and you can watch it happen live in the panel. But a
*genuine tell-apart morph* — a real gap in trait space, not just a shifted mean
— is harder: it emerges on roughly **one seed in three**, and always on the
**body-size axis** (big Plains grazers vs. small Forest darters). Seeds **3** and
**4** show it clearly; the default seed is **4**. Even there the large-grazer
morph is intermittent: the population often collapses back toward the single
small-fast forager, so the split flickers in and out over a run rather than
locking in.

This is exactly what the **species count** is built to report honestly: it reads
**1** for a single morph or a smooth cline (a shifted-but-cohesive population —
the separation gate refuses to bisect a continuum), and rises to **2–3** only
when real trait-space gaps open (late-run trajectories reach 3). Watching it
toggle **1↔3** at 64× *is* the speciation signal.

**Next lever (deferred).** The strongest remaining knob for robust, locked-in
speciation is a **border-gradient brain input** (distance/direction to the
nearest biome edge), which would let "return home" behavior evolve and cut the
migration that keeps re-mixing the gene pool. It was left out of v2 to keep the
genome change small; the environment-culls-migrants pressure plus the one-hot
sense were enough to make divergence visible, which was the v2 goal.

- Design spec: [`docs/superpowers/specs/2026-07-18-biomes-speciation-design.md`](docs/superpowers/specs/2026-07-18-biomes-speciation-design.md)
- Implementation plan: [`docs/superpowers/plans/2026-07-18-biomes-speciation.md`](docs/superpowers/plans/2026-07-18-biomes-speciation.md)

## Spec & plan (v1)

- Design spec: [`docs/superpowers/specs/2026-07-16-alife-simulator-design.md`](docs/superpowers/specs/2026-07-16-alife-simulator-design.md)
- Implementation plan: [`docs/superpowers/plans/2026-07-16-alife-simulator.md`](docs/superpowers/plans/2026-07-16-alife-simulator.md)
