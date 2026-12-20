import { useEffect, useMemo, useState } from "react";
import {
  ArrowUpDown,
  Bookmark,
  CalendarClock,
  ChevronDown,
  ChevronRight,
  Columns3,
  FolderKanban,
  Globe,
  Home,
  LayoutPanelTop,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  RefreshCw,
  Search,
  Settings,
  Sun,
  Undo2,
  X,
} from "lucide-react";

import { useYatdStore } from "../hooks/useYatdStore";
import {
  type KanbanDimension,
  type KanbanSubGroup,
  VALID_KANBAN_DIMENSIONS,
} from "../lib/kanban";
import {
  createSavedView,
  deleteSavedView,
  duplicateSavedView,
  type KanbanSavedView,
  type KanbanViewConfig,
  loadActiveSavedViewId,
  loadSavedViews,
  renameSavedView,
  saveActiveSavedViewId,
  saveSavedViews,
  updateSavedViewConfig,
} from "../lib/kanbanViews";
import {
  buildChildMap,
  collectDescendantIds,
  collectDistinctAgents,
  computeChildProgress,
  filterAndSortTasks,
  formatShortTime,
  getOverdueTasks,
  getRootTasksForList,
  getTimelineTasks,
  PriorityFilter,
  rankTasks,
  TaskSortOption,
  TaskStatusFilter,
} from "../lib/tasks";
import type { Project, TaskStatus, TodoTask } from "../types";
import { KanbanView } from "./KanbanView";
import { SettingsModal } from "./SettingsModal";
import { TaskContextMenu } from "./TaskContextMenu";
import { TaskInspector } from "./TaskInspector";
import { TaskRow } from "./TaskRow";

type SidebarView =
  | { kind: "today" }
  | { kind: "kanban" }
  | { kind: "global" }
  | { kind: "personal" }
  | { kind: "schedule" }
  | { kind: "project"; projectId: string };

const SIDEBAR_STORAGE_KEY = "yatd.sidebarHidden";
const DONE_TODAY_STORAGE_KEY = "yatd.doneTodayCollapsed";
const DAILY_SORT_STORAGE_KEY = "yatd.dailySort";
const ACTIVE_VIEW_STORAGE_KEY = "yatd.activeView";
const KANBAN_DIMENSION_STORAGE_KEY = "yatd.kanban.dimension";
const KANBAN_SUBGROUP_STORAGE_KEY = "yatd.kanban.subGroup";
const KANBAN_SHOW_DONE_STORAGE_KEY = "yatd.kanban.showDone";
const KANBAN_HIDE_EMPTY_STORAGE_KEY = "yatd.kanban.hideEmpty";
const KANBAN_FLATTEN_SUBTASKS_STORAGE_KEY = "yatd.kanban.flattenSubtasks";
const SIDEBAR_VIEWS_COLLAPSED_STORAGE_KEY = "yatd.sidebarViewsCollapsed";

function loadStoredBool(key: string, fallback: boolean): boolean {
  try {
    const raw = window.localStorage.getItem(key);
    if (raw === "1") return true;
    if (raw === "0") return false;
  } catch {
    // Ignore storage failures
  }
  return fallback;
}

function loadKanbanDimension(fallback: KanbanDimension = "status"): KanbanDimension {
  try {
    const raw = window.localStorage.getItem(KANBAN_DIMENSION_STORAGE_KEY) as KanbanDimension | null;
    if (raw && VALID_KANBAN_DIMENSIONS.includes(raw)) return raw;
  } catch {
    // Ignore storage failures
  }
  return fallback;
}

function loadKanbanSubGroup(
  primary: KanbanDimension,
  fallback: KanbanSubGroup = "none",
): KanbanSubGroup {
  try {
    const raw = window.localStorage.getItem(KANBAN_SUBGROUP_STORAGE_KEY) as KanbanSubGroup | null;
    if (raw === "none") return "none";
    if (raw && VALID_KANBAN_DIMENSIONS.includes(raw) && raw !== primary) return raw;
  } catch {
    // Ignore storage failures
  }
  return fallback === primary ? "none" : fallback;
}

function loadSavedView(): SidebarView {
  try {
    const raw = window.localStorage.getItem(ACTIVE_VIEW_STORAGE_KEY);
    if (!raw) return { kind: "today" };
    const parsed = JSON.parse(raw) as unknown;
    if (!parsed || typeof parsed !== "object") return { kind: "today" };
    const candidate = parsed as Partial<SidebarView> & { projectId?: unknown };
    if (
      candidate.kind === "today" ||
      candidate.kind === "kanban" ||
      candidate.kind === "global" ||
      candidate.kind === "personal" ||
      candidate.kind === "schedule"
    ) {
      return { kind: candidate.kind };
    }
    if (
      candidate.kind === "project" &&
      typeof candidate.projectId === "string" &&
      candidate.projectId.length > 0
    ) {
      return { kind: "project", projectId: candidate.projectId };
    }
  } catch {
    // Ignore storage failures
  }
  return { kind: "today" };
}

const VALID_SORTS: TaskSortOption[] = [
  "smart",
  "updated_desc",
  "started_desc",
  "started_asc",
  "created_desc",
  "created_asc",
  "priority_asc",
  "project_asc",
  "title_asc",
];

