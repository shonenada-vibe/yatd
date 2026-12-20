import type {
  Priority,
  Project,
  QuickAddPayload,
  TaskChange,
  TaskDate,
  TaskStatus,
  TodoTask,
} from "../types";
import {
  collectDistinctAgents,
  logicalDayEnd,
  logicalDayStart,
  parseTaskDateStart,
} from "./tasks";

export type KanbanDimension = "status" | "priority" | "project" | "schedule" | "agent";
export type KanbanSubGroup = "none" | KanbanDimension;

export type KanbanTone = "neutral" | "accent" | "warn" | "danger" | "purple" | "ok";

export interface KanbanColumnDef {
  key: string;
  label: string;
  tone: KanbanTone;
  canDrop: boolean;
  canQuickAdd: boolean;
  subtitle?: string;
}

export interface KanbanColumn extends KanbanColumnDef {
  tasks: TodoTask[];
}

export interface KanbanSwimlane {
  key: string;
  label: string;
  tone: KanbanTone;
  canDrop: boolean;
  totalCount: number;
  cells: Record<string, TodoTask[]>;
}

export type KanbanDropAction =
  | { kind: "none" }
  | { kind: "complete"; taskId: string }
  | { kind: "reopen"; taskId: string }
  | { kind: "start"; taskId: string }
  | { kind: "move_project"; taskId: string; targetProjectId: string }
  | { kind: "update"; taskId: string; changes: TaskChange[] };

export const KANBAN_DIMENSIONS: Array<{ value: KanbanDimension; label: string }> = [
  { value: "status", label: "Status" },
  { value: "priority", label: "Priority" },
  { value: "project", label: "Project" },
  { value: "schedule", label: "Schedule" },
  { value: "agent", label: "Agent" },
];

export const VALID_KANBAN_DIMENSIONS: KanbanDimension[] = KANBAN_DIMENSIONS.map((d) => d.value);

export const UNASSIGNED_PROJECT_KEY = "__no_project__";
export const NO_PRIORITY_KEY = "__no_priority__";
export const NO_AGENT_KEY = "__no_agent__";

function localMidnight(d: Date): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate(), 0, 0, 0, 0);
}

