// Mirrors crates/sim-core/src/render.rs byte for byte. Change together or not at all.

export const HEADER_BYTES = 16;
export const CREATURE_STRIDE = 24; // 6 × f32: x, y, heading, radius, hue, energyFrac
export const FOOD_STRIDE = 12; // 3 × f32: x, y, amountFrac
export const CREATURE_FLOATS = 6;
export const FOOD_FLOATS = 3;

export const MAX_CREATURES = 65_536;
export const MAX_FOOD = 65_536;
export const BUFFER_BYTES =
  HEADER_BYTES + MAX_CREATURES * CREATURE_STRIDE + MAX_FOOD * FOOD_STRIDE;

export interface FrameHeader {
  tick: number;
  creatureCount: number;
  foodCount: number;
  extinct: boolean;
}

export function readHeader(buf: ArrayBuffer): FrameHeader {
  const v = new DataView(buf);
  return {
    tick: v.getUint32(0, true),
    creatureCount: v.getUint32(4, true),
    foodCount: v.getUint32(8, true),
    extinct: (v.getUint32(12, true) & 1) === 1,
  };
}

/** Float32Array view over the creature records (length = count × 6). */
export function creatureView(buf: ArrayBuffer, count: number): Float32Array {
  return new Float32Array(buf, HEADER_BYTES, count * CREATURE_FLOATS);
}

/** Float32Array view over the food records (length = foodCount × 3). */
export function foodView(buf: ArrayBuffer, creatureCount: number, foodCount: number): Float32Array {
  return new Float32Array(buf, HEADER_BYTES + creatureCount * CREATURE_STRIDE, foodCount * FOOD_FLOATS);
}
