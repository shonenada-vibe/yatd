import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, expect, it } from "vitest";

import { resolveAssetPath } from "../../main/assetPaths";
import { createNdjsonParser, locateYatdBinary } from "../../main/daemon";
import {
  readWindowStates,
  sanitizeWindowState,
  WindowStateStore,
  writeWindowStates,
} from "../../main/windowState";
import type { TodoTask } from "../types";
import {
  buildChildMap,
  collectDescendantIds,
  collectDistinctAgents,
  computeChildProgress,
  filterAndSortTasks,
  formatRelativeDate,
  formatRelativeDateTime,
  formatRelativeTimeRange,
  formatShortTime,
  getOverdueTasks,
  getRootTasksForList,
  rankTasks,
  summarizeAgentSessions,
} from "./tasks";
import {
  buildCompleteUndoAction,
  buildCompleteUndoLabel,
  buildReverseChanges,
  describeUpdateChanges,
  formatTaskLabel,
  MAX_UNDO_STACK,
  pushUndoEntry,
  type UndoEntry,
} from "./undo";

function makeTask(overrides: Partial<TodoTask>): TodoTask {
  return {
    id: "id-1",
    title: "Task",
    done: false,
    createdTime: "2026-12-03T01:00:00.000Z",
    status: "Open",
    ...overrides,
  };
}

describe("createNdjsonParser", () => {
  it("handles split chunks and multiple lines in one chunk", () => {
    const received: unknown[] = [];
    const feed = createNdjsonParser((v) => received.push(v));

    feed('{"kind":"ok","message":');
    expect(received).toHaveLength(0);
    feed('"pong"}\n{"kind":"event","snapshot":null}\n');
    expect(received).toEqual([
      { kind: "ok", message: "pong" },
      { kind: "event", snapshot: null },
    ]);
  });
});

describe("task ranking and progress helpers", () => {
  const now = new Date(2026, 11, 3, 10, 0, 0);

  it("ranks blocked/review, started, overdue, today, and upcoming tasks", () => {
    const tTodayLow = makeTask({
      id: "low",
      priority: "Low",
      date: { start: "2026-12-03", hasTime: false },
    });
    const tBlocked = makeTask({
      id: "blocked",
      status: "Blocked",
      date: { start: "2026-12-03", hasTime: false },
    });
    const tOverdue = makeTask({
      id: "overdue",
      date: { start: "2026-12-02", hasTime: false },
    });
    const tStarted = makeTask({
      id: "started",
      status: "Started",
      startedAt: "2026-12-03T08:00:00.000Z",
      date: { start: "2026-12-03", hasTime: false },
    });
    const tUpcomingLater = makeTask({
      id: "upcoming-later",
      date: { start: "2026-12-10", hasTime: false },
    });
    const tUpcomingSoon = makeTask({
      id: "upcoming-soon",
      date: { start: "2026-12-05", hasTime: false },
    });

    const ranked = rankTasks(
      [tUpcomingLater, tTodayLow, tBlocked, tOverdue, tStarted, tUpcomingSoon],
      now,
      4,
    );
    expect(ranked.map((t) => t.id)).toEqual([
      "blocked",
      "started",
      "overdue",
      "low",
      "upcoming-soon",
      "upcoming-later",
    ]);
    expect(getOverdueTasks([tTodayLow, tOverdue, tUpcomingSoon], now, 4).map((t) => t.id)).toEqual([
      "overdue",
    ]);
  });

  it("computes child progress across tasks", () => {
    const parentStarted = makeTask({ id: "p-started", status: "Started" });
    const childDone = makeTask({
      id: "c1",
      done: true,
      status: "Done",
      parentId: "p-started",
    });
    const childOpen = makeTask({ id: "c2", parentId: "p-started" });

    const progress = computeChildProgress([parentStarted, childDone, childOpen]);
    expect(progress.get("p-started")).toEqual({ done: 1, total: 2, needsReview: 0 });
  });

  it("tracks review/blocked subtask counts, nested roots, and cyclic descendants", () => {
    const parent = makeTask({ id: "p1", title: "Parent" });
    const subOpen = makeTask({ id: "s1", parentId: "p1", status: "Open" });
    const subReview = makeTask({ id: "s2", parentId: "p1", status: "Review" });
    const subDone = makeTask({ id: "s3", parentId: "p1", done: true, status: "Done" });
    const orphanChild = makeTask({ id: "s4", parentId: "hidden-parent", status: "Review" });

    const progress = computeChildProgress([parent, subOpen, subReview, subDone]);
    expect(progress.get("p1")).toEqual({ done: 1, total: 3, needsReview: 1 });

    const roots = getRootTasksForList([parent, subOpen, subReview, orphanChild]);
    expect(roots.map((t) => t.id)).toEqual(["p1", "s4"]);

    const childMap = buildChildMap([parent, subOpen, subReview, subDone]);
    expect(childMap.get("p1")?.map((t) => t.id)).toEqual(["s2", "s1", "s3"]);

    // Cycle safety in collectDescendantIds
    const cyclicA = makeTask({ id: "a", parentId: "b" });
    const cyclicB = makeTask({ id: "b", parentId: "a" });
    const leaf = makeTask({ id: "c", parentId: "b" });
    expect(collectDescendantIds("a", [cyclicA, cyclicB, leaf])).toEqual(new Set(["b", "c"]));
  });

  it("summarizes single and multi-agent session associations", () => {
    expect(summarizeAgentSessions([])).toBeNull();
    expect(
      summarizeAgentSessions([
        { agent: "codex", sessionId: "thr-1", machine: "mac-mini", model: "gpt-5" },
      ]),
    ).toEqual({
      label: "codex · mac-mini",
      tooltip: "codex · gpt-5 · mac-mini · thr-1",
    });
    expect(
      summarizeAgentSessions([
        { agent: "codex", sessionId: "thr-1", machine: "mac-mini", model: "gpt-5" },
        { agent: "antigravity-cli", sessionId: "conv-2", machine: "mac-mini", model: "gemini" },
      ]),
    ).toEqual({
      label: "codex, antigravity-cli · mac-mini",
      tooltip: "codex · gpt-5 · mac-mini · thr-1\nantigravity-cli · gemini · mac-mini · conv-2",
    });
  });
});

