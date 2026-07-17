import init, { Sim } from "./wasm/sim_wasm.js";
import type { MainToWorker, WorkerToMain } from "./messages";

let sim: Sim | null = null;
let wasmMemory: WebAssembly.Memory | null = null;
let abundance = 1.0; // tracked so restart preserves the slider setting

function post(msg: WorkerToMain, transfer: Transferable[] = []) {
  (self as unknown as Worker).postMessage(msg, transfer);
}

function fail(e: unknown) {
  post({ type: "error", message: e instanceof Error ? e.message : String(e) });
}

self.onmessage = async (ev: MessageEvent<MainToWorker>) => {
  const msg = ev.data;
  try {
    switch (msg.type) {
      case "init": {
        const wasm = await init();
        wasmMemory = wasm.memory;
        abundance = msg.foodAbundance;
        sim = new Sim(msg.seed >>> 0, abundance);
        post({ type: "ready", worldSize: sim.world_size() });
        break;
      }
      case "restart": {
        if (!sim) return;
        sim.free();
        sim = new Sim(msg.seed >>> 0, abundance);
        post({ type: "ready", worldSize: sim.world_size() });
        break;
      }
      case "frame": {
        if (!sim || !wasmMemory) return;
        sim.tick(msg.ticks);
        const len = sim.fill_render();
        // view over wasm memory AFTER fill_render (memory may have grown)
        const src = new Uint8Array(wasmMemory.buffer, sim.buf_ptr(), len);
        new Uint8Array(msg.buffer).set(src);
        post({ type: "frame", buffer: msg.buffer, filled: len }, [msg.buffer]);
        break;
      }
      case "setFoodAbundance":
        abundance = msg.value;
        sim?.set_food_abundance(msg.value);
        break;
      case "inspectAt":
        post({ type: "inspectResult", json: sim?.inspect_at(msg.x, msg.y) ?? null });
        break;
      case "inspect":
        post({ type: "inspectResult", json: sim?.inspect(msg.id) ?? null });
        break;
    }
  } catch (e) {
    fail(e);
  }
};
