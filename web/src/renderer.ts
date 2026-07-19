import type { Camera } from "./camera";
import {
  CREATURE_STRIDE,
  FOOD_STRIDE,
  creatureView,
  foodView,
  readHeader,
} from "./protocol";

const CREATURE_VERT = `#version 300 es
layout(location=0) in vec2 a_vert;      // static triangle: (1.4,0) (-1,.9) (-1,-.9)
layout(location=1) in vec2 i_pos;
layout(location=2) in float i_heading;
layout(location=3) in float i_radius;
layout(location=4) in float i_hue;
layout(location=5) in float i_energy;
uniform vec2 u_cam;      // camera center, world units
uniform float u_zoom;    // px per world unit
uniform vec2 u_viewport; // px
uniform float u_world;   // world size
out float v_hue;
out float v_energy;
void main() {
  vec2 rel = mod(i_pos - u_cam + 0.5 * u_world, u_world) - 0.5 * u_world;
  float c = cos(i_heading), s = sin(i_heading);
  vec2 local = mat2(c, s, -s, c) * (a_vert * i_radius);
  vec2 px = (rel + local) * u_zoom;
  vec2 clip = px / (0.5 * u_viewport);
  gl_Position = vec4(clip.x, -clip.y, 0.0, 1.0);
  v_hue = i_hue;
  v_energy = i_energy;
}`;

const CREATURE_FRAG = `#version 300 es
precision mediump float;
in float v_hue;
in float v_energy;
out vec4 color;
vec3 hsv2rgb(vec3 c) {
  vec3 p = abs(fract(c.xxx + vec3(0.0, 2.0/3.0, 1.0/3.0)) * 6.0 - 3.0);
  return c.z * mix(vec3(1.0), clamp(p - 1.0, 0.0, 1.0), c.y);
}
void main() {
  float v = mix(0.35, 1.0, v_energy);
  color = vec4(hsv2rgb(vec3(v_hue, 0.8, v)), 1.0);
}`;

const FOOD_VERT = `#version 300 es
layout(location=0) in vec2 i_pos;
layout(location=1) in float i_amount;
uniform vec2 u_cam;
uniform float u_zoom;
uniform vec2 u_viewport;
uniform float u_world;
void main() {
  vec2 rel = mod(i_pos - u_cam + 0.5 * u_world, u_world) - 0.5 * u_world;
  vec2 clip = rel * u_zoom / (0.5 * u_viewport);
  gl_Position = vec4(clip.x, -clip.y, 0.0, 1.0);
  gl_PointSize = clamp(i_amount * 3.0 * u_zoom, 1.0, 8.0);
}`;

const FOOD_FRAG = `#version 300 es
precision mediump float;
out vec4 color;
void main() {
  color = vec4(0.35, 0.65, 0.3, 1.0);
}`;

// Biome background: a full-screen quad whose fragments recover their world
// position (inverting the creature transform), torus-wrap it, and sample the
// static biome tile map. Dark-blended so the tint reads but creatures still pop.
const BG_VERT = `#version 300 es
layout(location=0) in vec2 a_quad;   // full-screen clip-space quad, -1..1
uniform vec2 u_cam;
uniform float u_zoom;
uniform vec2 u_viewport;
out highp vec2 v_world;
void main() {
  // Invert draw()'s forward map (rel*zoom → px → clip, y flipped) to get the
  // world position under each fragment. highp so 6k-scale coords stay precise.
  vec2 px = vec2(a_quad.x * 0.5 * u_viewport.x, -a_quad.y * 0.5 * u_viewport.y);
  v_world = u_cam + px / u_zoom;
  gl_Position = vec4(a_quad, 0.0, 1.0);
}`;

const BG_FRAG = `#version 300 es
precision highp float;
in highp vec2 v_world;
uniform sampler2D u_biome;   // R8, tile kind index in the red channel
uniform float u_world;
uniform vec3 u_colors[3];
out vec4 color;
void main() {
  vec2 uv = fract(v_world / u_world);           // torus wrap → [0,1)
  int idx = int(texture(u_biome, uv).r * 255.0 + 0.5);
  vec3 biome = u_colors[idx];
  color = vec4(mix(vec3(0.04, 0.055, 0.071), biome, 0.22), 1.0);
}`;

// full-screen quad as a triangle strip (non-instanced)
const QUAD = new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]);

// static creature triangle, pointing +x (heading 0)
const TRIANGLE = new Float32Array([1.4, 0.0, -1.0, 0.9, -1.0, -0.9]);

function compile(gl: WebGL2RenderingContext, type: number, src: string): WebGLShader {
  const sh = gl.createShader(type)!;
  gl.shaderSource(sh, src);
  gl.compileShader(sh);
  if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
    const log = gl.getShaderInfoLog(sh);
    gl.deleteShader(sh);
    throw new Error(`shader compile failed: ${log}`);
  }
  return sh;
}

