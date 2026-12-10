import { useState } from "react";
import { X } from "lucide-react";

import type { AgentSyncScope, AuthMode, ProjectKind } from "../types";

interface SettingsModalProps {
  authMode: AuthMode;
  pollSeconds: number;
  agentSyncScope: AgentSyncScope;
  platform: NodeJS.Platform;
  isSyncing: boolean;
  onClose: () => void;
  onSaveToken: (token: string) => Promise<void>;
  onInitLists: () => Promise<void>;
  onCreateProject: (name: string, kind?: ProjectKind) => Promise<void>;
  onSetPollSeconds: (seconds: number) => Promise<void>;
  onSetAgentSyncScope: (scope: AgentSyncScope) => Promise<void>;
}

export function SettingsModal({
  authMode,
  pollSeconds,
  agentSyncScope,
  platform,
  isSyncing,
  onClose,
  onSaveToken,
  onInitLists,
  onCreateProject,
  onSetPollSeconds,
  onSetAgentSyncScope,
}: SettingsModalProps) {
  const [token, setToken] = useState("");
  const [projectName, setProjectName] = useState("");
  const isMac = platform === "darwin";

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card" onClick={(e) => e.stopPropagation()}>
        <div className="column-head">
          <h2>YATD Settings</h2>
          <button type="button" className="icon-btn" onClick={onClose}>
            <X size={16} />
          </button>
        </div>

        <div className="field-group">
          <div className="field-label">
            Notion Authentication (current:{" "}
            <strong>
              {authMode === "token"
                ? "Integration Token"
                : authMode === "ntn"
                  ? "ntn CLI"
                  : "Not configured"}
            </strong>
            )
          </div>
          <div className="quick-add-form">
            <input
              type="password"
              className="input"
              placeholder="ntn_… Notion integration token"
              value={token}
              onChange={(e) => setToken(e.target.value)}
            />
            <button
              type="button"
              className="btn btn-primary"
              disabled={!token.trim() || isSyncing}
              onClick={() => {
                void onSaveToken(token).then(() => setToken(""));
              }}
            >
              Save & Sync
            </button>
          </div>
        </div>

        <div className="field-group">
          <div className="field-label">Global & Personal Lists</div>
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
            <span style={{ fontSize: 12.5, color: "var(--text-muted)" }}>
              Create dedicated Global and Personal Notion databases under your YATD page.
            </span>
            <button
              type="button"
              className="btn"
              disabled={isSyncing}
              onClick={() => void onInitLists()}
            >
              Initialize Lists
            </button>
          </div>
        </div>

        <div className="field-group">
          <div className="field-label">New Project</div>
          <div className="quick-add-form">
            <input
              className="input"
              placeholder="Project name (e.g. Side Project)"
              value={projectName}
              onChange={(e) => setProjectName(e.target.value)}
            />
            <button
              type="button"
              className="btn"
              disabled={!projectName.trim() || isSyncing}
              onClick={() => {
                void onCreateProject(projectName).then(() => setProjectName(""));
              }}
            >
              Create
            </button>
          </div>
        </div>

        <div className="field-group">
          <div className="field-label">Real-time Sync Interval</div>
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
            <span style={{ fontSize: 12.5, color: "var(--text-muted)" }}>
              How often the local daemon polls Notion for updates from other devices.
            </span>
            <select
              className="panel-select"
              value={pollSeconds}
              onChange={(e) => void onSetPollSeconds(Number(e.target.value))}
            >
              <option value={10}>10s</option>
              <option value={15}>15s</option>
              <option value={20}>20s</option>
              <option value={30}>30s</option>
              <option value={60}>60s</option>
            </select>
          </div>
        </div>

        <div className="field-group">
          <div className="field-label">Agent Auto-Sync Scope</div>
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
            <span style={{ fontSize: 12.5, color: "var(--text-muted)" }}>
              Restrict AI agents to create/manage tasks only inside repos with a bound YATD project library (avoids Global clutter).
            </span>
            <select
              className="panel-select"
              value={agentSyncScope}
              onChange={(e) => void onSetAgentSyncScope(e.target.value as AgentSyncScope)}
            >
              <option value="bound-project">Bound projects only</option>
              <option value="all">All folders (fallback Global)</option>
            </select>
          </div>
        </div>

        <div className="field-group">
          <div className="field-label">Global Shortcuts (macOS & Windows)</div>
          <div style={{ fontSize: 12.5, color: "var(--text-muted)", lineHeight: 1.6 }}>
            <div>
              <strong>{isMac ? "⌥⌘Y" : "Ctrl+Alt+Y"}</strong> — Toggle floating always-on-top panel
            </div>
            <div>
              <strong>{isMac ? "⌥⌘B" : "Ctrl+Alt+B"}</strong> — Focus main YATD Board window
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
