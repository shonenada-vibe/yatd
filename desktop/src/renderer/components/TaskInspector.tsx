import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  ArrowUpRight,
  Bot,
  Check,
  CheckCircle2,
  Circle,
  Copy,
  ExternalLink,
  Trash2,
  X,
} from "lucide-react";

import { MarkdownView } from "./MarkdownView";

import {
  collectDescendantIds,
  displayTaskId,
  formatDateInputValue,
  formatTimeInputValue,
  statusCycleNext,
} from "../lib/tasks";
import type {
  AgentSession,
  Priority,
  SubtaskOptions,
  TaskChange,
  TaskStatus,
  TodoTask,
} from "../types";

interface TaskInspectorProps {
  task: TodoTask;
  allTasks: TodoTask[];
  defaultMachine?: string | null;
  onSelectTask: (id: string) => void;
  onAddSubtask: (parentId: string, title: string, options?: SubtaskOptions) => Promise<void>;
  onAttachAgent: (taskId: string, session: AgentSession) => Promise<void>;
  onDetachAgent: (
    taskId: string,
    filter: { sessionId?: string; agent?: string },
  ) => Promise<void>;
  onToggleDone: (task: TodoTask) => void;
  onStatusChange: (task: TodoTask, next: TaskStatus) => void;
  onClose: () => void;
  onSave: (taskId: string, changes: TaskChange[]) => Promise<void>;
  onDelete: (taskId: string) => Promise<void>;
}

const STATUSES: TaskStatus[] = ["Open", "Ready", "Started", "Blocked", "Review", "Done"];
const INSPECTOR_WIDTH_PCT_KEY = "yatd.inspectorWidthPct";
const DEFAULT_INSPECTOR_WIDTH_PCT = 80;
const MIN_INSPECTOR_WIDTH_PX = 420;
const MAX_INSPECTOR_WIDTH_PCT = 95;

function clampInspectorWidthPct(pct: number): number {
  const minPct =
    typeof window !== "undefined" && window.innerWidth > 0
      ? Math.min(MAX_INSPECTOR_WIDTH_PCT, (MIN_INSPECTOR_WIDTH_PX / window.innerWidth) * 100)
      : 35;
  const clamped = Math.max(minPct, Math.min(MAX_INSPECTOR_WIDTH_PCT, pct));
  return Math.round(clamped * 10) / 10;
}

