import type { AgentSession, Priority, TaskStatus, TodoTask } from "../types";

export enum Bucket {
  NeedsAttention = 0,
  InProgress = 1,
  Now = 2,
  Overdue = 3,
  Today = 4,
  Later = 5,
  Someday = 6,
  Upcoming = 7,
}

const LEAD_TIME_MS = 60 * 60 * 1000;

export function displayTaskId(task: TodoTask): string {
  if (task.shortId && task.shortId.length > 0) {
    return task.shortId;
  }
  const hex = task.id.replace(/[^0-9a-fA-F]/g, "").slice(0, 6);
  return hex.length > 0 ? hex : "draft";
}

export function priorityRank(p?: Priority | null): number {
  switch (p) {
    case "High":
      return 0;
    case "Medium":
      return 1;
    case "Low":
      return 3;
    default:
      return 2;
  }
}

export function statusCycleNext(s: TaskStatus): TaskStatus {
  switch (s) {
    case "Open":
      return "Ready";
    case "Ready":
      return "Started";
    case "Started":
      return "Blocked";
    case "Blocked":
      return "Review";
    case "Review":
      return "Done";
    case "Done":
      return "Open";
  }
}

export function needsAttention(status: TaskStatus): boolean {
  return status === "Blocked" || status === "Review";
}

function localMidnight(d: Date): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate(), 0, 0, 0, 0);
}

export function parseTaskDateStart(raw: string, hasTime: boolean): Date {
  if (!hasTime && raw.length === 10) {
    const [y, m, d] = raw.split("-").map(Number);
    if (y && m && d) {
      return new Date(y, m - 1, d, 0, 0, 0, 0);
    }
  }
  return new Date(raw);
}

export function logicalDayStart(now: Date, dayStartHour = 4): Date {
  const shifted = new Date(now.getTime() - dayStartHour * 60 * 60 * 1000);
  return localMidnight(shifted);
}

export function logicalDayEnd(now: Date, dayStartHour = 4): Date {
  const start = logicalDayStart(now, dayStartHour);
  return new Date(start.getFullYear(), start.getMonth(), start.getDate() + 1, 0, 0, 0, 0);
}

export function scheduledStart(task: TodoTask, now: Date, dayStartHour = 4): Date | null {
  if (task.date?.hasTime) {
    return parseTaskDateStart(task.date.start, true);
  }
  if (!task.plannedStart) return null;
  const planned = new Date(task.plannedStart);
  const start = logicalDayStart(now, dayStartHour);
  const end = logicalDayEnd(now, dayStartHour);
  return planned >= start && planned < end ? planned : null;
}

export function taskBucket(task: TodoTask, now: Date, dayStartHour = 4): Bucket | null {
  if (task.done || task.status === "Done") return null;
  if (needsAttention(task.status)) return Bucket.NeedsAttention;
  const startedAt = task.startedAt ? new Date(task.startedAt) : null;
  if ((task.repeat == null && startedAt && startedAt <= now) || task.status === "Started") {
    return Bucket.InProgress;
  }

  const start = logicalDayStart(now, dayStartHour);
  const end = logicalDayEnd(now, dayStartHour);

  if (task.date?.hasTime) {
    const dStart = parseTaskDateStart(task.date.start, true);
    if (dStart >= end) return Bucket.Upcoming;
    if (dStart < start) return Bucket.Overdue;
    return dStart.getTime() - now.getTime() <= LEAD_TIME_MS ? Bucket.Now : Bucket.Later;
  }

  const dayRef = task.date
    ? parseTaskDateStart(task.date.start, task.date.hasTime)
    : task.plannedStart
      ? new Date(task.plannedStart)
      : null;

  if (!dayRef) return Bucket.Someday;
  const dayMid = localMidnight(dayRef);
  if (dayMid >= end) return Bucket.Upcoming;
  if (dayMid < start) return Bucket.Overdue;

  const planned = scheduledStart(task, now, dayStartHour);
  if (planned) {
    return planned.getTime() - now.getTime() <= LEAD_TIME_MS ? Bucket.Now : Bucket.Later;
  }
  return Bucket.Today;
}

