import { useState } from "react";
import {
  Bot,
  Calendar,
  CheckCircle2,
  CheckSquare,
  ChevronDown,
  ChevronRight,
  Circle,
  Clock,
  ExternalLink,
  ListPlus,
  Play,
} from "lucide-react";

import type { KanbanDimension, KanbanSubGroup } from "../lib/kanban";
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

interface KanbanCardProps {
  task: TodoTask;
  project?: Project;
  progress?: ChildProgress;
  childrenTasks?: TodoTask[];
  parentTask?: TodoTask;
  dimension: KanbanDimension;
  subGroup: KanbanSubGroup;
  showSubtaskChecklist: boolean;
  canDrag: boolean;
  dragging: boolean;
  selected: boolean;
  dayStartHour: number;
  onDragStart: (e: React.DragEvent<HTMLDivElement>, task: TodoTask) => void;
  onDragEnd: () => void;
  onSelect: () => void;
  onContextMenu: (e: React.MouseEvent<HTMLDivElement>) => void;
  onToggleDone: (task: TodoTask) => void;
  onStart: (task: TodoTask) => void;
  onStatusChange: (task: TodoTask, status: TaskStatus) => void;
  onAddSubtask: (task: TodoTask) => void;
  onSelectTask: (taskId: string) => void;
}

