# Artificial Life Simulator — Design

**Date:** 2026-07-16
**Status:** Approved (user delegated design authority; approach confirmed in conversation)

## Purpose

A browser-based artificial life simulator: a 2D world where creatures forage, hunt,
reproduce, and die. No behavior is scripted — each creature acts on a tiny neural
net whose weights are its genome, copied with mutation at reproduction. Selection
does the rest. Success criterion: run it for ten minutes from a fresh seed and see
evolved behavior nobody programmed (foraging strategies, flight responses,
predation), at populations of 10,000+ creatures without dropping frames.

## Architecture

Three layers, one direction of data flow:

```
┌────────────────────────── Browser main thread ──────────────────────────┐
│  UI (TypeScript)          WebGL2 renderer (instanced, 1 draw call)      │
└──────────────▲──────────────────────▲───────────────────────────────────┘
               │ commands              │ render buffer (transferable, 60Hz)
┌──────────────┴──────────────────────┴─────────── Web Worker ────────────┐
│  sim-wasm (thin wasm-bindgen shim)                                      │
│  sim-core (pure Rust: all simulation logic, zero JS/DOM knowledge)      │
└──────────────────────────────────────────────────────────────────────────┘
```

### Components

- **`crates/sim-core`** — pure Rust library. World state, creatures, brains,
  evolution, food, spatial hash grid. Fully deterministic: fixed timestep,
  explicit seeded PCG PRNG (no `thread_rng`, no floats from platform sources).
  Contains all simulation logic and all serious tests. No `wasm-bindgen`
  dependency; compiles and tests natively with `cargo test`.
- **`crates/sim-wasm`** — thin `wasm-bindgen` shim over sim-core:
  `new(seed, config)`, `tick(n)`, `write_render_state(&mut [u8])`,
  `inspect_at(x, y)` (nearest-creature lookup in world coordinates, returns a
  snapshot including the creature's id), `inspect(id)` (refresh a known
  creature; returns null once it is dead), config setters. No logic beyond
  marshalling. Creature ids are monotonically increasing u64s — stable for a
  creature's lifetime and never reused.
- **`web/`** — Vite + TypeScript app.
  - **Worker** (`sim.worker.ts`): owns the WASM instance. Frame pacing is
    driven by the main thread (workers have no `requestAnimationFrame`): each
    rAF, the main thread posts the buffer it just finished drawing back to the
    worker as a transferable, with a request to run K ticks (K = speed
    multiplier) and fill it. The worker ticks, writes render state, and posts
    the buffer back. Two pre-allocated ArrayBuffers circulate, so the renderer
    always holds one to draw while the other is in flight — ownership transfer
    is the back-pressure: if the machine can't keep up, frames arrive late and
    the effective speed drops, but sim correctness never depends on wall
    clock.
  - **Renderer** (`renderer.ts`): WebGL2, instanced drawing. Creatures are
    oriented triangles (one instanced draw call), food is instanced dots
    (second draw call). Color from heritable hue; brightness from energy.
    Pan/zoom camera (wheel + drag).
  - **UI** (`ui.ts` + minimal DOM): play/pause, speed multiplier (1×–64×),
    seed + restart, food-abundance slider, population sparkline,
    click-to-inspect panel. A click maps screen → world coordinates and calls
    `inspect_at`; the panel shows id, generation, age, energy, body genes
    (size, speed bias, metabolic efficiency, hue), and brain weights, and
    refreshes each frame via `inspect(id)` until the creature dies ("died"
    state shown, panel stays until dismissed).

### Render buffer protocol

Per creature, 6 × f32 (24 bytes): x, y, heading, radius, hue, energy-fraction.
Header carries tick number, creature count, food count; food entries are
3 × f32 (x, y, amount). At 50k creatures ≈ 1.2 MB per frame, moved (not
copied) at 60 Hz. `SharedArrayBuffer` deliberately avoided in v1 (COOP/COEP
headers not worth it yet).

The protocol lives in one place: a Rust writer in `sim-wasm` and a TS reader
in `web/src/protocol.ts`, with layout constants documented in both and a
round-trip test on the TS side.

## Simulation mechanics

Fixed timestep; all tuning constants live in a single `Config` struct with
defaults in one Rust module (`config.rs`) so tuning is one-file.