export function rankTasks(tasks: TodoTask[], now = new Date(), dayStartHour = 4): TodoTask[] {
  const withBucket = tasks
    .map((t) => ({ task: t, bucket: taskBucket(t, now, dayStartHour) }))
    .filter((item): item is { task: TodoTask; bucket: Bucket } => item.bucket !== null);

  withBucket.sort((a, b) => {
    if (a.bucket !== b.bucket) return a.bucket - b.bucket;
    if (a.bucket === Bucket.InProgress) {
      const sa = new Date(a.task.startedAt ?? a.task.createdTime).getTime();
      const sb = new Date(b.task.startedAt ?? b.task.createdTime).getTime();
      return sa - sb;
    }
    if (a.bucket === Bucket.Now || a.bucket === Bucket.Later) {
      const sa = scheduledStart(a.task, now, dayStartHour)?.getTime();
      const sb = scheduledStart(b.task, now, dayStartHour)?.getTime();
      if (sa != null && sb != null && sa !== sb) return sa - sb;
    }
    if (a.bucket === Bucket.Upcoming) {
      const da = a.task.date
        ? parseTaskDateStart(a.task.date.start, a.task.date.hasTime).getTime()
        : a.task.plannedStart
          ? new Date(a.task.plannedStart).getTime()
          : Number.MAX_VALUE;
      const db = b.task.date
        ? parseTaskDateStart(b.task.date.start, b.task.date.hasTime).getTime()
        : b.task.plannedStart
          ? new Date(b.task.plannedStart).getTime()
          : Number.MAX_VALUE;
      if (da !== db) return da - db;
    }
    const pa = priorityRank(a.task.priority);
    const pb = priorityRank(b.task.priority);
    if (pa !== pb) return pa - pb;
    const oa = a.task.order ?? Number.MAX_VALUE;
    const ob = b.task.order ?? Number.MAX_VALUE;
    if (oa !== ob) return oa - ob;
    return new Date(a.task.createdTime).getTime() - new Date(b.task.createdTime).getTime();
  });

  return withBucket.map((item) => item.task);
}

export interface ChildProgress {
  done: number;
  total: number;
  needsReview: number;
}

export function computeChildProgress(tasks: TodoTask[]): Map<string, ChildProgress> {
  const map = new Map<string, ChildProgress>();
  for (const task of tasks) {
    if (!task.parentId || task.parentId === task.id) continue;
    const entry = map.get(task.parentId) ?? { done: 0, total: 0, needsReview: 0 };
    entry.total += 1;
    const isDone = task.done || task.status === "Done";
    if (isDone) {
      entry.done += 1;
    } else if (needsAttention(task.status)) {
      entry.needsReview += 1;
    }
    map.set(task.parentId, entry);
  }
  return map;
}

function subtaskSortRank(t: TodoTask): number {
  if (t.done || t.status === "Done") return 3;
  if (needsAttention(t.status)) return 0;
  if (t.status === "Started") return 1;
  return 2;
}

export function buildChildMap(tasks: TodoTask[]): Map<string, TodoTask[]> {
  const map = new Map<string, TodoTask[]>();
  for (const task of tasks) {
    if (!task.parentId || task.parentId === task.id) continue;
    const list = map.get(task.parentId) ?? [];
    list.push(task);
    map.set(task.parentId, list);
  }
  for (const list of map.values()) {
    list.sort((a, b) => {
      const ra = subtaskSortRank(a);
      const rb = subtaskSortRank(b);
      if (ra !== rb) return ra - rb;
      return new Date(a.createdTime).getTime() - new Date(b.createdTime).getTime();
    });
  }
  return map;
}

export function getRootTasksForList(tasks: TodoTask[]): TodoTask[] {
  const visibleIds = new Set(tasks.map((t) => t.id));
  return tasks.filter(
    (t) => !t.parentId || t.parentId === t.id || !visibleIds.has(t.parentId),
  );
}