describe("locateYatdBinary", () => {
  it("prioritizes bundled resourcesPath/bin/<exe> over fallback paths", () => {
    const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "yatd-bin-test-"));
    const resourcesDir = path.join(tmpRoot, "resources");
    const appRoot = path.join(tmpRoot, "app");
    const exeName = process.platform === "win32" ? "yatd.exe" : "yatd";

    const bundledBin = path.join(resourcesDir, "bin", exeName);
    const localResourcesBin = path.join(appRoot, "resources", "bin", exeName);
    fs.mkdirSync(path.dirname(bundledBin), { recursive: true });
    fs.mkdirSync(path.dirname(localResourcesBin), { recursive: true });
    fs.writeFileSync(bundledBin, "bundled");
    fs.writeFileSync(localResourcesBin, "local");

    try {
      expect(locateYatdBinary(appRoot, resourcesDir)).toBe(bundledBin);
      expect(locateYatdBinary(appRoot, path.join(tmpRoot, "missing"))).toBe(localResourcesBin);
    } finally {
      fs.rmSync(tmpRoot, { recursive: true, force: true });
    }
  });
});

describe("resolveAssetPath", () => {
  it("resolves real PNG tray and app icons in desktop/assets", () => {
    const desktopRoot = path.resolve(__dirname, "../../..");
    for (const filename of ["trayTemplate.png", "trayTemplate@2x.png", "icon.png"]) {
      const resolved = resolveAssetPath(desktopRoot, filename, path.join(desktopRoot, "missing"));
      expect(resolved).not.toBeNull();
      const header = fs.readFileSync(resolved!).subarray(0, 4);
      expect(Array.from(header)).toEqual([0x89, 0x50, 0x4e, 0x47]);
    }
  });
});

