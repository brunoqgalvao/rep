export class Camera {
  x: number; // world coords of screen center
  y: number;
  zoom = 0.25; // pixels per world unit

  constructor(public worldSize: number, cx = worldSize / 2, cy = worldSize / 2) {
    this.x = cx;
    this.y = cy;
  }

  screenToWorld(px: number, py: number, w: number, h: number): [number, number] {
    const wx = this.x + (px - w / 2) / this.zoom;
    const wy = this.y + (py - h / 2) / this.zoom;
    return [((wx % this.worldSize) + this.worldSize) % this.worldSize,
            ((wy % this.worldSize) + this.worldSize) % this.worldSize];
  }

  pan(dpx: number, dpy: number) {
    this.x -= dpx / this.zoom;
    this.y -= dpy / this.zoom;
  }

  zoomAt(factor: number, px: number, py: number, w: number, h: number) {
    const [wx, wy] = this.screenToWorld(px, py, w, h);
    this.zoom = Math.min(8, Math.max(0.05, this.zoom * factor));
    // keep the point under the cursor fixed
    this.x = wx - (px - w / 2) / this.zoom;
    this.y = wy - (py - h / 2) / this.zoom;
  }
}