export function collectDescendantIds(rootId: string, tasks: TodoTask[]): Set<string> {
  const byParent = new Map<string, string[]>();
  for (const t of tasks) {
    if (!t.parentId || t.parentId === t.id) continue;
    const list = byParent.get(t.parentId) ?? [];
    list.push(t.id);
    byParent.set(t.parentId, list);
  }
  const descendants = new Set<string>();
  const queue = [...(byParent.get(rootId) ?? [])];
  while (queue.length > 0) {
    const id = queue.shift()!;
    if (id === rootId || descendants.has(id)) continue;
    descendants.add(id);
    for (const childId of byParent.get(id) ?? []) {
      if (!descendants.has(childId)) {
        queue.push(childId);
      }
    }
  }
  return descendants;
}

export function getOverdueTasks(tasks: TodoTask[], now = new Date(), dayStartHour = 4): TodoTask[] {
  return tasks.filter(
    (t) =>
      t.repeat == null &&
      taskBucket(t, now, dayStartHour) === Bucket.Overdue,
  );
}

export function getTimelineTasks(tasks: TodoTask[], now = new Date(), dayStartHour = 4): TodoTask[] {
  const start = logicalDayStart(now, dayStartHour);
  const end = logicalDayEnd(now, dayStartHour);
  return tasks
    .map((t) => ({ task: t, at: scheduledStart(t, now, dayStartHour) }))
    .filter((item): item is { task: TodoTask; at: Date } => item.at !== null && item.at >= start && item.at < end)
    .sort((a, b) => a.at.getTime() - b.at.getTime())
    .map((item) => item.task);
}