describe("date and time formatting", () => {
  const now = new Date(2026, 11, 12, 17, 0);

  it("formats Today, Yesterday, Tomorrow, same-year dates, and other years", () => {
    const todayIso = new Date(2026, 11, 12, 9, 30).toISOString();
    const yesterdayIso = new Date(2026, 11, 11, 20, 26).toISOString();
    const tomorrowIso = new Date(2026, 11, 13, 14, 15).toISOString();
    const earlierSameYearIso = new Date(2026, 11, 5, 11, 43).toISOString();
    const prevYearIso = new Date(2025, 10, 20, 8, 5).toISOString();

    expect(formatRelativeDateTime(todayIso, now)).toBe(`Today ${formatShortTime(todayIso)}`);
    expect(formatRelativeDateTime(yesterdayIso, now)).toBe(
      `Yesterday ${formatShortTime(yesterdayIso)}`,
    );
    expect(formatRelativeDateTime(tomorrowIso, now)).toBe(
      `Tomorrow ${formatShortTime(tomorrowIso)}`,
    );

    const earlierText = formatRelativeDateTime(earlierSameYearIso, now);
    expect(earlierText).not.toContain("Today");
    expect(earlierText).not.toContain("Yesterday");
    expect(earlierText).toContain(formatShortTime(earlierSameYearIso));
    expect(earlierText).not.toContain("2026");

    const prevYearText = formatRelativeDateTime(prevYearIso, now);
    expect(prevYearText).toContain("2025");
    expect(prevYearText).toContain(formatShortTime(prevYearIso));
  });

  it("formats same-day and cross-day time ranges", () => {
    const todayStart = new Date(2026, 11, 12, 9, 0).toISOString();
    const todayEnd = new Date(2026, 11, 12, 10, 30).toISOString();
    const tomorrowEnd = new Date(2026, 11, 13, 10, 30).toISOString();

    expect(formatRelativeTimeRange(todayStart, todayEnd, now)).toBe(
      `Today ${formatShortTime(todayStart)}–${formatShortTime(todayEnd)}`,
    );
    expect(formatRelativeTimeRange(todayStart, tomorrowEnd, now)).toBe(
      `Today ${formatShortTime(todayStart)}–Tomorrow ${formatShortTime(tomorrowEnd)}`,
    );
  });

  it("formats date-only values as Today, Yesterday, Tomorrow, or calendar dates", () => {
    expect(formatRelativeDate("2026-12-12", false, now)).toBe("Today");
    expect(formatRelativeDate("2026-12-11", false, now)).toBe("Yesterday");
    expect(formatRelativeDate("2026-12-13", false, now)).toBe("Tomorrow");

    const sameYearDate = formatRelativeDate("2026-12-05", false, now);
    expect(sameYearDate).not.toContain("Today");
    expect(sameYearDate).not.toContain("Yesterday");
    expect(sameYearDate).not.toContain("2026");

    expect(formatRelativeDate("2025-11-20", false, now)).toContain("2025");
  });
});

describe("filterAndSortTasks and collectDistinctAgents", () => {
  const projectNames = new Map<string, string>([
    ["p-alpha", "Alpha"],
    ["p-beta", "Beta"],
  ]);

  const tasks: TodoTask[] = [
    makeTask({
      id: "t1",
      shortId: "ALP-1",
      title: "Fix upload retry",
      projectId: "p-alpha",
      status: "Review",
      priority: "Low",
      createdTime: "2026-12-10T08:00:00.000Z",
      startedAt: "2026-12-10T09:00:00.000Z",
      lastEditedTime: "2026-12-12T10:00:00.000Z",
      agentSessions: [{ agent: "codex", sessionId: "s1", machine: "mac-mini" }],
    }),
    makeTask({
      id: "t2",
      shortId: "BET-2",
      title: "Audit sync logs",
      projectId: "p-beta",
      status: "Started",
      priority: "High",
      createdTime: "2026-12-12T06:00:00.000Z",
      startedAt: "2026-12-12T07:00:00.000Z",
      lastEditedTime: "2026-12-12T07:30:00.000Z",
      agentSessions: [{ agent: "Antigravity", sessionId: "s2", machine: "macbook" }],
    }),
    makeTask({
      id: "t3",
      shortId: "ALP-3",
      title: "Draft onboarding notes",
      projectId: "p-alpha",
      status: "Open",
      priority: undefined,
      createdTime: "2026-12-11T12:00:00.000Z",
      lastEditedTime: "2026-12-11T12:00:00.000Z",
    }),
    makeTask({
      id: "t4",
      shortId: "BET-4",
      title: "Blocked schema check",
      projectId: "p-beta",
      status: "Blocked",
      priority: "Medium",
      createdTime: "2026-12-09T12:00:00.000Z",
      agentSessions: [{ agent: "CODEX", sessionId: "s4" }],
    }),
  ];

  it("deduplicates and sorts distinct agent names case-insensitively", () => {
    expect(collectDistinctAgents(tasks)).toEqual(["Antigravity", "codex"]);
  });

  it("filters by project, status, priority, agent, and search query", () => {
    expect(
      filterAndSortTasks(tasks, { projectId: "p-alpha", projectNames }).map((t) => t.id),
    ).toEqual(["t1", "t3"]);

    expect(
      filterAndSortTasks(tasks, { status: "needs_me", projectNames }).map((t) => t.id),
    ).toEqual(["t1", "t4"]);

    expect(
      filterAndSortTasks(tasks, { status: "Review", projectNames }).map((t) => t.id),
    ).toEqual(["t1"]);

    expect(
      filterAndSortTasks(tasks, { priority: "none", projectNames }).map((t) => t.id),
    ).toEqual(["t3"]);

    expect(
      filterAndSortTasks(tasks, { agent: "__any__", projectNames }).map((t) => t.id),
    ).toEqual(["t1", "t2", "t4"]);

    expect(
      filterAndSortTasks(tasks, { agent: "__none__", projectNames }).map((t) => t.id),
    ).toEqual(["t3"]);

    expect(
      filterAndSortTasks(tasks, { agent: "codex", projectNames }).map((t) => t.id),
    ).toEqual(["t1", "t4"]);

    expect(
      filterAndSortTasks(tasks, { search: "macbook", projectNames }).map((t) => t.id),
    ).toEqual(["t2"]);

    expect(
      filterAndSortTasks(tasks, { search: "alp-3", projectNames }).map((t) => t.id),
    ).toEqual(["t3"]);
  });

  it("sorts across all supported TaskSortOption modes", () => {
    expect(
      filterAndSortTasks(tasks, { sort: "smart", projectNames }).map((t) => t.id),
    ).toEqual(["t1", "t2", "t3", "t4"]);

    expect(
      filterAndSortTasks(tasks, { sort: "updated_desc", projectNames }).map((t) => t.id),
    ).toEqual(["t1", "t2", "t3", "t4"]);

    expect(
      filterAndSortTasks(tasks, { sort: "started_desc", projectNames }).map((t) => t.id),
    ).toEqual(["t2", "t1", "t3", "t4"]);

    expect(
      filterAndSortTasks(tasks, { sort: "started_asc", projectNames }).map((t) => t.id),
    ).toEqual(["t1", "t2", "t4", "t3"]);

    expect(
      filterAndSortTasks(tasks, { sort: "created_desc", projectNames }).map((t) => t.id),
    ).toEqual(["t2", "t3", "t1", "t4"]);

    expect(
      filterAndSortTasks(tasks, { sort: "created_asc", projectNames }).map((t) => t.id),
    ).toEqual(["t4", "t1", "t3", "t2"]);

    expect(
      filterAndSortTasks(tasks, { sort: "priority_asc", projectNames }).map((t) => t.id),
    ).toEqual(["t2", "t4", "t3", "t1"]);

    expect(
      filterAndSortTasks(tasks, { sort: "project_asc", projectNames }).map((t) => t.id),
    ).toEqual(["t1", "t3", "t2", "t4"]);

    expect(
      filterAndSortTasks(tasks, { sort: "title_asc", projectNames }).map((t) => t.id),
    ).toEqual(["t2", "t4", "t3", "t1"]);
  });
});

