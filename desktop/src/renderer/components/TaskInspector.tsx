import { useEffect, useState } from "react";
import { ExternalLink, Trash2, X } from "lucide-react";

import {
  displayTaskId,
  formatDateInputValue,
  formatTimeInputValue,
} from "../lib/tasks";
import type { Horizon, Priority, TaskChange, TaskStatus, TodoTask } from "../types";

interface TaskInspectorProps {
  task: TodoTask;
  longTermCandidates: TodoTask[];
  onClose: () => void;
  onSave: (taskId: string, changes: TaskChange[]) => Promise<void>;
  onDelete: (taskId: string) => Promise<void>;
}

const STATUSES: TaskStatus[] = ["Open", "Ready", "Started", "Blocked", "Review", "Done"];

export function TaskInspector({
  task,
  longTermCandidates,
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
  }, [task]);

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
            <label className="field-label">Parent Long-term Task</label>
            <select
              className="input"
              value={parentId}
              onChange={(e) => setParentId(e.target.value)}
            >
              <option value="">None</option>
              {longTermCandidates
                .filter((c) => c.id !== task.id)
                .map((c) => (
                  <option key={c.id} value={c.id}>
                    {displayTaskId(c)} · {c.title}
                  </option>
                ))}
            </select>
          </div>
        </div>

        <div className="field-group">
          <label className="field-label">Notes / Block Reason</label>
          <textarea
            className="input"
            rows={5}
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
