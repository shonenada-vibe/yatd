import { app, BrowserWindow, globalShortcut, ipcMain, Menu, shell } from "electron";
import path from "node:path";

import type {
  AgentSession,
  AgentSyncScope,
  AuthMode,
  DaemonConnectionState,
  ProjectKind,
  QuickAddPayload,
  StoreSnapshot,
  SubtaskOptions,
  TaskChange,
  TodoTask,
} from "../renderer/types";
import { YatdDaemonClient } from "./daemon";
import { loadAppIcon } from "./icons";
import { YatdTray } from "./tray";
import { createMainWindow, createPanelWindow } from "./windows";
import { WindowStateStore } from "./windowState";

const appRoot = path.resolve(__dirname, "..");

let isQuitting = false;
let mainWindow: BrowserWindow | null = null;
let panelWindow: BrowserWindow | null = null;
let tray: YatdTray | null = null;
let appIcon: Electron.NativeImage | undefined;
let windowStateStore: WindowStateStore | null = null;
let latestSnapshot: StoreSnapshot | null = null;
let latestConnection: DaemonConnectionState = { connected: false, error: null };

const daemon = new YatdDaemonClient(appRoot);

function broadcastSnapshot(snapshot: StoreSnapshot): void {
  latestSnapshot = snapshot;
  tray?.update(snapshot);
  for (const win of BrowserWindow.getAllWindows()) {
    if (!win.isDestroyed()) {
      win.webContents.send("yatd:snapshot", snapshot);
    }
  }
}

function broadcastConnection(state: DaemonConnectionState): void {
  latestConnection = state;
  for (const win of BrowserWindow.getAllWindows()) {
    if (!win.isDestroyed()) {
      win.webContents.send("yatd:connection", state);
    }
  }
}

function ensureMainWindow(): BrowserWindow {
  if (!mainWindow || mainWindow.isDestroyed()) {
    mainWindow = createMainWindow(() => isQuitting, appIcon, windowStateStore ?? undefined);
  }
  return mainWindow;
}

function ensurePanelWindow(): BrowserWindow {
  if (!panelWindow || panelWindow.isDestroyed()) {
    panelWindow = createPanelWindow(() => isQuitting, windowStateStore ?? undefined);
  }
  return panelWindow;
}

function showMainWindow(): void {
  const win = ensureMainWindow();
  if (win.isMinimized()) {
    win.restore();
  }
  win.show();
  win.focus();
}

function togglePanelWindow(): void {
  const panel = ensurePanelWindow();
  if (panel.isVisible()) {
    panel.hide();
  } else {
    panel.show();
    panel.focus();
  }
}

