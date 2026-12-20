import { describe, expect, it } from "vitest";

import type { Project, TodoTask } from "../types";
import {
  buildKanbanColumns,
  buildKanbanQuickAdd,
  buildKanbanSwimlanes,
  NO_AGENT_KEY,
  NO_PRIORITY_KEY,
  resolveKanbanDropAction,
  UNASSIGNED_PROJECT_KEY,
} from "./kanban";
import {
  areViewConfigsEqual,
  createDefaultViewConfig,
  createSavedView,
  DEFAULT_SAVED_VIEWS,
  deleteSavedView,
  duplicateSavedView,
  loadActiveSavedViewId,
  loadSavedViews,
  renameSavedView,
  sanitizeViewConfig,
  saveActiveSavedViewId,
  saveSavedViews,
  suggestViewName,
  updateSavedViewConfig,
} from "./kanbanViews";

function makeTask(overrides: Partial<TodoTask> & { id: string }): TodoTask {
  return {
    title: `Task ${overrides.id}`,
    done: false,
    status: "Open",
    createdTime: "2026-12-18T08:00:00Z",
    ...overrides,
  };
}

const PROJECTS: Project[] = [
  { dataSourceID: "p-alpha", name: "Alpha", kind: "project" },
  { dataSourceID: "p-global", name: "Global", kind: "global" },
];

describe("Kanban grouping and swimlanes", () => {
  const now = new Date(2026, 11, 19, 13, 0, 0); // Dec 19, 2026 13:00 local

  it("groups tasks by status with optional Done Today and hideEmpty", () => {
    const tasks = [
      makeTask({ id: "t1", status: "Open" }),
      makeTask({ id: "t2", status: "Started" }),
      makeTask({ id: "t3", status: "Review" }),
      makeTask({ id: "t4", status: "Done", done: true }),
    ];

    const withDone = buildKanbanColumns({
      tasks,
      dimension: "status",
      projects: PROJECTS,
      includeDone: true,
      now,
    });
    expect(withDone.map((c) => c.key)).toEqual([
      "Open",
      "Ready",
      "Started",
      "Blocked",
      "Review",
      "Done",
    ]);
    expect(withDone.find((c) => c.key === "Done")?.tasks.map((t) => t.id)).toEqual(["t4"]);

    const hideEmptyCols = buildKanbanColumns({
      tasks,
      dimension: "status",
      projects: PROJECTS,
      includeDone: false,
      hideEmpty: true,
      now,
    });
    expect(hideEmptyCols.map((c) => c.key)).toEqual(["Open", "Started", "Review"]);
  });

  it("groups tasks by priority, project, schedule, and agent", () => {
    const tasks = [
      makeTask({
        id: "overdue",
        priority: "High",
        projectId: "p-alpha",
        date: { start: "2026-12-17", hasTime: false },
        agentSessions: [{ agent: "codex", sessionId: "s1" }],
      }),
      makeTask({
        id: "today",
        priority: "Medium",
        projectId: "p-global",
        date: { start: "2026-12-19", hasTime: false },
        agentSessions: [
          { agent: "codex", sessionId: "s2" },
          { agent: "claude", sessionId: "s3" },
        ],
      }),
      makeTask({
        id: "tomorrow",
        priority: "Low",
        projectId: "p-alpha",
        date: { start: "2026-12-20", hasTime: false },
      }),
      makeTask({
        id: "upcoming",
        projectId: "p-alpha",
        date: { start: "2026-12-25", hasTime: false },
      }),
      makeTask({
        id: "someday",
        projectId: null,
        date: null,
      }),
    ];

    const byPriority = buildKanbanColumns({
      tasks,
      dimension: "priority",
      projects: PROJECTS,
      includeDone: false,
      now,
    });
    expect(byPriority.find((c) => c.key === "High")?.tasks.map((t) => t.id)).toEqual(["overdue"]);
    expect(byPriority.find((c) => c.key === NO_PRIORITY_KEY)?.tasks.map((t) => t.id)).toEqual([
      "upcoming",
      "someday",
    ]);

    const byProject = buildKanbanColumns({
      tasks,
      dimension: "project",
      projects: PROJECTS,
      includeDone: false,
      now,
    });
    expect(byProject.map((c) => c.key)).toEqual(["p-alpha", "p-global", UNASSIGNED_PROJECT_KEY]);
    expect(byProject.find((c) => c.key === UNASSIGNED_PROJECT_KEY)?.tasks.map((t) => t.id)).toEqual(
      ["someday"],
    );

    const bySchedule = buildKanbanColumns({
      tasks,
      dimension: "schedule",
      projects: PROJECTS,
      includeDone: false,
      now,
    });
    expect(bySchedule.find((c) => c.key === "overdue")?.tasks.map((t) => t.id)).toEqual(["overdue"]);
    expect(bySchedule.find((c) => c.key === "today")?.tasks.map((t) => t.id)).toEqual(["today"]);
    expect(bySchedule.find((c) => c.key === "tomorrow")?.tasks.map((t) => t.id)).toEqual([
      "tomorrow",
    ]);
    expect(bySchedule.find((c) => c.key === "upcoming")?.tasks.map((t) => t.id)).toEqual([
      "upcoming",
    ]);
    expect(bySchedule.find((c) => c.key === "someday")?.tasks.map((t) => t.id)).toEqual(["someday"]);

    const byAgent = buildKanbanColumns({
      tasks,
      dimension: "agent",
      projects: PROJECTS,
      includeDone: false,
      now,
    });
    expect(byAgent.find((c) => c.key === "codex")?.tasks.map((t) => t.id)).toEqual([
      "overdue",
      "today",
    ]);
    expect(byAgent.find((c) => c.key === "claude")?.tasks.map((t) => t.id)).toEqual(["today"]);
    expect(byAgent.find((c) => c.key === NO_AGENT_KEY)?.tasks.map((t) => t.id)).toEqual([
      "tomorrow",
      "upcoming",
      "someday",
    ]);
  });

  it("builds swimlanes across two dimensions", () => {
    const tasks = [
      makeTask({ id: "t1", status: "Open", priority: "High", projectId: "p-alpha" }),
      makeTask({ id: "t2", status: "Started", priority: "High", projectId: "p-alpha" }),
      makeTask({ id: "t3", status: "Open", priority: "Low", projectId: "p-global" }),
    ];

    const columns = buildKanbanColumns({
      tasks,
      dimension: "status",
      projects: PROJECTS,
      includeDone: false,
      hideEmpty: true,
      now,
    });

    const lanes = buildKanbanSwimlanes(
      columns,
      tasks,
      "priority",
      PROJECTS,
      false,
      true,
      now,
    );

    expect(lanes.map((l) => l.key)).toEqual(["High", "Low"]);
    expect(lanes[0].totalCount).toBe(2);
    expect(lanes[0].cells.Open.map((t) => t.id)).toEqual(["t1"]);
    expect(lanes[0].cells.Started.map((t) => t.id)).toEqual(["t2"]);
    expect(lanes[1].cells.Open.map((t) => t.id)).toEqual(["t3"]);
    expect(lanes[1].cells.Started).toEqual([]);
  });
});

