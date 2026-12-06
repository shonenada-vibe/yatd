import { describe, expect, it } from "vitest";

import { createNdjsonParser } from "../../main/daemon";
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