export function BoardApp() {
  const store = useYatdStore();
  const [view, setView] = useState<SidebarView>(loadSavedView);
  const [filter, setFilter] = useState<TaskStatusFilter>("all");
  const [searchQuery, setSearchQuery] = useState("");
  const [projectFilter, setProjectFilter] = useState<string>("all");
  const [priorityFilter, setPriorityFilter] = useState<PriorityFilter>("all");
  const [agentFilter, setAgentFilter] = useState<string>("all");
  const [sortBy, setSortBy] = useState<TaskSortOption>(() => {
    try {
      const saved = window.localStorage.getItem(DAILY_SORT_STORAGE_KEY) as TaskSortOption | null;
      return saved && VALID_SORTS.includes(saved) ? saved : "smart";
    } catch {
      return "smart";
    }
  });
  const [sidebarHidden, setSidebarHidden] = useState<boolean>(() => {
    try {
      return window.localStorage.getItem(SIDEBAR_STORAGE_KEY) === "1";
    } catch {
      return false;
    }
  });
  const [doneTodayCollapsed, setDoneTodayCollapsed] = useState<boolean>(() => {
    try {
      return window.localStorage.getItem(DONE_TODAY_STORAGE_KEY) === "1";
    } catch {
      return false;
    }
  });
  const [taskInput, setTaskInput] = useState("");
  const [subtaskParentId, setSubtaskParentId] = useState<string | null>(null);
  const [subtaskInput, setSubtaskInput] = useState("");
  const [subtaskForReview, setSubtaskForReview] = useState(false);
  const [collapsedIds, setCollapsedIds] = useState<Set<string>>(() => new Set());
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(null);
  const [contextMenu, setContextMenu] = useState<{
    taskId: string;
    x: number;
    y: number;
  } | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [addingProject, setAddingProject] = useState(false);
  const [newProjectName, setNewProjectName] = useState("");
  const [savedKanbanViews, setSavedKanbanViews] = useState<KanbanSavedView[]>(() =>
    loadSavedViews(),
  );
  const [activeSavedViewId, setActiveSavedViewId] = useState<string | null>(() =>
    loadActiveSavedViewId(loadSavedViews()),
  );
  const [kanbanDimension, setKanbanDimension] = useState<KanbanDimension>(() =>
    loadKanbanDimension(),
  );
  const [kanbanSubGroup, setKanbanSubGroup] = useState<KanbanSubGroup>(() =>
    loadKanbanSubGroup(loadKanbanDimension()),
  );
  const [kanbanShowDone, setKanbanShowDone] = useState<boolean>(() =>
    loadStoredBool(KANBAN_SHOW_DONE_STORAGE_KEY, true),
  );
  const [kanbanHideEmpty, setKanbanHideEmpty] = useState<boolean>(() =>
    loadStoredBool(KANBAN_HIDE_EMPTY_STORAGE_KEY, false),
  );
  const [kanbanFlattenSubtasks, setKanbanFlattenSubtasks] = useState<boolean>(() =>
    loadStoredBool(KANBAN_FLATTEN_SUBTASKS_STORAGE_KEY, false),
  );
  const [sidebarViewsCollapsed, setSidebarViewsCollapsed] = useState<boolean>(() =>
    loadStoredBool(SIDEBAR_VIEWS_COLLAPSED_STORAGE_KEY, false),
  );

  useEffect(() => {
    saveSavedViews(savedKanbanViews);
  }, [savedKanbanViews]);

  useEffect(() => {
    saveActiveSavedViewId(activeSavedViewId);
  }, [activeSavedViewId]);

  useEffect(() => {
    try {
      window.localStorage.setItem(KANBAN_DIMENSION_STORAGE_KEY, kanbanDimension);
    } catch {
      // Ignore storage failures
    }
    if (kanbanSubGroup === kanbanDimension) {
      setKanbanSubGroup("none");
    }
  }, [kanbanDimension, kanbanSubGroup]);

  useEffect(() => {
    try {
      window.localStorage.setItem(KANBAN_SUBGROUP_STORAGE_KEY, kanbanSubGroup);
    } catch {
      // Ignore storage failures
    }
  }, [kanbanSubGroup]);

  useEffect(() => {
    try {
      window.localStorage.setItem(KANBAN_SHOW_DONE_STORAGE_KEY, kanbanShowDone ? "1" : "0");
    } catch {
      // Ignore storage failures
    }
  }, [kanbanShowDone]);

  useEffect(() => {
    try {
      window.localStorage.setItem(KANBAN_HIDE_EMPTY_STORAGE_KEY, kanbanHideEmpty ? "1" : "0");
    } catch {
      // Ignore storage failures
    }
  }, [kanbanHideEmpty]);

  useEffect(() => {
    try {
      window.localStorage.setItem(
        KANBAN_FLATTEN_SUBTASKS_STORAGE_KEY,
        kanbanFlattenSubtasks ? "1" : "0",
      );
    } catch {
      // Ignore storage failures
    }
  }, [kanbanFlattenSubtasks]);

  useEffect(() => {
    try {
      window.localStorage.setItem(
        SIDEBAR_VIEWS_COLLAPSED_STORAGE_KEY,
        sidebarViewsCollapsed ? "1" : "0",
      );
    } catch {
      // Ignore storage failures
    }
  }, [sidebarViewsCollapsed]);

  useEffect(() => {
    try {
      window.localStorage.setItem(SIDEBAR_STORAGE_KEY, sidebarHidden ? "1" : "0");
    } catch {
      // Ignore storage failures
    }
  }, [sidebarHidden]);

  useEffect(() => {
    try {
      window.localStorage.setItem(DONE_TODAY_STORAGE_KEY, doneTodayCollapsed ? "1" : "0");
    } catch {
      // Ignore storage failures
    }
  }, [doneTodayCollapsed]);

  useEffect(() => {
    try {
      window.localStorage.setItem(DAILY_SORT_STORAGE_KEY, sortBy);
    } catch {
      // Ignore storage failures
    }
  }, [sortBy]);

  useEffect(() => {
    try {
      window.localStorage.setItem(ACTIVE_VIEW_STORAGE_KEY, JSON.stringify(view));
    } catch {
      // Ignore storage failures
    }
  }, [view]);

  useEffect(() => {
    if (view.kind !== "today" && view.kind !== "kanban") {
      setProjectFilter("all");
    }
  }, [view.kind]);

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey && e.key === "\\") {
        e.preventDefault();
        setSidebarHidden((v) => !v);
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, []);

  const snapshot = store.snapshot;
  const projects = snapshot?.settings.projects ?? [];
  const dayStartHour = snapshot?.settings.dayStartHour ?? 4;
  const openTasks = snapshot?.open ?? [];
  const doneToday = snapshot?.doneToday ?? [];
  const allTasks = useMemo(() => [...openTasks, ...doneToday], [openTasks, doneToday]);

  const projectMap = useMemo(() => {
    const map = new Map<string, Project>();
    for (const p of projects) map.set(p.dataSourceID, p);
    return map;
  }, [projects]);

  useEffect(() => {
    if (view.kind === "project" && projects.length > 0 && !projectMap.has(view.projectId)) {
      setView({ kind: "today" });
    }
  }, [view, projects.length, projectMap]);

  const globalProject = projects.find((p) => p.kind === "global");
  const personalProject = projects.find((p) => p.kind === "personal");
  const regularProjects = projects.filter((p) => p.kind !== "global" && p.kind !== "personal");

  const progressMap = useMemo(() => computeChildProgress(allTasks), [allTasks]);
  const childMap = useMemo(() => buildChildMap(allTasks), [allTasks]);
  const taskMap = useMemo(() => {
    const map = new Map<string, TodoTask>();
    for (const t of allTasks) map.set(t.id, t);
    return map;
  }, [allTasks]);

  const now = new Date();
  const allRanked = useMemo(() => rankTasks(openTasks, now, dayStartHour), [openTasks, dayStartHour]);
  const overdueTasks = useMemo(
    () => getOverdueTasks(openTasks, now, dayStartHour),
    [openTasks, dayStartHour],
  );
  const timelineTasks = useMemo(
    () => getTimelineTasks(allTasks, now, dayStartHour),
    [allTasks, dayStartHour],
  );

  const activeProject =
    view.kind === "project"
      ? projectMap.get(view.projectId)
      : view.kind === "global"
        ? globalProject
        : view.kind === "personal"
          ? personalProject
          : undefined;

  const projectNameMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const p of projects) map.set(p.dataSourceID, p.name);
    return map;
  }, [projects]);

  const baseScopedTasks = useMemo(() => {
    let base = allRanked;
    if (view.kind === "project") {
      base = base.filter((t) => t.projectId === view.projectId);
    } else if (view.kind === "global") {
      base = base.filter((t) => t.projectId === globalProject?.dataSourceID);
    } else if (view.kind === "personal") {
      base = base.filter((t) => t.projectId === personalProject?.dataSourceID);
    }
    return base;
  }, [allRanked, view, globalProject, personalProject]);

  const availableProjects = useMemo(() => {
    const counts = new Map<string, number>();
    for (const t of baseScopedTasks) {
      if (!t.projectId) continue;
      counts.set(t.projectId, (counts.get(t.projectId) ?? 0) + 1);
    }
    return Array.from(counts.entries())
      .map(([id, count]) => ({
        id,
        name: projectNameMap.get(id) ?? "Unknown",
        count,
      }))
      .sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }));
  }, [baseScopedTasks, projectNameMap]);

  const availableAgents = useMemo(() => collectDistinctAgents(baseScopedTasks), [baseScopedTasks]);

  const scopedTasks = useMemo(
    () =>
      filterAndSortTasks(baseScopedTasks, {
        search: searchQuery,
        projectId: view.kind === "today" ? projectFilter : "all",
        status: filter,
        priority: priorityFilter,
        agent: agentFilter,
        sort: sortBy,
        projectNames: projectNameMap,
      }),
    [
      baseScopedTasks,
      searchQuery,
      view.kind,
      projectFilter,
      filter,
      priorityFilter,
      agentFilter,
      sortBy,
      projectNameMap,
    ],
  );

  const hasActiveFilters =
    searchQuery.trim().length > 0 ||
    ((view.kind === "today" || view.kind === "kanban") && projectFilter !== "all") ||
    filter !== "all" ||
    priorityFilter !== "all" ||
    agentFilter !== "all";

  const hasActiveControls = hasActiveFilters || sortBy !== "smart";

  const resetFilters = (includeSort = true) => {
    setSearchQuery("");
    setProjectFilter("all");
    setFilter("all");
    setPriorityFilter("all");
    setAgentFilter("all");
    if (includeSort) {
      setSortBy("smart");
    }
  };

  const scopedDoneToday = useMemo(() => {
    if (view.kind === "project") return doneToday.filter((t) => t.projectId === view.projectId);
    if (view.kind === "global")
      return doneToday.filter((t) => t.projectId === globalProject?.dataSourceID);
    if (view.kind === "personal")
      return doneToday.filter((t) => t.projectId === personalProject?.dataSourceID);
    return doneToday;
  }, [doneToday, view, globalProject, personalProject]);

  const scopedOverdue = useMemo(() => {
    if (view.kind === "project") return overdueTasks.filter((t) => t.projectId === view.projectId);
    if (view.kind === "global")
      return overdueTasks.filter((t) => t.projectId === globalProject?.dataSourceID);
    if (view.kind === "personal")
      return overdueTasks.filter((t) => t.projectId === personalProject?.dataSourceID);
    return overdueTasks;
  }, [overdueTasks, view, globalProject, personalProject]);

  const selectedTask = allTasks.find((t) => t.id === selectedTaskId) ?? null;

  const currentKanbanConfig: KanbanViewConfig = {
    dimension: kanbanDimension,
    subGroup: kanbanSubGroup === kanbanDimension ? "none" : kanbanSubGroup,
    showDone: kanbanShowDone,
    hideEmpty: kanbanHideEmpty,
    flattenSubtasks: kanbanFlattenSubtasks,
    searchQuery,
    projectFilter,
    statusFilter: filter,
    priorityFilter,
    agentFilter,
    sortBy,
  };

  const applyKanbanViewConfig = (cfg: KanbanViewConfig) => {
    setKanbanDimension(cfg.dimension);
    setKanbanSubGroup(cfg.subGroup === cfg.dimension ? "none" : cfg.subGroup);
    setKanbanShowDone(cfg.showDone);
    setKanbanHideEmpty(cfg.hideEmpty);
    setKanbanFlattenSubtasks(cfg.flattenSubtasks);
    setSearchQuery(cfg.searchQuery);
    setProjectFilter(
      cfg.projectFilter !== "all" && projects.length > 0 && !projectMap.has(cfg.projectFilter)
        ? "all"
        : cfg.projectFilter,
    );
    setFilter(cfg.statusFilter);
    setPriorityFilter(cfg.priorityFilter);
    setAgentFilter(cfg.agentFilter);
    setSortBy(cfg.sortBy);
  };

  const handleSelectSavedView = (sv: KanbanSavedView) => {
    setView({ kind: "kanban" });
    setActiveSavedViewId(sv.id);
    applyKanbanViewConfig(sv.config);
  };

  const handleSaveNewKanbanView = (name: string) => {
    const { views, created } = createSavedView(savedKanbanViews, name, currentKanbanConfig);
    setSavedKanbanViews(views);
    setActiveSavedViewId(created.id);
  };

  const handleUpdateSavedKanbanView = (id: string) => {
    setSavedKanbanViews((prev) => updateSavedViewConfig(prev, id, currentKanbanConfig));
  };

  const handleRevertSavedKanbanView = (sv: KanbanSavedView) => {
    applyKanbanViewConfig(sv.config);
  };

  const handleRenameSavedKanbanView = (id: string, name: string) => {
    setSavedKanbanViews((prev) => renameSavedView(prev, id, name));
  };

  const handleDuplicateSavedKanbanView = (id: string) => {
    const { views, duplicated } = duplicateSavedView(savedKanbanViews, id);
    setSavedKanbanViews(views);
    if (duplicated) {
      setActiveSavedViewId(duplicated.id);
      applyKanbanViewConfig(duplicated.config);
    }
  };

  const handleDeleteSavedKanbanView = (id: string) => {
    const next = deleteSavedView(savedKanbanViews, id);
    setSavedKanbanViews(next);
    if (activeSavedViewId === id) {
      setActiveSavedViewId(next[0]?.id ?? null);
    }
  };

  const activeSavedView = savedKanbanViews.find((v) => v.id === activeSavedViewId) ?? null;

  const viewTitle =
    view.kind === "today"
      ? "Today"
      : view.kind === "kanban"
        ? activeSavedView
          ? `Kanban · ${activeSavedView.name}`
          : "Kanban Board"
        : view.kind === "global"
          ? "Global"
          : view.kind === "personal"
            ? "Personal"
            : view.kind === "schedule"
              ? "Schedule"
              : activeProject?.name ?? "Project";

  const handleTaskAdd = async (e: React.FormEvent) => {
    e.preventDefault();
    const text = taskInput.trim();
    if (!text) return;
    setTaskInput("");
    await store.quickAdd({
      text,
      defaultProjectId: activeProject?.dataSourceID ?? null,
    });
  };

  const openSubtaskForm = (parentId: string) => {
    if (view.kind === "kanban") {
      setSelectedTaskId(parentId);
      return;
    }
    setSubtaskParentId(parentId);
    setSubtaskInput("");
    setSubtaskForReview(false);
    setCollapsedIds((prev) => {
      if (!prev.has(parentId)) return prev;
      const next = new Set(prev);
      next.delete(parentId);
      return next;
    });
  };

  const toggleExpand = (taskId: string) => {
    setCollapsedIds((prev) => {
      const next = new Set(prev);
      if (next.has(taskId)) {
        next.delete(taskId);
      } else {
        next.add(taskId);
      }
      return next;
    });
  };

  const handleSubtaskSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!subtaskParentId || !subtaskInput.trim()) return;
    const title = subtaskInput.trim();
    setSubtaskInput("");
    await store.sliceTask(
      subtaskParentId,
      title,
      subtaskForReview ? { status: "Review" } : undefined,
    );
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
    const res = await store.moveTask(task.id, targetProjectId);
    if (res?.task && selectedTaskId === task.id) {
      setSelectedTaskId(res.task.id);
    }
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

  const renderTaskNode = (
    task: TodoTask,
    showProjectBadge: boolean,
    isSubtask: boolean,
    showParentChip: boolean,
    visited: Set<string>,
  ): React.ReactNode => {
    if (visited.has(task.id)) return null;
    const nextVisited = new Set(visited);
    nextVisited.add(task.id);

    const children = childMap.get(task.id) ?? [];
    const hasChildren = children.length > 0;
    const expanded = !collapsedIds.has(task.id);
    const showingInlineForm = subtaskParentId === task.id;
    const parentTask =
      showParentChip && task.parentId ? taskMap.get(task.parentId) : undefined;

    return (
      <div key={task.id} className="task-node">
        <TaskRow
          task={task}
          project={task.projectId ? projectMap.get(task.projectId) : undefined}
          progress={progressMap.get(task.id)}
          parentTask={parentTask}
          isSubtask={isSubtask}
          hasChildren={hasChildren}
          expanded={expanded}
          onToggleExpand={() => toggleExpand(task.id)}
          showProjectBadge={showProjectBadge}
          selected={task.id === selectedTaskId}
          dayStartHour={dayStartHour}
          onSelect={() => setSelectedTaskId(task.id)}
          onContextMenu={(e) => setContextMenu({ taskId: task.id, x: e.clientX, y: e.clientY })}
          onToggleDone={() =>
            task.done ? void store.reopenTask(task.id) : void store.completeTask(task.id)
          }
          onStart={() => void store.startTask(task.id)}
          onStatusChange={(next) => handleStatusChange(task, next)}
          onAddSubtask={() => openSubtaskForm(task.id)}
        />

        {((hasChildren && expanded) || showingInlineForm) && (
          <div className="subtask-group">
            {hasChildren &&
              expanded &&
              children.map((child) =>
                renderTaskNode(child, showProjectBadge, true, false, nextVisited),
              )}
            {showingInlineForm && (
              <form
                className="subtask-inline-form"
                onSubmit={(e) => void handleSubtaskSubmit(e)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    setSubtaskParentId(null);
                  }
                }}
              >
                <input
                  className="input"
                  autoFocus
                  placeholder={`Add subtask under "${task.title}"…`}
                  value={subtaskInput}
                  onChange={(e) => setSubtaskInput(e.target.value)}
                />
                <button
                  type="button"
                  className={`pill-tab ${subtaskForReview ? "active" : ""}`}
                  title="Mark subtask as Review (needs confirmation)"
                  onClick={() => setSubtaskForReview((v) => !v)}
                >
                  Confirm
                </button>
                <button type="submit" className="btn btn-primary">
                  Add
                </button>
                <button
                  type="button"
                  className="btn"
                  onClick={() => setSubtaskParentId(null)}
                >
                  Done
                </button>
              </form>
            )}
          </div>
        )}
      </div>
    );
  };

  const renderTaskTree = (list: TodoTask[], showProjectBadge: boolean) =>
    getRootTasksForList(list).map((task) =>
      renderTaskNode(task, showProjectBadge, false, true, new Set()),
    );

  const renderDoneTodaySection = (showProjectBadge: boolean) => {
    if (scopedDoneToday.length === 0) return null;
    return (
      <>
        <button
          type="button"
          className="section-toggle-header"
          aria-expanded={!doneTodayCollapsed}
          title={doneTodayCollapsed ? "Show completed tasks" : "Hide completed tasks"}
          onClick={() => setDoneTodayCollapsed((v) => !v)}
        >
          <span className="section-toggle-left">
            {doneTodayCollapsed ? <ChevronRight size={14} /> : <ChevronDown size={14} />}
            <span>Done Today ({scopedDoneToday.length})</span>
          </span>
          <span className="section-toggle-hint">
            {doneTodayCollapsed ? "Show" : "Hide"}
          </span>
        </button>
        {!doneTodayCollapsed && (
          <div className="task-list">
            {renderTaskTree(scopedDoneToday, showProjectBadge)}
          </div>
        )}
      </>
    );
  };

  const renderFilterSortBar = (showProjectFilter: boolean) => (
    <div className="list-toolbar">
      <div className="toolbar-search">
        <Search size={13} className="toolbar-search-icon" />
        <input
          className="toolbar-search-input"
          placeholder="Filter by title, ID, notes, agent…"
          value={searchQuery}
          onChange={(e) => setSearchQuery(e.target.value)}
        />
        {searchQuery && (
          <button
            type="button"
            className="toolbar-search-clear"
            aria-label="Clear search"
            onClick={() => setSearchQuery("")}
          >
            <X size={12} />
          </button>
        )}
      </div>

      {showProjectFilter && (
        <select
          className={`toolbar-select ${projectFilter !== "all" ? "active" : ""}`}
          aria-label="Filter by project"
          value={projectFilter}
          onChange={(e) => setProjectFilter(e.target.value)}
        >
          <option value="all">All Projects</option>
          {availableProjects.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name} ({p.count})
            </option>
          ))}
        </select>
      )}

      <select
        className={`toolbar-select ${filter !== "all" ? "active" : ""}`}
        aria-label="Filter by status"
        value={filter}
        onChange={(e) => setFilter(e.target.value as TaskStatusFilter)}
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
        onChange={(e) => setPriorityFilter(e.target.value as PriorityFilter)}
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
          onChange={(e) => setAgentFilter(e.target.value)}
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
          aria-label="Sort tasks"
          value={sortBy}
          onChange={(e) => setSortBy(e.target.value as TaskSortOption)}
        >
          <option value="smart">Smart (Default)</option>
          <option value="updated_desc">Recent Activity</option>
          <option value="started_desc">Started (Newest)</option>
          <option value="started_asc">Started (Oldest)</option>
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
          title="Reset all filters and sort"
          onClick={() => resetFilters(true)}
        >
          Reset
        </button>
      )}
    </div>
  );

  const menuTask = contextMenu ? taskMap.get(contextMenu.taskId) ?? null : null;

  const sidebarShortcut = store.platform === "darwin" ? "⌘\\" : "Ctrl+\\";
  const undoShortcut = store.platform === "darwin" ? "⌘Z" : "Ctrl+Z";

  return (
    <div className={`app-shell ${sidebarHidden ? "sidebar-hidden" : ""}`}>
      {!sidebarHidden && (
        <aside className="sidebar">
        <div className="sidebar-drag">YATD</div>

        <nav className="nav-section">
          <button
            type="button"
            className={`nav-item ${view.kind === "today" ? "active" : ""}`}
            onClick={() => setView({ kind: "today" })}
          >
            <span className="nav-item-left">
              <Sun size={15} /> <span>Today</span>
            </span>
            <span className="badge-count">{allRanked.length}</span>
          </button>

          <button
            type="button"
            className={`nav-item ${view.kind === "kanban" ? "active" : ""}`}
            onClick={() => setView({ kind: "kanban" })}
          >
            <span className="nav-item-left">
              <Columns3 size={15} /> <span>Kanban</span>
            </span>
            <span className="badge-count">{allRanked.length}</span>
          </button>

          <button
            type="button"
            className={`nav-item ${view.kind === "global" ? "active" : ""}`}
            onClick={() => setView({ kind: "global" })}
          >
            <span className="nav-item-left">
              <Globe size={15} /> <span>Global</span>
            </span>
            <span className="badge-count">
              {openTasks.filter((t) => t.projectId === globalProject?.dataSourceID).length}
            </span>
          </button>

          <button
            type="button"
            className={`nav-item ${view.kind === "personal" ? "active" : ""}`}
            onClick={() => setView({ kind: "personal" })}
          >
            <span className="nav-item-left">
              <Home size={15} /> <span>Personal</span>
            </span>
            <span className="badge-count">
              {openTasks.filter((t) => t.projectId === personalProject?.dataSourceID).length}
            </span>
          </button>

          <button
            type="button"
            className={`nav-item ${view.kind === "schedule" ? "active" : ""}`}
            onClick={() => setView({ kind: "schedule" })}
          >
            <span className="nav-item-left">
              <CalendarClock size={15} /> <span>Schedule</span>
            </span>
            <span className="badge-count">{timelineTasks.length}</span>
          </button>
        </nav>

        {savedKanbanViews.length > 0 && (
          <div className="sidebar-views-block">
            <button
              type="button"
              className="nav-section-header nav-section-toggle"
              aria-expanded={!sidebarViewsCollapsed}
              onClick={() => setSidebarViewsCollapsed((v) => !v)}
            >
              <span className="nav-section-toggle-left">
                {sidebarViewsCollapsed ? <ChevronRight size={12} /> : <ChevronDown size={12} />}
                <span>Views</span>
              </span>
              <span className="badge-count">{savedKanbanViews.length}</span>
            </button>

            {!sidebarViewsCollapsed && (
              <div className="sidebar-views-list nav-section">
                {savedKanbanViews.map((sv) => {
                  const active = view.kind === "kanban" && activeSavedViewId === sv.id;
                  return (
                    <button
                      key={sv.id}
                      type="button"
                      className={`nav-item nav-item-compact ${active ? "active" : ""}`}
                      onClick={() => handleSelectSavedView(sv)}
                    >
                      <span className="nav-item-left">
                        <Bookmark size={13} />
                        <span>{sv.name}</span>
                      </span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        )}

        <div className="nav-section-header">
          <span>Projects</span>
          <button
            type="button"
            className="icon-btn"
            title="New Project"
            onClick={() => setAddingProject((v) => !v)}
          >
            <Plus size={14} />
          </button>
        </div>

        {addingProject && (
          <form
            className="quick-add-form"
            onSubmit={(e) => {
              e.preventDefault();
              if (!newProjectName.trim()) return;
              void store.createProject(newProjectName.trim()).then(() => {
                setNewProjectName("");
                setAddingProject(false);
              });
            }}
          >
            <input
              className="input"
              autoFocus
              placeholder="Project name…"
              value={newProjectName}
              onChange={(e) => setNewProjectName(e.target.value)}
            />
          </form>
        )}

        <div className="projects-scroll nav-section">
          {regularProjects.map((p) => {
            const pCount = openTasks.filter((t) => t.projectId === p.dataSourceID).length;
            const active = view.kind === "project" && view.projectId === p.dataSourceID;
            return (
              <button
                key={p.dataSourceID}
                type="button"
                className={`nav-item ${active ? "active" : ""}`}
                onClick={() => setView({ kind: "project", projectId: p.dataSourceID })}
              >
                <span className="nav-item-left">
                  <FolderKanban size={15} />
                  <span>{p.name}</span>
                </span>
                <span className="badge-count">{pCount}</span>
              </button>
            );
          })}
        </div>

        <div className="sidebar-footer">
          <div className="sync-row">
            <span>
              <span className={`dot ${store.connection.connected ? "ok" : "offline"}`} />
              {store.connection.connected
                ? snapshot?.lastSync
                  ? `Synced ${formatShortTime(snapshot.lastSync)}`
                  : "Daemon ready"
                : "Reconnecting…"}
            </span>
            {snapshot && snapshot.pendingCount > 0 && (
              <span className="badge-count">{snapshot.pendingCount} queued</span>
            )}
          </div>

          <div className="footer-actions">
            <button
              type="button"
              className="btn"
              style={{ flex: 1 }}
              disabled={store.isSyncing}
              onClick={() => void store.sync()}
            >
              <RefreshCw size={13} /> {store.isSyncing ? "Syncing" : "Sync"}
            </button>
            <button
              type="button"
              className="btn"
              title="Toggle Floating Mini Panel"
              onClick={() => void window.yatd.togglePanel()}
            >
              <LayoutPanelTop size={14} />
            </button>
            <button
              type="button"
              className="btn"
              title="Settings"
              onClick={() => setShowSettings(true)}
            >
              <Settings size={14} />
            </button>
          </div>
        </div>
        </aside>
      )}

      <main className="main-area">
        <header className={`topbar ${sidebarHidden && store.platform === "darwin" ? "topbar-mac-inset" : ""}`}>
          <div className="topbar-left">
            <button
              type="button"
              className="icon-btn topbar-toggle-btn"
              aria-label={sidebarHidden ? "Show sidebar" : "Hide sidebar"}
              aria-expanded={!sidebarHidden}
              title={`${sidebarHidden ? "Show" : "Hide"} sidebar (${sidebarShortcut})`}
              onClick={() => setSidebarHidden((v) => !v)}
            >
              {sidebarHidden ? <PanelLeftOpen size={16} /> : <PanelLeftClose size={16} />}
            </button>
            <h1 className="topbar-title">{viewTitle}</h1>
          </div>

          <div className="topbar-actions">
            <button
              type="button"
              className="icon-btn"
              disabled={!store.canUndo || store.isUndoing}
              title={
                store.lastUndoLabel
                  ? `Undo: ${store.lastUndoLabel} (${undoShortcut})`
                  : `Nothing to undo (${undoShortcut})`
              }
              aria-label="Undo last action"
              onClick={() => void store.undo()}
            >
              <Undo2 size={15} />
            </button>
            {view.kind !== "schedule" && (
              <div className="filter-pills">
                {(
                  [
                    ["all", "All"],
                    ["needs_me", "Needs Me"],
                    ["Started", "Started"],
                  ] as const
                ).map(([key, label]) => (
                  <button
                    key={key}
                    type="button"
                    className={`pill-tab ${filter === key ? "active" : ""}`}
                    onClick={() => setFilter(key)}
                  >
                    {label}
                  </button>
                ))}
              </div>
            )}
            {sidebarHidden && (
              <div className="topbar-compact-actions">
                <button
                  type="button"
                  className="icon-btn"
                  title={store.isSyncing ? "Syncing…" : "Sync Now"}
                  disabled={store.isSyncing}
                  onClick={() => void store.sync()}
                >
                  <RefreshCw size={15} />
                </button>
                <button
                  type="button"
                  className="icon-btn"
                  title="Toggle Floating Mini Panel"
                  onClick={() => void window.yatd.togglePanel()}
                >
                  <LayoutPanelTop size={15} />
                </button>
                <button
                  type="button"
                  className="icon-btn"
                  title="Settings"
                  onClick={() => setShowSettings(true)}
                >
                  <Settings size={15} />
                </button>
              </div>
            )}
          </div>
        </header>

        <div className={`workspace-scroll ${view.kind === "kanban" ? "workspace-kanban" : ""}`}>
          {(store.actionError || snapshot?.lastError || (!store.connection.connected && store.connection.error)) && (
            <div className="banner error">
              <span>{store.actionError ?? snapshot?.lastError ?? store.connection.error}</span>
              {store.actionError && (
                <button type="button" className="icon-btn" onClick={store.clearError}>
                  <X size={14} />
                </button>
              )}
            </div>
          )}

          {store.authMode === "none" && projects.length === 0 && (
            <div className="banner">
              <div className="banner-head">
                <span>Connect YATD to Notion</span>
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => setShowSettings(true)}
                >
                  Open Settings
                </button>
              </div>
              <span style={{ fontSize: 12.5, color: "var(--text-muted)" }}>
                Add your Notion integration token (or run <code>ntn login</code>) to sync projects,
                Global &amp; Personal reminder lists, and Herdr panels across macOS, Windows, and
                iPhone.
              </span>
            </div>
          )}

          {view.kind !== "schedule" && view.kind !== "kanban" && scopedOverdue.length > 0 && (
            <div className="banner warn">
              <div className="banner-head">
                <span>Morning Triage · {scopedOverdue.length} overdue task(s)</span>
                <button
                  type="button"
                  className="btn"
                  onClick={() => void store.carryOverMany(scopedOverdue.map((t) => t.id))}
                >
                  Carry All to Today
                </button>
              </div>
              <div className="triage-list">
                {scopedOverdue.map((t) => (
                  <div key={t.id} className="triage-row">
                    <span>{t.title}</span>
                    <div style={{ display: "flex", gap: 6 }}>
                      <button
                        type="button"
                        className="btn"
                        onClick={() => void store.carryOver(t.id)}
                      >
                        Today
                      </button>
                      <button
                        type="button"
                        className="btn"
                        onClick={() =>
                          void store.updateTask(t.id, [{ type: "date", value: null }])
                        }
                      >
                        Clear date
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            </div>
          )}

          {view.kind === "kanban" ? (
            <KanbanView
              openTasks={allRanked}
              doneToday={doneToday}
              projects={projects}
              projectMap={projectMap}
              projectNameMap={projectNameMap}
              taskMap={taskMap}
              progressMap={progressMap}
              childMap={childMap}
              dayStartHour={dayStartHour}
              selectedTaskId={selectedTaskId}
              dimension={kanbanDimension}
              onDimensionChange={setKanbanDimension}
              subGroup={kanbanSubGroup}
              onSubGroupChange={setKanbanSubGroup}
              showDone={kanbanShowDone}
              onShowDoneChange={setKanbanShowDone}
              hideEmpty={kanbanHideEmpty}
              onHideEmptyChange={setKanbanHideEmpty}
              flattenSubtasks={kanbanFlattenSubtasks}
              onFlattenSubtasksChange={setKanbanFlattenSubtasks}
              savedViews={savedKanbanViews}
              activeSavedViewId={activeSavedViewId}
              onSelectSavedView={handleSelectSavedView}
              onSaveNewView={handleSaveNewKanbanView}
              onUpdateSavedView={handleUpdateSavedKanbanView}
              onRevertSavedView={handleRevertSavedKanbanView}
              onRenameSavedView={handleRenameSavedKanbanView}
              onDuplicateSavedView={handleDuplicateSavedKanbanView}
              onDeleteSavedView={handleDeleteSavedKanbanView}
              searchQuery={searchQuery}
              onSearchQueryChange={setSearchQuery}
              projectFilter={projectFilter}
              onProjectFilterChange={setProjectFilter}
              statusFilter={filter}
              onStatusFilterChange={setFilter}
              priorityFilter={priorityFilter}
              onPriorityFilterChange={setPriorityFilter}
              agentFilter={agentFilter}
              onAgentFilterChange={setAgentFilter}
              sortBy={sortBy}
              onSortByChange={setSortBy}
              hasActiveControls={hasActiveControls}
              onResetFilters={() => resetFilters(true)}
              onSelectTask={(id) => setSelectedTaskId(id)}
              onContextMenuTask={(taskId, x, y) => setContextMenu({ taskId, x, y })}
              onToggleDone={(t) =>
                t.done ? void store.reopenTask(t.id) : void store.completeTask(t.id)
              }
              onStartTask={(t) => void store.startTask(t.id)}
              onStatusChange={handleStatusChange}
              onUpdateTask={store.updateTask}
              onMoveToProject={handleMoveToProject}
              onQuickAdd={store.quickAdd}
              onAddSubtask={(t) => setSelectedTaskId(t.id)}
            />
          ) : view.kind === "schedule" ? (
            <div className="column-card">
              <div className="column-head">
                <h2>Today&apos;s Timeline</h2>
                <span className="badge-count">{timelineTasks.length}</span>
              </div>
              {timelineTasks.length === 0 ? (
                <div className="empty-state">
                  Nothing scheduled today. Quick-add with <code>@10:00</code> or{" "}
                  <code>^14:30</code>.
                </div>
              ) : (
                <div className="task-list">
                  {renderTaskTree(timelineTasks, true)}
                </div>
              )}
            </div>
          ) : (
            <section className="column-card">
              <div className="column-head">
                <h2>
                  {view.kind === "today"
                    ? "Today Across Active Projects"
                    : view.kind === "project"
                      ? activeProject?.name ?? "Project Tasks"
                      : `${viewTitle} Reminders`}
                </h2>
                <span className="badge-count">
                  {hasActiveFilters
                    ? `${scopedTasks.length} / ${baseScopedTasks.length}`
                    : scopedTasks.length}
                </span>
              </div>

              <form className="quick-add-form" onSubmit={(e) => void handleTaskAdd(e)}>
                <input
                  className="input"
                  placeholder={
                    view.kind === "global"
                      ? "Add Global reminder… (!h ^16:00)"
                      : view.kind === "personal"
                        ? "Add Personal reminder… (!m)"
                        : view.kind === "project"
                          ? "Add task… (@10:00 ^14:30 !h ~ ?ready)"
                          : "Quick add (@10:00 !h ~ #g #p #project)…"
                  }
                  value={taskInput}
                  onChange={(e) => setTaskInput(e.target.value)}
                />
                <button type="submit" className="btn btn-primary">
                  Add
                </button>
              </form>

              {renderFilterSortBar(view.kind === "today")}

              {scopedTasks.length === 0 ? (
                baseScopedTasks.length > 0 && hasActiveFilters ? (
                  <div className="empty-state">
                    <div>No tasks match the current filters.</div>
                    <div className="empty-state-actions">
                      <button
                        type="button"
                        className="btn"
                        onClick={() => resetFilters(false)}
                      >
                        Reset filters
                      </button>
                    </div>
                  </div>
                ) : (
                  <div className="empty-state">
                    {view.kind === "project"
                      ? "No open tasks for this project."
                      : "All clear here!"}
                  </div>
                )
              ) : (
                <div className="task-list">
                  {renderTaskTree(scopedTasks, view.kind === "today")}
                </div>
              )}

              {renderDoneTodaySection(view.kind === "today")}
            </section>
          )}
        </div>
      </main>

      {selectedTask && (
        <TaskInspector
          task={selectedTask}
          allTasks={allTasks}
          defaultMachine={store.resolvedMachine}
          onSelectTask={(id) => setSelectedTaskId(id)}
          onAddSubtask={store.sliceTask}
          onAttachAgent={store.attachAgent}
          onDetachAgent={store.detachAgent}
          onToggleDone={(t) =>
            t.done ? void store.reopenTask(t.id) : void store.completeTask(t.id)
          }
          onStatusChange={handleStatusChange}
          onClose={() => setSelectedTaskId(null)}
          onSave={store.updateTask}
          onDelete={store.trashTask}
        />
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
          onInspect={(t) => setSelectedTaskId(t.id)}
          onAddSubtask={(t) => openSubtaskForm(t.id)}
          onDelete={(t) => {
            if (selectedTaskId === t.id) setSelectedTaskId(null);
            void store.trashTask(t.id);
          }}
        />
      )}

      {store.toast && (
        <div className="toast-bar" role="status" aria-live="polite">
          <span className="toast-message">{store.toast.message}</span>
          <div className="toast-actions">
            {store.toast.canUndo && (
              <button
                type="button"
                className="btn toast-btn"
                disabled={store.isUndoing}
                onClick={() => void store.undo()}
              >
                <Undo2 size={13} />
                <span>Undo</span>
              </button>
            )}
            {!store.toast.canUndo &&
              store.toast.taskId &&
              taskMap.has(store.toast.taskId) && (
                <button
                  type="button"
                  className="btn toast-btn"
                  onClick={() => {
                    if (store.toast?.taskId) {
                      setSelectedTaskId(store.toast.taskId);
                    }
                  }}
                >
                  Inspect
                </button>
              )}
            <button
              type="button"
              className="icon-btn"
              aria-label="Dismiss notification"
              onClick={store.dismissToast}
            >
              <X size={13} />
            </button>
          </div>
        </div>
      )}

      {showSettings && (
        <SettingsModal
          authMode={store.authMode}
          pollSeconds={store.pollSeconds}
          agentSyncScope={store.agentSyncScope}
          platform={store.platform}
          isSyncing={store.isSyncing}
          onClose={() => setShowSettings(false)}
          onSaveToken={store.setToken}
          onInitLists={store.initLists}
          onCreateProject={async (name, kind) => {
            await store.createProject(name, kind);
          }}
          onSetPollSeconds={store.setPollSeconds}
          onSetAgentSyncScope={store.setAgentSyncScope}
        />
      )}
    </div>
  );
}
