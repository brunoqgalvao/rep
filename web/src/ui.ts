import type { FrameHeader } from "./protocol";

export interface UIHandlers {
  onPlayPause: (playing: boolean) => void;
  onSpeed: (ticksPerFrame: number) => void;
  onRestart: (seed: number) => void;
  onFood: (abundance: number) => void;
  onInspectRefresh: (id: number) => void;
}

interface BannerButton {
  label: string;
  onClick: () => void;
}

const bannerEl = () => document.getElementById("banner")!;

/** Show the banner with a message and, optionally, action buttons.
 *  Used for extinction (with restart buttons), sim crash, WebGL2/WASM failure. */
export function showBanner(text: string, buttons?: BannerButton[]): void {
  const el = bannerEl();
  el.textContent = "";
  const msg = document.createElement("span");
  msg.className = "banner-msg";
  msg.textContent = text;
  el.appendChild(msg);
  if (buttons) {
    for (const b of buttons) {
      const btn = document.createElement("button");
      btn.textContent = b.label;
      btn.addEventListener("click", b.onClick);
      el.appendChild(btn);
    }
  }
  el.hidden = false;
}

function clearBannerImpl(): void {
  const el = bannerEl();
  el.textContent = "";
  el.hidden = true;
}

/** Mirrors sim-core's stats::BiomeStat / WorldStats (serde JSON). */
interface BiomeStat {
  kind: number;
  population: number;
  mean_size: number;
  mean_speed: number;
  mean_efficiency: number;
  dominant_hue: number;
}
interface WorldStats {
  tick: number;
  total_population: number;
  species: number;
  biomes: BiomeStat[];
}

// Biome identity colors (match config.rs cfg.biomes[k].color and the map tint),
// indexed by BiomeKind 0/1/2, as CSS rgb strings for the swatches.
const BIOME_NAMES = ["Plains", "Forest", "Tundra"];
const BIOME_COLORS = [
  "rgb(51, 153, 128)", // Plains  teal-green  [0.20,0.60,0.50]
  "rgb(26, 102, 38)", // Forest  deep green  [0.10,0.40,0.15]
  "rgb(179, 217, 242)", // Tundra  pale blue   [0.70,0.85,0.95]
];

/** Mirrors sim-core's Snapshot (serde JSON) — see world.rs `struct Snapshot`. */
interface Snapshot {
  id: number;
  generation: number;
  age: number;
  energy: number;
  max_energy: number;
  size: number;
  speed_bias: number;
  efficiency: number;
  hue: number;
  brain: number[];
}

/** HSV→RGB matching the renderer's fragment shader (hue in [0,1)). Keeps the
 *  inspector's hue swatch identical to the creature's on-screen color. */
function hsv2rgb(h: number, s: number, v: number): string {
  const fract = (x: number) => x - Math.floor(x);
  const chan = (off: number) => {
    const p = Math.abs(fract(h + off) * 6 - 3);
    const c = Math.max(0, Math.min(1, p - 1));
    return Math.round(255 * v * (1 - s + s * c));
  };
  return `rgb(${chan(0)}, ${chan(2 / 3)}, ${chan(1 / 3)})`;
}

/** Diverging color for a brain weight: blue (negative) → white (0) → red
 *  (positive), clamped at ±2. */
function weightColor(w: number): string {
  const t = Math.max(-1, Math.min(1, w / 2));
  const white = [230, 234, 240];
  const blue = [70, 120, 235];
  const red = [235, 80, 80];
  const target = t < 0 ? blue : red;
  const a = Math.abs(t);
  const mix = (i: number) => Math.round(white[i] + (target[i] - white[i]) * a);
  return `rgb(${mix(0)}, ${mix(1)}, ${mix(2)})`;
}

