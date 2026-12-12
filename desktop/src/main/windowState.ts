import fs from "node:fs";
import path from "node:path";

export interface WindowBounds {
  x?: number;
  y?: number;
  width: number;
  height: number;
}

export interface SavedWindowState extends WindowBounds {
  isMaximized?: boolean;
  isFullScreen?: boolean;
}

export interface PersistedWindowStates {
  main?: SavedWindowState;
  panel?: SavedWindowState;
}

export interface DisplayRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface WindowBoundsDefaults {
  width: number;
  height: number;
  minWidth: number;
  minHeight: number;
  x?: number;
  y?: number;
}

export type WindowStateKey = "main" | "panel";

const MIN_VISIBLE_X = 120;
const MIN_VISIBLE_Y = 80;

function isFiniteNumber(v: unknown): v is number {
  return typeof v === "number" && Number.isFinite(v);
}

function findMatchingDisplay(
  bounds: { x: number; y: number; width: number; height: number },
  workAreas: DisplayRect[],
): DisplayRect | undefined {
  const requiredOverlapX = Math.min(MIN_VISIBLE_X, bounds.width);
  const requiredOverlapY = Math.min(MIN_VISIBLE_Y, bounds.height);

  return workAreas.find((area) => {
    const overlapX =
      Math.min(bounds.x + bounds.width, area.x + area.width) - Math.max(bounds.x, area.x);
    const overlapY =
      Math.min(bounds.y + bounds.height, area.y + area.height) - Math.max(bounds.y, area.y);
    const titleBarVisible =
      bounds.y >= area.y - 20 && bounds.y <= area.y + area.height - 40;
    return overlapX >= requiredOverlapX && overlapY >= requiredOverlapY && titleBarVisible;
  });
}

export function sanitizeWindowState(
  saved: Partial<SavedWindowState> | undefined | null,
  defaults: WindowBoundsDefaults,
  workAreas: DisplayRect[],
): SavedWindowState {
  if (!saved || !isFiniteNumber(saved.width) || !isFiniteNumber(saved.height) || saved.width <= 0 || saved.height <= 0) {
    return {
      width: defaults.width,
      height: defaults.height,
      ...(defaults.x !== undefined ? { x: defaults.x } : {}),
      ...(defaults.y !== undefined ? { y: defaults.y } : {}),
      isMaximized: false,
      isFullScreen: false,
    };
  }

  let width = Math.max(defaults.minWidth, Math.round(saved.width));
  let height = Math.max(defaults.minHeight, Math.round(saved.height));
  let x = isFiniteNumber(saved.x) ? Math.round(saved.x) : undefined;
  let y = isFiniteNumber(saved.y) ? Math.round(saved.y) : undefined;

  if (workAreas.length > 0) {
    if (x !== undefined && y !== undefined) {
      const matched = findMatchingDisplay({ x, y, width, height }, workAreas);
      if (matched) {
        width = Math.min(width, matched.width);
        height = Math.min(height, matched.height);
      } else {
        const primary = workAreas[0];
        width = Math.min(width, primary.width);
        height = Math.min(height, primary.height);
        x = defaults.x;
        y = defaults.y;
      }
    } else {
      const primary = workAreas[0];
      width = Math.min(width, primary.width);
      height = Math.min(height, primary.height);
      x = defaults.x;
      y = defaults.y;
    }
  }

  return {
    width,
    height,
    ...(x !== undefined ? { x } : {}),
    ...(y !== undefined ? { y } : {}),
    isMaximized: Boolean(saved.isMaximized),
    isFullScreen: Boolean(saved.isFullScreen),
  };
}

export function readWindowStates(filePath: string): PersistedWindowStates {
  try {
    const raw = fs.readFileSync(filePath, "utf8");
    const parsed = JSON.parse(raw) as unknown;
    if (!parsed || typeof parsed !== "object") return {};
    return parsed as PersistedWindowStates;
  } catch {
    return {};
  }
}

export function writeWindowStates(filePath: string, states: PersistedWindowStates): void {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, `${JSON.stringify(states, null, 2)}\n`, "utf8");
}

export class WindowStateStore {
  private readonly filePath: string;
  private states: PersistedWindowStates;
  private timer: NodeJS.Timeout | null = null;
  private dirty = false;

  constructor(filePath: string) {
    this.filePath = filePath;
    this.states = readWindowStates(filePath);
  }

  get(key: WindowStateKey): SavedWindowState | undefined {
    return this.states[key];
  }

  update(key: WindowStateKey, state: SavedWindowState, immediate = false): void {
    this.states = { ...this.states, [key]: state };
    this.dirty = true;
    if (immediate) {
      this.flush();
      return;
    }
    if (this.timer) {
      clearTimeout(this.timer);
    }
    this.timer = setTimeout(() => {
      this.timer = null;
      this.flush();
    }, 250);
  }

  flush(): void {
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    if (!this.dirty) return;
    this.dirty = false;
    try {
      writeWindowStates(this.filePath, this.states);
    } catch {
      // Ignore persistence write failures so window lifecycle never crashes
    }
  }
}