describe("Kanban drag-and-drop and inline quick-add", () => {
  const now = new Date(2026, 11, 19, 13, 0, 0);

  it("resolves drop actions for status, priority, project, schedule, and agent", () => {
    const openTask = makeTask({
      id: "t1",
      status: "Open",
      priority: "Low",
      projectId: "p-alpha",
      date: null,
    });
    const doneTask = makeTask({
      id: "t2",
      status: "Done",
      done: true,
      finishedAt: "2026-12-19T10:00:00Z",
      projectId: "p-alpha",
    });

    expect(resolveKanbanDropAction(openTask, "status", "Done", now)).toEqual({
      kind: "complete",
      taskId: "t1",
    });
    expect(resolveKanbanDropAction(openTask, "status", "Started", now)).toEqual({
      kind: "start",
      taskId: "t1",
    });
    expect(resolveKanbanDropAction(doneTask, "status", "Review", now)).toEqual({
      kind: "update",
      taskId: "t2",
      changes: [
        { type: "status", value: "Review" },
        { type: "done", value: false },
        { type: "finishedAt", value: null },
      ],
    });
    expect(resolveKanbanDropAction(openTask, "priority", "High", now)).toEqual({
      kind: "update",
      taskId: "t1",
      changes: [{ type: "priority", value: "High" }],
    });
    expect(resolveKanbanDropAction(openTask, "priority", NO_PRIORITY_KEY, now)).toEqual({
      kind: "update",
      taskId: "t1",
      changes: [{ type: "priority", value: null }],
    });
    expect(resolveKanbanDropAction(openTask, "project", "p-global", now)).toEqual({
      kind: "move_project",
      taskId: "t1",
      targetProjectId: "p-global",
    });
    expect(resolveKanbanDropAction(openTask, "schedule", "today", now)).toEqual({
      kind: "update",
      taskId: "t1",
      changes: [{ type: "date", value: { start: "2026-12-19", end: null, hasTime: false } }],
    });
    expect(resolveKanbanDropAction(openTask, "schedule", "tomorrow", now)).toEqual({
      kind: "update",
      taskId: "t1",
      changes: [{ type: "date", value: { start: "2026-12-20", end: null, hasTime: false } }],
    });
    expect(resolveKanbanDropAction(openTask, "schedule", "overdue", now)).toEqual({
      kind: "none",
    });
    expect(resolveKanbanDropAction(openTask, "agent", "codex", now)).toEqual({
      kind: "none",
    });
  });

  it("builds inline quick-add payloads combining column and swimlane dimensions", () => {
    const spec = buildKanbanQuickAdd("Ship kanban view", {
      dimension: "status",
      columnKey: "Review",
      subGroup: "priority",
      subGroupKey: "High",
      defaultProjectId: "p-alpha",
      now,
    });
    expect(spec).toEqual({
      payload: {
        text: "Ship kanban view ?review !h",
        defaultProjectId: "p-alpha",
      },
      followUpChanges: [],
    });

    const tomorrowSpec = buildKanbanQuickAdd("Follow up", {
      dimension: "schedule",
      columnKey: "tomorrow",
      subGroup: "project",
      subGroupKey: "p-global",
      now,
    });
    expect(tomorrowSpec).toEqual({
      payload: {
        text: "Follow up",
        defaultProjectId: "p-global",
      },
      followUpChanges: [
        { type: "date", value: { start: "2026-12-20", end: null, hasTime: false } },
      ],
    });
  });
});

