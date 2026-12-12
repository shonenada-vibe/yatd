import { useCallback, useEffect, useState } from "react";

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
} from "../types";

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
  const [actionError, setActionError] = useState<string | null>(null);
  const [platform, setPlatform] = useState<NodeJS.Platform>("darwin");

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

  const runAction = useCallback(async <T,>(fn: () => Promise<T>): Promise<T | undefined> => {
    setActionError(null);
    try {
      return await fn();
    } catch (err) {
      setActionError(err instanceof Error ? err.message : String(err));
      return undefined;
    }
  }, []);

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
      return res;
    },
    [runAction],
  );

  const completeTask = useCallback(
    async (taskId: string) => {
      const snap = await runAction(() => window.yatd.completeTask(taskId));
      if (snap) setSnapshot(snap);
    },
    [runAction],
  );

  const reopenTask = useCallback(
    async (taskId: string) => {
      const snap = await runAction(() => window.yatd.reopenTask(taskId));
      if (snap) setSnapshot(snap);
    },
    [runAction],
  );

  const startTask = useCallback(
    async (taskId: string) => {
      const snap = await runAction(() => window.yatd.startTask(taskId));
      if (snap) setSnapshot(snap);
    },
    [runAction],
  );

  const updateTask = useCallback(
    async (taskId: string, changes: TaskChange[]) => {
      const snap = await runAction(() => window.yatd.updateTask(taskId, changes));
      if (snap) setSnapshot(snap);
    },
    [runAction],
  );

  const sliceTask = useCallback(
    async (parentId: string, title: string, options?: SubtaskOptions) => {
      const snap = await runAction(() => window.yatd.sliceTask(parentId, title, options));
      if (snap) setSnapshot(snap);
    },
    [runAction],
  );

  const attachAgent = useCallback(
    async (taskId: string, session: AgentSession) => {
      const snap = await runAction(() => window.yatd.attachAgent(taskId, session));
      if (snap) setSnapshot(snap);
    },
    [runAction],
  );

  const detachAgent = useCallback(
    async (taskId: string, filter: { sessionId?: string; agent?: string }) => {
      const snap = await runAction(() => window.yatd.detachAgent(taskId, filter));
      if (snap) setSnapshot(snap);
    },
    [runAction],
  );

  const carryOver = useCallback(
    async (taskId: string) => {
      const snap = await runAction(() => window.yatd.carryOver(taskId));
      if (snap) setSnapshot(snap);
    },
    [runAction],
  );

  const trashTask = useCallback(
    async (taskId: string) => {
      const snap = await runAction(() => window.yatd.trashTask(taskId));
      if (snap) setSnapshot(snap);
    },
    [runAction],
  );

  const moveTask = useCallback(
    async (taskId: string, targetProjectId: string) => {
      const res = await runAction(() => window.yatd.moveTask(taskId, targetProjectId));
      if (res?.snapshot) setSnapshot(res.snapshot);
      return res;
    },
    [runAction],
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

  return {
    snapshot,
    connection,
    authMode,
    pollSeconds,
    agentSyncScope,
    resolvedMachine,
    isSyncing,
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
    trashTask,
    moveTask,
    setToken,
    initLists,
    createProject,
    setPollSeconds,
    setAgentSyncScope,
  };
}
