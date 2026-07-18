# Biomes & Speciation — Design (v2)

**Date:** 2026-07-18
**Status:** Approved (user delegated design authority; approach confirmed via brainstorming)
**Builds on:** the v1 a-life simulator (docs/.../2026-07-16-alife-simulator-design.md)

## Motivation

Measured fact (four 40k-tick runs, v1): the world evolves **one** strategy —
small (size ~0.55), fast (speed ~1.9) forager — every seed. Color "lineages"
collapse to a single clade; the only trait with spread is efficiency, along a
smooth gradient with no clustering elbow. Cause: a **homogeneous** world has
one niche, so directional selection drives everyone to one peak. To get real
species we need multiple niches → a **heterogeneous** environment.

## Approach

Add **biomes** whose local economics reward different body plans, give the
brain a **biome sense** so habitat preference can evolve, and add
**monitoring** (per-biome panel + map overlay + live species count) to watch
divergence happen.

## 1. Biomes (sim core)

**Kinds:** 3 — `Plains`, `Forest`, `Tundra` (index 0/1/2).

**Layout:** ~7 seed points placed by the world PRNG on the torus, each tagged
with a biome kind; a position belongs to the nearest seed (toroidal distance).
A coarse **tile map** (`biome_tile_res` = 128, so 128×128 `u8`) is precomputed
at world creation for O(1) position→biome lookup. Biomes are **static**.

**Per-biome parameters** (in `Config`, one set per kind): `move_cost_mult`,
`metabolism_mult`, `food_richness_mult`, and a display `color: [f32;3]`. These
three multipliers plus size's existing role as energy storage create three
distinct optima:

| Biome | move_cost× | metabolism× | food_richness× | Rewards |
|---|---|---|---|---|
| Plains | low (0.6) | 1.0 | 1.0 | cheap running → **speed**, lean |
| Forest | high (1.8) | 1.0 | 1.4 | running costly, food rich → **small + efficient** |
| Tundra | 1.0 | high (2.0) | 1.6 | high drain, rich food → **large + efficient** |

(Numbers are starting points; tuned in Chunk B until the reference world
speciates.) Per-biome food *density/spread* is deliberately **out of v1** —
the three multipliers already differentiate optima; density is future flavor.

**Energy model changes** (all still ledgered — conservation invariant unchanged):
- movement: `cost = move_cost · speed · size · biome(x,y).move_cost_mult`
- metabolism: `upkeep = metabolism · size · √eff · biome(x,y).metabolism_mult`
- food spawn: `amount = food_energy · biome(x,y).food_richness_mult`

## 2. Brain biome sense

Append a **3-input one-hot** ("which biome am I in") to `senses()`. Brain grows
10→**13 inputs**, 87→**105 weights** (`13·6 + 6 + 6·3 + 3`). Breaking genome
change — acceptable, there is no save/load.

Two forces then limit gene flow so populations split: (a) a Forest-adapted
creature wandering into Tundra is metabolically punished and usually dies before
breeding — **the environment culls migrants**; (b) with the biome sense,
"stay when home" behavior can evolve on top. A border-direction gradient input
would strengthen "return home" further — **deferred** (documented future lever)
to keep the genome change small.

## 3. Monitoring

- **Map overlay:** biome tile map + colors exported **once at init** via new
  wasm calls `biome_map() -> Vec<u8>`, `biome_map_res() -> u32`,
  `biome_colors() -> Vec<f32>` (3×rgb). Renderer draws it as a dark-blended
  textured background quad (torus-wrapped). Zero per-frame cost.
- **Live panel:** new wasm `stats() -> String` (JSON), polled ~4 Hz off the hot
  path (like `inspect`), returning per-biome `{kind, population, mean
  size/speed/efficiency, dominant_hue}` and a top-level `species: N`.
- **Species count:** k-means-elbow on a deterministic sample of normalized
  (size, speed, efficiency), computed in the core (`stats.rs`). Picks the
  smallest k (1..4) past which SSE improvement drops below a threshold. This is
  the number that reads "1" today and should read "2–3" once biomes bite — it
  is the proof the feature works.

## 4. Honest change surface

- Genome/brain size changes (breaking) and **the init RNG stream shifts**
  (biome seeding), so every determinism hash and the TS render fixture
  regenerate — expected, not a regression. The 50k determinism test is
  self-relative and still valid.
- New tuning-gated smoke test: `species_count ≥ 2` on a reference seed after N
  ticks. Energy-conservation and determinism tests must still pass untouched.
- `Config` gains biome fields; frame-buffer protocol layout is unchanged (biome
  map + stats are separate channels).

## 5. Architecture / new units

- `crates/sim-core/src/biome.rs` — `BiomeKind`, `BiomeParams`, `BiomeMap`
  (seed generation, tile precompute, `at(x,y)`), pure + tested.
- `crates/sim-core/src/stats.rs` — per-biome aggregation + k-means species
  count (absorbs the throwaway `speciation.rs` prototype), pure + tested.
- `world.rs` — energy model reads biome; `senses()` adds the one-hot; food
  amount scaled; holds the `BiomeMap`; exposes `biome_stats()`/`species_count()`.
- `config.rs`, `brain.rs`, `genome.rs` — biome params; 13/105 constants.
- `sim-wasm` — `biome_map`/`biome_map_res`/`biome_colors`/`stats` endpoints.
- web: `renderer.ts` biome background; `sim.worker.ts` init-map + poll-stats;
  `ui.ts` per-biome panel + species count; `messages.ts`/`protocol.ts` additions.

## 6. Scope fence (deferred)

Border-gradient brain input; per-species sparkline & trait histograms (the
"full dashboard"); a dedicated physiological gene; biome food density/spread;
biome drift/seasons. Still no save/load, no sexual reproduction.
