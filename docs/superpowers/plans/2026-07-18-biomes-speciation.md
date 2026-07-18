# Biomes & Speciation Implementation Plan (v2)

> **For agentic workers:** implemented via subagent-driven-development with per-chunk spec + quality review. TDD throughout. Steps use `- [ ]`.

**Goal:** Add biomes with trait-differentiated niches, a brain biome-sense, and per-biome + species-count monitoring, so the world evolves multiple distinct species instead of one.

**Design:** docs/superpowers/specs/2026-07-18-biomes-speciation-design.md — read it first; all contracts below implement it.

**Baseline:** v1 merged on `main`; work on branch `biomes-speciation`. sim-core has rng/config/brain/genome/grid/world/render; sim-wasm shim; web app (protocol/worker/renderer/camera/main/ui). Conventions from the v1 plan still hold: **determinism is law** (single Pcg32, Vec-only, no time), **every energy mutation is ledgered**, TDD per task, one commit per task.

---

## Chunk A: Biome model + energy coupling + brain sense (sim core)

### Task A1: Biome module

**Files:** create `crates/sim-core/src/biome.rs`; modify `lib.rs` (`pub mod biome;`), `config.rs`.

Contract:
- `#[derive(Clone,Copy,PartialEq)] pub enum BiomeKind { Plains=0, Forest=1, Tundra=2 }` with `pub const ALL: [BiomeKind;3]` and `fn index(self)->usize`.
- `pub struct BiomeParams { pub move_cost_mult, metabolism_mult, food_richness_mult: f32, pub color: [f32;3] }`.
- `Config` gains: `biome_seeds: u32` (default 7), `biome_tile_res: u32` (default 128), `biomes: [BiomeParams;3]` (defaults per the design table; Plains color teal-green, Forest deep green, Tundra pale blue). Extend `Config::validate()`: all mults finite & > 0, `biome_seeds ≥ 3`, `biome_tile_res` in 8..=1024.
- `pub struct BiomeMap { res: u32, world: f32, tiles: Vec<u8> }` with:
  - `fn build(rng: &mut Pcg32, world: f32, seeds: u32, res: u32) -> BiomeMap`: draw `seeds` seed points (uniform on torus) each assigned a kind (round-robin `i % 3` so all three always present), then fill `tiles[res*res]` = kind index of nearest seed by **toroidal** distance (reuse `grid::torus_dist2`).
  - `fn at(&self, x: f32, y: f32) -> BiomeKind`: tile lookup (`rem_euclid`, clamp to res-1).
  - `fn tiles(&self) -> &[u8]`, `fn res(&self) -> u32`.

Tests (biome.rs): every tile is a valid kind (0..3) and all three kinds present with seeds=7 across a few seeds; `at()` matches a brute-force nearest-seed scan on random points; determinism (same rng seed → identical `tiles`); default Config validates, bad mult/res rejected.

Steps: [ ] failing tests → [ ] run (fail) → [ ] implement → [ ] pass → [ ] commit "feat: biome map (Voronoi tiles) + config".

### Task A2: Brain 13 inputs / 105 weights

**Files:** modify `brain.rs`, `genome.rs`.

- `brain.rs`: `N_INPUTS = 13`, recompute `BRAIN_WEIGHTS = 105` (`13*6+6+6*3+3`). `eval` already uses the constants — no logic change. Update `weight_count_is_87` → `weight_count_is_105` (rename + value). Verify `outputs_bounded` / `zero_weights_zero_drive` still pass (they build arrays from `N_INPUTS`/`BRAIN_WEIGHTS`, so they adapt automatically).
- `genome.rs`: `random`/`mutated` already iterate `BRAIN_WEIGHTS`-length arrays — no change; confirm tests still pass (`mutation_is_deterministic` etc.). No hardcoded 87 anywhere (grep to confirm).