export function formatShortTime(iso: string): string {
  const d = new Date(iso);
  return d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function isSameLocalDay(a: Date, b: Date): boolean {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

export function formatRelativeDateTime(iso: string, now = new Date()): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;

  const utcDay = (date: Date) => Date.UTC(date.getFullYear(), date.getMonth(), date.getDate());
  const diffDays = Math.round((utcDay(d) - utcDay(now)) / 86_400_000);
  const time = formatShortTime(iso);

  if (diffDays === 0) return `Today ${time}`;
  if (diffDays === -1) return `Yesterday ${time}`;
  if (diffDays === 1) return `Tomorrow ${time}`;

  if (d.getFullYear() === now.getFullYear()) {
    const datePart = d.toLocaleDateString([], { month: "short", day: "numeric" });
    return `${datePart} ${time}`;
  }

  const datePart = d.toLocaleDateString([], { year: "numeric", month: "short", day: "numeric" });
  return `${datePart} ${time}`;
}

export function formatRelativeTimeRange(
  startIso: string,
  endIso?: string | null,
  now = new Date(),
): string {
  const startText = formatRelativeDateTime(startIso, now);
  if (!endIso) return startText;

  const startDate = new Date(startIso);
  const endDate = new Date(endIso);
  if (
    !Number.isNaN(startDate.getTime()) &&
    !Number.isNaN(endDate.getTime()) &&
    isSameLocalDay(startDate, endDate)
  ) {
    return `${startText}–${formatShortTime(endIso)}`;
  }

  return `${startText}–${formatRelativeDateTime(endIso, now)}`;
}

export function formatFullDateTime(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString([], {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function formatRelativeDate(raw: string, hasTime = false, now = new Date()): string {
  const d = parseTaskDateStart(raw, hasTime);
  if (Number.isNaN(d.getTime())) return raw;

  const utcDay = (date: Date) => Date.UTC(date.getFullYear(), date.getMonth(), date.getDate());
  const diffDays = Math.round((utcDay(d) - utcDay(now)) / 86_400_000);

  if (diffDays === 0) return "Today";
  if (diffDays === -1) return "Yesterday";
  if (diffDays === 1) return "Tomorrow";

  if (d.getFullYear() === now.getFullYear()) {
    return d.toLocaleDateString([], { month: "short", day: "numeric" });
  }
  return d.toLocaleDateString([], { year: "numeric", month: "short", day: "numeric" });
}

export function formatFullDate(raw: string, hasTime = false): string {
  const d = parseTaskDateStart(raw, hasTime);
  if (Number.isNaN(d.getTime())) return raw;
  return d.toLocaleDateString([], {
    year: "numeric",
    month: "short",
    day: "numeric",
  });
}

export function formatDateInputValue(task: TodoTask): string {
  if (!task.date) return "";
  const d = parseTaskDateStart(task.date.start, task.date.hasTime);
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

export function formatTimeInputValue(iso?: string | null): string {
  if (!iso) return "";
  const d = new Date(iso);
  const h = String(d.getHours()).padStart(2, "0");
  const m = String(d.getMinutes()).padStart(2, "0");
  return `${h}:${m}`;
}

export function summarizeAgentSessions(
  sessions?: AgentSession[],
): { label: string; tooltip: string } | null {
  if (!sessions || sessions.length === 0) return null;

  const unique = (values: Array<string | null | undefined>): string[] => {
    const out: string[] = [];
    const seen = new Set<string>();
    for (const v of values) {
      const trimmed = v?.trim();
      if (!trimmed) continue;
      const key = trimmed.toLowerCase();
      if (!seen.has(key)) {
        seen.add(key);
        out.push(trimmed);
      }
    }
    return out;
  };

  const agents = unique(sessions.map((s) => s.agent));
  const machines = unique(sessions.map((s) => s.machine));
  const agentPart =
    agents.length === 1
      ? agents[0]
      : agents.length === 2
        ? `${agents[0]}, ${agents[1]}`
        : `${agents[0]} +${agents.length - 1}`;
  const machinePart =
    machines.length === 0
      ? ""
      : machines.length === 1
        ? ` · ${machines[0]}`
        : ` · ${machines[0]} +${machines.length - 1}`;

  const tooltip = sessions
    .map((s) => {
      const bits = [s.agent, s.model, s.machine, s.sessionId].filter(Boolean);
      return bits.join(" · ");
    })
    .join("\n");

  return {
    label: `${agentPart}${machinePart}`,
    tooltip,
  };
}

export type TaskStatusFilter =
  | "all"
  | "needs_me"
  | "Review"
  | "Blocked"
  | "Started"
  | "Ready"
  | "Open";

export type PriorityFilter = "all" | Priority | "none";

export type TaskSortOption =
  | "smart"
  | "updated_desc"
  | "started_desc"
  | "started_asc"
  | "created_desc"
  | "created_asc"
  | "priority_asc"
  | "project_asc"
  | "title_asc";

export interface TaskQueryOptions {
  search?: string;
  projectId?: string;
  status?: TaskStatusFilter;
  priority?: PriorityFilter;
  agent?: string;
  sort?: TaskSortOption;
  projectNames?: Map<string, string>;
}

export function collectDistinctAgents(tasks: TodoTask[]): string[] {
  const seen = new Map<string, string>();
  for (const task of tasks) {
    for (const session of task.agentSessions ?? []) {
      const trimmed = session.agent.trim();
      if (!trimmed) continue;
      const key = trimmed.toLowerCase();
      if (!seen.has(key)) {
        seen.set(key, trimmed);
      }
    }
  }
  return Array.from(seen.values()).sort((a, b) =>
    a.localeCompare(b, undefined, { sensitivity: "base" }),
  );
}

function toTimestamp(iso?: string | null): number {
  if (!iso) return 0;
  const ms = new Date(iso).getTime();
  return Number.isNaN(ms) ? 0 : ms;
}

function latestActivityTimestamp(task: TodoTask): number {
  return Math.max(
    toTimestamp(task.lastEditedTime),
    toTimestamp(task.startedAt),
    toTimestamp(task.createdTime),
  );
}

function matchesSearchQuery(
  task: TodoTask,
  query: string,
  projectNames?: Map<string, string>,
): boolean {
  const fields: Array<string | null | undefined> = [
    task.title,
    task.shortId,
    task.notes,
    task.projectId ? projectNames?.get(task.projectId) : undefined,
  ];
  for (const session of task.agentSessions ?? []) {
    fields.push(session.agent, session.machine, session.model, session.sessionId);
  }
  return fields.some((field) => field && field.toLowerCase().includes(query));
}

export function filterAndSortTasks(
  rankedTasks: TodoTask[],
  options: TaskQueryOptions,
): TodoTask[] {
  const query = options.search?.trim().toLowerCase() ?? "";
  const projectId = options.projectId && options.projectId !== "all" ? options.projectId : null;
  const status = options.status ?? "all";
  const priority = options.priority ?? "all";
  const agent = options.agent ?? "all";
  const agentLower = agent.trim().toLowerCase();
  const sort = options.sort ?? "smart";

  const indexed = rankedTasks
    .map((task, index) => ({ task, index }))
    .filter(({ task }) => {
      if (projectId && task.projectId !== projectId) {
        return false;
      }

      if (status === "needs_me") {
        if (task.status !== "Blocked" && task.status !== "Review") return false;
      } else if (status !== "all" && task.status !== status) {
        return false;
      }

      if (priority === "none") {
        if (task.priority) return false;
      } else if (priority !== "all" && task.priority !== priority) {
        return false;
      }

      if (agent === "__any__") {
        if (!task.agentSessions || task.agentSessions.length === 0) return false;
      } else if (agent === "__none__") {
        if (task.agentSessions && task.agentSessions.length > 0) return false;
      } else if (agent !== "all") {
        const hasAgent = task.agentSessions?.some(
          (s) => s.agent.trim().toLowerCase() === agentLower,
        );
        if (!hasAgent) return false;
      }

      if (query && !matchesSearchQuery(task, query, options.projectNames)) {
        return false;
      }

      return true;
    });

  if (sort === "smart") {
    return indexed.map((item) => item.task);
  }

  indexed.sort((a, b) => {
    let cmp = 0;
    switch (sort) {
      case "updated_desc":
        cmp = latestActivityTimestamp(b.task) - latestActivityTimestamp(a.task);
        break;
      case "started_desc": {
        const aStarted = toTimestamp(a.task.startedAt);
        const bStarted = toTimestamp(b.task.startedAt);
        if ((aStarted > 0) !== (bStarted > 0)) {
          cmp = bStarted > 0 ? 1 : -1;
        } else if (aStarted > 0 && bStarted > 0) {
          cmp = bStarted - aStarted;
        } else {
          cmp = toTimestamp(b.task.createdTime) - toTimestamp(a.task.createdTime);
        }
        break;
      }
      case "started_asc": {
        const aStarted = toTimestamp(a.task.startedAt);
        const bStarted = toTimestamp(b.task.startedAt);
        if ((aStarted > 0) !== (bStarted > 0)) {
          cmp = aStarted > 0 ? -1 : 1;
        } else if (aStarted > 0 && bStarted > 0) {
          cmp = aStarted - bStarted;
        } else {
          cmp = toTimestamp(a.task.createdTime) - toTimestamp(b.task.createdTime);
        }
        break;
      }
      case "created_desc":
        cmp = toTimestamp(b.task.createdTime) - toTimestamp(a.task.createdTime);
        break;
      case "created_asc":
        cmp = toTimestamp(a.task.createdTime) - toTimestamp(b.task.createdTime);
        break;
      case "priority_asc":
        cmp = priorityRank(a.task.priority) - priorityRank(b.task.priority);
        break;
      case "project_asc": {
        const pa = a.task.projectId ? options.projectNames?.get(a.task.projectId) ?? "" : "";
        const pb = b.task.projectId ? options.projectNames?.get(b.task.projectId) ?? "" : "";
        cmp = pa.localeCompare(pb, undefined, { sensitivity: "base" });
        break;
      }
      case "title_asc":
        cmp = a.task.title.localeCompare(b.task.title, undefined, { sensitivity: "base" });
        break;
    }
    return cmp !== 0 ? cmp : a.index - b.index;
  });

  return indexed.map((item) => item.task);
}
