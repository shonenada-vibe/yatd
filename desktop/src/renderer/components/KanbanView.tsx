import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowUpDown,
  BookmarkPlus,
  Bot,
  Calendar,
  Check,
  ChevronDown,
  ChevronRight,
  Columns3,
  Copy,
  Eye,
  EyeOff,
  Flag,
  FolderKanban,
  GitBranch,
  Layers,
  MoreHorizontal,
  Pencil,
  Plus,
  RotateCcw,
  Rows3,
  Save,
  Search,
  Trash2,
  X,
} from "lucide-react";

import {
  buildKanbanColumns,
  buildKanbanQuickAdd,
  buildKanbanSwimlanes,
  KANBAN_DIMENSIONS,
  type KanbanColumn,
  type KanbanDimension,
  type KanbanDropAction,
  type KanbanSubGroup,
  resolveKanbanDropAction,
} from "../lib/kanban";
import {
  areViewConfigsEqual,
  type KanbanSavedView,
  type KanbanViewConfig,
  suggestViewName,
} from "../lib/kanbanViews";
import {
  type ChildProgress,
  collectDistinctAgents,
  filterAndSortTasks,
  getRootTasksForList,
  type PriorityFilter,
  type TaskSortOption,
  type TaskStatusFilter,
} from "../lib/tasks";
import type {
  Project,
  QuickAddPayload,
  TaskChange,
  TaskStatus,
  TodoTask,
} from "../types";
import { KanbanCard } from "./KanbanCard";

interface KanbanViewProps {
  openTasks: TodoTask[];
  doneToday: TodoTask[];
  projects: Project[];
  projectMap: Map<string, Project>;
  projectNameMap: Map<string, string>;
  taskMap: Map<string, TodoTask>;
  progressMap: Map<string, ChildProgress>;
  childMap: Map<string, TodoTask[]>;
  dayStartHour: number;
  selectedTaskId: string | null;
  dimension: KanbanDimension;
  onDimensionChange: (d: KanbanDimension) => void;
  subGroup: KanbanSubGroup;
  onSubGroupChange: (s: KanbanSubGroup) => void;
  showDone: boolean;
  onShowDoneChange: (v: boolean) => void;
  hideEmpty: boolean;
  onHideEmptyChange: (v: boolean) => void;
  flattenSubtasks: boolean;
  onFlattenSubtasksChange: (v: boolean) => void;
  savedViews: KanbanSavedView[];
  activeSavedViewId: string | null;
  onSelectSavedView: (view: KanbanSavedView) => void;
  onSaveNewView: (name: string) => void;
  onUpdateSavedView: (id: string) => void;
  onRevertSavedView: (view: KanbanSavedView) => void;
  onRenameSavedView: (id: string, name: string) => void;
  onDuplicateSavedView: (id: string) => void;
  onDeleteSavedView: (id: string) => void;
  searchQuery: string;
  onSearchQueryChange: (q: string) => void;
  projectFilter: string;
  onProjectFilterChange: (id: string) => void;
  statusFilter: TaskStatusFilter;
  onStatusFilterChange: (f: TaskStatusFilter) => void;
  priorityFilter: PriorityFilter;
  onPriorityFilterChange: (p: PriorityFilter) => void;
  agentFilter: string;
  onAgentFilterChange: (a: string) => void;
  sortBy: TaskSortOption;
  onSortByChange: (s: TaskSortOption) => void;
  hasActiveControls: boolean;
  onResetFilters: () => void;
  onSelectTask: (taskId: string) => void;
  onContextMenuTask: (taskId: string, x: number, y: number) => void;
  onToggleDone: (task: TodoTask) => void;
  onStartTask: (task: TodoTask) => void;
  onStatusChange: (task: TodoTask, status: TaskStatus) => void;
  onUpdateTask: (taskId: string, changes: TaskChange[]) => Promise<void>;
  onMoveToProject: (task: TodoTask, targetProjectId: string) => Promise<void>;
  onQuickAdd: (payload: QuickAddPayload) => Promise<{ task?: TodoTask } | undefined>;
  onAddSubtask: (task: TodoTask) => void;
}

function renderDimensionIcon(dim: KanbanDimension, size = 12) {
  switch (dim) {
    case "status":
      return <Columns3 size={size} />;
    case "priority":
      return <Flag size={size} />;
    case "project":
      return <FolderKanban size={size} />;
    case "schedule":
      return <Calendar size={size} />;
    case "agent":
      return <Bot size={size} />;
  }
}