describe("windowState persistence and sanitization", () => {
  const primary = { x: 0, y: 0, width: 1920, height: 1080 };
  const secondary = { x: 1920, y: 0, width: 1440, height: 900 };
  const defaults = { width: 1120, height: 740, minWidth: 520, minHeight: 540 };

  it("restores valid on-screen bounds along with maximized/fullscreen flags", () => {
    const result = sanitizeWindowState(
      { x: 140, y: 80, width: 1360, height: 860, isMaximized: true, isFullScreen: false },
      defaults,
      [primary],
    );
    expect(result).toEqual({
      x: 140,
      y: 80,
      width: 1360,
      height: 860,
      isMaximized: true,
      isFullScreen: false,
    });
  });

  it("clamps below minWidth/minHeight and resets off-screen bounds from disconnected monitors", () => {
    const minClamped = sanitizeWindowState(
      { x: 100, y: 100, width: 200, height: 300 },
      defaults,
      [primary],
    );
    expect(minClamped.width).toBe(520);
    expect(minClamped.height).toBe(540);
    expect(minClamped.x).toBe(100);
    expect(minClamped.y).toBe(100);

    const disconnected = sanitizeWindowState(
      { x: 2200, y: 120, width: 1280, height: 800, isMaximized: false },
      defaults,
      [primary],
    );
    expect(disconnected.x).toBeUndefined();
    expect(disconnected.y).toBeUndefined();
    expect(disconnected.width).toBe(1280);
    expect(disconnected.height).toBe(800);
  });

  it("preserves secondary monitor placement when that display is connected", () => {
    const multi = sanitizeWindowState(
      { x: 2100, y: 100, width: 1200, height: 780 },
      defaults,
      [primary, secondary],
    );
    expect(multi).toEqual({
      x: 2100,
      y: 100,
      width: 1200,
      height: 780,
      isMaximized: false,
      isFullScreen: false,
    });
  });

  it("reads, writes, and flushes window state JSON via WindowStateStore", () => {
    const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "yatd-winstate-test-"));
    const stateFile = path.join(tmpRoot, "nested", "window-state.json");
    try {
      expect(readWindowStates(stateFile)).toEqual({});

      writeWindowStates(stateFile, {
        main: { x: 80, y: 60, width: 1280, height: 820, isMaximized: false, isFullScreen: false },
      });

      const store = new WindowStateStore(stateFile);
      expect(store.get("main")).toEqual({
        x: 80,
        y: 60,
        width: 1280,
        height: 820,
        isMaximized: false,
        isFullScreen: false,
      });

      store.update("panel", { x: 1500, y: 40, width: 380, height: 560 });
      store.flush();

      const reloaded = readWindowStates(stateFile);
      expect(reloaded.panel).toEqual({ x: 1500, y: 40, width: 380, height: 560 });
    } finally {
      fs.rmSync(tmpRoot, { recursive: true, force: true });
    }
  });
});

