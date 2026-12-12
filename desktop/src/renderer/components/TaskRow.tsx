import {
  Bot,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Circle,
  ExternalLink,
  ListPlus,
  Play,
} from "lucide-react";

import {
  Bucket,
  ChildProgress,
  displayTaskId,
  formatFullDate,
  formatFullDateTime,
  formatRelativeDate,
  formatRelativeDateTime,
  formatRelativeTimeRange,
  statusCycleNext,
  summarizeAgentSessions,
  taskBucket,
} from "../lib/tasks";
import type { Project, TaskStatus, TodoTask } from "../types";

interface TaskRowProps {
  task: TodoTask;
  project?: Project;
  progress?: ChildProgress;
  parentTask?: TodoTask;
  isSubtask?: boolean;
  hasChildren?: boolean;
  expanded?: boolean;
  onToggleExpand?: () => void;
  showProjectBadge?: boolean;
  selected?: boolean;
  compact?: boolean;
  dayStartHour?: number;
  onSelect?: () => void;
  onContextMenu?: (e: React.MouseEvent<HTMLDivElement>) => void;
  onToggleDone: () => void;
  onStart: () => void;
  onStatusChange: (status: TaskStatus) => void;
  onAddSubtask?: () => void;
}

export function TaskRow({
  task,
  project,
  progress,
  parentTask,
  isSubtask,
  hasChildren,
  expanded,
  onToggleExpand,
  showProjectBadge,
  selected,
  compact,
  dayStartHour = 4,
  onSelect,
  onContextMenu,
  onToggleDone,
  onStart,
  onStatusChange,
  onAddSubtask,
}: TaskRowProps) {
  const now = new Date();
  const bucket = taskBucket(task, now, dayStartHour);
  const canStart = !task.done && task.repeat == null && !task.startedAt;
  const agentSummary = summarizeAgentSessions(task.agentSessions);
  const dueDateLabel =
    task.date && !task.date.hasTime ? formatRelativeDate(task.date.start, false, now) : null;
  const priClass =
    task.priority === "High" ? "high" : task.priority === "Medium" ? "medium" : "";

  return (
    <div
      className={`task-row ${isSubtask ? "subtask-row" : ""} ${task.done ? "done" : ""} ${selected ? "selected" : ""}`}
      onClick={onSelect}
      onContextMenu={(e) => {
        if (onContextMenu) {
          e.preventDefault();
          e.stopPropagation();
          onContextMenu(e);
        }
      }}
    >
      {onToggleExpand &&
        (hasChildren ? (
          <button
            type="button"
            className="icon-btn subtask-toggle-btn"
            title={expanded ? "Collapse subtasks" : "Expand subtasks"}
            onClick={(e) => {
              e.stopPropagation();
              onToggleExpand();
            }}
          >
            {expanded ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
          </button>
        ) : (
          <span className="subtask-toggle-spacer" aria-hidden="true" />
        ))}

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
          {showProjectBadge && project && (
            <span className="task-project-tag" title={`Project: ${project.name}`}>
              {project.name}
            </span>
          )}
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

          {parentTask && (
            <span className="chip" title={parentTask.title}>
              ↳ {displayTaskId(parentTask)} ·{" "}
              {parentTask.title.length > 24
                ? `${parentTask.title.slice(0, 23)}…`
                : parentTask.title}
            </span>
          )}

          {bucket === Bucket.Overdue && <span className="chip overdue">Overdue</span>}

          {task.date?.hasTime && (
            <span
              title={
                task.date.end
                  ? `${formatFullDateTime(task.date.start)} – ${formatFullDateTime(task.date.end)}`
                  : formatFullDateTime(task.date.start)
              }
            >
              @{formatRelativeTimeRange(task.date.start, task.date.end, now)}
            </span>
          )}

          {dueDateLabel && dueDateLabel !== "Today" && !task.done && (
            <span title={`Due: ${formatFullDate(task.date!.start, false)}`}>
              Due {dueDateLabel}
            </span>
          )}

          {task.plannedStart && !task.date?.hasTime && (
            <span title={`Planned: ${formatFullDateTime(task.plannedStart)}`}>
              Plan {formatRelativeDateTime(task.plannedStart, now)}
            </span>
          )}

          {task.done && task.finishedAt ? (
            <span title={`Finished: ${formatFullDateTime(task.finishedAt)}`}>
              ✓ {formatRelativeDateTime(task.finishedAt, now)}
            </span>
          ) : task.startedAt && !task.done ? (
            <span title={`Started: ${formatFullDateTime(task.startedAt)}`}>
              ▶ {formatRelativeDateTime(task.startedAt, now)}
            </span>
          ) : task.createdTime ? (
            <span
              title={
                task.lastEditedTime && task.lastEditedTime !== task.createdTime
                  ? `Created: ${formatFullDateTime(task.createdTime)}\nUpdated: ${formatFullDateTime(task.lastEditedTime)}`
                  : `Created: ${formatFullDateTime(task.createdTime)}`
              }
            >
              Created {formatRelativeDateTime(task.createdTime, now)}
            </span>
          ) : null}

          {task.repeat && <span>↻ {task.repeat}</span>}

          {progress && (
            <span className="chip">
              {progress.done}/{progress.total} subtasks
            </span>
          )}

          {progress && progress.needsReview > 0 && (
            <span className="chip needs-confirm">{progress.needsReview} to confirm</span>
          )}

          {agentSummary && (
            <span className="chip agent-chip" title={agentSummary.tooltip}>
              <Bot size={11} />
              {agentSummary.label}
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
        {onAddSubtask && !task.done && (
          <button
            type="button"
            className="icon-btn"
            title="Add subtask"
            onClick={(e) => {
              e.stopPropagation();
              onAddSubtask();
            }}
          >
            <ListPlus size={14} />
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
