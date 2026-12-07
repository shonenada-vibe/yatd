import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, expect, it } from "vitest";

import { resolveAssetPath } from "../../main/assetPaths";
import { createNdjsonParser, locateYatdBinary } from "../../main/daemon";
import type { TodoTask } from "../types";
import {
  computeChildProgress,
  getOverdueDailyTasks,
  rankDailyTasks,
  rankLongTermTasks,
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
    expect(progress.get("lt-started")).toEqual({ done: 1, total: 2 });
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
