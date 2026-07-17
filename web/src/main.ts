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

// inspect logic lives in main.ts (it owns the canvas + camera); UI is handed a
// reference so it can retrigger, and the canvas click listener calls it too.
function inspectAt(px: number, py: number) {
  if (!camera) return;
  const [wx, wy] = camera.screenToWorld(px, py, canvas.width, canvas.height);
  send({ type: "inspectAt", x: wx, y: wy });
}

const ui = initUI({
  onPlayPause: (p) => (running = p),
  onSpeed: (s) => (speed = s),
  onRestart: (seed) => {
    // return the latest buffer to the pool before dropping the reference —
    // otherwise the pool shrinks to 1 and the frame loop deadlocks
    if (latest) spare.push(latest);
    latest = null;
    send({ type: "restart", seed });
  },
  onFood: (v) => send({ type: "setFoodAbundance", value: v }),
  onInspectAt: inspectAt,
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
      if (latest) spare.push(latest);
      latest = msg.buffer;
      const h = readHeader(latest);
      ui.onFrame(h);
      if (h.extinct) ui.showExtinct();
      break;
    }
    case "inspectResult":
      ui.onInspectResult(msg.json);
      break;
    case "error":
      showBanner(`Simulation crashed: ${msg.message} — restart?`);
      break;
  }
};

send({ type: "init", seed: 42, foodAbundance: 1.0 });

// --- canvas ownership: pan/zoom/inspect + keep the drawing buffer at window size ---
const resize = () => renderer.resize(window.innerWidth, window.innerHeight);
new ResizeObserver(resize).observe(document.documentElement);
resize();

let dragging = false;
let moved = false;
canvas.addEventListener("pointerdown", (e) => {
  dragging = true;
  moved = false;
  canvas.setPointerCapture(e.pointerId);
});
canvas.addEventListener("pointermove", (e) => {
  if (!dragging || !camera) return;
  if (e.movementX !== 0 || e.movementY !== 0) moved = true;
  camera.pan(e.movementX, e.movementY);
});
canvas.addEventListener("pointerup", (e) => {
  dragging = false;
  canvas.releasePointerCapture(e.pointerId);
  if (!moved) inspectAt(e.offsetX, e.offsetY); // click without drag = inspect
});
canvas.addEventListener(
  "wheel",
  (e) => {
    e.preventDefault();
    if (!camera) return;
    const factor = e.deltaY < 0 ? 1.1 : 1 / 1.1;
    camera.zoomAt(factor, e.offsetX, e.offsetY, canvas.width, canvas.height);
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
