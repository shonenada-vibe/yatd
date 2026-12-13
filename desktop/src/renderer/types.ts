export type Priority = "High" | "Medium" | "Low";
export type Repeat = "Daily" | "Weekdays";
export type TaskStatus = "Open" | "Ready" | "Started" | "Blocked" | "Review" | "Done";
export type ProjectKind = "project" | "global" | "personal";

export interface TaskDate {
  start: string;
  end?: string | null;
  hasTime: boolean;
}

export interface AgentSession {
  agent: string;
  sessionId: string;
  machine?: string | null;
  model?: string | null;
}

export interface TodoTask {
  id: string;
  title: string;
  done: boolean;
  date?: TaskDate | null;
  priority?: Priority | null;
  repeat?: Repeat | null;
  order?: number | null;
  startedAt?: string | null;
  finishedAt?: string | null;
  plannedStart?: string | null;
  createdTime: string;
  lastEditedTime?: string | null;
  url?: string | null;
  projectId?: string | null;
  status: TaskStatus;
  parentId?: string | null;
  notes?: string | null;
  shortId?: string | null;
  agentSessions?: AgentSession[];
}

export interface Project {
  dataSourceID: string;
  name: string;
  pageURL?: string | null;
  kind?: ProjectKind;
  shortKey?: string | null;
  gitRemotes?: string[];
  alwaysSurfaceReminders?: boolean;
  color?: string | null;
}

export interface ScheduleRule {
  id: string;
  weekdays: number[];
  startMinute: number;
  endMinute: number;
  projectIDs: string[];
}

export interface SharedSettings {
  version: number;
  projects: Project[];
  rules: ScheduleRule[];
  dayStartHour?: number | null;
  updatedAt?: string | null;
}

export interface StoreSnapshot {
  settings: SharedSettings;
  open: TodoTask[];
  doneToday: TodoTask[];
  lastSync?: string | null;
  lastFullReconcile?: string | null;
  rootPageId?: string | null;
  settingsBlockId?: string | null;
  lastError?: string | null;
  pendingCount: number;
}

export type TaskChange =
  | { type: "done"; value: boolean }
  | { type: "date"; value: TaskDate | null }
  | { type: "startedAt"; value: string | null }
  | { type: "finishedAt"; value: string | null }
  | { type: "plannedStart"; value: string | null }
  | { type: "status"; value: TaskStatus }
  | { type: "parentId"; value: string | null }
  | { type: "notes"; value: string | null }
  | { type: "title"; value: string }
  | { type: "priority"; value: Priority | null }
  | { type: "agentSessions"; value: AgentSession[] };

export type AuthMode = "token" | "ntn" | "none";
export type AgentSyncScope = "all" | "bound-project";

export interface DaemonConnectionState {
  connected: boolean;
  error?: string | null;
}

export interface DaemonConfig {
  pollSeconds: number;
  dayStartHour: number;
  authMode?: AuthMode;
  machineName?: string | null;
  resolvedMachine?: string | null;
  agentSyncScope?: AgentSyncScope;
}

export interface QuickAddPayload {
  text: string;
  defaultProjectId?: string | null;
}

export interface SubtaskOptions {
  status?: TaskStatus;
  notes?: string;
}

export interface YatdBridge {
  snapshot: () => Promise<StoreSnapshot>;
  sync: (forceFull?: boolean) => Promise<StoreSnapshot>;
  quickAdd: (payload: QuickAddPayload) => Promise<{ snapshot: StoreSnapshot; task?: TodoTask }>;
  updateTask: (taskId: string, changes: TaskChange[]) => Promise<StoreSnapshot>;
  completeTask: (taskId: string) => Promise<StoreSnapshot>;
  reopenTask: (taskId: string) => Promise<StoreSnapshot>;
  startTask: (taskId: string) => Promise<StoreSnapshot>;
  sliceTask: (
    parentId: string,
    title: string,
    options?: SubtaskOptions,
  ) => Promise<StoreSnapshot>;
  attachAgent: (taskId: string, session: AgentSession) => Promise<StoreSnapshot>;
  detachAgent: (
    taskId: string,
    filter: { sessionId?: string; agent?: string },
  ) => Promise<StoreSnapshot>;
  carryOver: (taskId: string) => Promise<StoreSnapshot>;
  trashTask: (taskId: string) => Promise<StoreSnapshot>;
  restoreTask: (task: TodoTask) => Promise<StoreSnapshot>;
  moveTask: (
    taskId: string,
    targetProjectId: string,
  ) => Promise<{ snapshot: StoreSnapshot; task?: TodoTask }>;
  authStatus: () => Promise<{ mode: AuthMode; snapshot: StoreSnapshot }>;
  setToken: (token: string) => Promise<StoreSnapshot>;
  initLists: () => Promise<StoreSnapshot>;
  createProject: (name: string, kind?: ProjectKind) => Promise<StoreSnapshot>;
  getConfig: () => Promise<DaemonConfig>;
  setPollSeconds: (pollSeconds: number) => Promise<DaemonConfig>;
  setAgentSyncScope: (scope: AgentSyncScope) => Promise<DaemonConfig>;
  openExternal: (url: string) => Promise<void>;
  togglePanel: () => Promise<void>;
  openBoard: () => Promise<void>;
  setPanelAlwaysOnTop: (on: boolean) => Promise<void>;
  getPlatform: () => Promise<NodeJS.Platform>;
  nativeUndo: () => Promise<void>;
  onUndo: (cb: () => void) => () => void;
  onSnapshot: (cb: (snapshot: StoreSnapshot) => void) => () => void;
  onConnection: (cb: (state: DaemonConnectionState) => void) => () => void;
}
