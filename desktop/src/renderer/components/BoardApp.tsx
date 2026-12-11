import { useEffect, useMemo, useState } from "react";
import {
  CalendarClock,
  ChevronDown,
  ChevronRight,
  FolderKanban,
  Globe,
  Home,
  LayoutPanelTop,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  RefreshCw,
  Settings,
  Sun,
  X,
} from "lucide-react";

import { useYatdStore } from "../hooks/useYatdStore";
import {
  buildChildMap,
  computeChildProgress,
  formatShortTime,
  getOverdueDailyTasks,
  getRootTasksForList,
  getTimelineTasks,
  rankDailyTasks,
  rankLongTermTasks,
} from "../lib/tasks";
import type { Project, TaskStatus, TodoTask } from "../types";
import { SettingsModal } from "./SettingsModal";
import { TaskInspector } from "./TaskInspector";
import { TaskRow } from "./TaskRow";

type SidebarView =
  | { kind: "today" }
  | { kind: "global" }
  | { kind: "personal" }
  | { kind: "schedule" }
  | { kind: "project"; projectId: string };

type DailyFilter = "all" | "needs_me" | "started";

const SIDEBAR_STORAGE_KEY = "yatd.sidebarHidden";
const DONE_TODAY_STORAGE_KEY = "yatd.doneTodayCollapsed";

