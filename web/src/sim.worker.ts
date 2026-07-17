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
        if (!wasmMemory) return; // wasm not initialized yet — nothing to build with
        // construct-then-swap: if the constructor throws (invalid config, or a
        // poisoned instance after a panic) the previous sim stays referenced and
        // valid instead of being freed then dangling. Works with sim === null too
        // (e.g. recovering after a crash), so restart is never a silent no-op.
        const next = new Sim(msg.seed >>> 0, abundance);
        if (sim) sim.free();
        sim = next;
        post({ type: "ready", worldSize: sim.world_size() });
        break;
      }
      case "frame": {
        if (!sim || !wasmMemory) {
          // no sim yet — hand the buffer straight back (filled:0) so main's pool
          // stays at 2 and never shrinks into a deadlock.
          post({ type: "frame", buffer: msg.buffer, filled: 0 }, [msg.buffer]);
          return;
        }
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
    // A frame that threw (e.g. sim panic in tick) still owns its transferred
    // buffer — return it (filled:0) so the pool survives, then report the error.
    // Guard the return in its own try: if we already posted the buffer it's
    // detached and re-transfer would throw.
    if (msg.type === "frame") {
      try {
        post({ type: "frame", buffer: msg.buffer, filled: 0 }, [msg.buffer]);
      } catch {
        /* buffer already handed back or detached — nothing to recover */
      }
    }
    fail(e);
  }
};
