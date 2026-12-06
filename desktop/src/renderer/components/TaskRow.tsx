import { CheckCircle2, Circle, ExternalLink, Play, Scissors } from "lucide-react";

import {
  Bucket,
  displayTaskId,
  formatShortTime,
  statusCycleNext,
  taskBucket,
} from "../lib/tasks";
import type { Project, TaskStatus, TodoTask } from "../types";

interface TaskRowProps {
  task: TodoTask;
  project?: Project;
  progress?: { done: number; total: number };
  showProjectBadge?: boolean;
  selected?: boolean;
  compact?: boolean;
  dayStartHour?: number;
  onSelect?: () => void;
  onToggleDone: () => void;
  onStart: () => void;
  onStatusChange: (status: TaskStatus) => void;
  onSlice?: (title: string) => void;
}

export function TaskRow({
  task,
  project,
  progress,
  showProjectBadge,
  selected,
  compact,
  dayStartHour = 4,
  onSelect,
  onToggleDone,
  onStart,
  onStatusChange,
  onSlice,
}: TaskRowProps) {
  const bucket = taskBucket(task, new Date(), dayStartHour);
  const canStart = !task.done && task.repeat == null && !task.startedAt;
  const priClass =
    task.priority === "High" ? "high" : task.priority === "Medium" ? "medium" : "";

  return (
    <div
      className={`task-row ${task.done ? "done" : ""} ${selected ? "selected" : ""}`}
      onClick={onSelect}
    >
      <button
        type="button"
        className={`task-check ${task.done ? "done" : priClass}`}
        title={task.done ? "Reopen task" : "Complete task"}
        onClick={(e) => {
          e.stopPropagation();
          onToggleDone();
        }}
      >
        {task.done ? <CheckCircle2 size={17} /> : <Circle size={17} />}
      </button>

      <div className="task-body">
        <div className="task-title-line">
          <span className="task-title">{task.title}</span>
        </div>

        <div className="task-meta">
          <span className="chip">{displayTaskId(task)}</span>
          <button
            type="button"
            className={`chip clickable status-${task.status}`}
            title="Click to cycle status"
            onClick={(e) => {
              e.stopPropagation();
              onStatusChange(statusCycleNext(task.status));
            }}
          >
            {task.status}
          </button>

          {showProjectBadge && project && <span className="chip">{project.name}</span>}

          {bucket === Bucket.Overdue && <span className="chip overdue">Overdue</span>}

          {task.date?.hasTime && (
            <span>
              @{formatShortTime(task.date.start)}
              {task.date.end ? `–${formatShortTime(task.date.end)}` : ""}
            </span>
          )}

          {task.plannedStart && !task.date?.hasTime && (
            <span>Plan {formatShortTime(task.plannedStart)}</span>
          )}

          {task.startedAt && !task.done && <span>▶ {formatShortTime(task.startedAt)}</span>}

          {task.repeat && <span>↻ {task.repeat}</span>}

          {progress && (
            <span className="chip">
              {progress.done}/{progress.total} daily
            </span>
          )}
        </div>

        {progress && progress.total > 0 && (
          <div className="progress-track">
            <div
              className="progress-fill"
              style={{ width: `${Math.round((progress.done / progress.total) * 100)}%` }}
            />
          </div>
        )}

        {!compact && task.notes && (
          <div className="task-meta" style={{ fontStyle: "italic" }}>
            {task.notes.length > 90 ? `${task.notes.slice(0, 89)}…` : task.notes}
          </div>
        )}
      </div>

      <div style={{ display: "flex", alignItems: "center", gap: 2 }}>
        {onSlice && !task.done && task.horizon === "Long-term" && (
          <button
            type="button"
            className="icon-btn"
            title="Plan a 1-day slice for Today"
            onClick={(e) => {
              e.stopPropagation();
              onSlice(task.title);
            }}
          >
            <Scissors size={14} />
          </button>
        )}

        {canStart && (
          <button
            type="button"
            className="icon-btn"
            title="Start working"
            onClick={(e) => {
              e.stopPropagation();
              onStart();
            }}
          >
            <Play size={14} />
          </button>
        )}

        {!compact && task.url && (
          <button
            type="button"
            className="icon-btn"
            title="Open in Notion"
            onClick={(e) => {
              e.stopPropagation();
              if (task.url) void window.yatd.openExternal(task.url);
            }}
          >
            <ExternalLink size={13} />
          </button>
        )}
      </div>
    </div>
  );
}