function registerIpcHandlers(): void {
  ipcMain.handle("yatd:snapshot", async () => {
    try {
      await daemon.ensureRunning();
      const resp = await daemon.request({ method: "snapshot" });
      if (resp.snapshot) {
        broadcastSnapshot(resp.snapshot);
        return resp.snapshot;
      }
    } catch (err) {
      if (latestSnapshot) return latestSnapshot;
      throw err;
    }
    if (!latestSnapshot) {
      throw new Error("No snapshot available");
    }
    return latestSnapshot;
  });

  ipcMain.handle("yatd:sync", async (_event, forceFull?: boolean) => {
    await daemon.ensureRunning();
    const resp = await daemon.request({ method: "sync", force_full: Boolean(forceFull) });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    return resp.snapshot ?? latestSnapshot;
  });

  ipcMain.handle("yatd:quickAdd", async (_event, payload: QuickAddPayload) => {
    await daemon.ensureRunning();
    const resp = await daemon.request({
      method: "quick_add",
      text: payload.text,
      default_project_id: payload.defaultProjectId ?? null,
    });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    return { snapshot: resp.snapshot ?? latestSnapshot, task: resp.task ?? undefined };
  });

  ipcMain.handle("yatd:updateTask", async (_event, taskId: string, changes: TaskChange[]) => {
    await daemon.ensureRunning();
    const resp = await daemon.request({
      method: "update_task",
      task_id: taskId,
      changes,
    });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    return resp.snapshot ?? latestSnapshot;
  });

  ipcMain.handle("yatd:completeTask", async (_event, taskId: string) => {
    await daemon.ensureRunning();
    const resp = await daemon.request({ method: "complete_task", task_id: taskId });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    return resp.snapshot ?? latestSnapshot;
  });

  ipcMain.handle("yatd:reopenTask", async (_event, taskId: string) => {
    await daemon.ensureRunning();
    const resp = await daemon.request({ method: "reopen_task", task_id: taskId });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    return resp.snapshot ?? latestSnapshot;
  });

  ipcMain.handle("yatd:startTask", async (_event, taskId: string) => {
    await daemon.ensureRunning();
    const resp = await daemon.request({ method: "start_task", task_id: taskId });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    return resp.snapshot ?? latestSnapshot;
  });

  ipcMain.handle(
    "yatd:sliceTask",
    async (_event, parentId: string, title: string, options?: SubtaskOptions) => {
      await daemon.ensureRunning();
      const resp = await daemon.request({
        method: "slice_task",
        parent_id: parentId,
        title,
        status: options?.status ?? null,
        notes: options?.notes ?? null,
      });
      if (resp.snapshot) broadcastSnapshot(resp.snapshot);
      return resp.snapshot ?? latestSnapshot;
    },
  );

  ipcMain.handle(
    "yatd:attachAgent",
    async (_event, taskId: string, session: AgentSession) => {
      await daemon.ensureRunning();
      const resp = await daemon.request({
        method: "attach_agent",
        task_id: taskId,
        session,
      });
      if (resp.snapshot) broadcastSnapshot(resp.snapshot);
      return resp.snapshot ?? latestSnapshot;
    },
  );

  ipcMain.handle(
    "yatd:detachAgent",
    async (_event, taskId: string, filter: { sessionId?: string; agent?: string }) => {
      await daemon.ensureRunning();
      const resp = await daemon.request({
        method: "detach_agent",
        task_id: taskId,
        session_id: filter.sessionId ?? null,
        agent: filter.agent ?? null,
      });
      if (resp.snapshot) broadcastSnapshot(resp.snapshot);
      return resp.snapshot ?? latestSnapshot;
    },
  );

  ipcMain.handle("yatd:carryOver", async (_event, taskId: string) => {
    await daemon.ensureRunning();
    const resp = await daemon.request({ method: "carry_over", task_id: taskId });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    return resp.snapshot ?? latestSnapshot;
  });

  ipcMain.handle("yatd:trashTask", async (_event, taskId: string) => {
    await daemon.ensureRunning();
    const resp = await daemon.request({ method: "trash_task", task_id: taskId });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    return resp.snapshot ?? latestSnapshot;
  });

  ipcMain.handle("yatd:restoreTask", async (_event, task: TodoTask) => {
    await daemon.ensureRunning();
    const resp = await daemon.request({ method: "restore_task", task });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    return resp.snapshot ?? latestSnapshot;
  });

  ipcMain.handle(
    "yatd:moveTask",
    async (_event, taskId: string, targetProjectId: string) => {
      await daemon.ensureRunning();
      const resp = await daemon.request({
        method: "move_task",
        task_id: taskId,
        target_project_id: targetProjectId,
      });
      if (resp.snapshot) broadcastSnapshot(resp.snapshot);
      return { snapshot: resp.snapshot ?? latestSnapshot, task: resp.task ?? undefined };
    },
  );

  ipcMain.handle("yatd:authStatus", async () => {
    await daemon.ensureRunning();
    const resp = await daemon.request({ method: "auth_status" });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    const mode = (resp.message as AuthMode | undefined) ?? "none";
    return { mode, snapshot: resp.snapshot ?? latestSnapshot };
  });

  ipcMain.handle("yatd:setToken", async (_event, token: string) => {
    await daemon.ensureRunning();
    const resp = await daemon.request({ method: "set_token", token });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    return resp.snapshot ?? latestSnapshot;
  });

  ipcMain.handle("yatd:initLists", async () => {
    await daemon.ensureRunning();
    const resp = await daemon.request({ method: "init_lists" });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    return resp.snapshot ?? latestSnapshot;
  });

  ipcMain.handle("yatd:createProject", async (_event, name: string, kind?: ProjectKind) => {
    await daemon.ensureRunning();
    const resp = await daemon.request({
      method: "create_project",
      name,
      kind: kind ?? null,
    });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    return resp.snapshot ?? latestSnapshot;
  });

  ipcMain.handle("yatd:getConfig", async () => {
    await daemon.ensureRunning();
    const resp = await daemon.request({ method: "get_config" });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    const parsed = resp.message
      ? (JSON.parse(resp.message) as {
          pollSeconds?: number;
          dayStartHour?: number;
          authMode?: AuthMode;
          machineName?: string | null;
          resolvedMachine?: string | null;
          agentSyncScope?: AgentSyncScope;
        })
      : {};
    return {
      pollSeconds: parsed.pollSeconds ?? 20,
      dayStartHour: parsed.dayStartHour ?? 4,
      authMode: parsed.authMode ?? "none",
      machineName: parsed.machineName ?? null,
      resolvedMachine: parsed.resolvedMachine ?? null,
      agentSyncScope: parsed.agentSyncScope ?? "all",
    };
  });

  ipcMain.handle("yatd:setPollSeconds", async (_event, pollSeconds: number) => {
    await daemon.ensureRunning();
    const resp = await daemon.request({
      method: "set_config",
      poll_seconds: pollSeconds,
    });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    const parsed = resp.message
      ? (JSON.parse(resp.message) as {
          pollSeconds?: number;
          dayStartHour?: number;
          authMode?: AuthMode;
          machineName?: string | null;
          resolvedMachine?: string | null;
          agentSyncScope?: AgentSyncScope;
        })
      : {};
    return {
      pollSeconds: parsed.pollSeconds ?? pollSeconds,
      dayStartHour: parsed.dayStartHour ?? 4,
      authMode: parsed.authMode ?? "none",
      machineName: parsed.machineName ?? null,
      resolvedMachine: parsed.resolvedMachine ?? null,
      agentSyncScope: parsed.agentSyncScope ?? "all",
    };
  });

  ipcMain.handle("yatd:setAgentSyncScope", async (_event, scope: AgentSyncScope) => {
    await daemon.ensureRunning();
    const resp = await daemon.request({
      method: "set_config",
      agent_sync_scope: scope,
    });
    if (resp.snapshot) broadcastSnapshot(resp.snapshot);
    const parsed = resp.message
      ? (JSON.parse(resp.message) as {
          pollSeconds?: number;
          dayStartHour?: number;
          authMode?: AuthMode;
          machineName?: string | null;
          resolvedMachine?: string | null;
          agentSyncScope?: AgentSyncScope;
        })
      : {};
    return {
      pollSeconds: parsed.pollSeconds ?? 20,
      dayStartHour: parsed.dayStartHour ?? 4,
      authMode: parsed.authMode ?? "none",
      machineName: parsed.machineName ?? null,
      resolvedMachine: parsed.resolvedMachine ?? null,
      agentSyncScope: parsed.agentSyncScope ?? scope,
    };
  });

  ipcMain.handle("yatd:openExternal", async (_event, url: string) => {
    if (url.startsWith("https://") || url.startsWith("http://")) {
      await shell.openExternal(url);
    }
  });

  ipcMain.handle("yatd:togglePanel", () => {
    togglePanelWindow();
  });

  ipcMain.handle("yatd:openBoard", () => {
    showMainWindow();
  });

  ipcMain.handle("yatd:setPanelAlwaysOnTop", (_event, on: boolean) => {
    panelWindow?.setAlwaysOnTop(on);
  });

  ipcMain.handle("yatd:getPlatform", () => process.platform);
  ipcMain.handle("yatd:nativeUndo", (event) => {
    event.sender.undo();
  });
  ipcMain.handle("yatd:connectionState", () => latestConnection);
}

