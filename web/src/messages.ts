export type MainToWorker =
  | { type: "init"; seed: number; foodAbundance: number }
  | { type: "frame"; buffer: ArrayBuffer; ticks: number }
  | { type: "restart"; seed: number }
  | { type: "setFoodAbundance"; value: number }
  | { type: "inspectAt"; x: number; y: number }
  | { type: "inspect"; id: number };

export type WorkerToMain =
  | { type: "ready"; worldSize: number }
  | { type: "frame"; buffer: ArrayBuffer; filled: number }
  | { type: "inspectResult"; json: string | null }
  | { type: "error"; message: string };