- **World**: continuous 2D torus (default 4096 × 4096 world units). Food
  spawns in ~12 gaussian patches that drift slowly; total food regrowth per
  tick is capped, so booms cause famines.
- **Energy**: the only currency. Metabolism cost per tick scales with body
  size; movement cost scales with thrust × size; biting costs a flat amount
  (dissipated, i.e. it leaves the system).
  Eating food or prey transfers energy in. Energy ≤ 0 → death; corpse drops
  a food item worth a fraction of the creature's size. Energy above a
  reproduction threshold → asexual reproduction: child gets half the parent's
  energy and a mutated genome; parent keeps the other half.
- **Genome**: body genes — size, speed bias, metabolic efficiency, hue — plus
  ~90 brain weights. Trade-offs enforced in the cost model, not the genes:
  big ⇒ stronger bite and more storage but hungrier; fast ⇒ expensive.
- **Brain**: fixed topology feed-forward net, ~10 inputs → 6 hidden (tanh) →
  3 outputs (turn, thrust, bite; tanh/sigmoid-bounded). Inputs: vector to
  nearest food (as sin/cos of relative bearing + proximity), vector to nearest
  creature + its relative size, own energy fraction, own speed, bias. All
  inputs normalized to [-1, 1].
- **Predation**: a bite lands only if the attacker is ≥ 1.25× the target's
  size and within bite range; transfers a chunk of the victim's energy,
  killing it if drained. This single rule opens the predator/prey niche.
- **Mutation**: per-gene gaussian jitter (σ small), plus a rare "saltation"
  (probability ~1%, σ large). Hue mutates with tiny σ and has no fitness
  effect, so color clusters read as lineages.
- **Spawning**: world starts with N (default 300) random-genome creatures. If
  population hits 0, the sim reports extinction; the UI offers restart
  (same or new seed). Extinction is an outcome, not an error.

## Performance plan

- Spatial hash grid (cell size ≈ max sense radius) for nearest-neighbor
  queries; rebuilt or incrementally updated per tick.
- Structure-of-arrays layout for hot creature data (positions, headings,
  energies) to keep the tick cache-friendly.
- Target: 10k creatures at 60 ticks/s in WASM on a laptop; degrade gracefully
  (sim keeps its fixed timestep; the UI lowers the effective speed multiplier
  if the worker can't keep up — sim correctness never depends on wall clock).

## Testing

- **Rust (`cargo test`, the serious suite)**
  - Determinism: same seed + config ⇒ identical state hash after 10,000 ticks.
  - Energy conservation: energy entering (food growth) minus energy leaving
    (metabolism, movement, bite costs, deaths without corpse recovery) equals
    ΔΣ energy within float tolerance.
  - Reproduction: child + parent energy sums correctly; genome differs by
    mutation only.
  - Spatial hash: neighbor queries equal brute-force results on random worlds.
  - Brain: outputs bounded for arbitrary weights/inputs.
- **TypeScript (vitest, minimal)**: render-buffer protocol round-trip against
  fixture buffers generated by the Rust writer.
- **Eyes**: renderer and UI verified visually; no DOM test rigging in v1.

## Error handling

- WASM panic → `console_error_panic_hook` + worker posts an error message;
  UI shows a "sim crashed — restart?" banner instead of freezing silently.
- WASM instantiation failure or missing WebGL2 support → static error banner
  explaining what's unsupported (no silent blank page).
- Config values validated at init (rejects NaN/negative/zero-size worlds).
- Extinction handled as a first-class outcome (banner + restart offer).

## Scope fence (explicitly out of v1)

No sexual reproduction/crossover, no save/load, no mobile/touch support, no
multiplayer, no GPU-compute simulation, no charting beyond the population
sparkline, no SharedArrayBuffer, no creature memory/recurrent nets. All are
v2 candidates; none block v1.

## Toolchain

Rust 1.90 (installed), wasm32-unknown-unknown target + wasm-pack (to install),
Node 26 + Vite + TypeScript. Repo layout:

```
rep/
  Cargo.toml            # workspace
  crates/sim-core/
  crates/sim-wasm/
  web/                  # Vite + TS (worker, renderer, ui, protocol)
  docs/superpowers/specs/
```
