export function showBanner(text: string): void {
  const el = document.getElementById("banner")!;
  el.textContent = text;
  el.hidden = false;
}

export interface UIHandlers {
  onPlayPause: (playing: boolean) => void;
  onSpeed: (ticksPerFrame: number) => void;
  onRestart: (seed: number) => void;
  onFood: (abundance: number) => void;
  onInspectAt: (px: number, py: number) => void;
  onInspectRefresh: (id: number) => void;
}

export function initUI(_handlers: UIHandlers) {
  return {
    onFrame: (_h: { tick: number; creatureCount: number; foodCount: number; extinct: boolean }) => {},
    onInspectResult: (_json: string | null) => {},
    showExtinct: () => {},
    clearBanner: () => {
      document.getElementById("banner")!.hidden = true;
    },
  };
}
