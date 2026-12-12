import { BrowserWindow, screen } from "electron";
import path from "node:path";

import {
  sanitizeWindowState,
  type SavedWindowState,
  type WindowStateKey,
  type WindowStateStore,
} from "./windowState";

export function loadRendererUrl(win: BrowserWindow, hash?: string): void {
  const devUrl = process.env.VITE_DEV_SERVER_URL;
  if (devUrl) {
    const full = hash ? `${devUrl}#${hash}` : devUrl;
    void win.loadURL(full);
  } else {
    const filePath = path.join(__dirname, "..", "dist", "index.html");
    void win.loadFile(filePath, hash ? { hash } : undefined);
  }
}

function attachWindowStatePersistence(
  win: BrowserWindow,
  key: WindowStateKey,
  initialBounds: { width: number; height: number; x?: number; y?: number },
  stateStore?: WindowStateStore,
  trackModes = false,
): () => void {
  let lastNormalBounds = { ...initialBounds };

  const capture = (immediate = false) => {
    if (win.isDestroyed()) return;
    const isMaximized = win.isMaximized();
    const isFullScreen = win.isFullScreen();
    if (!isMaximized && !win.isMinimized() && !isFullScreen) {
      lastNormalBounds = win.getBounds();
    }
    const nextState: SavedWindowState = {
      ...lastNormalBounds,
      ...(trackModes ? { isMaximized, isFullScreen } : {}),
    };
    stateStore?.update(key, nextState, immediate);
  };

  win.on("resize", () => capture(false));
  win.on("move", () => capture(false));
  if (trackModes) {
    win.on("maximize", () => capture(false));
    win.on("unmaximize", () => capture(false));
    win.on("enter-full-screen", () => capture(false));
    win.on("leave-full-screen", () => capture(false));
  }
  win.on("hide", () => capture(true));
  win.on("close", () => capture(true));

  return () => capture(true);
}

export function createMainWindow(
  isQuitting: () => boolean,
  icon?: Electron.NativeImage,
  stateStore?: WindowStateStore,
): BrowserWindow {
  const isMac = process.platform === "darwin";
  const workAreas = screen.getAllDisplays().map((d) => d.workArea);
  const restored = sanitizeWindowState(
    stateStore?.get("main"),
    { width: 1120, height: 740, minWidth: 520, minHeight: 540 },
    workAreas,
  );

  const win = new BrowserWindow({
    width: restored.width,
    height: restored.height,
    ...(restored.x !== undefined ? { x: restored.x } : {}),
    ...(restored.y !== undefined ? { y: restored.y } : {}),
    minWidth: 520,
    minHeight: 540,
    show: false,
    title: "YATD",
    ...(icon ? { icon } : {}),
    backgroundColor: isMac ? "#00000000" : "#111318",
    titleBarStyle: isMac ? "hiddenInset" : "default",
    trafficLightPosition: isMac ? { x: 16, y: 16 } : undefined,
    vibrancy: isMac ? "under-window" : undefined,
    visualEffectState: isMac ? "active" : undefined,
    autoHideMenuBar: !isMac,
    webPreferences: {
      preload: path.join(__dirname, "preload.cjs"),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: false,
    },
  });

  attachWindowStatePersistence(win, "main", restored, stateStore, true);

  win.once("ready-to-show", () => {
    if (restored.isMaximized) {
      win.maximize();
    }
    if (restored.isFullScreen) {
      win.setFullScreen(true);
    }
    win.show();
  });

  win.on("close", (event) => {
    if (!isQuitting()) {
      event.preventDefault();
      win.hide();
    }
  });

  loadRendererUrl(win);
  return win;
}

export function createPanelWindow(
  isQuitting: () => boolean,
  stateStore?: WindowStateStore,
): BrowserWindow {
  const isMac = process.platform === "darwin";
  const workAreas = screen.getAllDisplays().map((d) => d.workArea);
  const display = screen.getPrimaryDisplay().workArea;
  const defaultWidth = 348;
  const defaultHeight = 490;
  const defaultX = Math.round(display.x + display.width - defaultWidth - 20);
  const defaultY = Math.round(display.y + 20);

  const restored = sanitizeWindowState(
    stateStore?.get("panel"),
    {
      width: defaultWidth,
      height: defaultHeight,
      minWidth: 300,
      minHeight: 260,
      x: defaultX,
      y: defaultY,
    },
    workAreas,
  );

  const panel = new BrowserWindow({
    width: restored.width,
    height: restored.height,
    minWidth: 300,
    minHeight: 260,
    ...(restored.x !== undefined ? { x: restored.x } : {}),
    ...(restored.y !== undefined ? { y: restored.y } : {}),
    show: false,
    frame: false,
    transparent: isMac,
    alwaysOnTop: true,
    skipTaskbar: true,
    resizable: true,
    hasShadow: true,
    backgroundColor: isMac ? "#00000000" : "#14171f",
    vibrancy: isMac ? "hud" : undefined,
    visualEffectState: isMac ? "active" : undefined,
    webPreferences: {
      preload: path.join(__dirname, "preload.cjs"),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: false,
    },
  });

  attachWindowStatePersistence(panel, "panel", restored, stateStore, false);

  if (isMac) {
    panel.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true });
  }

  panel.on("close", (event) => {
    if (!isQuitting()) {
      event.preventDefault();
      panel.hide();
    }
  });

  loadRendererUrl(panel, "panel");
  return panel;
}