describe("Kanban saved views CRUD and persistence", () => {
  function createMemoryStorage(): Storage {
    const map = new Map<string, string>();
    return {
      get length() {
        return map.size;
      },
      clear: () => map.clear(),
      getItem: (k: string) => map.get(k) ?? null,
      key: (i: number) => Array.from(map.keys())[i] ?? null,
      removeItem: (k: string) => {
        map.delete(k);
      },
      setItem: (k: string, v: string) => {
        map.set(k, v);
      },
    };
  }

  it("seeds default views and persists create/update/rename/duplicate/delete", () => {
    const storage = createMemoryStorage();
    const initial = loadSavedViews(storage);
    expect(initial.map((v) => v.id)).toEqual(DEFAULT_SAVED_VIEWS.map((v) => v.id));
    expect(loadActiveSavedViewId(initial, storage)).toBe("preset-status");

    const customCfg = createDefaultViewConfig({
      dimension: "priority",
      subGroup: "project",
      statusFilter: "needs_me",
      hideEmpty: true,
    });
    const { views: afterCreate, created } = createSavedView(
      initial,
      "Urgent Review",
      customCfg,
      "v-custom",
    );
    expect(created.id).toBe("v-custom");
    expect(afterCreate).toHaveLength(initial.length + 1);

    const afterRename = renameSavedView(afterCreate, "v-custom", "Triage Matrix");
    expect(afterRename.find((v) => v.id === "v-custom")?.name).toBe("Triage Matrix");

    const updatedCfg = createDefaultViewConfig({
      ...customCfg,
      priorityFilter: "High",
    });
    const afterUpdate = updateSavedViewConfig(afterRename, "v-custom", updatedCfg);
    expect(afterUpdate.find((v) => v.id === "v-custom")?.config.priorityFilter).toBe("High");

    const { views: afterDup, duplicated } = duplicateSavedView(afterUpdate, "v-custom", "v-copy");
    expect(duplicated?.name).toBe("Triage Matrix (Copy)");
    expect(duplicated?.config).toEqual(updatedCfg);

    saveSavedViews(afterDup, storage);
    saveActiveSavedViewId("v-copy", storage);

    const reloaded = loadSavedViews(storage);
    expect(reloaded.find((v) => v.id === "v-copy")?.name).toBe("Triage Matrix (Copy)");
    expect(loadActiveSavedViewId(reloaded, storage)).toBe("v-copy");

    const afterDelete = deleteSavedView(reloaded, "v-copy");
    expect(afterDelete.some((v) => v.id === "v-copy")).toBe(false);
  });

  it("detects modified configs, sanitizes invalid data, and suggests smart view names", () => {
    const a = createDefaultViewConfig({ dimension: "status", searchQuery: "  auth " });
    const b = createDefaultViewConfig({ dimension: "status", searchQuery: "auth" });
    const c = createDefaultViewConfig({ dimension: "status", searchQuery: "auth", hideEmpty: true });

    expect(areViewConfigsEqual(a, b)).toBe(true);
    expect(areViewConfigsEqual(a, c)).toBe(false);

    const sanitized = sanitizeViewConfig({
      dimension: "priority",
      subGroup: "priority", // same as dimension -> must reset to none
      sortBy: "invalid_sort",
    });
    expect(sanitized.dimension).toBe("priority");
    expect(sanitized.subGroup).toBe("none");
    expect(sanitized.sortBy).toBe("smart");

    const names = new Map([["p-alpha", "Alpha"]]);
    expect(
      suggestViewName(
        createDefaultViewConfig({ dimension: "status", subGroup: "priority" }),
        names,
      ),
    ).toBe("Status × Priority");
    expect(
      suggestViewName(
        createDefaultViewConfig({
          dimension: "schedule",
          projectFilter: "p-alpha",
          statusFilter: "needs_me",
        }),
        names,
      ),
    ).toBe("Alpha · Needs Me (Schedule)");
  });
});