describe("undo helpers", () => {
  it("builds exact reverse TaskChanges and concise labels", () => {
    const prev = makeTask({
      id: "task-1",
      shortId: "YATD-12",
      title: "Fix sidebar alignment",
      status: "Open",
      done: false,
      priority: "Medium",
      notes: "Original notes",
      date: { start: "2026-12-12", hasTime: false },
      startedAt: null,
      finishedAt: null,
      parentId: "parent-1",
    });

    const forward = [
      { type: "status" as const, value: "Review" as const },
      { type: "notes" as const, value: "Updated notes" },
      { type: "parentId" as const, value: null },
      { type: "priority" as const, value: "High" as const },
    ];

    expect(buildReverseChanges(prev, forward)).toEqual([
      { type: "status", value: "Open" },
      { type: "notes", value: "Original notes" },
      { type: "parentId", value: "parent-1" },
      { type: "priority", value: "Medium" },
    ]);

    expect(describeUpdateChanges(prev, [{ type: "status", value: "Review" }])).toBe(
      'Set "YATD-12 · Fix sidebar alignment" to Review',
    );
    expect(describeUpdateChanges(prev, forward)).toBe('Updated "YATD-12 · Fix sidebar alignment"');
  });

  it("caps undo stack at MAX_UNDO_STACK and truncates long labels", () => {
    const longTask = makeTask({
      id: "task-long",
      shortId: "YATD-99",
      title: "A".repeat(60),
    });
    expect(formatTaskLabel(longTask).length).toBeLessThan(55);

    let stack: UndoEntry[] = [];
    for (let i = 0; i < MAX_UNDO_STACK + 5; i += 1) {
      stack = pushUndoEntry(stack, {
        id: `u-${i}`,
        label: `Action ${i}`,
        action: { kind: "trash", taskId: `t-${i}` },
      });
    }
    expect(stack).toHaveLength(MAX_UNDO_STACK);
    expect(stack[0].id).toBe("u-5");
    expect(stack[stack.length - 1].id).toBe(`u-${MAX_UNDO_STACK + 4}`);
  });

  it("builds single or batch undo actions when completing a task with open subtasks", () => {
    const parent = makeTask({
      id: "p1",
      shortId: "YATD-10",
      title: "Ship release",
      status: "Started",
      done: false,
    });
    const child1 = makeTask({
      id: "c1",
      parentId: "p1",
      title: "Run tests",
      status: "Review",
      done: false,
    });
    const child2 = makeTask({
      id: "c2",
      parentId: "p1",
      title: "Publish tag",
      status: "Open",
      done: false,
    });

    expect(buildCompleteUndoLabel(parent, 0)).toBe('Completed "YATD-10 · Ship release"');
    expect(buildCompleteUndoAction(parent, [])).toEqual({
      kind: "update",
      taskId: "p1",
      changes: [
        { type: "done", value: false },
        { type: "status", value: "Started" },
        { type: "finishedAt", value: null },
      ],
    });

    expect(buildCompleteUndoLabel(parent, 1)).toBe(
      'Completed "YATD-10 · Ship release" (+1 subtask)',
    );
    expect(buildCompleteUndoLabel(parent, 2)).toBe(
      'Completed "YATD-10 · Ship release" (+2 subtasks)',
    );
    expect(buildCompleteUndoAction(parent, [child1, child2])).toEqual({
      kind: "batch",
      actions: [
        {
          kind: "update",
          taskId: "p1",
          changes: [
            { type: "done", value: false },
            { type: "status", value: "Started" },
            { type: "finishedAt", value: null },
          ],
        },
        {
          kind: "update",
          taskId: "c1",
          changes: [
            { type: "done", value: false },
            { type: "status", value: "Review" },
            { type: "finishedAt", value: null },
          ],
        },
        {
          kind: "update",
          taskId: "c2",
          changes: [
            { type: "done", value: false },
            { type: "status", value: "Open" },
            { type: "finishedAt", value: null },
          ],
        },
      ],
    });
  });
});
