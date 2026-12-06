import { Menu, Tray, nativeImage } from "electron";
import type { MenuItemConstructorOptions } from "electron";

import type { StoreSnapshot, TodoTask } from "../renderer/types";

// 18x18 monochrome SVG rendered inline as data URL so Tray works cleanly with zero external assets.
const TRAY_SVG = `
<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 18 18" fill="none">
  <rect x="2.2" y="3" width="13.6" height="3.1" rx="1.55" fill="#000000"/>
  <rect x="2.2" y="7.45" width="10.4" height="3.1" rx="1.55" fill="#000000" fill-opacity="0.78"/>
  <rect x="2.2" y="11.9" width="7.6" height="3.1" rx="1.55" fill="#000000" fill-opacity="0.56"/>
</svg>
`.trim();

function buildTrayIcon() {
  const dataUrl = `data:image/svg+xml;base64,${Buffer.from(TRAY_SVG, "utf8").toString("base64")}`;
  const img = nativeImage.createFromDataURL(dataUrl);
  if (process.platform === "darwin") {
    img.setTemplateImage(true);
  }
  return img;
}

export interface TrayHandlers {
  onOpenBoard: () => void;
  onTogglePanel: () => void;
  onSyncNow: () => void;
  onCompleteTask: (taskId: string) => void;
  onQuit: () => void;
}

export class YatdTray {
  private readonly tray: Tray;
  private readonly handlers: TrayHandlers;

  constructor(handlers: TrayHandlers) {
    this.handlers = handlers;
    this.tray = new Tray(buildTrayIcon());
    this.tray.setToolTip("YATD — Tasks synced via Notion");
    this.tray.on("click", () => {
      this.handlers.onTogglePanel();
    });
    this.update(null);
  }

  update(snapshot: StoreSnapshot | null): void {
    const shortcutLabel = process.platform === "darwin" ? "⌥⌘Y" : "Ctrl+Alt+Y";
    const openTasks: TodoTask[] = (snapshot?.open ?? [])
      .filter((t) => !t.done && t.horizon === "Daily")
      .slice(0, 3);

    const taskItems: MenuItemConstructorOptions[] = openTasks.map((t) => ({
      label: `○ ${t.title.length > 42 ? `${t.title.slice(0, 41)}…` : t.title}`,
      click: () => this.handlers.onCompleteTask(t.id),
    }));

    const template: MenuItemConstructorOptions[] = [
      ...taskItems,
      ...(taskItems.length > 0 ? [{ type: "separator" as const }] : []),
      {
        label: "Open Board",
        click: () => this.handlers.onOpenBoard(),
      },
      {
        label: `Toggle Floating Panel (${shortcutLabel})`,
        click: () => this.handlers.onTogglePanel(),
      },
      {
        label: "Sync Now",
        click: () => this.handlers.onSyncNow(),
      },
      { type: "separator" },
      {
        label: "Quit YATD",
        click: () => this.handlers.onQuit(),
      },
    ];

    this.tray.setContextMenu(Menu.buildFromTemplate(template));
  }

  destroy(): void {
    this.tray.destroy();
  }
}
