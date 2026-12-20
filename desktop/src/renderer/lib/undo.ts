import type { TaskChange, TodoTask } from "../types";
import { displayTaskId } from "./tasks";

export const MAX_UNDO_STACK = 30;

export type UndoAction =
  | { kind: "update"; taskId: string; changes: TaskChange[] }
  | { kind: "trash"; taskId: string }
  | { kind: "restore"; task: TodoTask }
  | { kind: "move_back"; currentTaskId: string; targetProjectId: string }
  | { kind: "batch"; actions: UndoAction[] };

export interface UndoEntry {
  id: string;
  label: string;
  taskId?: string;
  action: UndoAction;
}

export function formatTaskLabel(task: TodoTask): string {
  const id = displayTaskId(task);
  const title = task.title.length > 42 ? `${task.title.slice(0, 41)}…` : task.title;
  return `${id} · ${title}`;
}

export function buildCompletionRestoreAction(task: TodoTask): UndoAction {
  return {
    kind: "update",
    taskId: task.id,
    changes: [
      { type: "done", value: task.done },
      { type: "status", value: task.status },
      { type: "finishedAt", value: task.finishedAt ?? null },
    ],
  };
}

export function buildCompleteUndoAction(
  prev: TodoTask,
  openDescendants: TodoTask[],
): UndoAction {
  const rootRestore = buildCompletionRestoreAction(prev);
  if (openDescendants.length === 0) {
    return rootRestore;
  }
  return {
    kind: "batch",
    actions: [rootRestore, ...openDescendants.map(buildCompletionRestoreAction)],
  };
}

export function buildCompleteUndoLabel(prev: TodoTask, descendantCount: number): string {
  const base = `Completed "${formatTaskLabel(prev)}"`;
  if (descendantCount <= 0) {
    return base;
  }
  return `${base} (+${descendantCount} subtask${descendantCount === 1 ? "" : "s"})`;
}

export function buildReverseChanges(prev: TodoTask, changes: TaskChange[]): TaskChange[] {
  const reverse: TaskChange[] = [];
  for (const c of changes) {
    switch (c.type) {
      case "done":
        reverse.push({ type: "done", value: prev.done });
        break;
      case "date":
        reverse.push({ type: "date", value: prev.date ?? null });
        break;
      case "startedAt":
        reverse.push({ type: "startedAt", value: prev.startedAt ?? null });
        break;
      case "finishedAt":
        reverse.push({ type: "finishedAt", value: prev.finishedAt ?? null });
        break;
      case "plannedStart":
        reverse.push({ type: "plannedStart", value: prev.plannedStart ?? null });
        break;
      case "status":
        reverse.push({ type: "status", value: prev.status });
        break;
      case "parentId":
        reverse.push({ type: "parentId", value: prev.parentId ?? null });
        break;
      case "notes":
        reverse.push({ type: "notes", value: prev.notes ?? null });
        break;
      case "title":
        reverse.push({ type: "title", value: prev.title });
        break;
      case "priority":
        reverse.push({ type: "priority", value: prev.priority ?? null });
        break;
      case "agentSessions":
        reverse.push({ type: "agentSessions", value: [...(prev.agentSessions ?? [])] });
        break;
    }
  }
  return reverse;
}

export function describeUpdateChanges(prev: TodoTask, changes: TaskChange[]): string {
  const label = formatTaskLabel(prev);
  const statusChange = changes.find((c): c is { type: "status"; value: TodoTask["status"] } => c.type === "status");
  if (statusChange && changes.length <= 2) {
    return `Set "${label}" to ${statusChange.value}`;
  }
  const titleChange = changes.find((c): c is { type: "title"; value: string } => c.type === "title");
  if (titleChange && changes.length === 1) {
    return `Renamed "${label}"`;
  }
  return `Updated "${label}"`;
}

export function pushUndoEntry(stack: UndoEntry[], entry: UndoEntry): UndoEntry[] {
  const next = [...stack, entry];
  if (next.length > MAX_UNDO_STACK) {
    return next.slice(next.length - MAX_UNDO_STACK);
  }
  return next;
}

export function isEditableTarget(el: Element | null): boolean {
  if (!el) return false;
  const tag = el.tagName;
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") {
    return true;
  }
  return el instanceof HTMLElement && el.isContentEditable;
}