export function BoardApp() {
  const store = useYatdStore();
  const [view, setView] = useState<SidebarView>({ kind: "today" });
  const [filter, setFilter] = useState<DailyFilter>("all");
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
  const [dailyInput, setDailyInput] = useState("");
  const [ltInput, setLtInput] = useState("");
  const [subtaskParentId, setSubtaskParentId] = useState<string | null>(null);
  const [subtaskInput, setSubtaskInput] = useState("");
  const [subtaskForReview, setSubtaskForReview] = useState(false);
  const [collapsedIds, setCollapsedIds] = useState<Set<string>>(() => new Set());
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [addingProject, setAddingProject] = useState(false);
  const [newProjectName, setNewProjectName] = useState("");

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
  const allDaily = useMemo(() => rankDailyTasks(openTasks, now, dayStartHour), [openTasks, dayStartHour]);
  const overdueDaily = useMemo(
    () => getOverdueDailyTasks(openTasks, now, dayStartHour),
    [openTasks, dayStartHour],
  );
  const timelineTasks = useMemo(
    () => getTimelineTasks(allTasks, now, dayStartHour),
    [allTasks, dayStartHour],
  );
  const allLongTerm = useMemo(() => rankLongTermTasks(openTasks), [openTasks]);

  const activeProject =
    view.kind === "project"
      ? projectMap.get(view.projectId)
      : view.kind === "global"
        ? globalProject
        : view.kind === "personal"
          ? personalProject
          : undefined;

  const filterDaily = (list: TodoTask[]) => {
    if (filter === "needs_me") {
      return list.filter((t) => t.status === "Blocked" || t.status === "Review");
    }
    if (filter === "started") {
      return list.filter((t) => t.status === "Started");
    }
    return list;
  };

  const scopedDaily = useMemo(() => {
    let base = allDaily;
    if (view.kind === "project") {
      base = base.filter((t) => t.projectId === view.projectId);
    } else if (view.kind === "global") {
      base = base.filter((t) => t.projectId === globalProject?.dataSourceID);
    } else if (view.kind === "personal") {
      base = base.filter((t) => t.projectId === personalProject?.dataSourceID);
    }
    return filterDaily(base);
  }, [allDaily, view, globalProject, personalProject, filter]);

  const scopedDoneToday = useMemo(() => {
    if (view.kind === "project") return doneToday.filter((t) => t.projectId === view.projectId);
    if (view.kind === "global")
      return doneToday.filter((t) => t.projectId === globalProject?.dataSourceID);
    if (view.kind === "personal")
      return doneToday.filter((t) => t.projectId === personalProject?.dataSourceID);
    return doneToday;
  }, [doneToday, view, globalProject, personalProject]);

  const scopedLongTerm = useMemo(() => {
    if (view.kind === "project") {
      return allLongTerm.filter((t) => t.projectId === view.projectId);
    }
    return allLongTerm;
  }, [allLongTerm, view]);

  const scopedOverdue = useMemo(() => {
    if (view.kind === "project") return overdueDaily.filter((t) => t.projectId === view.projectId);
    if (view.kind === "global")
      return overdueDaily.filter((t) => t.projectId === globalProject?.dataSourceID);
    if (view.kind === "personal")
      return overdueDaily.filter((t) => t.projectId === personalProject?.dataSourceID);
    return overdueDaily;
  }, [overdueDaily, view, globalProject, personalProject]);

  const selectedTask = allTasks.find((t) => t.id === selectedTaskId) ?? null;

  const viewTitle =
    view.kind === "today"
      ? "Today"
      : view.kind === "global"
        ? "Global"
        : view.kind === "personal"
          ? "Personal"
          : view.kind === "schedule"
            ? "Schedule"
            : activeProject?.name ?? "Project";

  const handleDailyAdd = async (e: React.FormEvent) => {
    e.preventDefault();
    const text = dailyInput.trim();
    if (!text) return;
    setDailyInput("");
    await store.quickAdd({
      text,
      defaultProjectId: activeProject?.dataSourceID ?? null,
      defaultHorizon: "Daily",
    });
  };

  const handleLongTermAdd = async (e: React.FormEvent) => {
    e.preventDefault();
    const text = ltInput.trim();
    if (!text) return;
    setLtInput("");
    await store.quickAdd({
      text,
      defaultProjectId: activeProject?.dataSourceID ?? null,
      defaultHorizon: "Long-term",
    });
  };

  const openSubtaskForm = (parentId: string) => {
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

  const sidebarShortcut = store.platform === "darwin" ? "⌘\\" : "Ctrl+\\";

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
            <span className="badge-count">{allDaily.length}</span>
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
            const pDaily = openTasks.filter(
              (t) => t.projectId === p.dataSourceID && t.horizon === "Daily",
            ).length;
            const pLt = openTasks.filter(
              (t) => t.projectId === p.dataSourceID && t.horizon === "Long-term",
            ).length;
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
                <span className="badge-count">
                  {pDaily}/{pLt}
                </span>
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
            {view.kind !== "schedule" && (
              <div className="filter-pills">
                {(
                  [
                    ["all", "All"],
                    ["needs_me", "Needs Me"],
                    ["started", "Started"],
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

        <div className="workspace-scroll">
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

          {view.kind !== "schedule" && scopedOverdue.length > 0 && (
            <div className="banner warn">
              <div className="banner-head">
                <span>Morning Triage · {scopedOverdue.length} unfinished daily task(s)</span>
                <button
                  type="button"
                  className="btn"
                  onClick={() => {
                    for (const t of scopedOverdue) void store.carryOver(t.id);
                  }}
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
                          void store.updateTask(t.id, [
                            { type: "horizon", value: "Long-term" },
                            { type: "date", value: null },
                          ])
                        }
                      >
                        → Long-term
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            </div>
          )}

          {view.kind === "schedule" ? (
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
          ) : view.kind === "project" ? (
            <div className="split-grid">
              <section className="column-card">
                <div className="column-head">
                  <h2>Daily (1-day tasks)</h2>
                  <span className="badge-count">{scopedDaily.length}</span>
                </div>

                <form className="quick-add-form" onSubmit={(e) => void handleDailyAdd(e)}>
                  <input
                    className="input"
                    placeholder="Add daily task… (@10:00 ^14:30 !h ?ready)"
                    value={dailyInput}
                    onChange={(e) => setDailyInput(e.target.value)}
                  />
                  <button type="submit" className="btn btn-primary">
                    Add
                  </button>
                </form>

                {scopedDaily.length === 0 ? (
                  <div className="empty-state">No open daily tasks for this project.</div>
                ) : (
                  <div className="task-list">
                    {renderTaskTree(scopedDaily, false)}
                  </div>
                )}

                {renderDoneTodaySection(false)}
              </section>

              <section className="column-card">
                <div className="column-head">
                  <h2>Long-term Milestones</h2>
                  <span className="badge-count">{scopedLongTerm.length}</span>
                </div>

                <form className="quick-add-form" onSubmit={(e) => void handleLongTermAdd(e)}>
                  <input
                    className="input"
                    placeholder="Add long-term task… (!h ?started)"
                    value={ltInput}
                    onChange={(e) => setLtInput(e.target.value)}
                  />
                  <button type="submit" className="btn">
                    Add
                  </button>
                </form>

                {scopedLongTerm.length === 0 ? (
                  <div className="empty-state">
                    No long-term goals yet. Add one above or add subtasks directly under any goal.
                  </div>
                ) : (
                  <div className="task-list">
                    {renderTaskTree(scopedLongTerm, false)}
                  </div>
                )}
              </section>
            </div>
          ) : (
            <section className="column-card">
              <div className="column-head">
                <h2>
                  {view.kind === "today"
                    ? "Today Across Active Projects"
                    : `${viewTitle} Reminders`}
                </h2>
                <span className="badge-count">{scopedDaily.length}</span>
              </div>

              <form className="quick-add-form" onSubmit={(e) => void handleDailyAdd(e)}>
                <input
                  className="input"
                  placeholder={
                    view.kind === "global"
                      ? "Add Global reminder… (!h ^16:00)"
                      : view.kind === "personal"
                        ? "Add Personal reminder… (!m)"
                        : "Quick add (@10:00 !h +lt #g #p #project)…"
                  }
                  value={dailyInput}
                  onChange={(e) => setDailyInput(e.target.value)}
                />
                <button type="submit" className="btn btn-primary">
                  Add
                </button>
              </form>

              {scopedDaily.length === 0 ? (
                <div className="empty-state">All clear here!</div>
              ) : (
                <div className="task-list">
                  {renderTaskTree(scopedDaily, view.kind === "today")}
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
          onCreateProject={store.createProject}
          onSetPollSeconds={store.setPollSeconds}
          onSetAgentSyncScope={store.setAgentSyncScope}
        />
      )}
    </div>
  );
}