Steps: [ ] update brain test → [ ] run (fail) → [ ] change constants → [ ] `cargo test -p sim-core brain genome` pass → [ ] commit "feat: brain gains 3 biome-sense inputs (13→105 weights)".

### Task A3: World reads biomes — energy model, senses, food

**Files:** modify `world.rs`.

- `World` gains `pub biomes: BiomeMap`. In `World::new`, build it from `rng` **immediately after patches, before creatures** (fixed order; this shifts the creature RNG stream — expected). Add `biomes` to `state_hash` input? No — it's static; skip (hash stays over dynamic state). But its construction consumes rng, changing all later draws → hashes differ from v1, which is fine.
- Energy model (keep every ledger entry):
  - `apply_movement`: `cost = cfg.move_cost * speed * c.size() * self.biomes.at(c.x,c.y).params(&cfg).move_cost_mult`. Note: read biome by the creature's **pre-move** position for determinism-simplicity, or post-move — pick pre-move (position at start of the phase) and document it. Ledger outflow += cost as today.
  - `metabolize`: `upkeep = cfg.metabolism * c.size() * eff.sqrt() * self.biomes.at(c.x,c.y).params(&cfg).metabolism_mult`.
  - `spawn_food_item`: `amount = cfg.food_energy * self.biomes.at(x,y).food_richness_mult(&cfg)`; ledger inflow += amount (as today, with the scaled value).
  - Add a helper on `BiomeKind`: `fn params<'a>(self, cfg:&'a Config)->&'a BiomeParams { &cfg.biomes[self.index()] }` (in biome.rs).
- `senses()`: append 3 one-hot inputs at indices 10,11,12 for `self.biomes.at(c.x,c.y)` (1.0 for the current kind, 0.0 others). Keep indices 0–9 exactly as today. `N_INPUTS` is now 13 so the array widens automatically.

Tests (world.rs): `senses` one-hot — a creature placed in a known-biome tile yields exactly one of inputs[10..13] == 1.0, rest 0.0 (construct a tiny world, force a position, assert). Determinism: `tick_advances_and_stays_deterministic` and the existing suite still pass (values change, determinism holds). Movement/metabolism still finite & wrapping. Regenerate any hard-coded expected hashes (there are none — determinism tests compare two live runs).

Steps: [ ] failing biome-sense test → [ ] run (fail) → [ ] implement → [ ] `cargo test -p sim-core` all pass → [ ] commit "feat: world energy model + senses read biomes".

### Task A4: Invariants still hold + balance

**Files:** `tests/invariants.rs` (energy_is_conserved, determinism_2k, smoke, 50k) — should pass unchanged in *structure* (they compare live runs / ledger). Run `cargo test -p sim-core --release` incl. `-- --ignored`. If conservation fails, a biome multiplier path missed the ledger — fix it. If the smoke `population_survives_reference_world` fails (extinction/explosion under new economics), tune biome mults / base Config until the reference world lives. Commit any tuning as "tune: biome economics for a living reference world" (only if changed).

Steps: [ ] run full suite → [ ] fix/tune as needed → [ ] commit if changed.

---

## Chunk B: Per-biome stats + species count (sim core)

### Task B1: stats module

**Files:** create `crates/sim-core/src/stats.rs`; modify `lib.rs`.

