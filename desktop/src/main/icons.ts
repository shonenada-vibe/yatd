import { nativeImage } from "electron";

import { resolveAssetPath } from "./assetPaths";

/** Loads the 1x/2x PNG template tray icon for the system menu bar / tray. */
export function loadTrayIcon(appRoot: string): Electron.NativeImage {
  const trayPath = resolveAssetPath(appRoot, "trayTemplate.png");
  if (!trayPath) {
    return nativeImage.createEmpty();
  }
  const img = nativeImage.createFromPath(trayPath);
  if (process.platform === "darwin" && !img.isEmpty()) {
    img.setTemplateImage(true);
  }
  return img;
}

/** Loads the YATD application icon PNG for the Dock and window frame. */
export function loadAppIcon(appRoot: string): Electron.NativeImage | undefined {
  const iconPath = resolveAssetPath(appRoot, "icon.png");
  if (!iconPath) {
    return undefined;
  }
  const img = nativeImage.createFromPath(iconPath);
  return img.isEmpty() ? undefined : img;
}
