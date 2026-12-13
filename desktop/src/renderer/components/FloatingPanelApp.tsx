import { useMemo, useState } from "react";
import { Maximize2, Pin, PinOff, RefreshCw, Undo2, X } from "lucide-react";

import { useYatdStore } from "../hooks/useYatdStore";
import { collectDescendantIds, computeChildProgress, rankTasks } from "../lib/tasks";
import type { Project, TaskStatus, TodoTask } from "../types";
import { TaskContextMenu } from "./TaskContextMenu";
import { TaskRow } from "./TaskRow";

export function FloatingPanelApp() {
  const store = useYatdStore();
  const [scope, setScope] = useState<string>("today");
  const [alwaysOnTop, setAlwaysOnTop] = useState(true);
  const [input, setInput] = useState("");
  const [contextMenu, setContextMenu] = useState<{
    taskId: string;
    x: number;
    y: number;
  } | null>(null);

  const snapshot = store.snapshot;
  const projects = snapshot?.settings.projects ?? [];
  const dayStartHour = snapshot?.settings.dayStartHour ?? 4;
  const openTasks = snapshot?.open ?? [];
  const allTasks = useMemo(
    () => [...openTasks, ...(snapshot?.doneToday ?? [])],
    [openTasks, snapshot?.doneToday],
  );

  const projectMap = useMemo(() => {
    const map = new Map<string, Project>();
    for (const p of projects) map.set(p.dataSourceID, p);
    return map;
  }, [projects]);

  const progressMap = useMemo(() => computeChildProgress(allTasks), [allTasks]);
  const taskMap = useMemo(() => {
    const map = new Map<string, TodoTask>();
    for (const t of allTasks) map.set(t.id, t);
    return map;
  }, [allTasks]);

  const tasks = useMemo(() => {
    const ranked = rankTasks(openTasks, new Date(), dayStartHour);
    if (scope === "today") return ranked;
    if (scope === "reminders") {
      const reminderIds = new Set(
        projects
          .filter((p) => p.kind === "global" || p.kind === "personal")
          .map((p) => p.dataSourceID),
      );
      return ranked.filter((t) => t.projectId && reminderIds.has(t.projectId));
    }
    return ranked.filter((t) => t.projectId === scope);
  }, [openTasks, dayStartHour, scope, projects]);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const text = input.trim();
    if (!text) return;
    setInput("");
    const defaultProjectId =
      scope !== "today" && scope !== "reminders"
        ? scope
        : scope === "reminders"
          ? projects.find((p) => p.kind === "global")?.dataSourceID ?? null
          : null;
    await store.quickAdd({ text, defaultProjectId });
  };

  const handleStatusChange = (task: TodoTask, next: TaskStatus) => {
    if (next === "Done") {
      void store.completeTask(task.id);
    } else if (next === "Started") {
      void store.startTask(task.id);
    } else {
      void store.updateTask(task.id, [
        { type: "status", value: next },
        ...(task.done ? [{ type: "done" as const, value: false }] : []),
      ]);
    }
  };

  const handleMoveToProject = async (task: TodoTask, targetProjectId: string) => {
    await store.moveTask(task.id, targetProjectId);
  };

  const handleCreateAndMoveToProject = async (task: TodoTask, projectName: string) => {
    const prevIds = new Set(projects.map((p) => p.dataSourceID));
    const snap = await store.createProject(projectName);
    const nextProjects = snap?.settings.projects ?? [];
    const created =
      nextProjects.find((p) => !prevIds.has(p.dataSourceID)) ??
      nextProjects.find(
        (p) => p.name.trim().toLowerCase() === projectName.trim().toLowerCase(),
      );
    if (created) {
      await handleMoveToProject(task, created.dataSourceID);
    }
  };

  const menuTask = contextMenu ? taskMap.get(contextMenu.taskId) ?? null : null;

  return (
    <div className="panel-shell">
      <header className="panel-header">
        <select
          className="panel-select"
          value={scope}
          onChange={(e) => setScope(e.target.value)}
        >
          <option value="today">Today ({tasks.length})</option>
          <option value="reminders">Global + Personal</option>
          {projects.map((p) => (
            <option key={p.dataSourceID} value={p.dataSourceID}>
              {p.name}
            </option>
          ))}
        </select>

        <div style={{ display: "flex", gap: 4 }}>
          <button
            type="button"
            className="icon-btn"
            title="Sync now"
            onClick={() => void store.sync()}
          >
            <RefreshCw size={14} />
          </button>
          <button
            type="button"
            className="icon-btn"
            title={alwaysOnTop ? "Pinned on top" : "Not pinned"}
            onClick={() => {
              const next = !alwaysOnTop;
              setAlwaysOnTop(next);
              void window.yatd.setPanelAlwaysOnTop(next);
            }}
          >
            {alwaysOnTop ? <Pin size={14} /> : <PinOff size={14} />}
          </button>
          <button
            type="button"
            className="icon-btn"
            title="Open Full Board"
            onClick={() => void window.yatd.openBoard()}
          >
            <Maximize2 size={14} />
          </button>
        </div>
      </header>

      <div className="panel-scroll">
        {tasks.length === 0 ? (
          <div className="empty-state">All clear 🎉</div>
        ) : (
          tasks.slice(0, 8).map((t) => (
            <TaskRow
              key={t.id}
              task={t}
              compact
              project={t.projectId ? projectMap.get(t.projectId) : undefined}
              progress={progressMap.get(t.id)}
              parentTask={t.parentId ? taskMap.get(t.parentId) : undefined}
              showProjectBadge={scope === "today" || scope === "reminders"}
              dayStartHour={dayStartHour}
              onContextMenu={(e) => setContextMenu({ taskId: t.id, x: e.clientX, y: e.clientY })}
              onToggleDone={() =>
                t.done ? void store.reopenTask(t.id) : void store.completeTask(t.id)
              }
              onStart={() => void store.startTask(t.id)}
              onStatusChange={(next) => handleStatusChange(t, next)}
            />
          ))
        )}
      </div>

      <form className="quick-add-form" onSubmit={(e) => void handleSubmit(e)}>
        <input
          className="input"
          placeholder="Add task (@10:00 !h #g #p)…"
          value={input}
          onChange={(e) => setInput(e.target.value)}
        />
      </form>

      {store.toast && (
        <div className="toast-bar compact" role="status" aria-live="polite">
          <span className="toast-message">{store.toast.message}</span>
          <div className="toast-actions">
            {store.toast.canUndo && (
              <button
                type="button"
                className="btn toast-btn"
                disabled={store.isUndoing}
                onClick={() => void store.undo()}
              >
                <Undo2 size={12} />
                <span>Undo</span>
              </button>
            )}
            <button
              type="button"
              className="icon-btn"
              aria-label="Dismiss notification"
              onClick={store.dismissToast}
            >
              <X size={12} />
            </button>
          </div>
        </div>
      )}

      {menuTask && contextMenu && (
        <TaskContextMenu
          task={menuTask}
          projects={projects}
          subtaskCount={collectDescendantIds(menuTask.id, allTasks).size}
          x={contextMenu.x}
          y={contextMenu.y}
          onClose={() => setContextMenu(null)}
          onMoveToProject={handleMoveToProject}
          onCreateAndMoveToProject={handleCreateAndMoveToProject}
          onStatusChange={handleStatusChange}
          onToggleDone={(t) =>
            t.done ? void store.reopenTask(t.id) : void store.completeTask(t.id)
          }
          onStart={(t) => void store.startTask(t.id)}
          onDelete={(t) => void store.trashTask(t.id)}
        />
      )}
    </div>
  );
}