function setupApplicationMenu(): void {
  const isMac = process.platform === "darwin";
  const template: Electron.MenuItemConstructorOptions[] = [
    ...(isMac
      ? [
          {
            label: app.name,
            submenu: [
              { role: "about" as const },
              { type: "separator" as const },
              { role: "services" as const },
              { type: "separator" as const },
              { role: "hide" as const },
              { role: "hideOthers" as const },
              { role: "unhide" as const },
              { type: "separator" as const },
              { role: "quit" as const },
            ],
          },
        ]
      : []),
    {
      label: "Edit",
      submenu: [
        {
          label: "Undo",
          accelerator: "CmdOrCtrl+Z",
          click: () => {
            const focused = BrowserWindow.getFocusedWindow();
            if (focused && !focused.isDestroyed()) {
              focused.webContents.send("yatd:undo");
            }
          },
        },
        { role: "redo" },
        { type: "separator" },
        { role: "cut" },
        { role: "copy" },
        { role: "paste" },
        { role: "selectAll" },
      ],
    },
    {
      label: "Window",
      submenu: [{ role: "minimize" }, { role: "close" }],
    },
  ];
  Menu.setApplicationMenu(Menu.buildFromTemplate(template));
}

app.setName("YATD");

const singleInstance = app.requestSingleInstanceLock();
if (!singleInstance) {
  app.quit();
} else {
  app.on("second-instance", () => {
    showMainWindow();
  });

  void app.whenReady().then(() => {
    registerIpcHandlers();
    setupApplicationMenu();
    appIcon = loadAppIcon(appRoot);
    if (process.platform === "darwin") {
      if (appIcon && !appIcon.isEmpty()) {
        app.dock?.setIcon(appIcon);
      }
      void app.dock?.show();
    }

    windowStateStore = new WindowStateStore(path.join(app.getPath("userData"), "window-state.json"));
    mainWindow = createMainWindow(() => isQuitting, appIcon, windowStateStore);
    panelWindow = createPanelWindow(() => isQuitting, windowStateStore);

    tray = new YatdTray({
      onOpenBoard: () => showMainWindow(),
      onTogglePanel: () => togglePanelWindow(),
      onSyncNow: () => {
        void daemon.request({ method: "sync", force_full: false }).then((r) => {
          if (r.snapshot) broadcastSnapshot(r.snapshot);
        });
      },
      onCompleteTask: (taskId) => {
        void daemon.request({ method: "complete_task", task_id: taskId }).then((r) => {
          if (r.snapshot) broadcastSnapshot(r.snapshot);
        });
      },
      onQuit: () => {
        isQuitting = true;
        app.quit();
      },
    }, appRoot);

    globalShortcut.register("CommandOrControl+Alt+Y", () => {
      togglePanelWindow();
    });
    globalShortcut.register("CommandOrControl+Alt+B", () => {
      showMainWindow();
    });

    daemon.startSubscription(broadcastSnapshot, broadcastConnection);

    app.on("activate", () => {
      showMainWindow();
    });
  });

  app.on("before-quit", () => {
    isQuitting = true;
    if (mainWindow && !mainWindow.isDestroyed()) {
      const bounds = mainWindow.getBounds();
      const prev = windowStateStore?.get("main");
      const isMaximized = mainWindow.isMaximized();
      const isFullScreen = mainWindow.isFullScreen();
      const useNormal = !isMaximized && !mainWindow.isMinimized() && !isFullScreen;
      windowStateStore?.update(
        "main",
        {
          ...(useNormal ? bounds : prev ?? bounds),
          isMaximized,
          isFullScreen,
        },
        true,
      );
    }
    if (panelWindow && !panelWindow.isDestroyed()) {
      windowStateStore?.update("panel", panelWindow.getBounds(), true);
    }
    windowStateStore?.flush();
    globalShortcut.unregisterAll();
    daemon.stop();
    tray?.destroy();
  });
}