function link(gl: WebGL2RenderingContext, vsSrc: string, fsSrc: string): WebGLProgram {
  const prog = gl.createProgram()!;
  gl.attachShader(prog, compile(gl, gl.VERTEX_SHADER, vsSrc));
  gl.attachShader(prog, compile(gl, gl.FRAGMENT_SHADER, fsSrc));
  gl.linkProgram(prog);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    throw new Error(`program link failed: ${gl.getProgramInfoLog(prog)}`);
  }
  return prog;
}

interface Uniforms {
  cam: WebGLUniformLocation | null;
  zoom: WebGLUniformLocation | null;
  viewport: WebGLUniformLocation | null;
  world: WebGLUniformLocation | null;
}

function uniforms(gl: WebGL2RenderingContext, prog: WebGLProgram): Uniforms {
  return {
    cam: gl.getUniformLocation(prog, "u_cam"),
    zoom: gl.getUniformLocation(prog, "u_zoom"),
    viewport: gl.getUniformLocation(prog, "u_viewport"),
    world: gl.getUniformLocation(prog, "u_world"),
  };
}

export class Renderer {
  private canvas: HTMLCanvasElement;
  private gl: WebGL2RenderingContext;
  private creatureProg: WebGLProgram;
  private foodProg: WebGLProgram;
  private bgProg: WebGLProgram;
  private creatureVAO: WebGLVertexArrayObject;
  private foodVAO: WebGLVertexArrayObject;
  private bgVAO: WebGLVertexArrayObject;
  private instanceVBO: WebGLBuffer;
  private foodVBO: WebGLBuffer;
  private cU: Uniforms;
  private fU: Uniforms;
  private bgU: Uniforms;
  private bgBiomeLoc: WebGLUniformLocation | null;
  private bgColorsLoc: WebGLUniformLocation | null;
  private biomeTex: WebGLTexture | null = null;
  private biomeColors = new Float32Array(9); // 3 × rgb, uploaded with the map
  private hasBiome = false;
  private worldSize = 1;
  private width = 1;
  private height = 1;