export function KanbanCard({
  task,
  project,
  progress,
  childrenTasks = [],
  parentTask,
  dimension,
  subGroup,
  showSubtaskChecklist,
  canDrag,
  dragging,
  selected,
  dayStartHour,
  onDragStart,
  onDragEnd,
  onSelect,
  onContextMenu,
  onToggleDone,
  onStart,
  onStatusChange,
  onAddSubtask,
  onSelectTask,
}: KanbanCardProps) {
  const [checklistOpen, setChecklistOpen] = useState(false);

  const now = new Date();
  const bucket = taskBucket(task, now, dayStartHour);
  const canStart = !task.done && task.repeat == null && !task.startedAt;
  const agentSummary = summarizeAgentSessions(task.agentSessions);

  const hideProject = dimension === "project" || subGroup === "project";
  const hideStatus = dimension === "status" || subGroup === "status";
  const hidePriority = dimension === "priority" || subGroup === "priority";

  const dueDateLabel =
    task.date && !task.date.hasTime ? formatRelativeDate(task.date.start, false, now) : null;

  const priorityClass =
    task.priority === "High"
      ? "pri-high"
      : task.priority === "Medium"
        ? "pri-medium"
        : task.priority === "Low"
          ? "pri-low"
          : "";

  const checkPriClass =
    task.priority === "High" ? "high" : task.priority === "Medium" ? "medium" : "";

  const notesSnippet = task.notes?.trim()
    ? task.notes
        .trim()
        .replace(/\s+/g, " ")
        .slice(0, 110)
    : null;

  return (
    <div
      className={`kanban-card ${priorityClass} ${task.done ? "done" : ""} ${selected ? "selected" : ""} ${dragging ? "dragging" : ""} ${canDrag ? "draggable" : ""}`}
      draggable={canDrag}
      onDragStart={(e) => {
        if (!canDrag) return;
        onDragStart(e, task);
      }}
      onDragEnd={onDragEnd}
      onClick={onSelect}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onContextMenu(e);
      }}
    >
      <div className="kanban-card-top">
        <button
          type="button"
          className={`task-check kanban-card-check ${task.done ? "done" : checkPriClass}`}
          title={task.done ? "Reopen task" : "Complete task"}
          onClick={(e) => {
            e.stopPropagation();
            onToggleDone(task);
          }}
        >
          {task.done ? <CheckCircle2 size={16} /> : <Circle size={16} />}
        </button>

        <div className="kanban-card-title">{task.title}</div>

        <div className="kanban-card-hover-actions">
          {!task.done && (
            <button
              type="button"
              className="icon-btn kanban-mini-btn"
              title="Add subtask"
              onClick={(e) => {
                e.stopPropagation();
                onAddSubtask(task);
              }}
            >
              <ListPlus size={13} />
            </button>
          )}
          {canStart && (
            <button
              type="button"
              className="icon-btn kanban-mini-btn"
              title="Start working"
              onClick={(e) => {
                e.stopPropagation();
                onStart(task);
              }}
            >
              <Play size={13} />
            </button>
          )}
          {task.url && (
            <button
              type="button"
              className="icon-btn kanban-mini-btn"
              title="Open in Notion"
              onClick={(e) => {
                e.stopPropagation();
                if (task.url) void window.yatd.openExternal(task.url);
              }}
            >
              <ExternalLink size={12} />
            </button>
          )}
        </div>
      </div>

      {parentTask && (
        <div
          className="kanban-card-parent"
          title={`Parent: ${parentTask.title}`}
          onClick={(e) => {
            e.stopPropagation();
            onSelectTask(parentTask.id);
          }}
        >
          ↳ {displayTaskId(parentTask)} · {parentTask.title}
        </div>
      )}

      {notesSnippet && <div className="kanban-card-notes">{notesSnippet}</div>}

      <div className="kanban-card-chips">
        <span className="chip">{displayTaskId(task)}</span>

        {!hideProject && project && (
          <span className="chip kanban-project-chip" title={`Project: ${project.name}`}>
            {project.name}
          </span>
        )}

        {!hideStatus && (
          <button
            type="button"
            className={`chip clickable status-${task.status}`}
            title="Click to cycle status"
            onClick={(e) => {
              e.stopPropagation();
              onStatusChange(task, statusCycleNext(task.status));
            }}
          >
            {task.status}
          </button>
        )}

        {!hidePriority && task.priority && (
          <span className={`chip kanban-pri-chip pri-${task.priority.toLowerCase()}`}>
            {task.priority}
          </span>
        )}

        {bucket === Bucket.Overdue && <span className="chip overdue">Overdue</span>}

        {task.date?.hasTime && (
          <span
            className="chip kanban-date-chip"
            title={
              task.date.end
                ? `${formatFullDateTime(task.date.start)} – ${formatFullDateTime(task.date.end)}`
                : formatFullDateTime(task.date.start)
            }
          >
            <Clock size={10} />
            {formatRelativeTimeRange(task.date.start, task.date.end, now)}
          </span>
        )}

        {dueDateLabel && !task.done && (
          <span
            className={`chip kanban-date-chip ${bucket === Bucket.Overdue ? "overdue" : ""}`}
            title={`Due: ${formatFullDate(task.date!.start, false)}`}
          >
            <Calendar size={10} />
            {dueDateLabel}
          </span>
        )}

        {task.plannedStart && !task.date?.hasTime && !task.done && (
          <span
            className="chip kanban-date-chip"
            title={`Planned: ${formatFullDateTime(task.plannedStart)}`}
          >
            <Clock size={10} />
            {formatRelativeDateTime(task.plannedStart, now)}
          </span>
        )}

        {agentSummary && (
          <span className="chip agent-chip" title={agentSummary.tooltip}>
            <Bot size={10} />
            {agentSummary.label}
          </span>
        )}

        {progress && progress.needsReview > 0 && (
          <span className="chip needs-confirm">{progress.needsReview} confirm</span>
        )}
      </div>

      {showSubtaskChecklist && progress && progress.total > 0 && (
        <div className="kanban-card-subtasks">
          <button
            type="button"
            className="kanban-subtask-bar-btn"
            onClick={(e) => {
              e.stopPropagation();
              setChecklistOpen((v) => !v);
            }}
          >
            <span className="kanban-subtask-label">
              {checklistOpen ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
              <CheckSquare size={11} />
              <span>
                {progress.done}/{progress.total}
              </span>
            </span>
            <div className="progress-track kanban-progress-track">
              <div
                className="progress-fill"
                style={{ width: `${Math.round((progress.done / progress.total) * 100)}%` }}
              />
            </div>
          </button>

          {checklistOpen && childrenTasks.length > 0 && (
            <div className="kanban-checklist">
              {childrenTasks.map((sub) => (
                <div
                  key={sub.id}
                  className={`kanban-checklist-item ${sub.done ? "done" : ""}`}
                  onClick={(e) => {
                    e.stopPropagation();
                    onSelectTask(sub.id);
                  }}
                >
                  <button
                    type="button"
                    className={`task-check ${sub.done ? "done" : ""}`}
                    title={sub.done ? "Reopen subtask" : "Complete subtask"}
                    onClick={(e) => {
                      e.stopPropagation();
                      onToggleDone(sub);
                    }}
                  >
                    {sub.done ? <CheckCircle2 size={13} /> : <Circle size={13} />}
                  </button>
                  <span className="kanban-checklist-title">{sub.title}</span>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
