export type MainToWorker =
  | { type: "init"; seed: number; foodAbundance: number }
  | { type: "frame"; buffer: ArrayBuffer; ticks: number }
  | { type: "restart"; seed: number }
  | { type: "setFoodAbundance"; value: number }
  | { type: "inspectAt"; x: number; y: number }
  | { type: "inspect"; id: number }
  | { type: "biomeMap" }
  | { type: "stats" };

export type WorkerToMain =
  | { type: "ready"; worldSize: number }
  | { type: "frame"; buffer: ArrayBuffer; filled: number }
  | { type: "inspectResult"; json: string | null }
  | { type: "biomeMap"; res: number; tiles: Uint8Array; colors: Float32Array }
  | { type: "stats"; json: string }
  | { type: "error"; message: string };
