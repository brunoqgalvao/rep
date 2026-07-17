import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  CREATURE_STRIDE,
  FOOD_STRIDE,
  HEADER_BYTES,
  creatureView,
  foodView,
  readHeader,
} from "../src/protocol";

const bin = readFileSync(new URL("./fixtures/render_state.bin", import.meta.url));
const expected = JSON.parse(
  readFileSync(new URL("./fixtures/render_state.json", import.meta.url), "utf8"),
);
const buf = bin.buffer.slice(bin.byteOffset, bin.byteOffset + bin.byteLength);

describe("render protocol", () => {
  it("reads the header", () => {
    const h = readHeader(buf);
    expect(h.tick).toBe(expected.tick);
    expect(h.creatureCount).toBe(expected.creatureCount);
    expect(h.foodCount).toBe(expected.foodCount);
    expect(h.extinct).toBe(expected.extinct);
  });

  it("buffer length matches counts", () => {
    const h = readHeader(buf);
    expect(buf.byteLength).toBe(
      HEADER_BYTES + h.creatureCount * CREATURE_STRIDE + h.foodCount * FOOD_STRIDE,
    );
  });

  it("decodes creature 0", () => {
    const h = readHeader(buf);
    const c = creatureView(buf, h.creatureCount);
    // positions are f32 at magnitudes up to 4096 — one ULP is ~2.4e-4, so
    // compare coordinates at 2 decimals; small-magnitude fields at 4
    expect(c[0]).toBeCloseTo(expected.creature0.x, 2);
    expect(c[1]).toBeCloseTo(expected.creature0.y, 2);
    expect(c[2]).toBeCloseTo(expected.creature0.heading, 4);
    expect(c[3]).toBeCloseTo(expected.creature0.radius, 4);
    expect(c[4]).toBeCloseTo(expected.creature0.hue, 4);
    expect(c[5]).toBeCloseTo(expected.creature0.energyFrac, 4);
  });

  it("decodes food 0", () => {
    const h = readHeader(buf);
    const f = foodView(buf, h.creatureCount, h.foodCount);
    expect(f[0]).toBeCloseTo(expected.food0.x, 2);
    expect(f[1]).toBeCloseTo(expected.food0.y, 2);
    expect(f[2]).toBeCloseTo(expected.food0.amountFrac, 4);
  });
});
