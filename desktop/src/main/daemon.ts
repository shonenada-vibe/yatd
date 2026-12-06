import { spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";

import type { DaemonConnectionState, StoreSnapshot, TodoTask } from "../renderer/types";

export interface RpcMessage {
  kind: "ok" | "err" | "event";
  snapshot?: StoreSnapshot | null;
  task?: TodoTask | null;
  message?: string | null;
  error?: string;
}

/** Splits incoming byte chunks into trimmed non-empty NDJSON lines. */
export function createNdjsonParser(onObject: (value: unknown) => void, onParseError?: (err: unknown) => void) {
  let buffer = "";
  return (chunk: Buffer | string) => {
    buffer += typeof chunk === "string" ? chunk : chunk.toString("utf8");
    let newlineIdx = buffer.indexOf("\n");
    while (newlineIdx !== -1) {
      const rawLine = buffer.slice(0, newlineIdx).trim();
      buffer = buffer.slice(newlineIdx + 1);
      if (rawLine.length > 0) {
        try {
          onObject(JSON.parse(rawLine));
        } catch (err) {
          onParseError?.(err);
        }
      }
      newlineIdx = buffer.indexOf("\n");
    }
  };
}

export function getRuntimeDir(): string {
  const override = process.env.YATD_RUNTIME_DIR?.trim();
  if (override) {
    return override;
  }
  return path.join(os.homedir(), ".yatd");
}

export function locateYatdBinary(
  appRoot?: string,
  resourcesPath: string | undefined = process.resourcesPath,
): string {
  const envBin = process.env.YATD_BIN?.trim();
  if (envBin && fs.existsSync(envBin)) {
    return envBin;
  }

  const exeName = process.platform === "win32" ? "yatd.exe" : "yatd";
  const candidates = [
    resourcesPath ? path.join(resourcesPath, "bin", exeName) : null,
    appRoot ? path.resolve(appRoot, "resources", "bin", exeName) : null,
    appRoot ? path.resolve(appRoot, "..", "cli", "target", "release", exeName) : null,
    appRoot ? path.resolve(appRoot, "..", "cli", "target", "debug", exeName) : null,
    path.join(os.homedir(), ".cargo", "bin", exeName),
    process.platform !== "win32" ? `/opt/homebrew/bin/${exeName}` : null,
    process.platform !== "win32" ? `/usr/local/bin/${exeName}` : null,
  ].filter((p): p is string => Boolean(p));

  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) {
      return candidate;
    }
  }
  return exeName;
}

function connectToDaemonSocket(runtimeDir: string): net.Socket {
  if (process.platform === "win32") {
    const addrPath = path.join(runtimeDir, "daemon.addr");
    if (!fs.existsSync(addrPath)) {
      throw new Error(`Daemon address file not found at ${addrPath}`);
    }
    const raw = fs.readFileSync(addrPath, "utf8").trim();
    const lastColon = raw.lastIndexOf(":");
    if (lastColon === -1) {
      throw new Error(`Invalid daemon address: ${raw}`);
    }
    const host = raw.slice(0, lastColon);
    const port = Number(raw.slice(lastColon + 1));
    if (!Number.isFinite(port) || port <= 0) {
      throw new Error(`Invalid daemon port in ${raw}`);
    }
    return net.createConnection({ host, port });
  }
  const sockPath = path.join(runtimeDir, "ipc.sock");
  return net.createConnection({ path: sockPath });
}

export class YatdDaemonClient {
  private readonly runtimeDir: string;
  private readonly binaryPath: string;
  private subSocket: net.Socket | null = null;
  private reconnectTimer: NodeJS.Timeout | null = null;
  private stopped = false;

  constructor(appRoot?: string) {
    this.runtimeDir = getRuntimeDir();
    this.binaryPath = locateYatdBinary(appRoot);
  }