  constructor(canvas: HTMLCanvasElement) {
    const gl = canvas.getContext("webgl2", { antialias: true, alpha: false });
    if (!gl) throw new Error("webgl2-unsupported");
    this.canvas = canvas;
    this.gl = gl;

    this.creatureProg = link(gl, CREATURE_VERT, CREATURE_FRAG);
    this.foodProg = link(gl, FOOD_VERT, FOOD_FRAG);
    this.bgProg = link(gl, BG_VERT, BG_FRAG);
    this.cU = uniforms(gl, this.creatureProg);
    this.fU = uniforms(gl, this.foodProg);
    this.bgU = uniforms(gl, this.bgProg);
    this.bgBiomeLoc = gl.getUniformLocation(this.bgProg, "u_biome");
    this.bgColorsLoc = gl.getUniformLocation(this.bgProg, "u_colors");

    // static triangle shared across all creature instances (location 0)
    const triVBO = gl.createBuffer()!;
    gl.bindBuffer(gl.ARRAY_BUFFER, triVBO);
    gl.bufferData(gl.ARRAY_BUFFER, TRIANGLE, gl.STATIC_DRAW);

    // creature VAO: static triangle at loc 0 + interleaved instance attrs 1..5
    this.instanceVBO = gl.createBuffer()!;
    this.creatureVAO = gl.createVertexArray()!;
    gl.bindVertexArray(this.creatureVAO);
    gl.bindBuffer(gl.ARRAY_BUFFER, triVBO);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.instanceVBO);
    // stride 24 = 6 f32: x, y, heading, radius, hue, energyFrac (no repacking)
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 2, gl.FLOAT, false, CREATURE_STRIDE, 0);
    gl.vertexAttribDivisor(1, 1);
    gl.enableVertexAttribArray(2);
    gl.vertexAttribPointer(2, 1, gl.FLOAT, false, CREATURE_STRIDE, 8);
    gl.vertexAttribDivisor(2, 1);
    gl.enableVertexAttribArray(3);
    gl.vertexAttribPointer(3, 1, gl.FLOAT, false, CREATURE_STRIDE, 12);
    gl.vertexAttribDivisor(3, 1);
    gl.enableVertexAttribArray(4);
    gl.vertexAttribPointer(4, 1, gl.FLOAT, false, CREATURE_STRIDE, 16);
    gl.vertexAttribDivisor(4, 1);
    gl.enableVertexAttribArray(5);
    gl.vertexAttribPointer(5, 1, gl.FLOAT, false, CREATURE_STRIDE, 20);
    gl.vertexAttribDivisor(5, 1);

    // food VAO: interleaved points, non-instanced (divisor 0)
    this.foodVBO = gl.createBuffer()!;
    this.foodVAO = gl.createVertexArray()!;
    gl.bindVertexArray(this.foodVAO);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.foodVBO);
    // stride 12 = 3 f32: x, y, amountFrac
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, FOOD_STRIDE, 0);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 1, gl.FLOAT, false, FOOD_STRIDE, 8);

    // background VAO: static full-screen quad, non-instanced (divisor 0)
    const quadVBO = gl.createBuffer()!;
    this.bgVAO = gl.createVertexArray()!;
    gl.bindVertexArray(this.bgVAO);
    gl.bindBuffer(gl.ARRAY_BUFFER, quadVBO);
    gl.bufferData(gl.ARRAY_BUFFER, QUAD, gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);

    gl.bindVertexArray(null);
    gl.bindBuffer(gl.ARRAY_BUFFER, null);
    gl.clearColor(0.039, 0.055, 0.071, 1.0); // #0a0e12
  }

  setWorldSize(size: number): void {
    this.worldSize = size;
  }

  /** Upload the static biome tile map (res×res kind indices) + its 3 display
   *  colors. Called once per world (init/restart); drawn as the background tint. */
  setBiomeMap(res: number, tiles: Uint8Array, colors: Float32Array): void {
    const gl = this.gl;
    this.biomeColors = colors.slice(0, 9);
    if (!this.biomeTex) this.biomeTex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, this.biomeTex);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1); // tightly packed single-channel rows
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, res, res, 0, gl.RED, gl.UNSIGNED_BYTE, tiles);
    // NEAREST + no mips: crisp Voronoi tiles, no filtering across kinds.
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.bindTexture(gl.TEXTURE_2D, null);
    this.hasBiome = true;
  }

  resize(cssW: number, cssH: number): void {
    // Keep shader/camera math in CSS px (u_viewport, zoom = CSS px/world), but
    // give the drawing buffer a DPR-scaled backing store so retina stays crisp.
    // clip = px_css / (0.5 * cssViewport) maps correctly onto the larger
    // gl.viewport, so these two changes must land together.
    const dpr = window.devicePixelRatio || 1;
    this.width = cssW;
    this.height = cssH;
    this.canvas.width = Math.round(cssW * dpr);
    this.canvas.height = Math.round(cssH * dpr);
    this.gl.viewport(0, 0, this.canvas.width, this.canvas.height);
  }

  /** Upload + draw one frame straight from the protocol buffer views. */
  draw(buf: ArrayBuffer, camera: Camera): void {
    const gl = this.gl;
    const h = readHeader(buf);
    gl.clear(gl.COLOR_BUFFER_BIT);

    // Biome background first (opaque), so food + creatures draw on top. Before a
    // map has arrived, the clear color alone stands in — no tint, no error.
    if (this.hasBiome) {
      gl.useProgram(this.bgProg);
      gl.bindVertexArray(this.bgVAO);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, this.biomeTex);
      gl.uniform1i(this.bgBiomeLoc, 0);
      gl.uniform3fv(this.bgColorsLoc, this.biomeColors);
      gl.uniform2f(this.bgU.cam, camera.x, camera.y);
      gl.uniform1f(this.bgU.zoom, camera.zoom);
      gl.uniform2f(this.bgU.viewport, this.width, this.height);
      gl.uniform1f(this.bgU.world, this.worldSize);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    }

    if (h.creatureCount > 0) {
      const view = creatureView(buf, h.creatureCount);
      gl.useProgram(this.creatureProg);
      gl.bindVertexArray(this.creatureVAO);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.instanceVBO);
      gl.bufferData(gl.ARRAY_BUFFER, view, gl.DYNAMIC_DRAW);
      gl.uniform2f(this.cU.cam, camera.x, camera.y);
      gl.uniform1f(this.cU.zoom, camera.zoom);
      gl.uniform2f(this.cU.viewport, this.width, this.height);
      gl.uniform1f(this.cU.world, this.worldSize);
      gl.drawArraysInstanced(gl.TRIANGLES, 0, 3, h.creatureCount);
    }

    if (h.foodCount > 0) {
      const view = foodView(buf, h.creatureCount, h.foodCount);
      gl.useProgram(this.foodProg);
      gl.bindVertexArray(this.foodVAO);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.foodVBO);
      gl.bufferData(gl.ARRAY_BUFFER, view, gl.DYNAMIC_DRAW);
      gl.uniform2f(this.fU.cam, camera.x, camera.y);
      gl.uniform1f(this.fU.zoom, camera.zoom);
      gl.uniform2f(this.fU.viewport, this.width, this.height);
      gl.uniform1f(this.fU.world, this.worldSize);
      gl.drawArrays(gl.POINTS, 0, h.foodCount);
    }

    gl.bindVertexArray(null);
  }
}
