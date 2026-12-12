import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  Check,
  CheckCircle2,
  ChevronRight,
  Circle,
  ExternalLink,
  FolderInput,
  FolderPlus,
  ListPlus,
  Pencil,
  Play,
  Trash2,
} from "lucide-react";

import type { Project, TaskStatus, TodoTask } from "../types";

const STATUSES: TaskStatus[] = ["Open", "Ready", "Started", "Blocked", "Review", "Done"];

interface TaskContextMenuProps {
  task: TodoTask;
  projects: Project[];
  subtaskCount: number;
  x: number;
  y: number;
  onClose: () => void;
  onMoveToProject: (task: TodoTask, targetProjectId: string) => Promise<void>;
  onCreateAndMoveToProject: (task: TodoTask, projectName: string) => Promise<void>;
  onStatusChange: (task: TodoTask, next: TaskStatus) => void;
  onToggleDone: (task: TodoTask) => void;
  onStart?: (task: TodoTask) => void;
  onInspect?: (task: TodoTask) => void;
  onAddSubtask?: (task: TodoTask) => void;
  onDelete: (task: TodoTask) => void;
}

export function TaskContextMenu({
  task,
  projects,
  subtaskCount,
  x,
  y,
  onClose,
  onMoveToProject,
  onCreateAndMoveToProject,
  onStatusChange,
  onToggleDone,
  onStart,
  onInspect,
  onAddSubtask,
  onDelete,
}: TaskContextMenuProps) {
  const menuRef = useRef<HTMLDivElement | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number }>({ left: x, top: y });
  const [openSubmenu, setOpenSubmenu] = useState<"move" | "status" | null>(null);
  const [flipSubmenuLeft, setFlipSubmenuLeft] = useState(false);
  const [creatingProject, setCreatingProject] = useState(false);
  const [newProjectName, setNewProjectName] = useState("");
  const [busy, setBusy] = useState(false);

  useLayoutEffect(() => {
    const el = menuRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const pad = 8;
    const left = Math.max(pad, Math.min(x, window.innerWidth - rect.width - pad));
    const top = Math.max(pad, Math.min(y, window.innerHeight - rect.height - pad));
    setPos({ left, top });
    setFlipSubmenuLeft(left + rect.width + 230 > window.innerWidth - pad);
  }, [x, y]);

  useEffect(() => {
    const handleMouseDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        onClose();
      }
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        onClose();
      }
    };
    const handleBlur = () => onClose();
    const handleScroll = (e: Event) => {
      if (menuRef.current && e.target instanceof Node && menuRef.current.contains(e.target)) {
        return;
      }
      onClose();
    };

    window.addEventListener("mousedown", handleMouseDown, true);
    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("blur", handleBlur);
    window.addEventListener("scroll", handleScroll, true);
    return () => {
      window.removeEventListener("mousedown", handleMouseDown, true);
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("blur", handleBlur);
      window.removeEventListener("scroll", handleScroll, true);
    };
  }, [onClose]);

  const regularProjects = projects
    .filter((p) => p.kind !== "global" && p.kind !== "personal")
    .slice()
    .sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }));
  const specialProjects = projects.filter((p) => p.kind === "global" || p.kind === "personal");

  const handleSelectProject = async (targetProjectId: string) => {
    if (busy || targetProjectId === task.projectId) return;
    setBusy(true);
    try {
      await onMoveToProject(task, targetProjectId);
      onClose();
    } finally {
      setBusy(false);
    }
  };

  const handleCreateProjectSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newProjectName.trim();
    if (!trimmed || busy) return;
    setBusy(true);
    try {
      await onCreateAndMoveToProject(task, trimmed);
      onClose();
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      ref={menuRef}
      className="context-menu"
      style={{ left: pos.left, top: pos.top }}
      role="menu"
      onClick={(e) => e.stopPropagation()}
      onContextMenu={(e) => e.preventDefault()}
    >
      <div
        className="context-submenu-wrap"
        onMouseEnter={() => setOpenSubmenu("move")}
      >
        <button
          type="button"
          className={`context-menu-item ${openSubmenu === "move" ? "active" : ""}`}
          onClick={() => setOpenSubmenu((prev) => (prev === "move" ? null : "move"))}
        >
          <span className="context-menu-left">
            <FolderInput size={14} />
            <span>Move to Project</span>
          </span>
          <ChevronRight size={13} className="context-menu-chevron" />
        </button>

        {openSubmenu === "move" && (
          <div className={`context-submenu ${flipSubmenuLeft ? "flip-left" : ""}`} role="menu">
            {subtaskCount > 0 && (
              <div className="context-menu-hint">
                Moves with {subtaskCount} subtask{subtaskCount === 1 ? "" : "s"}
              </div>
            )}

            <div className="context-submenu-scroll">
              {regularProjects.map((p) => {
                const isCurrent = p.dataSourceID === task.projectId;
                return (
                  <button
                    key={p.dataSourceID}
                    type="button"
                    className={`context-menu-item ${isCurrent ? "disabled" : ""}`}
                    disabled={isCurrent || busy}
                    onClick={() => void handleSelectProject(p.dataSourceID)}
                  >
                    <span className="context-menu-left">
                      <span className="context-check-slot">
                        {isCurrent && <Check size={13} />}
                      </span>
                      <span className="context-item-label">{p.name}</span>
                    </span>
                  </button>
                );
              })}

              {regularProjects.length > 0 && specialProjects.length > 0 && (
                <div className="context-menu-sep" />
              )}

              {specialProjects.map((p) => {
                const isCurrent = p.dataSourceID === task.projectId;
                return (
                  <button
                    key={p.dataSourceID}
                    type="button"
                    className={`context-menu-item ${isCurrent ? "disabled" : ""}`}
                    disabled={isCurrent || busy}
                    onClick={() => void handleSelectProject(p.dataSourceID)}
                  >
                    <span className="context-menu-left">
                      <span className="context-check-slot">
                        {isCurrent && <Check size={13} />}
                      </span>
                      <span className="context-item-label">{p.name}</span>
                    </span>
                  </button>
                );
              })}
            </div>

            <div className="context-menu-sep" />

            {creatingProject ? (
              <form
                className="context-new-project-form"
                onSubmit={(e) => void handleCreateProjectSubmit(e)}
              >
                <input
                  className="input"
                  autoFocus
                  placeholder="New project name…"
                  value={newProjectName}
                  disabled={busy}
                  onChange={(e) => setNewProjectName(e.target.value)}
                />
                <button
                  type="submit"
                  className="btn btn-primary"
                  disabled={busy || !newProjectName.trim()}
                >
                  {busy ? "Moving…" : "Create & Move"}
                </button>
              </form>
            ) : (
              <button
                type="button"
                className="context-menu-item"
                disabled={busy}
                onClick={() => setCreatingProject(true)}
              >
                <span className="context-menu-left">
                  <FolderPlus size={14} />
                  <span>New Project…</span>
                </span>
              </button>
            )}
          </div>
        )}
      </div>

      <div
        className="context-submenu-wrap"
        onMouseEnter={() => setOpenSubmenu("status")}
      >
        <button
          type="button"
          className={`context-menu-item ${openSubmenu === "status" ? "active" : ""}`}
          onClick={() => setOpenSubmenu((prev) => (prev === "status" ? null : "status"))}
        >
          <span className="context-menu-left">
            <Circle size={14} />
            <span>Set Status</span>
          </span>
          <ChevronRight size={13} className="context-menu-chevron" />
        </button>

        {openSubmenu === "status" && (
          <div className={`context-submenu ${flipSubmenuLeft ? "flip-left" : ""}`} role="menu">
            {STATUSES.map((s) => {
              const isCurrent = task.status === s;
              return (
                <button
                  key={s}
                  type="button"
                  className="context-menu-item"
                  onClick={() => {
                    onStatusChange(task, s);
                    onClose();
                  }}
                >
                  <span className="context-menu-left">
                    <span className="context-check-slot">
                      {isCurrent && <Check size={13} />}
                    </span>
                    <span>{s}</span>
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </div>

      <div className="context-menu-sep" />

      {onInspect && (
        <button
          type="button"
          className="context-menu-item"
          onMouseEnter={() => setOpenSubmenu(null)}
          onClick={() => {
            onInspect(task);
            onClose();
          }}
        >
          <span className="context-menu-left">
            <Pencil size={14} />
            <span>Edit Details</span>
          </span>
        </button>
      )}

      {!task.done && !task.startedAt && onStart && (
        <button
          type="button"
          className="context-menu-item"
          onMouseEnter={() => setOpenSubmenu(null)}
          onClick={() => {
            onStart(task);
            onClose();
          }}
        >
          <span className="context-menu-left">
            <Play size={14} />
            <span>Start Task</span>
          </span>
        </button>
      )}

      <button
        type="button"
        className="context-menu-item"
        onMouseEnter={() => setOpenSubmenu(null)}
        onClick={() => {
          onToggleDone(task);
          onClose();
        }}
      >
        <span className="context-menu-left">
          <CheckCircle2 size={14} />
          <span>{task.done ? "Reopen Task" : "Mark Done"}</span>
        </span>
      </button>

      {!task.done && onAddSubtask && (
        <button
          type="button"
          className="context-menu-item"
          onMouseEnter={() => setOpenSubmenu(null)}
          onClick={() => {
            onAddSubtask(task);
            onClose();
          }}
        >
          <span className="context-menu-left">
            <ListPlus size={14} />
            <span>Add Subtask</span>
          </span>
        </button>
      )}

      {task.url && (
        <button
          type="button"
          className="context-menu-item"
          onMouseEnter={() => setOpenSubmenu(null)}
          onClick={() => {
            if (task.url) void window.yatd.openExternal(task.url);
            onClose();
          }}
        >
          <span className="context-menu-left">
            <ExternalLink size={14} />
            <span>Open in Notion</span>
          </span>
        </button>
      )}

      <div className="context-menu-sep" />

      <button
        type="button"
        className="context-menu-item danger"
        onMouseEnter={() => setOpenSubmenu(null)}
        onClick={() => {
          onDelete(task);
          onClose();
        }}
      >
        <span className="context-menu-left">
          <Trash2 size={14} />
          <span>Delete Task</span>
        </span>
      </button>
    </div>
  );
}