export function KanbanView({
  openTasks,
  doneToday,
  projects,
  projectMap,
  projectNameMap,
  taskMap,
  progressMap,
  childMap,
  dayStartHour,
  selectedTaskId,
  dimension,
  onDimensionChange,
  subGroup,
  onSubGroupChange,
  showDone,
  onShowDoneChange,
  hideEmpty,
  onHideEmptyChange,
  flattenSubtasks,
  onFlattenSubtasksChange,
  savedViews,
  activeSavedViewId,
  onSelectSavedView,
  onSaveNewView,
  onUpdateSavedView,
  onRevertSavedView,
  onRenameSavedView,
  onDuplicateSavedView,
  onDeleteSavedView,
  searchQuery,
  onSearchQueryChange,
  projectFilter,
  onProjectFilterChange,
  statusFilter,
  onStatusFilterChange,
  priorityFilter,
  onPriorityFilterChange,
  agentFilter,
  onAgentFilterChange,
  sortBy,
  onSortByChange,
  hasActiveControls,
  onResetFilters,
  onSelectTask,
  onContextMenuTask,
  onToggleDone,
  onStartTask,
  onStatusChange,
  onUpdateTask,
  onMoveToProject,
  onQuickAdd,
  onAddSubtask,
}: KanbanViewProps) {
  const [collapsedCols, setCollapsedCols] = useState<Set<string>>(() => new Set());
  const [collapsedLanes, setCollapsedLanes] = useState<Set<string>>(() => new Set());

  const [addingTarget, setAddingTarget] = useState<{
    colKey: string;
    laneKey?: string;
  } | null>(null);
  const [addInput, setAddInput] = useState("");
  const [addingBusy, setAddingBusy] = useState(false);

  const [draggingTaskId, setDraggingTaskId] = useState<string | null>(null);
  const [dropTargetKey, setDropTargetKey] = useState<string | null>(null);

  const [savingNewView, setSavingNewView] = useState(false);
  const [newViewName, setNewViewName] = useState("");
  const [menuViewId, setMenuViewId] = useState<string | null>(null);
  const [renamingViewId, setRenamingViewId] = useState<string | null>(null);
  const [renameInput, setRenameInput] = useState("");
  const viewMenuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    setCollapsedCols(new Set());
    setAddingTarget(null);
  }, [dimension]);

  useEffect(() => {
    setCollapsedLanes(new Set());
    setAddingTarget(null);
  }, [subGroup]);

  useEffect(() => {
    if (!menuViewId) return;
    const handleOutside = (e: MouseEvent) => {
      if (viewMenuRef.current && !viewMenuRef.current.contains(e.target as Node)) {
        setMenuViewId(null);
      }
    };
    const handleEsc = (e: KeyboardEvent) => {
      if (e.key === "Escape") setMenuViewId(null);
    };
    window.addEventListener("mousedown", handleOutside);
    window.addEventListener("keydown", handleEsc);
    return () => {
      window.removeEventListener("mousedown", handleOutside);
      window.removeEventListener("keydown", handleEsc);
    };
  }, [menuViewId]);

  const currentConfig: KanbanViewConfig = useMemo(
    () => ({
      dimension,
      subGroup,
      showDone,
      hideEmpty,
      flattenSubtasks,
      searchQuery,
      projectFilter,
      statusFilter,
      priorityFilter,
      agentFilter,
      sortBy,
    }),
    [
      dimension,
      subGroup,
      showDone,
      hideEmpty,
      flattenSubtasks,
      searchQuery,
      projectFilter,
      statusFilter,
      priorityFilter,
      agentFilter,
      sortBy,
    ],
  );

  const activeSavedView = useMemo(
    () => savedViews.find((v) => v.id === activeSavedViewId) ?? null,
    [savedViews, activeSavedViewId],
  );

  const isDirty = useMemo(
    () => (activeSavedView ? !areViewConfigsEqual(currentConfig, activeSavedView.config) : false),
    [activeSavedView, currentConfig],
  );

  const openSaveNewViewForm = () => {
    setMenuViewId(null);
    setRenamingViewId(null);
    setNewViewName(suggestViewName(currentConfig, projectNameMap));
    setSavingNewView(true);
  };

  const handleSaveNewSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newViewName.trim();
    if (!trimmed) return;
    onSaveNewView(trimmed);
    setSavingNewView(false);
    setNewViewName("");
  };

  const handleRenameSubmit = (e: React.FormEvent, id: string) => {
    e.preventDefault();
    const trimmed = renameInput.trim();
    if (trimmed) {
      onRenameSavedView(id, trimmed);
    }
    setRenamingViewId(null);
    setRenameInput("");
  };

  const combinedTasks = useMemo(
    () => (showDone ? [...openTasks, ...doneToday] : openTasks),
    [openTasks, doneToday, showDone],
  );

  const availableAgents = useMemo(() => collectDistinctAgents(combinedTasks), [combinedTasks]);

  const availableProjects = useMemo(() => {
    const counts = new Map<string, number>();
    for (const t of combinedTasks) {
      if (!t.projectId) continue;
      counts.set(t.projectId, (counts.get(t.projectId) ?? 0) + 1);
    }
    return projects
      .map((p) => ({ id: p.dataSourceID, name: p.name, count: counts.get(p.dataSourceID) ?? 0 }))
      .filter((p) => p.count > 0 || p.id === projectFilter);
  }, [combinedTasks, projects, projectFilter]);

  const filteredTasks = useMemo(() => {
    const base = filterAndSortTasks(combinedTasks, {
      search: searchQuery,
      projectId: projectFilter,
      status: statusFilter,
      priority: priorityFilter,
      agent: agentFilter,
      sort: sortBy,
      projectNames: projectNameMap,
    });
    return flattenSubtasks ? base : getRootTasksForList(base);
  }, [
    combinedTasks,
    searchQuery,
    projectFilter,
    statusFilter,
    priorityFilter,
    agentFilter,
    sortBy,
    projectNameMap,
    flattenSubtasks,
  ]);

  const visibleProjects = useMemo(
    () =>
      projectFilter !== "all"
        ? projects.filter((p) => p.dataSourceID === projectFilter)
        : projects,
    [projects, projectFilter],
  );

  const now = new Date();
  const columns = useMemo(
    () =>
      buildKanbanColumns({
        tasks: filteredTasks,
        dimension,
        projects: visibleProjects,
        includeDone: showDone,
        hideEmpty,
        now,
        dayStartHour,
      }),
    [filteredTasks, dimension, visibleProjects, showDone, hideEmpty, dayStartHour],
  );

  const swimlanes = useMemo(() => {
    if (subGroup === "none" || subGroup === dimension) return null;
    return buildKanbanSwimlanes(
      columns,
      filteredTasks,
      subGroup,
      visibleProjects,
      showDone,
      hideEmpty,
      now,
      dayStartHour,
    );
  }, [columns, filteredTasks, subGroup, dimension, visibleProjects, showDone, hideEmpty, dayStartHour]);

  const canDragAny =
    dimension !== "agent" || (subGroup !== "none" && subGroup !== "agent");

  const executeDropAction = async (task: TodoTask, action: KanbanDropAction) => {
    switch (action.kind) {
      case "none":
        return;
      case "complete":
        onToggleDone(task);
        return;
      case "reopen":
        onToggleDone(task);
        return;
      case "start":
        onStartTask(task);
        return;
      case "move_project":
        await onMoveToProject(task, action.targetProjectId);
        return;
      case "update":
        await onUpdateTask(action.taskId, action.changes);
        return;
    }
  };

  const handleDrop = async (colKey: string, laneKey?: string) => {
    const taskId = draggingTaskId;
    setDraggingTaskId(null);
    setDropTargetKey(null);
    if (!taskId) return;

    const task = taskMap.get(taskId);
    if (!task) return;

    const actions: KanbanDropAction[] = [];
    actions.push(resolveKanbanDropAction(task, dimension, colKey, new Date(), dayStartHour));
    if (subGroup !== "none" && subGroup !== dimension && laneKey) {
      actions.push(resolveKanbanDropAction(task, subGroup, laneKey, new Date(), dayStartHour));
    }

    const activeActions = actions.filter((a) => a.kind !== "none");
    if (activeActions.length === 0) return;

    if (
      activeActions.length === 2 &&
      activeActions[0].kind === "update" &&
      activeActions[1].kind === "update"
    ) {
      await onUpdateTask(task.id, [...activeActions[0].changes, ...activeActions[1].changes]);
      return;
    }

    const ordered = [...activeActions].sort((a, b) => {
      const rank = (k: KanbanDropAction["kind"]) => (k === "move_project" ? 1 : 0);
      return rank(a.kind) - rank(b.kind);
    });
    for (const action of ordered) {
      await executeDropAction(task, action);
    }
  };

  const handleQuickAddSubmit = async (e: React.FormEvent, colKey: string, laneKey?: string) => {
    e.preventDefault();
    if (addingBusy) return;
    const spec = buildKanbanQuickAdd(addInput, {
      dimension,
      columnKey: colKey,
      defaultProjectId: projectFilter !== "all" ? projectFilter : null,
      subGroup,
      subGroupKey: laneKey ?? null,
      now: new Date(),
      dayStartHour,
    });
    if (!spec) return;

    setAddingBusy(true);
    try {
      const res = await onQuickAdd(spec.payload);
      if (res?.task && spec.followUpChanges.length > 0) {
        await onUpdateTask(res.task.id, spec.followUpChanges);
      }
      setAddInput("");
    } finally {
      setAddingBusy(false);
    }
  };

  const toggleCollapseCol = (key: string) => {
    setCollapsedCols((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const toggleCollapseLane = (key: string) => {
    setCollapsedLanes((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const renderCard = (task: TodoTask) => (
    <KanbanCard
      key={task.id}
      task={task}
      project={task.projectId ? projectMap.get(task.projectId) : undefined}
      progress={progressMap.get(task.id)}
      childrenTasks={childMap.get(task.id) ?? []}
      parentTask={flattenSubtasks && task.parentId ? taskMap.get(task.parentId) : undefined}
      dimension={dimension}
      subGroup={subGroup}
      showSubtaskChecklist={!flattenSubtasks}
      canDrag={canDragAny}
      dragging={draggingTaskId === task.id}
      selected={selectedTaskId === task.id}
      dayStartHour={dayStartHour}
      onDragStart={(e, t) => {
        e.dataTransfer.effectAllowed = "move";
        e.dataTransfer.setData("text/plain", t.id);
        setDraggingTaskId(t.id);
      }}
      onDragEnd={() => {
        setDraggingTaskId(null);
        setDropTargetKey(null);
      }}
      onSelect={() => onSelectTask(task.id)}
      onContextMenu={(e) => onContextMenuTask(task.id, e.clientX, e.clientY)}
      onToggleDone={onToggleDone}
      onStart={onStartTask}
      onStatusChange={onStatusChange}
      onAddSubtask={onAddSubtask}
      onSelectTask={onSelectTask}
    />
  );

  const renderInlineComposer = (colKey: string, laneKey?: string, label = "Add card") => {
    const isOpen =
      addingTarget?.colKey === colKey && (addingTarget?.laneKey ?? undefined) === laneKey;
    if (!isOpen) {
      return (
        <button
          type="button"
          className="kanban-add-trigger"
          onClick={() => {
            setAddingTarget({ colKey, laneKey });
            setAddInput("");
          }}
        >
          <Plus size={13} />
          <span>{label}</span>
        </button>
      );
    }

    return (
      <form
        className="kanban-composer"
        onSubmit={(e) => void handleQuickAddSubmit(e, colKey, laneKey)}
      >
        <input
          className="kanban-composer-input"
          autoFocus
          placeholder="Card title… (@10:00 !h #project)"
          value={addInput}
          disabled={addingBusy}
          onChange={(e) => setAddInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              setAddingTarget(null);
              setAddInput("");
            }
          }}
        />
        <div className="kanban-composer-actions">
          <button
            type="submit"
            className="btn btn-primary kanban-composer-submit"
            disabled={addingBusy || !addInput.trim()}
          >
            Add
          </button>
          <button
            type="button"
            className="icon-btn"
            aria-label="Cancel add card"
            onClick={() => {
              setAddingTarget(null);
              setAddInput("");
            }}
          >
            <X size={14} />
          </button>
        </div>
      </form>
    );
  };

  const renderColumnHeader = (col: KanbanColumn, collapsible: boolean) => (
    <div className="kanban-col-head">
      <div className="kanban-col-head-left">
        <span className={`kanban-tone-dot tone-${col.tone}`} />
        <span className={`kanban-col-pill tone-${col.tone}`}>{col.label}</span>
        {col.subtitle && <span className="kanban-col-subtitle">{col.subtitle}</span>}
        <span className="kanban-col-count">{col.tasks.length}</span>
      </div>
      <div className="kanban-col-head-actions">
        {col.canQuickAdd && subGroup === "none" && (
          <button
            type="button"
            className="icon-btn kanban-mini-btn"
            title={`Add card to ${col.label}`}
            onClick={() => {
              setAddingTarget({ colKey: col.key });
              setAddInput("");
            }}
          >
            <Plus size={13} />
          </button>
        )}
        {collapsible && (
          <button
            type="button"
            className="icon-btn kanban-mini-btn"
            title="Collapse column"
            onClick={() => toggleCollapseCol(col.key)}
          >
            <ChevronDown size={13} />
          </button>
        )}
      </div>
    </div>
  );

  return (
    <div className="kanban-page">
      <div className="kanban-views-bar">
        <div className="kanban-views-tabs" role="tablist" aria-label="Saved Kanban views">
          {savedViews.map((sv) => {
            const isActive = sv.id === activeSavedViewId;
            const isRenaming = renamingViewId === sv.id;
            const isMenuOpen = menuViewId === sv.id;

            if (isRenaming) {
              return (
                <form
                  key={sv.id}
                  className="kanban-view-inline-form"
                  onSubmit={(e) => handleRenameSubmit(e, sv.id)}
                >
                  <input
                    className="kanban-view-inline-input"
                    autoFocus
                    value={renameInput}
                    onChange={(e) => setRenameInput(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Escape") {
                        setRenamingViewId(null);
                        setRenameInput("");
                      }
                    }}
                  />
                  <button type="submit" className="icon-btn kanban-mini-btn" title="Save name">
                    <Check size={13} />
                  </button>
                  <button
                    type="button"
                    className="icon-btn kanban-mini-btn"
                    title="Cancel"
                    onClick={() => {
                      setRenamingViewId(null);
                      setRenameInput("");
                    }}
                  >
                    <X size={13} />
                  </button>
                </form>
              );
            }

            return (
              <div key={sv.id} className="kanban-view-tab-wrap" ref={isMenuOpen ? viewMenuRef : undefined}>
                <button
                  type="button"
                  role="tab"
                  aria-selected={isActive}
                  className={`kanban-view-tab ${isActive ? "active" : ""}`}
                  onClick={() => {
                    setMenuViewId(null);
                    setSavingNewView(false);
                    onSelectSavedView(sv);
                  }}
                  onDoubleClick={() => {
                    setRenamingViewId(sv.id);
                    setRenameInput(sv.name);
                  }}
                >
                  {renderDimensionIcon(sv.config.dimension, 12)}
                  <span className="kanban-view-tab-name">{sv.name}</span>
                  {isActive && isDirty && (
                    <span
                      className="kanban-view-dirty-dot"
                      title="Unsaved changes to this view"
                    />
                  )}
                </button>
                {isActive && (
                  <button
                    type="button"
                    className="kanban-view-menu-trigger"
                    aria-label={`Manage view ${sv.name}`}
                    title="View options"
                    onClick={(e) => {
                      e.stopPropagation();
                      setMenuViewId((prev) => (prev === sv.id ? null : sv.id));
                    }}
                  >
                    <MoreHorizontal size={12} />
                  </button>
                )}

                {isMenuOpen && (
                  <div className="kanban-view-popover" role="menu">
                    <button
                      type="button"
                      className="kanban-view-popover-item"
                      role="menuitem"
                      onClick={() => {
                        setMenuViewId(null);
                        setRenamingViewId(sv.id);
                        setRenameInput(sv.name);
                      }}
                    >
                      <Pencil size={12} />
                      <span>Rename</span>
                    </button>
                    <button
                      type="button"
                      className="kanban-view-popover-item"
                      role="menuitem"
                      onClick={() => {
                        setMenuViewId(null);
                        onDuplicateSavedView(sv.id);
                      }}
                    >
                      <Copy size={12} />
                      <span>Duplicate</span>
                    </button>
                    <div className="kanban-view-popover-sep" />
                    <button
                      type="button"
                      className="kanban-view-popover-item danger"
                      role="menuitem"
                      onClick={() => {
                        setMenuViewId(null);
                        onDeleteSavedView(sv.id);
                      }}
                    >
                      <Trash2 size={12} />
                      <span>Delete view</span>
                    </button>
                  </div>
                )}
              </div>
            );
          })}

          {savingNewView ? (
            <form className="kanban-view-inline-form" onSubmit={handleSaveNewSubmit}>
              <input
                className="kanban-view-inline-input"
                autoFocus
                placeholder="View name…"
                value={newViewName}
                onChange={(e) => setNewViewName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    setSavingNewView(false);
                    setNewViewName("");
                  }
                }}
              />
              <button
                type="submit"
                className="btn btn-primary kanban-view-action-btn"
                disabled={!newViewName.trim()}
              >
                Save
              </button>
              <button
                type="button"
                className="icon-btn kanban-mini-btn"
                title="Cancel"
                onClick={() => {
                  setSavingNewView(false);
                  setNewViewName("");
                }}
              >
                <X size={13} />
              </button>
            </form>
          ) : (
            <button
              type="button"
              className="kanban-view-add-btn"
              title="Save current board layout & filters as a new view"
              onClick={openSaveNewViewForm}
            >
              <BookmarkPlus size={13} />
              <span>Save View</span>
            </button>
          )}
        </div>

        {activeSavedView && isDirty && (
          <div className="kanban-views-dirty-actions">
            <button
              type="button"
              className="btn btn-primary kanban-view-action-btn"
              title={`Save current changes to "${activeSavedView.name}"`}
              onClick={() => onUpdateSavedView(activeSavedView.id)}
            >
              <Save size={12} />
              <span>Update</span>
            </button>
            <button
              type="button"
              className="btn kanban-view-action-btn"
              title="Save modified settings as a separate view"
              onClick={openSaveNewViewForm}
            >
              <span>Save as new</span>
            </button>
            <button
              type="button"
              className="icon-btn kanban-mini-btn"
              title={`Revert changes to "${activeSavedView.name}"`}
              onClick={() => onRevertSavedView(activeSavedView)}
            >
              <RotateCcw size={13} />
            </button>
          </div>
        )}
      </div>

      <div className="kanban-controls">
        <div className="kanban-controls-primary">
          <div className="kanban-dim-group">
            <span className="kanban-control-label">
              <Columns3 size={13} />
              <span>Group by</span>
            </span>
            <div className="kanban-segmented" role="tablist" aria-label="Group columns by">
              {KANBAN_DIMENSIONS.map((d) => (
                <button
                  key={d.value}
                  type="button"
                  role="tab"
                  aria-selected={dimension === d.value}
                  className={`pill-tab ${dimension === d.value ? "active" : ""}`}
                  onClick={() => onDimensionChange(d.value)}
                >
                  {d.label}
                </button>
              ))}
            </div>
          </div>

          <div className="kanban-dim-group">
            <span className="kanban-control-label">
              <Rows3 size={13} />
              <span>Swimlanes</span>
            </span>
            <select
              className={`toolbar-select ${subGroup !== "none" ? "active" : ""}`}
              aria-label="Swimlane sub-group"
              value={subGroup}
              onChange={(e) => onSubGroupChange(e.target.value as KanbanSubGroup)}
            >
              <option value="none">None</option>
              {KANBAN_DIMENSIONS.filter((d) => d.value !== dimension).map((d) => (
                <option key={d.value} value={d.value}>
                  {d.label}
                </option>
              ))}
            </select>
          </div>

          <div className="kanban-toggle-chips">
            <button
              type="button"
              className={`kanban-toggle-chip ${showDone ? "active" : ""}`}
              title="Include tasks completed today"
              onClick={() => onShowDoneChange(!showDone)}
            >
              {showDone ? <Eye size={12} /> : <EyeOff size={12} />}
              <span>Done Today</span>
            </button>

            <button
              type="button"
              className={`kanban-toggle-chip ${hideEmpty ? "active" : ""}`}
              title="Hide columns and swimlanes with no tasks"
              onClick={() => onHideEmptyChange(!hideEmpty)}
            >
              <Layers size={12} />
              <span>Hide Empty</span>
            </button>

            <button
              type="button"
              className={`kanban-toggle-chip ${flattenSubtasks ? "active" : ""}`}
              title="Show subtasks as individual cards instead of checklist inside parent card"
              onClick={() => onFlattenSubtasksChange(!flattenSubtasks)}
            >
              <GitBranch size={12} />
              <span>Subtasks as Cards</span>
            </button>
          </div>
        </div>

        <div className="list-toolbar kanban-filter-bar">
          <div className="toolbar-search">
            <Search size={13} className="toolbar-search-icon" />
            <input
              className="toolbar-search-input"
              placeholder="Filter board cards…"
              value={searchQuery}
              onChange={(e) => onSearchQueryChange(e.target.value)}
            />
            {searchQuery && (
              <button
                type="button"
                className="toolbar-search-clear"
                aria-label="Clear search"
                onClick={() => onSearchQueryChange("")}
              >
                <X size={12} />
              </button>
            )}
          </div>

          <select
            className={`toolbar-select ${projectFilter !== "all" ? "active" : ""}`}
            aria-label="Filter by project"
            value={projectFilter}
            onChange={(e) => onProjectFilterChange(e.target.value)}
          >
            <option value="all">All Projects</option>
            {availableProjects.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name} ({p.count})
              </option>
            ))}
          </select>

          <select
            className={`toolbar-select ${statusFilter !== "all" ? "active" : ""}`}
            aria-label="Filter by status"
            value={statusFilter}
            onChange={(e) => onStatusFilterChange(e.target.value as TaskStatusFilter)}
          >
            <option value="all">All Statuses</option>
            <option value="needs_me">Needs Me</option>
            <option value="Review">Review</option>
            <option value="Blocked">Blocked</option>
            <option value="Started">Started</option>
            <option value="Ready">Ready</option>
            <option value="Open">Open</option>
          </select>

          <select
            className={`toolbar-select ${priorityFilter !== "all" ? "active" : ""}`}
            aria-label="Filter by priority"
            value={priorityFilter}
            onChange={(e) => onPriorityFilterChange(e.target.value as PriorityFilter)}
          >
            <option value="all">All Priorities</option>
            <option value="High">High</option>
            <option value="Medium">Medium</option>
            <option value="Low">Low</option>
            <option value="none">No Priority</option>
          </select>

          {availableAgents.length > 0 && (
            <select
              className={`toolbar-select ${agentFilter !== "all" ? "active" : ""}`}
              aria-label="Filter by agent"
              value={agentFilter}
              onChange={(e) => onAgentFilterChange(e.target.value)}
            >
              <option value="all">All Agents</option>
              <option value="__any__">Has Agent</option>
              <option value="__none__">No Agent</option>
              {availableAgents.map((agent) => (
                <option key={agent} value={agent}>
                  {agent}
                </option>
              ))}
            </select>
          )}

          <div className="toolbar-sort">
            <ArrowUpDown size={13} className="toolbar-sort-icon" />
            <select
              className={`toolbar-select ${sortBy !== "smart" ? "active" : ""}`}
              aria-label="Sort cards inside columns"
              value={sortBy}
              onChange={(e) => onSortByChange(e.target.value as TaskSortOption)}
            >
              <option value="smart">Smart (Default)</option>
              <option value="updated_desc">Recent Activity</option>
              <option value="started_desc">Started (Newest)</option>
              <option value="created_desc">Created (Newest)</option>
              <option value="created_asc">Created (Oldest)</option>
              <option value="priority_asc">Priority</option>
              <option value="project_asc">Project</option>
              <option value="title_asc">Title (A–Z)</option>
            </select>
          </div>

          {hasActiveControls && (
            <button
              type="button"
              className="btn toolbar-reset"
              onClick={onResetFilters}
            >
              Reset
            </button>
          )}
        </div>
      </div>

      {columns.length === 0 ? (
        <div className="kanban-empty-board">
          <div>No columns to display with the current filters.</div>
          <div className="empty-state-actions">
            {hideEmpty && (
              <button type="button" className="btn" onClick={() => onHideEmptyChange(false)}>
                Show empty columns
              </button>
            )}
            {hasActiveControls && (
              <button type="button" className="btn" onClick={onResetFilters}>
                Reset filters
              </button>
            )}
          </div>
        </div>
      ) : swimlanes ? (
        <div className="kanban-matrix-scroll">
          <div
            className="kanban-matrix"
            style={{
              gridTemplateColumns: `repeat(${columns.length}, minmax(268px, 1fr))`,
            }}
          >
            <div
              className="kanban-matrix-header-row"
              style={{
                gridColumn: `1 / -1`,
                gridTemplateColumns: `repeat(${columns.length}, minmax(268px, 1fr))`,
              }}
            >
              {columns.map((col) => (
                <div key={col.key} className="kanban-matrix-col-head">
                  {renderColumnHeader(col, false)}
                </div>
              ))}
            </div>

            {swimlanes.map((lane) => {
              const laneCollapsed = collapsedLanes.has(lane.key);
              return (
                <div key={lane.key} className="kanban-swimlane" style={{ gridColumn: "1 / -1" }}>
                  <button
                    type="button"
                    className="kanban-swimlane-header"
                    aria-expanded={!laneCollapsed}
                    onClick={() => toggleCollapseLane(lane.key)}
                  >
                    <span className="kanban-swimlane-title">
                      {laneCollapsed ? <ChevronRight size={14} /> : <ChevronDown size={14} />}
                      <span className={`kanban-tone-dot tone-${lane.tone}`} />
                      <span className={`kanban-col-pill tone-${lane.tone}`}>{lane.label}</span>
                      <span className="kanban-col-count">{lane.totalCount}</span>
                    </span>
                  </button>

                  {!laneCollapsed && (
                    <div
                      className="kanban-swimlane-cells"
                      style={{
                        gridTemplateColumns: `repeat(${columns.length}, minmax(268px, 1fr))`,
                      }}
                    >
                      {columns.map((col) => {
                        const cellId = `${lane.key}::${col.key}`;
                        const cellTasks = lane.cells[col.key] ?? [];
                        const droppable = col.canDrop || lane.canDrop;
                        const isOver = dropTargetKey === cellId;
                        return (
                          <div
                            key={cellId}
                            className={`kanban-cell ${isOver ? "drop-active" : ""}`}
                            onDragOver={(e) => {
                              if (!droppable || !draggingTaskId) return;
                              e.preventDefault();
                              e.dataTransfer.dropEffect = "move";
                              if (dropTargetKey !== cellId) {
                                setDropTargetKey(cellId);
                              }
                            }}
                            onDragLeave={(e) => {
                              if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
                                setDropTargetKey((prev) => (prev === cellId ? null : prev));
                              }
                            }}
                            onDrop={(e) => {
                              e.preventDefault();
                              if (!droppable) return;
                              void handleDrop(col.key, lane.key);
                            }}
                          >
                            <div className="kanban-card-stack">
                              {cellTasks.map(renderCard)}
                            </div>
                            {col.canQuickAdd &&
                              renderInlineComposer(col.key, lane.key, "Add")}
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      ) : (
        <div className="kanban-board-scroll">
          <div className="kanban-board">
            {columns.map((col) => {
              const isCollapsed = collapsedCols.has(col.key);
              const isOver = dropTargetKey === col.key;

              if (isCollapsed) {
                return (
                  <button
                    key={col.key}
                    type="button"
                    className={`kanban-col-collapsed ${isOver ? "drop-active" : ""}`}
                    title={`Expand ${col.label} (${col.tasks.length})`}
                    onClick={() => toggleCollapseCol(col.key)}
                    onDragOver={(e) => {
                      if (!col.canDrop || !draggingTaskId) return;
                      e.preventDefault();
                      e.dataTransfer.dropEffect = "move";
                      if (dropTargetKey !== col.key) setDropTargetKey(col.key);
                    }}
                    onDragLeave={() => {
                      setDropTargetKey((prev) => (prev === col.key ? null : prev));
                    }}
                    onDrop={(e) => {
                      e.preventDefault();
                      if (!col.canDrop) return;
                      void handleDrop(col.key);
                    }}
                  >
                    <span className={`kanban-tone-dot tone-${col.tone}`} />
                    <span className="kanban-col-count">{col.tasks.length}</span>
                    <span className="kanban-col-collapsed-label">{col.label}</span>
                  </button>
                );
              }

              return (
                <section
                  key={col.key}
                  className={`kanban-column ${isOver ? "drop-active" : ""}`}
                  onDragOver={(e) => {
                    if (!col.canDrop || !draggingTaskId) return;
                    e.preventDefault();
                    e.dataTransfer.dropEffect = "move";
                    if (dropTargetKey !== col.key) {
                      setDropTargetKey(col.key);
                    }
                  }}
                  onDragLeave={(e) => {
                    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
                      setDropTargetKey((prev) => (prev === col.key ? null : prev));
                    }
                  }}
                  onDrop={(e) => {
                    e.preventDefault();
                    if (!col.canDrop) return;
                    void handleDrop(col.key);
                  }}
                >
                  {renderColumnHeader(col, true)}

                  <div className="kanban-column-body">
                    {col.tasks.length === 0 ? (
                      <div className="kanban-col-empty">
                        {col.canDrop ? "Drop cards here" : "No cards"}
                      </div>
                    ) : (
                      <div className="kanban-card-stack">
                        {col.tasks.map(renderCard)}
                      </div>
                    )}
                  </div>

                  {col.canQuickAdd && (
                    <div className="kanban-column-footer">
                      {renderInlineComposer(col.key, undefined, "Add a card")}
                    </div>
                  )}
                </section>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