  async ensureRunning(): Promise<void> {
    try {
      await this.request({ method: "ping" });
      return;
    } catch {
      // Spawn detached daemon and poll until ready.
    }

    const child = spawn(this.binaryPath, ["daemon"], {
      detached: true,
      stdio: "ignore",
    });
    child.unref();

    for (let i = 0; i < 30; i += 1) {
      await new Promise((r) => setTimeout(r, 100));
      try {
        await this.request({ method: "ping" });
        return;
      } catch {
        // Retry until timeout
      }
    }
    throw new Error(`Timed out starting yatd daemon (${this.binaryPath})`);
  }

  request(payload: Record<string, unknown>): Promise<RpcMessage> {
    return new Promise((resolve, reject) => {
      let socket: net.Socket;
      try {
        socket = connectToDaemonSocket(this.runtimeDir);
      } catch (err) {
        reject(err);
        return;
      }

      let settled = false;
      const timer = setTimeout(() => {
        if (!settled) {
          settled = true;
          socket.destroy();
          reject(new Error("Timed out waiting for yatd daemon response"));
        }
      }, 30_000);

      const finish = (fn: () => void) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        socket.end();
        fn();
      };

      const feed = createNdjsonParser(
        (obj) => {
          const msg = obj as RpcMessage;
          finish(() => {
            if (msg.kind === "err") {
              reject(new Error(msg.error ?? "Unknown daemon error"));
            } else {
              resolve(msg);
            }
          });
        },
        (err) => {
          finish(() => reject(err));
        },
      );

      socket.on("connect", () => {
        socket.write(`${JSON.stringify(payload)}\n`);
      });
      socket.on("data", feed);
      socket.on("error", (err) => finish(() => reject(err)));
      socket.on("close", () => {
        if (!settled) {
          settled = true;
          clearTimeout(timer);
          reject(new Error("Daemon closed connection before replying"));
        }
      });
    });
  }

  startSubscription(
    onSnapshot: (snapshot: StoreSnapshot) => void,
    onConnection: (state: DaemonConnectionState) => void,
  ): void {
    this.stopped = false;
    let backoffMs = 1000;

    const connect = async () => {
      if (this.stopped) return;
      try {
        await this.ensureRunning();
      } catch (err) {
        onConnection({
          connected: false,
          error: err instanceof Error ? err.message : String(err),
        });
        this.scheduleReconnect(connect, backoffMs);
        backoffMs = Math.min(backoffMs * 2, 5000);
        return;
      }

      if (this.stopped) return;
      let socket: net.Socket;
      try {
        socket = connectToDaemonSocket(this.runtimeDir);
      } catch (err) {
        onConnection({
          connected: false,
          error: err instanceof Error ? err.message : String(err),
        });
        this.scheduleReconnect(connect, backoffMs);
        backoffMs = Math.min(backoffMs * 2, 5000);
        return;
      }

      this.subSocket = socket;
      const feed = createNdjsonParser((obj) => {
        const msg = obj as RpcMessage;
        if (msg.kind === "event" && msg.snapshot) {
          onSnapshot(msg.snapshot);
        }
      });

      socket.on("connect", () => {
        backoffMs = 1000;
        onConnection({ connected: true, error: null });
        socket.write(`${JSON.stringify({ method: "subscribe" })}\n`);
      });

      socket.on("data", feed);

      socket.on("error", (err) => {
        onConnection({ connected: false, error: err.message });
      });

      socket.on("close", () => {
        this.subSocket = null;
        if (!this.stopped) {
          onConnection({ connected: false, error: "Reconnecting to yatd daemon…" });
          this.scheduleReconnect(connect, backoffMs);
          backoffMs = Math.min(backoffMs * 2, 5000);
        }
      });
    };

    void connect();
  }

  private scheduleReconnect(fn: () => Promise<void>, delayMs: number): void {
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
    }
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      void fn();
    }, delayMs);
  }

  stop(): void {
    this.stopped = true;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    if (this.subSocket) {
      this.subSocket.destroy();
      this.subSocket = null;
    }
  }
}