Contract (all `#[cfg_attr(feature="serde", derive(Serialize))]`):
- `pub struct BiomeStat { pub kind: u8, pub population: u32, pub mean_size, mean_speed, mean_efficiency, dominant_hue: f32 }`.
- `pub struct WorldStats { pub tick: u64, pub total_population: u32, pub species: u32, pub biomes: Vec<BiomeStat> }`.
- `pub fn world_stats(w: &World) -> WorldStats`: bucket creatures by `w.biomes.at(pos)`, compute per-biome means (empty biome → zeros, population 0), dominant_hue = mean hue of that biome's creatures (circular-safe simple mean is fine for display); `species = species_count(w)`.
- `pub fn species_count(w: &World) -> u32`: k-means-elbow on normalized (size,speed,eff) over a deterministic sample (cap N=1500; if pop ≤ cap use all, else stride-sample). Deterministic k-means++ init with a `Pcg32` seeded from `w.tick ^ const` (so it's reproducible but varies over time). For k=1..4 compute SSE; return the smallest k where the next step's improvement `(sse[k]-sse[k+1])/sse[k] < 0.25`, else 4. (Port the prototype logic verbatim; it's already written and validated by eye.)

Tests: per-biome means match a brute-force computation on a hand-built world; empty-biome yields population 0 and zero means; `species_count` is deterministic (same world → same number twice); on a synthetic world with 3 well-separated trait clusters it returns 3, on one tight cluster returns 1.

Steps: [ ] failing tests → [ ] run (fail) → [ ] implement → [ ] pass → [ ] commit "feat: per-biome stats + k-means species count".

### Task B2: Reference world actually speciates

**Files:** `tests/invariants.rs` (add), possibly `config.rs` (tune).

Add `#[test] fn reference_world_speciates()`: run seed 42 (or a chosen good seed) for 40k ticks (`--release`; mark `#[ignore]` if slow in debug and run it in the release sweep), assert `stats::species_count(&w) >= 2` **and** that at least two biomes have meaningfully different mean size or speed (e.g., max pairwise |Δmean_speed| > 0.2 across non-empty biomes). If it fails, tune the biome multipliers in `config.rs` defaults until it holds (this is the core deliverable — a world that speciates). Timebox; document final multipliers.

Steps: [ ] write test → [ ] run, tune biomes until green → [ ] commit "test+tune: reference world evolves ≥2 species".

---

## Chunk C: WASM endpoints + protocol/fixture

### Task C1: sim-wasm biome + stats endpoints

**Files:** modify `crates/sim-wasm/src/lib.rs`.

Add to `Sim`:
- `pub fn biome_map_res(&self) -> u32` → `world.biomes.res()`.
- `pub fn biome_map(&self) -> Vec<u8>` → `world.biomes.tiles().to_vec()` (returned once at init; wasm-bindgen copies it to a JS `Uint8Array`).
- `pub fn biome_colors(&self) -> Vec<f32>` → flatten `cfg.biomes[k].color` for k=0..3 (9 floats).
- `pub fn stats(&self) -> Option<String>` → `serde_json::to_string(&sim_core::stats::world_stats(&self.world)).ok()`.

Rebuild wasm (`wasm-pack build crates/sim-wasm --target web --release --out-dir ../../web/src/wasm`). `cargo test -p sim-core` still green.

Steps: [ ] implement → [ ] wasm-pack build ok → [ ] commit "feat: wasm biome-map + stats endpoints".

### Task C2: Regenerate render fixture + TS protocol additions

**Files:** `crates/sim-core/examples/gen_fixture.rs` (unchanged code, re-run), `web/tests/fixtures/render_state.{bin,json}` (regenerate), `web/src/protocol.ts` + `web/tests/protocol.test.ts` (unchanged layout — just re-run to confirm still green against new fixture), `web/src/messages.ts`.

- Regenerate the fixture: `cargo run -p sim-core --example gen_fixture` (RNG stream shifted, so values differ). `cd web && npx vitest run` must stay green (the test reads counts/values from the JSON sidecar, so it self-updates).
- `messages.ts`: extend unions —
  - MainToWorker: no new outbound needed beyond existing (`init` already triggers ready). Add `{ type: "requestStats" }` OR just poll via a timer that posts `{type:"inspect"...}`-style; simplest: add `{ type: "stats" }` request and `{ type: "biomeMap" }` request.
  - WorkerToMain: add `{ type: "biomeMap"; res: number; tiles: Uint8Array; colors: Float32Array }` and `{ type: "stats"; json: string }`.

Steps: [ ] regenerate fixture → [ ] vitest green → [ ] add message types, `tsc --noEmit` clean → [ ] commit "chore: regenerate fixture; worker message types for biomes/stats".

---

## Chunk D: Web UI — biome tint + per-biome panel + species count

### Task D1: Worker wiring

**Files:** `web/src/sim.worker.ts`.

- On `init`/`restart` after constructing `Sim`, post a `biomeMap` message once: `{type:"biomeMap", res: sim.biome_map_res(), tiles: sim.biome_map(), colors: sim.biome_colors()}` (transfer the typed arrays' buffers). Send it right after `ready`.
- Handle `{type:"stats"}` → post `{type:"stats", json: sim.stats() ?? "{}"}`.
- Preserve the frame double-buffer contract and abundance/restart logic exactly.

Steps: [ ] implement → [ ] `tsc --noEmit` → [ ] commit "feat: worker exports biome map + stats".

### Task D2: Renderer biome background

**Files:** `web/src/renderer.ts`.

- Add a third program: a full-screen (in world space) biome background. On receiving the biome map, upload it as an `R8`/`LUMINANCE` texture (res×res, `NEAREST`); store `colors`. A background quad covering the visible torus samples the texture by world position (torus-wrapped like the creature shader) and outputs `mix(#0a0e12, biomeColor, 0.22)` — dark-blended so creatures still pop. Draw it FIRST each frame (before creatures/food). If no biome map yet, just clear as today.
- Method: `setBiomeMap(res, tiles, colors)`; `draw` renders background→food→creatures.

Steps: [ ] implement → [ ] `tsc --noEmit` → [ ] commit "feat: renderer draws biome background tint".

### Task D3: UI per-biome panel + species count + main wiring

**Files:** `web/src/ui.ts`, `web/src/main.ts`, `web/src/style.css`, `web/index.html` (add a `#biomes` panel container).

- `main.ts`: forward `biomeMap` messages to `renderer.setBiomeMap(...)`; start a ~4 Hz timer posting `{type:"stats"}` to the worker; on `stats` message call `ui.onStats(json)`. Preserve the normative buffer loop untouched.
- `ui.ts`: add `onStats(json)` to the returned object; render a compact panel — one row per biome `‹color swatch› name  n=NN  sz A.AA sp B.BB ef C.CC` and a header `species detected: N`. Throttle DOM writes to what arrives (already ~4 Hz). Keep existing controls/inspector/sparkline.
- Extend `UIHandlers`/return type minimally; keep `initUI` signature compatible with main.ts (add `onStats` to the returned object, no breaking change to handlers).

Steps: [ ] implement → [ ] `tsc --noEmit` + `vitest` green → [ ] commit "feat: per-biome + species-count panel".

### Task D4: End-to-end verification + docs

**Files:** `README.md`, `docs/screenshot.png` (refresh).

- Full sweep: `cargo test -p sim-core --release` (+ `-- --ignored`), `cd web && npx vitest run && npx tsc --noEmit && npm run build`.
- Browser (headless system Chrome, real WebGL2): biome tint visible; per-biome panel populates and biomes show **different** mean traits; `species detected` climbs past 1 within a fast-forwarded run; inspect/controls still work; no console errors. Capture a fresh screenshot.
- README: add a "v2: biomes & speciation" section (what changed, the species-count result before/after), refresh screenshot + alt text, note the design/plan docs.

Steps: [ ] full sweep green → [ ] browser verify (report observations) → [ ] README + screenshot → [ ] commit "docs: biomes & speciation in README".

---

## Deviations / notes

- Per-biome food density & spread omitted (multipliers suffice); documented future flavor.
- Border-gradient brain input omitted (env-culls-migrants + one-hot sense suffice for v1).
- Biome read at pre-move position in `apply_movement` (documented; deterministic either way).
- All v1 invariants (energy conservation, determinism incl. 50k) must remain green throughout; the render frame-buffer layout is unchanged (only fixture *values* regenerate).
