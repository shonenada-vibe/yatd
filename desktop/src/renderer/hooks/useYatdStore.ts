import { useCallback, useEffect, useRef, useState } from "react";

import { collectDescendantIds } from "../lib/tasks";
import {
  buildCompleteUndoAction,
  buildCompleteUndoLabel,
  buildCompletionRestoreAction,
  buildReverseChanges,
  describeUpdateChanges,
  formatTaskLabel,
  isEditableTarget,
  pushUndoEntry,
  type UndoAction,
  type UndoEntry,
} from "../lib/undo";
import type {
  AgentSession,
  AgentSyncScope,
  AuthMode,
  DaemonConnectionState,
  ProjectKind,
  QuickAddPayload,
  StoreSnapshot,
  SubtaskOptions,
  TaskChange,
  TodoTask,
} from "../types";

export interface ToastMessage {
  id: string;
  message: string;
  canUndo?: boolean;
  taskId?: string;
}

export function useYatdStore() {
  const [snapshot, setSnapshot] = useState<StoreSnapshot | null>(null);
  const [connection, setConnection] = useState<DaemonConnectionState>({
    connected: false,
    error: null,
  });
  const [authMode, setAuthMode] = useState<AuthMode>("none");
  const [pollSeconds, setPollSecondsState] = useState<number>(20);
  const [agentSyncScope, setAgentSyncScopeState] = useState<AgentSyncScope>("all");
  const [resolvedMachine, setResolvedMachine] = useState<string | null>(null);
  const [isSyncing, setIsSyncing] = useState(false);
  const [isUndoing, setIsUndoing] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [platform, setPlatform] = useState<NodeJS.Platform>("darwin");
  const [undoStack, setUndoStack] = useState<UndoEntry[]>([]);
  const [toast, setToast] = useState<ToastMessage | null>(null);

  const snapshotRef = useRef<StoreSnapshot | null>(null);
  const undoStackRef = useRef<UndoEntry[]>([]);
  const isUndoingRef = useRef(false);
  const toastTimerRef = useRef<number | null>(null);

  snapshotRef.current = snapshot;
  undoStackRef.current = undoStack;

  const showToast = useCallback((next: Omit<ToastMessage, "id">) => {
    if (toastTimerRef.current !== null) {
      window.clearTimeout(toastTimerRef.current);
      toastTimerRef.current = null;
    }
    const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    setToast({ id, ...next });
    toastTimerRef.current = window.setTimeout(() => {
      setToast((prev) => (prev?.id === id ? null : prev));
      toastTimerRef.current = null;
    }, 5500);
  }, []);

  const dismissToast = useCallback(() => {
    if (toastTimerRef.current !== null) {
      window.clearTimeout(toastTimerRef.current);
      toastTimerRef.current = null;
    }
    setToast(null);
  }, []);

  useEffect(() => {
    return () => {
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    let active = true;

    const unsubSnap = window.yatd.onSnapshot((snap) => {
      if (active) {
        setSnapshot(snap);
        setConnection({ connected: true, error: null });
      }
    });

    const unsubConn = window.yatd.onConnection((state) => {
      if (active) {
        setConnection(state);
      }
    });

    void window.yatd.getPlatform().then((p) => {
      if (active) setPlatform(p);
    });

    void window.yatd
      .getConfig()
      .then((cfg) => {
        if (!active) return;
        setPollSecondsState(cfg.pollSeconds);
        setAgentSyncScopeState(cfg.agentSyncScope ?? "all");
        setResolvedMachine(cfg.resolvedMachine ?? cfg.machineName ?? null);
      })
      .catch(() => {
        // Ignore config fetch error while daemon starts
      });

    void window.yatd
      .authStatus()
      .then((res) => {
        if (!active) return;
        setAuthMode(res.mode);
        setSnapshot(res.snapshot);
        setConnection({ connected: true, error: null });
      })
      .catch((err) => {
        if (!active) return;
        setConnection({
          connected: false,
          error: err instanceof Error ? err.message : String(err),
        });
      });

    return () => {
      active = false;
      unsubSnap();
      unsubConn();
    };
  }, []);

  const findTaskInSnapshot = useCallback(
    (taskId: string, snap = snapshotRef.current): TodoTask | undefined => {
      if (!snap) return undefined;
      return (
        snap.open.find((t) => t.id === taskId) ??
        snap.doneToday.find((t) => t.id === taskId)
      );
    },
    [],
  );

  const recordUndo = useCallback(
    (entry: Omit<UndoEntry, "id">) => {
      const full: UndoEntry = {
        id: `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
        ...entry,
      };
      setUndoStack((prev) => pushUndoEntry(prev, full));
      showToast({ message: entry.label, canUndo: true, taskId: entry.taskId });
    },
    [showToast],
  );

  const runAction = useCallback(async <T,>(fn: () => Promise<T>): Promise<T | undefined> => {
    setActionError(null);
    try {
      return await fn();
    } catch (err) {
      setActionError(err instanceof Error ? err.message : String(err));
      return undefined;
    }
  }, []);

  const executeUndoAction = useCallback(
    async (action: UndoAction): Promise<StoreSnapshot | undefined> => {
      switch (action.kind) {
        case "update":
          return window.yatd.updateTask(action.taskId, action.changes);
        case "trash":
          return window.yatd.trashTask(action.taskId);
        case "restore":
          return window.yatd.restoreTask(action.task);
        case "move_back": {
          const res = await window.yatd.moveTask(action.currentTaskId, action.targetProjectId);
          return res?.snapshot;
        }
        case "batch": {
          let latest: StoreSnapshot | undefined;
          for (const sub of action.actions) {
            latest = await executeUndoAction(sub);
          }
          return latest;
        }
      }
    },
    [],
  );

  const undo = useCallback(async () => {
    if (isUndoingRef.current) return;
    const currentStack = undoStackRef.current;
    if (currentStack.length === 0) return;

    const entry = currentStack[currentStack.length - 1];
    isUndoingRef.current = true;
    setIsUndoing(true);
    setUndoStack((prev) => prev.slice(0, -1));

    try {
      const snap = await runAction(() => executeUndoAction(entry.action));
      if (snap) {
        setSnapshot(snap);
        showToast({
          message: `Undid: ${entry.label}`,
          canUndo: false,
          taskId: entry.taskId,
        });
      }
    } finally {
      isUndoingRef.current = false;
      setIsUndoing(false);
    }
  }, [executeUndoAction, runAction, showToast]);

  useEffect(() => {
    const unsubUndo = window.yatd.onUndo(() => {
      if (isEditableTarget(document.activeElement)) {
        void window.yatd.nativeUndo();
        return;
      }
      void undo();
    });

    const handleKeyDown = (e: KeyboardEvent) => {
      if (
        (e.metaKey || e.ctrlKey) &&
        !e.shiftKey &&
        !e.altKey &&
        e.key.toLowerCase() === "z" &&
        !isEditableTarget(document.activeElement)
      ) {
        e.preventDefault();
        void undo();
      }
    };

    window.addEventListener("keydown", handleKeyDown);
    return () => {
      unsubUndo();
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, [undo]);

  const sync = useCallback(
    async (forceFull = false) => {
      setIsSyncing(true);
      try {
        const snap = await runAction(() => window.yatd.sync(forceFull));
        if (snap) setSnapshot(snap);
      } finally {
        setIsSyncing(false);
      }
    },
    [runAction],
  );

  const quickAdd = useCallback(
    async (payload: QuickAddPayload) => {
      const res = await runAction(() => window.yatd.quickAdd(payload));
      if (res?.snapshot) setSnapshot(res.snapshot);
      if (res?.task) {
        recordUndo({
          label: `Added "${formatTaskLabel(res.task)}"`,
          taskId: res.task.id,
          action: { kind: "trash", taskId: res.task.id },
        });
      }
      return res;
    },
    [recordUndo, runAction],
  );

  const findOpenDescendants = useCallback(
    (taskId: string, snap = snapshotRef.current): TodoTask[] => {
      if (!snap) return [];
      const all = [...snap.open, ...snap.doneToday];
      const descendantIds = collectDescendantIds(taskId, all);
      if (descendantIds.size === 0) return [];
      return all.filter(
        (t) => descendantIds.has(t.id) && (!t.done || t.status !== "Done"),
      );
    },
    [],
  );

  const completeTask = useCallback(
    async (taskId: string) => {
      const prev = findTaskInSnapshot(taskId);
      const openDescendants = findOpenDescendants(taskId);
      const snap = await runAction(() => window.yatd.completeTask(taskId));
      if (snap) {
        setSnapshot(snap);
        if (prev) {
          recordUndo({
            label: buildCompleteUndoLabel(prev, openDescendants.length),
            taskId: prev.id,
            action: buildCompleteUndoAction(prev, openDescendants),
          });
        }
      }
    },
    [findOpenDescendants, findTaskInSnapshot, recordUndo, runAction],
  );

  const reopenTask = useCallback(
    async (taskId: string) => {
      const prev = findTaskInSnapshot(taskId);
      const snap = await runAction(() => window.yatd.reopenTask(taskId));
      if (snap) {
        setSnapshot(snap);
        if (prev) {
          recordUndo({
            label: `Reopened "${formatTaskLabel(prev)}"`,
            taskId: prev.id,
            action: {
              kind: "update",
              taskId: prev.id,
              changes: [
                { type: "done", value: prev.done },
                { type: "status", value: prev.status },
                { type: "finishedAt", value: prev.finishedAt ?? null },
              ],
            },
          });
        }
      }
    },
    [findTaskInSnapshot, recordUndo, runAction],
  );

  const startTask = useCallback(
    async (taskId: string) => {
      const prev = findTaskInSnapshot(taskId);
      const snap = await runAction(() => window.yatd.startTask(taskId));
      if (snap) {
        setSnapshot(snap);
        if (prev) {
          recordUndo({
            label: `Started "${formatTaskLabel(prev)}"`,
            taskId: prev.id,
            action: {
              kind: "update",
              taskId: prev.id,
              changes: [
                { type: "status", value: prev.status },
                { type: "startedAt", value: prev.startedAt ?? null },
              ],
            },
          });
        }
      }
    },
    [findTaskInSnapshot, recordUndo, runAction],
  );

  const updateTask = useCallback(
    async (taskId: string, changes: TaskChange[]) => {
      const prev = findTaskInSnapshot(taskId);
      const transitionsToDone =
        prev !== undefined &&
        ((!prev.done && changes.some((c) => c.type === "done" && c.value)) ||
          (prev.status !== "Done" &&
            changes.some((c) => c.type === "status" && c.value === "Done")));
      const openDescendants = transitionsToDone ? findOpenDescendants(taskId) : [];
      const snap = await runAction(() => window.yatd.updateTask(taskId, changes));
      if (snap) {
        setSnapshot(snap);
        if (prev && changes.length > 0) {
          const reverse = buildReverseChanges(prev, changes);
          if (reverse.length > 0) {
            const rootAction: UndoAction = {
              kind: "update",
              taskId: prev.id,
              changes: reverse,
            };
            const action: UndoAction =
              openDescendants.length > 0
                ? {
                    kind: "batch",
                    actions: [
                      rootAction,
                      ...openDescendants.map(buildCompletionRestoreAction),
                    ],
                  }
                : rootAction;
            const baseLabel = describeUpdateChanges(prev, changes);
            const label =
              openDescendants.length > 0
                ? `${baseLabel} (+${openDescendants.length} subtask${openDescendants.length === 1 ? "" : "s"})`
                : baseLabel;
            recordUndo({
              label,
              taskId: prev.id,
              action,
            });
          }
        }
      }
    },
    [findOpenDescendants, findTaskInSnapshot, recordUndo, runAction],
  );

  const sliceTask = useCallback(
    async (parentId: string, title: string, options?: SubtaskOptions) => {
      const prevIds = new Set(
        [
          ...(snapshotRef.current?.open ?? []),
          ...(snapshotRef.current?.doneToday ?? []),
        ].map((t) => t.id),
      );
      const snap = await runAction(() => window.yatd.sliceTask(parentId, title, options));
      if (snap) {
        setSnapshot(snap);
        const created = snap.open.find(
          (t) => !prevIds.has(t.id) && t.parentId === parentId,
        );
        if (created) {
          recordUndo({
            label: `Added subtask "${formatTaskLabel(created)}"`,
            taskId: created.id,
            action: { kind: "trash", taskId: created.id },
          });
        }
      }
    },
    [recordUndo, runAction],
  );

  const attachAgent = useCallback(
    async (taskId: string, session: AgentSession) => {
      const prev = findTaskInSnapshot(taskId);
      const snap = await runAction(() => window.yatd.attachAgent(taskId, session));
      if (snap) {
        setSnapshot(snap);
        if (prev) {
          recordUndo({
            label: `Attached ${session.agent} to "${formatTaskLabel(prev)}"`,
            taskId: prev.id,
            action: {
              kind: "update",
              taskId: prev.id,
              changes: [{ type: "agentSessions", value: [...(prev.agentSessions ?? [])] }],
            },
          });
        }
      }
    },
    [findTaskInSnapshot, recordUndo, runAction],
  );

  const detachAgent = useCallback(
    async (taskId: string, filter: { sessionId?: string; agent?: string }) => {
      const prev = findTaskInSnapshot(taskId);
      const snap = await runAction(() => window.yatd.detachAgent(taskId, filter));
      if (snap) {
        setSnapshot(snap);
        if (prev) {
          recordUndo({
            label: `Detached agent from "${formatTaskLabel(prev)}"`,
            taskId: prev.id,
            action: {
              kind: "update",
              taskId: prev.id,
              changes: [{ type: "agentSessions", value: [...(prev.agentSessions ?? [])] }],
            },
          });
        }
      }
    },
    [findTaskInSnapshot, recordUndo, runAction],
  );

  const carryOver = useCallback(
    async (taskId: string) => {
      const prev = findTaskInSnapshot(taskId);
      const snap = await runAction(() => window.yatd.carryOver(taskId));
      if (snap) {
        setSnapshot(snap);
        if (prev) {
          recordUndo({
            label: `Carried over "${formatTaskLabel(prev)}" to Today`,
            taskId: prev.id,
            action: {
              kind: "update",
              taskId: prev.id,
              changes: [
                { type: "date", value: prev.date ?? null },
                { type: "status", value: prev.status },
              ],
            },
          });
        }
      }
    },
    [findTaskInSnapshot, recordUndo, runAction],
  );

  const carryOverMany = useCallback(
    async (taskIds: string[]) => {
      if (taskIds.length === 0) return;
      const prevTasks = taskIds
        .map((id) => findTaskInSnapshot(id))
        .filter((t): t is TodoTask => Boolean(t));
      let latest: StoreSnapshot | undefined;
      for (const id of taskIds) {
        const snap = await runAction(() => window.yatd.carryOver(id));
        if (snap) latest = snap;
      }
      if (latest) {
        setSnapshot(latest);
        if (prevTasks.length > 0) {
          recordUndo({
            label:
              prevTasks.length === 1
                ? `Carried over "${formatTaskLabel(prevTasks[0])}" to Today`
                : `Carried over ${prevTasks.length} overdue tasks to Today`,
            taskId: prevTasks.length === 1 ? prevTasks[0].id : undefined,
            action: {
              kind: "batch",
              actions: prevTasks.map((prev) => ({
                kind: "update",
                taskId: prev.id,
                changes: [
                  { type: "date", value: prev.date ?? null },
                  { type: "status", value: prev.status },
                ],
              })),
            },
          });
        }
      }
    },
    [findTaskInSnapshot, recordUndo, runAction],
  );

  const trashTask = useCallback(
    async (taskId: string) => {
      const prev = findTaskInSnapshot(taskId);
      const snap = await runAction(() => window.yatd.trashTask(taskId));
      if (snap) {
        setSnapshot(snap);
        if (prev) {
          recordUndo({
            label: `Deleted "${formatTaskLabel(prev)}"`,
            taskId: prev.id,
            action: { kind: "restore", task: prev },
          });
        }
      }
    },
    [findTaskInSnapshot, recordUndo, runAction],
  );

  const moveTask = useCallback(
    async (taskId: string, targetProjectId: string) => {
      const prev = findTaskInSnapshot(taskId);
      const res = await runAction(() => window.yatd.moveTask(taskId, targetProjectId));
      if (res?.snapshot) setSnapshot(res.snapshot);
      if (res?.task && prev && prev.projectId && prev.projectId !== targetProjectId) {
        const targetName =
          res.snapshot.settings.projects.find((p) => p.dataSourceID === targetProjectId)?.name ??
          "project";
        recordUndo({
          label: `Moved "${formatTaskLabel(prev)}" to ${targetName}`,
          taskId: res.task.id,
          action: {
            kind: "move_back",
            currentTaskId: res.task.id,
            targetProjectId: prev.projectId,
          },
        });
      }
      return res;
    },
    [findTaskInSnapshot, recordUndo, runAction],
  );

  const setToken = useCallback(
    async (token: string) => {
      setIsSyncing(true);
      try {
        const snap = await runAction(() => window.yatd.setToken(token));
        if (snap) {
          setSnapshot(snap);
          setAuthMode("token");
        }
      } finally {
        setIsSyncing(false);
      }
    },
    [runAction],
  );

  const initLists = useCallback(async () => {
    setIsSyncing(true);
    try {
      const snap = await runAction(() => window.yatd.initLists());
      if (snap) setSnapshot(snap);
    } finally {
      setIsSyncing(false);
    }
  }, [runAction]);

  const createProject = useCallback(
    async (name: string, kind?: ProjectKind) => {
      setIsSyncing(true);
      try {
        const snap = await runAction(() => window.yatd.createProject(name, kind));
        if (snap) setSnapshot(snap);
        return snap;
      } finally {
        setIsSyncing(false);
      }
    },
    [runAction],
  );

  const setPollSeconds = useCallback(
    async (seconds: number) => {
      const cfg = await runAction(() => window.yatd.setPollSeconds(seconds));
      if (cfg) {
        setPollSecondsState(cfg.pollSeconds);
      }
    },
    [runAction],
  );

  const setAgentSyncScope = useCallback(
    async (scope: AgentSyncScope) => {
      const cfg = await runAction(() => window.yatd.setAgentSyncScope(scope));
      if (cfg?.agentSyncScope) {
        setAgentSyncScopeState(cfg.agentSyncScope);
      }
    },
    [runAction],
  );

  const lastUndoLabel =
    undoStack.length > 0 ? undoStack[undoStack.length - 1].label : null;

  return {
    snapshot,
    connection,
    authMode,
    pollSeconds,
    agentSyncScope,
    resolvedMachine,
    isSyncing,
    isUndoing,
    canUndo: undoStack.length > 0,
    lastUndoLabel,
    undo,
    toast,
    dismissToast,
    actionError,
    clearError: () => setActionError(null),
    platform,
    sync,
    quickAdd,
    completeTask,
    reopenTask,
    startTask,
    updateTask,
    sliceTask,
    attachAgent,
    detachAgent,
    carryOver,
    carryOverMany,
    trashTask,
    moveTask,
    setToken,
    initLists,
    createProject,
    setPollSeconds,
    setAgentSyncScope,
  };
}