export function initUI(handlers: UIHandlers) {
  const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
  const playBtn = byId<HTMLButtonElement>("playpause");
  const speedInput = byId<HTMLInputElement>("speed");
  const speedVal = byId<HTMLSpanElement>("speedval");
  const foodInput = byId<HTMLInputElement>("food");
  const seedInput = byId<HTMLInputElement>("seed");
  const restartBtn = byId<HTMLButtonElement>("restart");
  const statsEl = byId<HTMLSpanElement>("stats");
  const spark = byId<HTMLCanvasElement>("spark");
  const inspector = byId<HTMLDivElement>("inspector");
  const biomesEl = byId<HTMLDivElement>("biomes");

  // --- play / pause (button + spacebar) ---
  let playing = true;
  const setPlaying = (p: boolean) => {
    playing = p;
    playBtn.textContent = p ? "⏸" : "▶";
    handlers.onPlayPause(p);
  };
  const togglePlay = () => setPlaying(!playing);
  playBtn.addEventListener("click", togglePlay);
  window.addEventListener("keydown", (e) => {
    if (e.code !== "Space" || e.repeat) return; // ignore key-repeat auto-fire
    const t = e.target as HTMLElement | null;
    if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA")) return;
    e.preventDefault(); // also suppresses the synthetic click on a focused button
    togglePlay();
  });

  // --- speed: slider 0..6 → 2^v ticks/frame (1..64) ---
  const applySpeed = () => {
    const tpf = 2 ** Number(speedInput.value);
    speedVal.textContent = `${tpf}×`;
    handlers.onSpeed(tpf);
  };
  speedInput.addEventListener("input", applySpeed);
  speedVal.textContent = `${2 ** Number(speedInput.value)}×`; // sync label at boot

  // --- food: slider 0..400 → abundance 0..4 ---
  foodInput.addEventListener("input", () =>
    handlers.onFood(Number(foodInput.value) / 100),
  );

  // --- seed + restart ---
  const randomU32 = () => (Math.random() * 2 ** 32) >>> 0;
  const readSeed = (): number => {
    const n = parseInt(seedInput.value, 10);
    return Number.isFinite(n) ? n >>> 0 : randomU32();
  };
  const doRestart = (s: number) => {
    clearBannerImpl();
    closeInspector(); // ids restart from 0 in a fresh world; drop any open panel
    handlers.onRestart(s >>> 0);
  };
  restartBtn.addEventListener("click", () => doRestart(readSeed()));

  // --- stats + sparkline, both driven at ~4 Hz ---
  const CAP = 600;
  const pop: number[] = [];
  let lastSample = 0;

  // DPR-scale the sparkline canvas once so the polyline stays crisp on retina.
  const spark2d = (() => {
    const dpr = window.devicePixelRatio || 1;
    const w = spark.width;
    const h = spark.height;
    spark.style.width = `${w}px`;
    spark.style.height = `${h}px`;
    spark.width = Math.round(w * dpr);
    spark.height = Math.round(h * dpr);
    const ctx = spark.getContext("2d")!;
    ctx.scale(dpr, dpr);
    return { ctx, w, h };
  })();

  const drawSpark = () => {
    const { ctx, w, h } = spark2d;
    ctx.clearRect(0, 0, w, h);
    if (pop.length < 2) return;
    const max = Math.max(1, ...pop);
    ctx.beginPath();
    ctx.lineWidth = 1;
    ctx.strokeStyle = "#6fae4f";
    for (let i = 0; i < pop.length; i++) {
      const x = (i / (pop.length - 1)) * (w - 1) + 0.5;
      const y = h - 1 - (pop[i] / max) * (h - 2);
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }
    ctx.stroke();
  };

  let lastTick = 0;
  let extinctShown = false;

  const onFrame = (h: FrameHeader) => {
    lastTick = h.tick;
    if (!h.extinct) extinctShown = false; // re-arm after a restart repopulates
    const now = performance.now();
    if (now - lastSample >= 250) {
      lastSample = now;
      statsEl.textContent = `pop ${h.creatureCount} · food ${h.foodCount} · tick ${h.tick}`;
      pop.push(h.creatureCount);
      if (pop.length > CAP) pop.shift();
      drawSpark();
    }
  };

  const showExtinct = () => {
    if (extinctShown) return; // main calls this every extinct frame; show once
    extinctShown = true;
    showBanner(`Life went extinct at tick ${lastTick}.`, [
      { label: "restart · same seed", onClick: () => doRestart(readSeed()) },
      {
        label: "restart · new seed",
        onClick: () => {
          const s = randomU32();
          seedInput.value = String(s);
          doRestart(s);
        },
      },
    ]);
  };

  // --- inspector panel ---
  let currentId: number | null = null;
  let dead = false;
  let pendingRefresh = false;
  let refreshTimer: ReturnType<typeof setInterval> | null = null;
  let lastSnap: Snapshot | null = null;

  const stopRefresh = () => {
    if (refreshTimer !== null) {
      clearInterval(refreshTimer);
      refreshTimer = null;
    }
  };
  const startRefresh = () => {
    if (refreshTimer !== null) return;
    refreshTimer = setInterval(() => {
      if (currentId === null || dead) return;
      pendingRefresh = true;
      handlers.onInspectRefresh(currentId);
    }, 250);
  };
  const closeInspector = () => {
    stopRefresh();
    currentId = null;
    dead = false;
    lastSnap = null;
    pendingRefresh = false;
    inspector.hidden = true;
    inspector.textContent = "";
  };

  const renderInspector = (s: Snapshot, isDead: boolean) => {
    inspector.textContent = "";

    const head = document.createElement("div");
    head.className = "insp-head";
    const title = document.createElement("span");
    title.className = isDead ? "insp-title dead" : "insp-title";
    title.textContent = isDead ? `☠ creature #${s.id} died` : `creature #${s.id}`;
    const close = document.createElement("button");
    close.className = "insp-close";
    close.textContent = "✕";
    close.title = "close";
    close.addEventListener("click", closeInspector);
    head.append(title, close);
    inspector.appendChild(head);

    const fields = document.createElement("div");
    fields.className = "insp-fields";
    const pct = s.max_energy > 0 ? Math.round((s.energy / s.max_energy) * 100) : 0;
    const addField = (k: string, v: string, swatch?: string) => {
      const key = document.createElement("span");
      key.className = "k";
      key.textContent = k;
      const val = document.createElement("span");
      val.className = "v";
      val.textContent = v;
      if (swatch) {
        const sw = document.createElement("span");
        sw.className = "swatch";
        sw.style.background = swatch;
        val.prepend(sw);
      }
      fields.append(key, val);
    };
    addField("generation", String(s.generation));
    addField("age", `${s.age} ticks`);
    addField("energy", `${s.energy.toFixed(0)} / ${s.max_energy.toFixed(0)} (${pct}%)`);
    addField("size", s.size.toFixed(2));
    addField("speed bias", s.speed_bias.toFixed(2));
    addField("efficiency", s.efficiency.toFixed(2));
    addField("hue", s.hue.toFixed(3), hsv2rgb(s.hue, 0.8, 0.9));
    inspector.appendChild(fields);

    const brainLabel = document.createElement("div");
    brainLabel.className = "insp-brainlabel";
    brainLabel.textContent = `brain · ${s.brain.length} weights`;
    inspector.appendChild(brainLabel);

    const grid = document.createElement("div");
    grid.className = "insp-brain";
    for (const w of s.brain) {
      const cell = document.createElement("div");
      cell.className = "cell";
      cell.style.background = weightColor(w);
      cell.title = w.toFixed(3);
      grid.appendChild(cell);
    }
    inspector.appendChild(grid);

    inspector.hidden = false;
  };

  const onInspectResult = (json: string | null) => {
    if (json === null) {
      // A null from an in-flight refresh means the tracked creature died. A null
      // from a click on empty space (no refresh pending) is ignored so a stray
      // click can never wrongly kill an open panel.
      if (pendingRefresh && currentId !== null && !dead) {
        dead = true;
        stopRefresh();
        if (lastSnap) renderInspector(lastSnap, true);
      }
      pendingRefresh = false;
      return;
    }
    const snap = JSON.parse(json) as Snapshot;
    pendingRefresh = false;
    currentId = snap.id;
    dead = false;
    lastSnap = snap;
    renderInspector(snap, false);
    startRefresh();
  };

  // --- per-biome + species-count panel, fed by ~4 Hz `stats` arrivals ---
  const fmt = (n: number) => (Number.isFinite(n) ? n.toFixed(2) : "—");
  const onStats = (json: string) => {
    let s: WorldStats;
    try {
      s = JSON.parse(json) as WorldStats;
    } catch {
      return; // "{}" before a sim exists parses to {}, guarded below
    }
    if (!s || !Array.isArray(s.biomes)) return;
    biomesEl.textContent = "";

    const header = document.createElement("div");
    header.className = "biome-head";
    header.textContent = `distinct morphs: ${s.species ?? 0}`;
    biomesEl.appendChild(header);

    // The count is a separation-gated k-means trait-cluster count, not a hard
    // taxonomic species tally — it legitimately jitters near a split. Say so.
    const sub = document.createElement("div");
    sub.className = "biome-sub";
    sub.textContent = "k-means trait-clusters · 1 = one strategy, rises on a real gap";
    biomesEl.appendChild(sub);

    for (const b of s.biomes) {
      const row = document.createElement("div");
      row.className = "biome-row";

      const sw = document.createElement("span");
      sw.className = "swatch";
      sw.style.background = BIOME_COLORS[b.kind] ?? "#888";
      row.appendChild(sw);

      const name = document.createElement("span");
      name.className = "biome-name";
      name.textContent = BIOME_NAMES[b.kind] ?? `biome ${b.kind}`;
      row.appendChild(name);

      const stat = document.createElement("span");
      stat.className = "biome-stat";
      stat.textContent =
        `n=${b.population}  sz ${fmt(b.mean_size)} ` +
        `sp ${fmt(b.mean_speed)} ef ${fmt(b.mean_efficiency)}`;
      row.appendChild(stat);

      biomesEl.appendChild(row);
    }
    biomesEl.hidden = false;
  };

  // Sim-crash banner: same shape as extinction, with a restart button wired to
  // the current seed so the user can recover instead of reloading the page.
  const showCrash = (message: string) => {
    showBanner(`Simulation crashed: ${message}`, [
      { label: "restart", onClick: () => doRestart(readSeed()) },
    ]);
  };

  return { onFrame, onStats, onInspectResult, showExtinct, showCrash, clearBanner: clearBannerImpl };
}