export function formatLocalIsoDate(d: Date): string {
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

export function getScheduleKey(task: TodoTask, now = new Date(), dayStartHour = 4): string {
  if (task.done || task.status === "Done") {
    return "done";
  }
  const todayStart = logicalDayStart(now, dayStartHour);
  const tomorrowStart = logicalDayEnd(now, dayStartHour);
  const afterTomorrowStart = new Date(
    tomorrowStart.getFullYear(),
    tomorrowStart.getMonth(),
    tomorrowStart.getDate() + 1,
    0,
    0,
    0,
    0,
  );

  const refDate = task.date
    ? parseTaskDateStart(task.date.start, task.date.hasTime)
    : task.plannedStart
      ? new Date(task.plannedStart)
      : null;

  if (!refDate || Number.isNaN(refDate.getTime())) {
    return "someday";
  }

  const refDay = localMidnight(refDate);
  if (refDay < todayStart) return "overdue";
  if (refDay < tomorrowStart) return "today";
  if (refDay < afterTomorrowStart) return "tomorrow";
  return "upcoming";
}

export function getTaskKeysForDimension(
  task: TodoTask,
  dimension: KanbanDimension,
  now = new Date(),
  dayStartHour = 4,
): string[] {
  switch (dimension) {
    case "status":
      return [task.done ? "Done" : task.status];
    case "priority":
      return [task.priority ?? NO_PRIORITY_KEY];
    case "project":
      return [task.projectId ?? UNASSIGNED_PROJECT_KEY];
    case "schedule":
      return [getScheduleKey(task, now, dayStartHour)];
    case "agent": {
      const agents = collectDistinctAgents([task]);
      return agents.length > 0 ? agents : [NO_AGENT_KEY];
    }
  }
}

export function getDimensionColumnDefs(
  dimension: KanbanDimension,
  projects: Project[],
  tasks: TodoTask[],
  includeDone: boolean,
): KanbanColumnDef[] {
  switch (dimension) {
    case "status": {
      const cols: KanbanColumnDef[] = [
        { key: "Open", label: "Open", tone: "neutral", canDrop: true, canQuickAdd: true },
        { key: "Ready", label: "Ready", tone: "warn", canDrop: true, canQuickAdd: true },
        { key: "Started", label: "Started", tone: "accent", canDrop: true, canQuickAdd: true },
        { key: "Blocked", label: "Blocked", tone: "danger", canDrop: true, canQuickAdd: true },
        { key: "Review", label: "Review", tone: "purple", canDrop: true, canQuickAdd: true },
      ];
      if (includeDone) {
        cols.push({
          key: "Done",
          label: "Done Today",
          tone: "ok",
          canDrop: true,
          canQuickAdd: false,
        });
      }
      return cols;
    }
    case "priority":
      return [
        { key: "High", label: "High", tone: "danger", canDrop: true, canQuickAdd: true },
        { key: "Medium", label: "Medium", tone: "warn", canDrop: true, canQuickAdd: true },
        { key: "Low", label: "Low", tone: "accent", canDrop: true, canQuickAdd: true },
        {
          key: NO_PRIORITY_KEY,
          label: "No Priority",
          tone: "neutral",
          canDrop: true,
          canQuickAdd: true,
        },
      ];
    case "project": {
      const cols: KanbanColumnDef[] = projects.map((p) => ({
        key: p.dataSourceID,
        label: p.name,
        tone: p.kind === "global" ? "accent" : p.kind === "personal" ? "purple" : "neutral",
        canDrop: true,
        canQuickAdd: true,
        subtitle: p.kind === "global" ? "Global" : p.kind === "personal" ? "Personal" : undefined,
      }));
      const knownIds = new Set(projects.map((p) => p.dataSourceID));
      const hasUnassigned = tasks.some((t) => !t.projectId || !knownIds.has(t.projectId));
      if (hasUnassigned) {
        cols.push({
          key: UNASSIGNED_PROJECT_KEY,
          label: "Unassigned",
          tone: "neutral",
          canDrop: false,
          canQuickAdd: false,
        });
      }
      return cols;
    }
    case "schedule": {
      const cols: KanbanColumnDef[] = [
        { key: "overdue", label: "Overdue", tone: "danger", canDrop: false, canQuickAdd: false },
        { key: "today", label: "Today", tone: "accent", canDrop: true, canQuickAdd: true },
        { key: "tomorrow", label: "Tomorrow", tone: "warn", canDrop: true, canQuickAdd: true },
        { key: "upcoming", label: "Upcoming", tone: "purple", canDrop: false, canQuickAdd: false },
        { key: "someday", label: "No Date", tone: "neutral", canDrop: true, canQuickAdd: true },
      ];
      if (includeDone) {
        cols.push({
          key: "done",
          label: "Done Today",
          tone: "ok",
          canDrop: true,
          canQuickAdd: false,
        });
      }
      return cols;
    }
    case "agent": {
      const agents = collectDistinctAgents(tasks);
      const cols: KanbanColumnDef[] = agents.map((agent) => ({
        key: agent,
        label: agent,
        tone: "purple",
        canDrop: false,
        canQuickAdd: false,
      }));
      cols.push({
        key: NO_AGENT_KEY,
        label: "No Agent",
        tone: "neutral",
        canDrop: false,
        canQuickAdd: true,
      });
      return cols;
    }
  }
}

export interface BuildKanbanOptions {
  tasks: TodoTask[];
  dimension: KanbanDimension;
  projects: Project[];
  includeDone: boolean;
  hideEmpty?: boolean;
  now?: Date;
  dayStartHour?: number;
}

export function buildKanbanColumns(options: BuildKanbanOptions): KanbanColumn[] {
  const {
    tasks,
    dimension,
    projects,
    includeDone,
    hideEmpty = false,
    now = new Date(),
    dayStartHour = 4,
  } = options;

  const defs = getDimensionColumnDefs(dimension, projects, tasks, includeDone);
  const buckets = new Map<string, TodoTask[]>();
  for (const def of defs) {
    buckets.set(def.key, []);
  }

  for (const task of tasks) {
    const keys = getTaskKeysForDimension(task, dimension, now, dayStartHour);
    for (const rawKey of keys) {
      const targetKey = buckets.has(rawKey)
        ? rawKey
        : dimension === "project" && buckets.has(UNASSIGNED_PROJECT_KEY)
          ? UNASSIGNED_PROJECT_KEY
          : null;
      if (targetKey) {
        buckets.get(targetKey)!.push(task);
      }
    }
  }

  const columns: KanbanColumn[] = defs.map((def) => ({
    ...def,
    tasks: buckets.get(def.key) ?? [],
  }));

  if (hideEmpty) {
    return columns.filter((col) => col.tasks.length > 0);
  }
  return columns;
}

export function buildKanbanSwimlanes(
  columns: KanbanColumn[],
  tasks: TodoTask[],
  subGroup: KanbanDimension,
  projects: Project[],
  includeDone: boolean,
  hideEmpty = false,
  now = new Date(),
  dayStartHour = 4,
): KanbanSwimlane[] {
  const laneDefs = getDimensionColumnDefs(subGroup, projects, tasks, includeDone);
  const colKeys = columns.map((c) => c.key);

  const lanes: KanbanSwimlane[] = laneDefs.map((def) => {
    const cells: Record<string, TodoTask[]> = {};
    for (const colKey of colKeys) {
      cells[colKey] = [];
    }
    return {
      key: def.key,
      label: def.label,
      tone: def.tone,
      canDrop: def.canDrop,
      totalCount: 0,
      cells,
    };
  });

  const laneByKey = new Map<string, KanbanSwimlane>();
  for (const lane of lanes) {
    laneByKey.set(lane.key, lane);
  }

  for (const col of columns) {
    for (const task of col.tasks) {
      const laneKeys = getTaskKeysForDimension(task, subGroup, now, dayStartHour);
      for (const rawKey of laneKeys) {
        const lane =
          laneByKey.get(rawKey) ??
          (subGroup === "project" ? laneByKey.get(UNASSIGNED_PROJECT_KEY) : undefined);
        if (lane) {
          lane.cells[col.key].push(task);
          lane.totalCount += 1;
        }
      }
    }
  }

  if (hideEmpty) {
    return lanes.filter((lane) => lane.totalCount > 0);
  }
  return lanes;
}

export function resolveKanbanDropAction(
  task: TodoTask,
  dimension: KanbanDimension,
  targetKey: string,
  now = new Date(),
  dayStartHour = 4,
): KanbanDropAction {
  switch (dimension) {
    case "status": {
      const nextStatus = targetKey as TaskStatus;
      const currentStatus: TaskStatus = task.done ? "Done" : task.status;
      if (currentStatus === nextStatus) return { kind: "none" };
      if (nextStatus === "Done") {
        return { kind: "complete", taskId: task.id };
      }
      if (nextStatus === "Started") {
        if (!task.done && task.repeat == null && !task.startedAt) {
          return { kind: "start", taskId: task.id };
        }
        const changes: TaskChange[] = [{ type: "status", value: "Started" }];
        if (task.done) {
          changes.push({ type: "done", value: false });
          if (task.repeat == null) {
            changes.push({ type: "finishedAt", value: null });
          }
        }
        if (task.repeat == null && !task.startedAt) {
          changes.push({ type: "startedAt", value: now.toISOString() });
        }
        return { kind: "update", taskId: task.id, changes };
      }
      const changes: TaskChange[] = [{ type: "status", value: nextStatus }];
      if (task.done) {
        changes.push({ type: "done", value: false });
        if (task.repeat == null) {
          changes.push({ type: "finishedAt", value: null });
        }
      }
      return { kind: "update", taskId: task.id, changes };
    }
    case "priority": {
      const nextPri: Priority | null =
        targetKey === NO_PRIORITY_KEY ? null : (targetKey as Priority);
      if ((task.priority ?? null) === nextPri) return { kind: "none" };
      return {
        kind: "update",
        taskId: task.id,
        changes: [{ type: "priority", value: nextPri }],
      };
    }
    case "project": {
      if (targetKey === UNASSIGNED_PROJECT_KEY) return { kind: "none" };
      if (task.projectId === targetKey) return { kind: "none" };
      return { kind: "move_project", taskId: task.id, targetProjectId: targetKey };
    }
    case "schedule": {
      const currentKey = getScheduleKey(task, now, dayStartHour);
      if (currentKey === targetKey) return { kind: "none" };
      if (targetKey === "done") {
        return task.done ? { kind: "none" } : { kind: "complete", taskId: task.id };
      }
      if (targetKey === "overdue" || targetKey === "upcoming") {
        return { kind: "none" };
      }
      const changes: TaskChange[] = [];
      if (targetKey === "today") {
        const todayIso = formatLocalIsoDate(logicalDayStart(now, dayStartHour));
        const nextDate: TaskDate = { start: todayIso, end: null, hasTime: false };
        changes.push({ type: "date", value: nextDate });
      } else if (targetKey === "tomorrow") {
        const tomorrowIso = formatLocalIsoDate(logicalDayEnd(now, dayStartHour));
        const nextDate: TaskDate = { start: tomorrowIso, end: null, hasTime: false };
        changes.push({ type: "date", value: nextDate });
      } else if (targetKey === "someday") {
        changes.push({ type: "date", value: null });
        if (task.plannedStart) {
          changes.push({ type: "plannedStart", value: null });
        }
      }
      if (task.done) {
        changes.push({ type: "done", value: false });
        changes.push({
          type: "status",
          value: task.startedAt ? "Started" : "Open",
        });
        if (task.repeat == null) {
          changes.push({ type: "finishedAt", value: null });
        }
      }
      return changes.length > 0
        ? { kind: "update", taskId: task.id, changes }
        : { kind: "none" };
    }
    case "agent":
      return { kind: "none" };
  }
}

export interface KanbanQuickAddSpec {
  payload: QuickAddPayload;
  followUpChanges: TaskChange[];
}

export function buildKanbanQuickAdd(
  rawTitle: string,
  options: {
    dimension: KanbanDimension;
    columnKey: string;
    defaultProjectId?: string | null;
    subGroup?: KanbanSubGroup;
    subGroupKey?: string | null;
    now?: Date;
    dayStartHour?: number;
  },
): KanbanQuickAddSpec | null {
  const trimmed = rawTitle.trim();
  if (!trimmed) return null;

  const now = options.now ?? new Date();
  const dayStartHour = options.dayStartHour ?? 4;
  let text = trimmed;
  let defaultProjectId = options.defaultProjectId ?? null;
  const followUpChanges: TaskChange[] = [];

  const applyDimension = (dim: KanbanDimension, key: string) => {
    switch (dim) {
      case "status": {
        const lower = key.toLowerCase();
        if (
          (lower === "ready" ||
            lower === "started" ||
            lower === "blocked" ||
            lower === "review") &&
          !/\?(open|ready|started|blocked|review|done)\b/i.test(text)
        ) {
          text = `${text} ?${lower}`;
        }
        break;
      }
      case "priority": {
        if (!/![hml]\b/i.test(text)) {
          if (key === "High") text = `${text} !h`;
          else if (key === "Medium") text = `${text} !m`;
          else if (key === "Low") text = `${text} !l`;
        }
        break;
      }
      case "project": {
        if (key && key !== UNASSIGNED_PROJECT_KEY) {
          defaultProjectId = key;
        }
        break;
      }
      case "schedule": {
        if (key === "someday" && !/(^|\s)~$/.test(text)) {
          text = `${text} ~`;
        } else if (key === "tomorrow") {
          const tomorrowIso = formatLocalIsoDate(logicalDayEnd(now, dayStartHour));
          followUpChanges.push({
            type: "date",
            value: { start: tomorrowIso, end: null, hasTime: false },
          });
        }
        break;
      }
      case "agent":
        break;
    }
  };

  applyDimension(options.dimension, options.columnKey);
  if (
    options.subGroup &&
    options.subGroup !== "none" &&
    options.subGroup !== options.dimension &&
    options.subGroupKey
  ) {
    applyDimension(options.subGroup, options.subGroupKey);
  }

  return {
    payload: {
      text,
      defaultProjectId,
    },
    followUpChanges,
  };
}
