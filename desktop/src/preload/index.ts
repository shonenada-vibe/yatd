import { contextBridge, ipcRenderer } from "electron";

import type {
  AgentSession,
  AgentSyncScope,
  DaemonConnectionState,
  ProjectKind,
  QuickAddPayload,
  StoreSnapshot,
  SubtaskOptions,
  TaskChange,
  TodoTask,
  YatdBridge,
} from "../renderer/types";

const api: YatdBridge = {
  snapshot: () => ipcRenderer.invoke("yatd:snapshot"),
  sync: (forceFull?: boolean) => ipcRenderer.invoke("yatd:sync", forceFull),
  quickAdd: (payload: QuickAddPayload) => ipcRenderer.invoke("yatd:quickAdd", payload),
  updateTask: (taskId: string, changes: TaskChange[]) =>
    ipcRenderer.invoke("yatd:updateTask", taskId, changes),
  completeTask: (taskId: string) => ipcRenderer.invoke("yatd:completeTask", taskId),
  reopenTask: (taskId: string) => ipcRenderer.invoke("yatd:reopenTask", taskId),
  startTask: (taskId: string) => ipcRenderer.invoke("yatd:startTask", taskId),
  sliceTask: (parentId: string, title: string, options?: SubtaskOptions) =>
    ipcRenderer.invoke("yatd:sliceTask", parentId, title, options),
  attachAgent: (taskId: string, session: AgentSession) =>
    ipcRenderer.invoke("yatd:attachAgent", taskId, session),
  detachAgent: (taskId: string, filter: { sessionId?: string; agent?: string }) =>
    ipcRenderer.invoke("yatd:detachAgent", taskId, filter),
  carryOver: (taskId: string) => ipcRenderer.invoke("yatd:carryOver", taskId),
  trashTask: (taskId: string) => ipcRenderer.invoke("yatd:trashTask", taskId),
  restoreTask: (task: TodoTask) => ipcRenderer.invoke("yatd:restoreTask", task),
  moveTask: (taskId: string, targetProjectId: string) =>
    ipcRenderer.invoke("yatd:moveTask", taskId, targetProjectId),
  authStatus: () => ipcRenderer.invoke("yatd:authStatus"),
  setToken: (token: string) => ipcRenderer.invoke("yatd:setToken", token),
  initLists: () => ipcRenderer.invoke("yatd:initLists"),
  createProject: (name: string, kind?: ProjectKind) =>
    ipcRenderer.invoke("yatd:createProject", name, kind),
  getConfig: () => ipcRenderer.invoke("yatd:getConfig"),
  setPollSeconds: (pollSeconds: number) => ipcRenderer.invoke("yatd:setPollSeconds", pollSeconds),
  setAgentSyncScope: (scope: AgentSyncScope) =>
    ipcRenderer.invoke("yatd:setAgentSyncScope", scope),
  openExternal: (url: string) => ipcRenderer.invoke("yatd:openExternal", url),
  togglePanel: () => ipcRenderer.invoke("yatd:togglePanel"),
  openBoard: () => ipcRenderer.invoke("yatd:openBoard"),
  setPanelAlwaysOnTop: (on: boolean) => ipcRenderer.invoke("yatd:setPanelAlwaysOnTop", on),
  getPlatform: () => ipcRenderer.invoke("yatd:getPlatform"),
  nativeUndo: () => ipcRenderer.invoke("yatd:nativeUndo"),
  onUndo: (cb: () => void) => {
    const listener = () => cb();
    ipcRenderer.on("yatd:undo", listener);
    return () => ipcRenderer.removeListener("yatd:undo", listener);
  },
  onSnapshot: (cb: (snapshot: StoreSnapshot) => void) => {
    const listener = (_event: Electron.IpcRendererEvent, snap: StoreSnapshot) => cb(snap);
    ipcRenderer.on("yatd:snapshot", listener);
    return () => ipcRenderer.removeListener("yatd:snapshot", listener);
  },
  onConnection: (cb: (state: DaemonConnectionState) => void) => {
    const listener = (_event: Electron.IpcRendererEvent, state: DaemonConnectionState) => cb(state);
    ipcRenderer.on("yatd:connection", listener);
    return () => ipcRenderer.removeListener("yatd:connection", listener);
  },
};

contextBridge.exposeInMainWorld("yatd", api);
