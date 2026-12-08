import { useEffect, useMemo, useState } from "react";
import { CheckCircle2, Circle, ExternalLink, Trash2, X } from "lucide-react";

import {
  collectDescendantIds,
  displayTaskId,
  formatDateInputValue,
  formatTimeInputValue,
  statusCycleNext,
} from "../lib/tasks";
import type {
  Horizon,
  Priority,
  SubtaskOptions,
  TaskChange,
  TaskStatus,
  TodoTask,
} from "../types";

interface TaskInspectorProps {
  task: TodoTask;
  allTasks: TodoTask[];
  onSelectTask: (id: string) => void;
  onAddSubtask: (parentId: string, title: string, options?: SubtaskOptions) => Promise<void>;
  onToggleDone: (task: TodoTask) => void;
  onStatusChange: (task: TodoTask, next: TaskStatus) => void;
  onClose: () => void;
  onSave: (taskId: string, changes: TaskChange[]) => Promise<void>;
  onDelete: (taskId: string) => Promise<void>;
}

const STATUSES: TaskStatus[] = ["Open", "Ready", "Started", "Blocked", "Review", "Done"];

export function TaskInspector({
  task,
  allTasks,
  onSelectTask,
  onAddSubtask,
  onToggleDone,
  onStatusChange,
  onClose,
  onSave,
  onDelete,
}: TaskInspectorProps) {
  const [title, setTitle] = useState(task.title);
  const [horizon, setHorizon] = useState<Horizon>(task.horizon);
  const [status, setStatus] = useState<TaskStatus>(task.status);
  const [priority, setPriority] = useState<string>(task.priority ?? "");
  const [dueDate, setDueDate] = useState<string>(formatDateInputValue(task));
  const [plannedTime, setPlannedTime] = useState<string>(formatTimeInputValue(task.plannedStart));
  const [parentId, setParentId] = useState<string>(task.parentId ?? "");
  const [notes, setNotes] = useState<string>(task.notes ?? "");
  const [newSubtaskTitle, setNewSubtaskTitle] = useState("");
  const [newSubtaskReview, setNewSubtaskReview] = useState(false);
  const [addingSubtask, setAddingSubtask] = useState(false);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setTitle(task.title);
    setHorizon(task.horizon);
    setStatus(task.status);
    setPriority(task.priority ?? "");
    setDueDate(formatDateInputValue(task));
    setPlannedTime(formatTimeInputValue(task.plannedStart));
    setParentId(task.parentId ?? "");
    setNotes(task.notes ?? "");
    setNewSubtaskTitle("");
    setNewSubtaskReview(false);
  }, [task]);

  const parentCandidates = useMemo(() => {
    const blocked = collectDescendantIds(task.id, allTasks);
    blocked.add(task.id);
    return allTasks.filter(
      (c) =>
        !c.done &&
        !blocked.has(c.id) &&
        (!task.projectId || !c.projectId || c.projectId === task.projectId),
    );
  }, [allTasks, task.id, task.projectId]);

  const subtasks = useMemo(
    () => allTasks.filter((t) => t.parentId === task.id),
    [allTasks, task.id],
  );

  const handleAddSubtask = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newSubtaskTitle.trim();
    if (!trimmed) return;
    setAddingSubtask(true);
    try {
      await onAddSubtask(
        task.id,
        trimmed,
        newSubtaskReview ? { status: "Review" } : undefined,
      );
      setNewSubtaskTitle("");
    } finally {
      setAddingSubtask(false);
    }
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      const changes: TaskChange[] = [];
      if (title.trim() && title.trim() !== task.title) {
        changes.push({ type: "title", value: title.trim() });
      }
      if (horizon !== task.horizon) {
        changes.push({ type: "horizon", value: horizon });
      }
      if (status !== task.status) {
        changes.push({ type: "status", value: status });
        changes.push({ type: "done", value: status === "Done" });
      }
      const nextPri = (priority || null) as Priority | null;
      if (nextPri !== (task.priority ?? null)) {
        changes.push({ type: "priority", value: nextPri });
      }

      const oldDate = formatDateInputValue(task);
      if (dueDate !== oldDate) {
        if (!dueDate) {
          changes.push({ type: "date", value: null });
        } else {
          changes.push({ type: "date", value: { start: dueDate, end: null, hasTime: false } });
        }
      }

      const oldPlan = formatTimeInputValue(task.plannedStart);
      if (plannedTime !== oldPlan) {
        if (!plannedTime) {
          changes.push({ type: "plannedStart", value: null });
        } else {
          const [hh, mm] = plannedTime.split(":").map(Number);
          const d = dueDate ? new Date(`${dueDate}T00:00:00`) : new Date();
          d.setHours(hh ?? 9, mm ?? 0, 0, 0);
          changes.push({ type: "plannedStart", value: d.toISOString() });
        }
      }

      const nextParent = parentId || null;
      if (nextParent !== (task.parentId ?? null)) {
        changes.push({ type: "parentId", value: nextParent });
      }

      const nextNotes = notes.trim() ? notes.trim() : null;
      if (nextNotes !== (task.notes ?? null)) {
        changes.push({ type: "notes", value: nextNotes });
      }

      if (changes.length > 0) {
        await onSave(task.id, changes);
      }
      onClose();
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="inspector-backdrop" onClick={onClose}>
      <div className="inspector-drawer" onClick={(e) => e.stopPropagation()}>
        <div className="column-head">
          <h2>Edit · {displayTaskId(task)}</h2>
          <div style={{ display: "flex", gap: 4 }}>
            {task.url && (
              <button
                type="button"
                className="icon-btn"
                title="Open in Notion"
                onClick={() => {
                  if (task.url) void window.yatd.openExternal(task.url);
                }}
              >
                <ExternalLink size={15} />
              </button>
            )}
            <button type="button" className="icon-btn" onClick={onClose}>
              <X size={16} />
            </button>
          </div>
        </div>

        <div className="field-group">
          <label className="field-label">Title</label>
          <input className="input" value={title} onChange={(e) => setTitle(e.target.value)} />
        </div>

        <div className="field-row">
          <div className="field-group">
            <label className="field-label">Horizon</label>
            <select
              className="input"
              value={horizon}
              onChange={(e) => setHorizon(e.target.value as Horizon)}
            >
              <option value="Daily">Daily (1-day)</option>
              <option value="Long-term">Long-term</option>
            </select>
          </div>

          <div className="field-group">
            <label className="field-label">Status</label>
            <select
              className="input"
              value={status}
              onChange={(e) => setStatus(e.target.value as TaskStatus)}
            >
              {STATUSES.map((s) => (
                <option key={s} value={s}>
                  {s}
                </option>
              ))}
            </select>
          </div>
        </div>

        <div className="field-row">
          <div className="field-group">
            <label className="field-label">Priority</label>
            <select
              className="input"
              value={priority}
              onChange={(e) => setPriority(e.target.value)}
            >
              <option value="">None</option>
              <option value="High">High</option>
              <option value="Medium">Medium</option>
              <option value="Low">Low</option>
            </select>
          </div>

          <div className="field-group">
            <label className="field-label">Due Date</label>
            <input
              type="date"
              className="input"
              value={dueDate}
              onChange={(e) => setDueDate(e.target.value)}
            />
          </div>
        </div>

        <div className="field-row">
          <div className="field-group">
            <label className="field-label">Plan Start Time</label>
            <input
              type="time"
              className="input"
              value={plannedTime}
              onChange={(e) => setPlannedTime(e.target.value)}
            />
          </div>

          <div className="field-group">
            <label className="field-label">Parent Task</label>
            <select
              className="input"
              value={parentId}
              onChange={(e) => setParentId(e.target.value)}
            >
              <option value="">None</option>
              {parentCandidates.map((c) => (
                <option key={c.id} value={c.id}>
                  {displayTaskId(c)} · {c.title}
                </option>
              ))}
            </select>
          </div>
        </div>

        <div className="field-group">
          <label className="field-label">Subtasks ({subtasks.length})</label>
          {subtasks.length > 0 && (
            <div className="inspector-subtasks">
              {subtasks.map((sub) => (
                <div key={sub.id} className="inspector-subtask-row">
                  <button
                    type="button"
                    className={`task-check ${sub.done ? "done" : ""}`}
                    title={sub.done ? "Reopen subtask" : "Complete subtask"}
                    onClick={() => onToggleDone(sub)}
                  >
                    {sub.done ? <CheckCircle2 size={15} /> : <Circle size={15} />}
                  </button>
                  <button
                    type="button"
                    className={`inspector-subtask-title ${sub.done ? "done" : ""}`}
                    title={sub.title}
                    onClick={() => onSelectTask(sub.id)}
                  >
                    {displayTaskId(sub)} · {sub.title}
                  </button>
                  <button
                    type="button"
                    className={`chip clickable status-${sub.status}`}
                    title="Click to cycle status"
                    onClick={() => onStatusChange(sub, statusCycleNext(sub.status))}
                  >
                    {sub.status}
                  </button>
                </div>
              ))}
            </div>
          )}
          <form className="subtask-inline-form" onSubmit={(e) => void handleAddSubtask(e)}>
            <input
              className="input"
              placeholder="Add subtask…"
              value={newSubtaskTitle}
              disabled={addingSubtask}
              onChange={(e) => setNewSubtaskTitle(e.target.value)}
            />
            <button
              type="button"
              className={`pill-tab ${newSubtaskReview ? "active" : ""}`}
              title="Mark subtask as Review (needs confirmation)"
              onClick={() => setNewSubtaskReview((v) => !v)}
            >
              Confirm
            </button>
            <button
              type="submit"
              className="btn"
              disabled={addingSubtask || !newSubtaskTitle.trim()}
            >
              Add
            </button>
          </form>
        </div>

        <div className="field-group">
          <label className="field-label">Notes / Block Reason</label>
          <textarea
            className="input"
            rows={4}
            value={notes}
            onChange={(e) => setNotes(e.target.value)}
            placeholder="Context, links, or what's blocking this task…"
          />
        </div>

        <div style={{ display: "flex", justifyContent: "space-between", marginTop: "auto" }}>
          <button
            type="button"
            className="btn btn-danger"
            onClick={() => {
              void onDelete(task.id).then(onClose);
            }}
          >
            <Trash2 size={14} /> Trash
          </button>
          <div style={{ display: "flex", gap: 8 }}>
            <button type="button" className="btn" onClick={onClose}>
              Cancel
            </button>
            <button
              type="button"
              className="btn btn-primary"
              disabled={saving}
              onClick={() => void handleSave()}
            >
              {saving ? "Saving…" : "Save"}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
