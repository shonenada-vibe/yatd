import { Menu, Tray } from "electron";
import type { MenuItemConstructorOptions } from "electron";

import type { StoreSnapshot, TodoTask } from "../renderer/types";
import { loadTrayIcon } from "./icons";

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

  constructor(handlers: TrayHandlers, appRoot: string) {
    this.handlers = handlers;
    this.tray = new Tray(loadTrayIcon(appRoot));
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
