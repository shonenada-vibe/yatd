import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, expect, it } from "vitest";

import { resolveAssetPath } from "../../main/assetPaths";
import { createNdjsonParser, locateYatdBinary } from "../../main/daemon";
import type { TodoTask } from "../types";
import {
  buildChildMap,
  collectDescendantIds,
  computeChildProgress,
  formatRelativeDateTime,
  formatRelativeTimeRange,
  formatShortTime,
  getOverdueDailyTasks,
  getRootTasksForList,
  rankDailyTasks,
  rankLongTermTasks,
  summarizeAgentSessions,
} from "./tasks";

function makeTask(overrides: Partial<TodoTask>): TodoTask {
  return {
    id: "id-1",
    title: "Task",
    done: false,
    createdTime: "2026-12-03T01:00:00.000Z",
    horizon: "Daily",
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

  it("ranks blocked/review, started, overdue, and priority daily tasks", () => {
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

    const ranked = rankDailyTasks([tTodayLow, tBlocked, tOverdue, tStarted], now, 4);
    expect(ranked.map((t) => t.id)).toEqual(["blocked", "started", "overdue", "low"]);
    expect(getOverdueDailyTasks([tTodayLow, tOverdue], now, 4).map((t) => t.id)).toEqual([
      "overdue",
    ]);
  });

  it("sorts long-term tasks and computes child progress", () => {
    const ltOpen = makeTask({ id: "lt-open", horizon: "Long-term", status: "Open" });
    const ltStarted = makeTask({ id: "lt-started", horizon: "Long-term", status: "Started" });
    const childDone = makeTask({
      id: "c1",
      done: true,
      status: "Done",
      parentId: "lt-started",
    });
    const childOpen = makeTask({ id: "c2", parentId: "lt-started" });

    const rankedLt = rankLongTermTasks([ltOpen, ltStarted, childDone, childOpen]);
    expect(rankedLt.map((t) => t.id)).toEqual(["lt-started", "lt-open"]);

    const progress = computeChildProgress([ltStarted, childDone, childOpen]);
    expect(progress.get("lt-started")).toEqual({ done: 1, total: 2, needsReview: 0 });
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
});
