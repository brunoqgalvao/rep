import { Camera } from "./camera";
import type { MainToWorker, WorkerToMain } from "./messages";
import { BUFFER_BYTES, readHeader } from "./protocol";
import { Renderer } from "./renderer";
import { initUI, showBanner } from "./ui";

const canvas = document.getElementById("world") as HTMLCanvasElement;
let renderer: Renderer;
try {
  renderer = new Renderer(canvas);
} catch {
  showBanner("WebGL2 is not supported by this browser — the simulator can't run.");
  throw new Error("webgl2");
}

const worker = new Worker(new URL("./sim.worker.ts", import.meta.url), { type: "module" });
const send = (m: MainToWorker, t: Transferable[] = []) => worker.postMessage(m, t);

let camera: Camera | null = null;
const spare: ArrayBuffer[] = [new ArrayBuffer(BUFFER_BYTES), new ArrayBuffer(BUFFER_BYTES)];
let latest: ArrayBuffer | null = null;
let running = true;
let speed = 1; // ticks per frame, set by UI (1..64)

// inspect logic lives in main.ts (it owns the canvas + camera): the canvas
// pointerup listener maps a click to world coords and asks the worker to
// inspect. The UI only drives 4 Hz refresh-by-id (onInspectRefresh).
function inspectAt(px: number, py: number) {
  if (!camera) return;
  // pointer coords are CSS px; camera math stays in CSS px (canvas.width is the
  // DPR-scaled backing store, so use clientWidth/Height for screen↔world).
  const [wx, wy] = camera.screenToWorld(px, py, canvas.clientWidth, canvas.clientHeight);
  send({ type: "inspectAt", x: wx, y: wy });
}

const ui = initUI({
  onPlayPause: (p) => (running = p),
  onSpeed: (s) => (speed = s),
  onRestart: (seed) => {
    // Reconstitute a clean two-buffer pool: a prior sim crash may have leaked a
    // transferred buffer (pool shrunk to 1), which would freeze the loop after
    // restart. Fresh buffers guarantee the invariant regardless of past state.
    spare.length = 0;
    spare.push(new ArrayBuffer(BUFFER_BYTES), new ArrayBuffer(BUFFER_BYTES));
    latest = null;
    send({ type: "restart", seed });
  },
  onFood: (v) => send({ type: "setFoodAbundance", value: v }),
  onInspectRefresh: (id) => send({ type: "inspect", id }),
});

worker.onmessage = (ev: MessageEvent<WorkerToMain>) => {
  const msg = ev.data;
  switch (msg.type) {
    case "ready":
      camera = camera ?? new Camera(msg.worldSize);
      renderer.setWorldSize(msg.worldSize);
      ui.clearBanner();
      break;
    case "frame": {
      if (msg.filled === 0) {
        // worker returned an unfilled buffer (no-sim / error path) — recycle it
        // to keep the pool at 2 and keep showing the last good frame.
        spare.push(msg.buffer);
        break;
      }
      if (latest) spare.push(latest);
      latest = msg.buffer;
      const h = readHeader(latest);
      ui.onFrame(h);
      if (h.extinct) ui.showExtinct();
      break;
    }
    case "biomeMap":
      // Static per-world map: pushed once by the worker after each `ready`.
      renderer.setBiomeMap(msg.res, msg.tiles, msg.colors);
      break;
    case "stats":
      ui.onStats(msg.json);
      break;
    case "inspectResult":
      ui.onInspectResult(msg.json);
      break;
    case "error":
      ui.showCrash(msg.message);
      break;
  }
};

// default seed 4: evolves a clear body-size split (big Plains grazers vs small
// Forest darters), so the out-of-the-box view actually speciates.
send({ type: "init", seed: 4, foodAbundance: 1.0 });

// Poll per-biome + species stats ~4 Hz, off the render hot path (like inspect).
setInterval(() => send({ type: "stats" }), 250);

// --- canvas ownership: pan/zoom/inspect + keep the drawing buffer at window size ---
const resize = () => renderer.resize(window.innerWidth, window.innerHeight);
new ResizeObserver(resize).observe(document.documentElement);
resize();

let dragging = false;
let dragDist = 0;
const DRAG_DEADZONE = 3; // px — below this a pointerup counts as a click (inspect),
// so trackpad jitter during a tap doesn't get swallowed as a drag.
canvas.addEventListener("pointerdown", (e) => {
  dragging = true;
  dragDist = 0;
  canvas.setPointerCapture(e.pointerId);
});
canvas.addEventListener("pointermove", (e) => {
  if (!dragging || !camera) return;
  dragDist += Math.abs(e.movementX) + Math.abs(e.movementY);
  camera.pan(e.movementX, e.movementY);
});
canvas.addEventListener("pointerup", (e) => {
  dragging = false;
  canvas.releasePointerCapture(e.pointerId);
  if (dragDist <= DRAG_DEADZONE) inspectAt(e.offsetX, e.offsetY); // click = inspect
});
canvas.addEventListener("pointercancel", (e) => {
  dragging = false;
  if (canvas.hasPointerCapture(e.pointerId)) canvas.releasePointerCapture(e.pointerId);
});
canvas.addEventListener(
  "wheel",
  (e) => {
    e.preventDefault();
    if (!camera) return;
    const factor = e.deltaY < 0 ? 1.1 : 1 / 1.1;
    camera.zoomAt(factor, e.offsetX, e.offsetY, canvas.clientWidth, canvas.clientHeight);
  },
  { passive: false },
);

function frame() {
  if (running && spare.length > 0 && camera) {
    const buffer = spare.pop()!;
    send({ type: "frame", buffer, ticks: speed }, [buffer]);
  }
  if (latest && camera) renderer.draw(latest, camera);
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