export function TaskInspector({
  task,
  allTasks,
  defaultMachine,
  onSelectTask,
  onAddSubtask,
  onAttachAgent,
  onDetachAgent,
  onToggleDone,
  onStatusChange,
  onClose,
  onSave,
  onDelete,
}: TaskInspectorProps) {
  const [title, setTitle] = useState(task.title);
  const [status, setStatus] = useState<TaskStatus>(task.status);
  const [priority, setPriority] = useState<string>(task.priority ?? "");
  const [dueDate, setDueDate] = useState<string>(formatDateInputValue(task));
  const [plannedTime, setPlannedTime] = useState<string>(formatTimeInputValue(task.plannedStart));
  const [parentId, setParentId] = useState<string>(task.parentId ?? "");
  const [notes, setNotes] = useState<string>(task.notes ?? "");
  const [notesMode, setNotesMode] = useState<"preview" | "edit">(() =>
    task.notes?.trim() ? "preview" : "edit",
  );
  const [newSubtaskTitle, setNewSubtaskTitle] = useState("");
  const [newSubtaskReview, setNewSubtaskReview] = useState(false);
  const [addingSubtask, setAddingSubtask] = useState(false);
  const [newAgentName, setNewAgentName] = useState("");
  const [newSessionId, setNewSessionId] = useState("");
  const [newModel, setNewModel] = useState("");
  const [newMachine, setNewMachine] = useState(defaultMachine ?? "");
  const [attachingAgent, setAttachingAgent] = useState(false);
  const [copiedSessionKey, setCopiedSessionKey] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [drawerWidthPct, setDrawerWidthPct] = useState<number>(() => {
    try {
      const saved = Number(window.localStorage.getItem(INSPECTOR_WIDTH_PCT_KEY));
      if (Number.isFinite(saved) && saved > 0) {
        return clampInspectorWidthPct(saved);
      }
    } catch {
      // Ignore storage errors
    }
    return clampInspectorWidthPct(DEFAULT_INSPECTOR_WIDTH_PCT);
  });
  const [isResizing, setIsResizing] = useState(false);
  const drawerRef = useRef<HTMLDivElement | null>(null);
  const notesRef = useRef<HTMLTextAreaElement | null>(null);
  const backdropMouseDownRef = useRef(false);

  useEffect(() => {
    try {
      window.localStorage.setItem(INSPECTOR_WIDTH_PCT_KEY, String(drawerWidthPct));
    } catch {
      // Ignore storage errors
    }
  }, [drawerWidthPct]);

  useLayoutEffect(() => {
    if (notesMode !== "edit") return;
    const el = notesRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.max(el.scrollHeight + 2, 140)}px`;
  }, [notes, drawerWidthPct, task.id, notesMode]);

  const handleResizeStart = (e: React.MouseEvent<HTMLDivElement>) => {
    e.preventDefault();
    e.stopPropagation();
    const startX = e.clientX;
    const viewportWidth = window.innerWidth || 1;
    const startWidthPx =
      drawerRef.current?.getBoundingClientRect().width ?? (viewportWidth * drawerWidthPct) / 100;
    setIsResizing(true);

    const onMouseMove = (moveEvent: MouseEvent) => {
      const delta = startX - moveEvent.clientX;
      const nextPct = ((startWidthPx + delta) / (window.innerWidth || viewportWidth)) * 100;
      setDrawerWidthPct(clampInspectorWidthPct(nextPct));
    };

    const onMouseUp = () => {
      setIsResizing(false);
      window.removeEventListener("mousemove", onMouseMove);
      window.removeEventListener("mouseup", onMouseUp);
    };

    window.addEventListener("mousemove", onMouseMove);
    window.addEventListener("mouseup", onMouseUp);
  };

  useEffect(() => {
    setTitle(task.title);
    setStatus(task.status);
    setPriority(task.priority ?? "");
    setDueDate(formatDateInputValue(task));
    setPlannedTime(formatTimeInputValue(task.plannedStart));
    setParentId(task.parentId ?? "");
    setNotes(task.notes ?? "");
    setNewSubtaskTitle("");
    setNewSubtaskReview(false);
    setNewAgentName("");
    setNewSessionId("");
    setNewModel("");
    setNewMachine(defaultMachine ?? "");
    setCopiedSessionKey(null);
  }, [task, defaultMachine]);

  useEffect(() => {
    setNotesMode(task.notes?.trim() ? "preview" : "edit");
  }, [task.id]);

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

  const selectedParentTask = useMemo(
    () => (parentId ? allTasks.find((t) => t.id === parentId) ?? null : null),
    [allTasks, parentId],
  );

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

  const handleAttachAgent = async (e: React.FormEvent) => {
    e.preventDefault();
    const agent = newAgentName.trim();
    const sessionId = newSessionId.trim();
    if (!agent || !sessionId) return;
    setAttachingAgent(true);
    try {
      await onAttachAgent(task.id, {
        agent,
        sessionId,
        machine: newMachine.trim() || null,
        model: newModel.trim() || null,
      });
      setNewAgentName("");
      setNewSessionId("");
      setNewModel("");
    } finally {
      setAttachingAgent(false);
    }
  };

  const handleCopySession = (session: AgentSession) => {
    const key = `${session.agent}:${session.sessionId}`;
    void navigator.clipboard.writeText(session.sessionId).then(() => {
      setCopiedSessionKey(key);
      window.setTimeout(() => {
        setCopiedSessionKey((prev) => (prev === key ? null : prev));
      }, 1500);
    });
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      const changes: TaskChange[] = [];
      if (title.trim() && title.trim() !== task.title) {
        changes.push({ type: "title", value: title.trim() });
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
    <div
      className="inspector-backdrop"
      onMouseDown={(e) => {
        backdropMouseDownRef.current = e.target === e.currentTarget;
      }}
      onClick={(e) => {
        if (backdropMouseDownRef.current && e.target === e.currentTarget) {
          onClose();
        }
        backdropMouseDownRef.current = false;
      }}
    >
      <div
        ref={drawerRef}
        className="inspector-drawer"
        style={{ width: `${drawerWidthPct}%` }}
        onClick={(e) => e.stopPropagation()}
      >
        <div
          className={`inspector-resize-handle ${isResizing ? "dragging" : ""}`}
          title="Drag to resize sidebar (double-click to reset to 80%)"
          onMouseDown={handleResizeStart}
          onDoubleClick={(e) => {
            e.stopPropagation();
            setDrawerWidthPct(clampInspectorWidthPct(DEFAULT_INSPECTOR_WIDTH_PCT));
          }}
        />

        <div className="inspector-header">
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
        </div>

        <div className="inspector-body">
          <div className="field-group">
            <label className="field-label">Title</label>
            <input className="input" value={title} onChange={(e) => setTitle(e.target.value)} />
          </div>

          <div className="field-row">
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
          </div>

          <div className="field-row">
            <div className="field-group">
              <label className="field-label">Due Date</label>
              <input
                type="date"
                className="input"
                value={dueDate}
                onChange={(e) => setDueDate(e.target.value)}
              />
            </div>

            <div className="field-group">
              <label className="field-label">Plan Start Time</label>
              <input
                type="time"
                className="input"
                value={plannedTime}
                onChange={(e) => setPlannedTime(e.target.value)}
              />
            </div>
          </div>

          <div className="field-group">
            <label className="field-label">Parent Task</label>
            <div className="parent-select-row">
              <select
                className="input"
                value={parentId}
                onChange={(e) => setParentId(e.target.value)}
              >
                <option value="">None</option>
                {selectedParentTask &&
                  !parentCandidates.some((c) => c.id === selectedParentTask.id) && (
                    <option value={selectedParentTask.id}>
                      {displayTaskId(selectedParentTask)} · {selectedParentTask.title}
                    </option>
                  )}
                {parentCandidates.map((c) => (
                  <option key={c.id} value={c.id}>
                    {displayTaskId(c)} · {c.title}
                  </option>
                ))}
              </select>
              {selectedParentTask && (
                <button
                  type="button"
                  className="btn parent-jump-btn"
                  title={`Jump to parent task: ${displayTaskId(selectedParentTask)} · ${selectedParentTask.title}`}
                  onClick={() => onSelectTask(selectedParentTask.id)}
                >
                  <ArrowUpRight size={14} />
                  <span>Jump</span>
                </button>
              )}
            </div>
          </div>

          <div className="field-group">
            <div className="inspector-notes-head">
              <label className="field-label">Notes / Block Reason</label>
              <div className="notes-mode-tabs">
                <button
                  type="button"
                  className={`pill-tab ${notesMode === "preview" ? "active" : ""}`}
                  onClick={() => setNotesMode("preview")}
                >
                  Preview
                </button>
                <button
                  type="button"
                  className={`pill-tab ${notesMode === "edit" ? "active" : ""}`}
                  onClick={() => setNotesMode("edit")}
                >
                  Edit
                </button>
              </div>
            </div>
            {notesMode === "preview" ? (
              <div
                className="inspector-notes-preview"
                title="Double-click to edit notes"
                onDoubleClick={(e) => {
                  if ((e.target as HTMLElement).closest("a")) return;
                  setNotesMode("edit");
                }}
              >
                {notes.trim() ? (
                  <MarkdownView
                    content={notes}
                    onOpenLink={(url) => void window.yatd.openExternal(url)}
                  />
                ) : (
                  <span className="inspector-notes-empty">
                    No notes yet — click Edit to add Markdown notes…
                  </span>
                )}
              </div>
            ) : (
              <textarea
                ref={notesRef}
                className="input inspector-notes-textarea"
                rows={5}
                value={notes}
                onChange={(e) => setNotes(e.target.value)}
                placeholder="Context, links, or Markdown notes…"
              />
            )}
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
          <label className="field-label">
            Agent Sessions ({task.agentSessions?.length ?? 0})
          </label>
          {task.agentSessions && task.agentSessions.length > 0 && (
            <div className="inspector-sessions">
              {task.agentSessions.map((sess) => {
                const key = `${sess.agent}:${sess.sessionId}`;
                return (
                  <div key={key} className="inspector-session-row">
                    <div className="inspector-session-main">
                      <div className="inspector-session-top">
                        <span className="chip agent-chip">
                          <Bot size={11} />
                          {sess.agent}
                        </span>
                        {sess.model && <span className="chip">{sess.model}</span>}
                        {sess.machine && <span className="chip">{sess.machine}</span>}
                      </div>
                      <code className="inspector-session-id" title={sess.sessionId}>
                        {sess.sessionId}
                      </code>
                    </div>
                    <button
                      type="button"
                      className="icon-btn"
                      title="Copy session ID"
                      onClick={() => handleCopySession(sess)}
                    >
                      {copiedSessionKey === key ? <Check size={13} /> : <Copy size={13} />}
                    </button>
                    <button
                      type="button"
                      className="icon-btn"
                      title="Detach agent session"
                      onClick={() =>
                        void onDetachAgent(task.id, {
                          agent: sess.agent,
                          sessionId: sess.sessionId,
                        })
                      }
                    >
                      <X size={13} />
                    </button>
                  </div>
                );
              })}
            </div>
          )}
          <form className="session-attach-form" onSubmit={(e) => void handleAttachAgent(e)}>
            <div className="field-row">
              <input
                className="input"
                placeholder="Agent (e.g. codex)"
                value={newAgentName}
                disabled={attachingAgent}
                onChange={(e) => setNewAgentName(e.target.value)}
              />
              <input
                className="input"
                placeholder="Session / Thread ID"
                value={newSessionId}
                disabled={attachingAgent}
                onChange={(e) => setNewSessionId(e.target.value)}
              />
            </div>
            <div className="session-attach-second-row">
              <input
                className="input"
                placeholder="Model (optional)"
                value={newModel}
                disabled={attachingAgent}
                onChange={(e) => setNewModel(e.target.value)}
              />
              <input
                className="input"
                placeholder="Machine"
                value={newMachine}
                disabled={attachingAgent}
                onChange={(e) => setNewMachine(e.target.value)}
              />
              <button
                type="submit"
                className="btn"
                disabled={attachingAgent || !newAgentName.trim() || !newSessionId.trim()}
              >
                Attach
              </button>
            </div>
          </form>
        </div>

        </div>

        <div className="inspector-footer">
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
