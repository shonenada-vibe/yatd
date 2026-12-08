import { BrowserWindow, screen } from "electron";
import path from "node:path";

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

export function createMainWindow(isQuitting: () => boolean, icon?: Electron.NativeImage): BrowserWindow {
  const isMac = process.platform === "darwin";
  const win = new BrowserWindow({
    width: 1120,
    height: 740,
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

  win.once("ready-to-show", () => {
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

export function createPanelWindow(isQuitting: () => boolean): BrowserWindow {
  const isMac = process.platform === "darwin";
  const display = screen.getPrimaryDisplay().workArea;
  const width = 348;
  const height = 490;
  const x = Math.round(display.x + display.width - width - 20);
  const y = Math.round(display.y + 20);

  const panel = new BrowserWindow({
    width,
    height,
    minWidth: 300,
    minHeight: 260,
    x,
    y,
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
