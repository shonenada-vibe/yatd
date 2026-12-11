# YATD Quickstart

Repeatable setup guide for installing `yatd` (CLI + sync daemon), launching the desktop GUI / TUI, and configuring AI coding agents to automatically sync task creation, progress, and completion with your shared Notion database.

---

## 1. Build, Install & Authenticate `yatd` CLI + Daemon

### Install or update from source

From the repository root:

```sh
cargo install --path cli/yatd-cli --force
```

(Alternatively, `just cli-build && just cli-install`, or on headless Linux/macOS machines without Rust/desktop GUI: `./scripts/install-cli.sh --token ntn_... --with-skill`.)

### Authenticate with Notion

`yatd` automatically reuses your Notion integration token from macOS Keychain (`com.shonenada.yatd` / `notion-token`) or `ntn login` if already configured. Otherwise, set an integration token directly:

```sh
yatd auth set-token ntn_...
```

Verify authentication and local configuration:

```sh
yatd auth status
yatd config show
```

### Initial Notion setup & repository binding

```sh
yatd sync                   # pull projects & tasks from Notion
yatd projects init-lists    # ensure Global & Personal lists exist
yatd projects bind-repo     # run inside any git repo to bind it to a Notion project
yatd config set --poll-seconds 20
```

### Restart the daemon after updating `yatd`

If a previous `yatd daemon` is running in the background, restart it so clients talk to the new binary:

```sh
pkill -f "yatd daemon" || true
yatd sync
```

*(Any `yatd` command will automatically start the daemon if it isn't running.)*

When upgrading after a duplicate-creation fix, first quit the Electron desktop app
(so it cannot respawn the old daemon), update the CLI **and** desktop build on every
machine, then stop the old daemon and relaunch. The updated daemon holds exclusive
runtime/store locks and saves a `YATD Creation ID` property on Notion pages to recover
queued writes after a lost response. Existing databases are migrated automatically;
the Notion integration needs permission to edit the data source schema.

Find existing suspected duplicates without deleting or modifying any tasks:

```sh
yatd ls --all --duplicates --json         # open + today's completed tasks
yatd ls --all --duplicates --no-daemon    # inspect the local cache only
```

The duplicate list is advisory; different records may contain important notes or
progress. For ordinary new tasks, matching unfinished work in the same project,
parent and schedule is reused when explicitly requested details match. Completed
work may be created again intentionally. Cross-machine simultaneous creates are
best-effort checked in Notion; Notion has no atomic uniqueness constraint.

---

## 2. Start the Task UI / GUI

### Electron Desktop App (Board + Floating Mini Panel + System Tray)

First-time dependency install:

```sh
npm install --prefix desktop
```

Build and launch the desktop GUI detached in the background:

```sh
npm --prefix desktop run build
nohup ./desktop/node_modules/.bin/electron ./desktop >/tmp/yatd-desktop.log 2>&1 </dev/null &
```

Other desktop modes:

- **Dev mode (hot reload):** `just desktop-dev`
- **Build native installers:**
  - macOS (`.dmg` / `.zip`): `just desktop-package-mac`
  - Windows (`.exe` / NSIS): `just desktop-package-win`
  - Linux (`AppImage` / `.deb`): `just desktop-package-linux`

**Global shortcuts:**

- **`⌥⌘B`** (macOS) / **`Ctrl+Alt+B`** (Windows/Linux): Focus the main task board
- **`⌥⌘Y`** (macOS) / **`Ctrl+Alt+Y`** (Windows/Linux): Show/hide the always-on-top floating mini panel

### Standalone Terminal TUI

Run `yatd` with no arguments in any terminal for the real-time synced TUI:

```sh
yatd                 # all projects
yatd tui --scope .   # current git repo only
```

### Native macOS Menu Bar App (optional)

```sh
just install
# or
brew install --cask shonenada/tap/yatd
```

---

## 3. Configure AI Coding Agents (Auto-Sync on Create & Completion)

### Install the `yatd` skill across agents

Install the embedded [skills/yatd/SKILL.md](skills/yatd/SKILL.md) to all local agent skill directories:

```sh
yatd skill install --target all --force
yatd skill status
```

Installed skill targets:

- `~/.agents/skills/yatd/SKILL.md` (shared `.agents` skill root)
- `~/.claude/skills/yatd/SKILL.md` (Claude Code)
- `~/.codex/skills/yatd/SKILL.md` (Codex)
- `~/.grok/skills/yatd/SKILL.md` (Grok)
- `~/.gemini/antigravity/skills/yatd/SKILL.md` (Antigravity)
- `~/.gemini/antigravity-cli/skills/yatd/SKILL.md` (Antigravity CLI)
- `~/.gemini/antigravity-ide/skills/yatd/SKILL.md` (Antigravity IDE, if present)

> **Note:** Whenever you edit `skills/yatd/SKILL.md` in this repo, rebuild/reinstall `yatd` (`cargo install --path cli/yatd-cli --force`) and re-run `yatd skill install --target all --force` so the embedded copy is refreshed.

### Configure always-on global rules

Skills are loaded on demand; adding the global rule below ensures Antigravity, Codex, and Claude Code **automatically** check for duplicates, create/start tasks, update `blocked`/`review` status, and mark tasks `done` on every substantial task.

Rule locations:

- **Antigravity:** `~/.gemini/GEMINI.md` and symlink `~/.gemini/config/GEMINI.md -> ~/.gemini/GEMINI.md`
- **Codex:** `~/.codex/AGENTS.md`
- **Grok:** `~/.grok/AGENTS.md`
- **Claude Code:** `~/.claude/CLAUDE.md`

Add this block to each file (if a file already contains your own instructions, **append** `>>` instead of overwriting `>`):

```markdown
# YATD Task Synchronization

Keep the user's shared YATD (Notion) task database synchronized via the `yatd` CLI. Refer to the `yatd` skill (`SKILL.md`) for full CLI details.

- **Check project binding first:** Run `yatd context --json` (`hasProjectLibrary` & `agentSyncScope`).
  - **Bound project (`hasProjectLibrary: true`):** Always track **both questions/Q&A and short or long tasks** in the bound project library (skip only trivial mechanical commands like `git commit`).
  - **No bound project (`hasProjectLibrary: false`):** Track **only actionable task types** (if `agentSyncScope` is `bound-project`, skip unless explicitly requested; if `all`, actionable tasks fall back to `Global`). For **Q&A / questions**, do **not** associate or track any task.
- **Avoid duplicates:** Check open tasks first (prefer `yatd ls -p . --done --sync --json` when bound, or `yatd ls --all --done --sync --json`). Reuse a matching task ID if one already exists.
- **On task creation / start:** Create the task with `yatd add "<concise title>" --wait --json` (omit `-p` so `yatd` auto-detects bound git repos), then mark it active with `yatd start <ID> --wait --json`. For subtasks (including items needing user confirmation), use `yatd sub <PARENT_ID> "<title>" --status review --note "<what to confirm>" --wait --json` (or `yatd sub <PARENT_ID> "<title>" --wait --json`).
- **Agent session & machine tracking:** Link the active agent (`--agent`), conversation/thread ID (`--session`), and model (`--model`) on `add`/`start`/`sub` or via `yatd attach <ID> --agent <name> --session <id> [--model <model>] --wait --json`. Multiple agents/machines can be attached per task; `machine` defaults automatically to `YATD_MACHINE`, `config.toml`, or the OS hostname.
- **On blocked:** Update with `yatd status <ID> blocked --note "<reason>" --wait --json`.
- **On finishing work (default to `review`):** Always update the task before finishing the turn with `yatd status <ID> review --note "<summary>" --wait --json` (or `blocked` if waiting on user input). **Never** automatically mark a task `Done` (`yatd done` / `yatd status <ID> done`) unless the user explicitly tells you to.
- **Sandbox execution:** `yatd` connects to the host daemon (`~/.yatd/ipc.sock`) and local YATD data dir (`~/Library/Application Support/yatd` on macOS). When running inside a sandboxed agent (Codex, Antigravity, etc.), execute `yatd` outside the sandbox (escalated/host permissions) so IPC and Notion sync succeed.
- **Safety & resilience:** Never print or log Notion tokens. If `yatd` is unavailable or offline, note it briefly and continue without blocking the user's work.
```

Quick setup snippet for fresh machines (inspect existing files first before overwriting):

```sh
mkdir -p ~/.gemini/config ~/.codex ~/.grok ~/.claude

cat <<'EOF' >> ~/.gemini/GEMINI.md
# YATD Task Synchronization

Keep the user's shared YATD (Notion) task database synchronized via the `yatd` CLI. Refer to the `yatd` skill (`SKILL.md`) for full CLI details.

- **Check project binding first:** Run `yatd context --json` (`hasProjectLibrary` & `agentSyncScope`).
  - **Bound project (`hasProjectLibrary: true`):** Always track **both questions/Q&A and short or long tasks** in the bound project library (skip only trivial mechanical commands like `git commit`).
  - **No bound project (`hasProjectLibrary: false`):** Track **only actionable task types** (if `agentSyncScope` is `bound-project`, skip unless explicitly requested; if `all`, actionable tasks fall back to `Global`). For **Q&A / questions**, do **not** associate or track any task.
- **Avoid duplicates:** Check open tasks first (prefer `yatd ls -p . --done --sync --json` when bound, or `yatd ls --all --done --sync --json`). Reuse a matching task ID if one already exists.
- **On task creation / start:** Create the task with `yatd add "<concise title>" --wait --json` (omit `-p` so `yatd` auto-detects bound git repos), then mark it active with `yatd start <ID> --wait --json`. For subtasks (including items needing user confirmation), use `yatd sub <PARENT_ID> "<title>" --status review --note "<what to confirm>" --wait --json` (or `yatd sub <PARENT_ID> "<title>" --wait --json`).
- **Agent session & machine tracking:** Link the active agent (`--agent`), conversation/thread ID (`--session`), and model (`--model`) on `add`/`start`/`sub` or via `yatd attach <ID> --agent <name> --session <id> [--model <model>] --wait --json`. Multiple agents/machines can be attached per task; `machine` defaults automatically to `YATD_MACHINE`, `config.toml`, or the OS hostname.
- **On blocked:** Update with `yatd status <ID> blocked --note "<reason>" --wait --json`.
- **On finishing work (default to `review`):** Always update the task before finishing the turn with `yatd status <ID> review --note "<summary>" --wait --json` (or `blocked` if waiting on user input). **Never** automatically mark a task `Done` (`yatd done` / `yatd status <ID> done`) unless the user explicitly tells you to.
- **Sandbox execution:** `yatd` connects to the host daemon (`~/.yatd/ipc.sock`) and local YATD data dir (`~/Library/Application Support/yatd` on macOS). When running inside a sandboxed agent (Codex, Antigravity, etc.), execute `yatd` outside the sandbox (escalated/host permissions) so IPC and Notion sync succeed.
- **Safety & resilience:** Never print or log Notion tokens. If `yatd` is unavailable or offline, note it briefly and continue without blocking the user's work.
EOF

ln -sf ~/.gemini/GEMINI.md ~/.gemini/config/GEMINI.md
cat ~/.gemini/GEMINI.md >> ~/.codex/AGENTS.md
cat ~/.gemini/GEMINI.md >> ~/.grok/AGENTS.md
cat ~/.gemini/GEMINI.md >> ~/.claude/CLAUDE.md
```

### Codex sandbox rules (optional, recommended)

If Codex runs inside a macOS sandbox that blocks `~/.yatd/ipc.sock` and `~/Library/Application Support/yatd`, add allow rules to `~/.codex/rules/default.rules` for safe `yatd` subcommands (keeping `yatd rm` and `yatd auth set-token` prompted):

```starlark
prefix_rule(pattern=["yatd", "ls"], decision="allow")
prefix_rule(pattern=["yatd", "show"], decision="allow")
prefix_rule(pattern=["yatd", "add"], decision="allow")
prefix_rule(pattern=["yatd", "start"], decision="allow")
prefix_rule(pattern=["yatd", "done"], decision="allow")
prefix_rule(pattern=["yatd", "reopen"], decision="allow")
prefix_rule(pattern=["yatd", "status"], decision="allow")
prefix_rule(pattern=["yatd", "slice"], decision="allow")
prefix_rule(pattern=["yatd", "sub"], decision="allow")
prefix_rule(pattern=["yatd", "subtask"], decision="allow")
prefix_rule(pattern=["yatd", "edit"], decision="allow")
prefix_rule(pattern=["yatd", "note"], decision="allow")
prefix_rule(pattern=["yatd", "carry-over"], decision="allow")
prefix_rule(pattern=["yatd", "sync"], decision="allow")
prefix_rule(pattern=["yatd", "projects"], decision="allow")
prefix_rule(pattern=["yatd", "auth", "status"], decision="allow")
prefix_rule(pattern=["yatd", "config", "show"], decision="allow")
prefix_rule(pattern=["yatd", "attach"], decision="allow")
prefix_rule(pattern=["yatd", "detach"], decision="allow")
prefix_rule(pattern=["yatd", "context"], decision="allow")
```

---

## 4. Everyday CLI Cheatsheet

```sh
yatd context --json                                    # check bound project library & shouldAutoSync policy
yatd config set --agent-sync bound-project             # restrict agents to repos with a bound project library
yatd ls --all --json                                  # list all open tasks
yatd ls --agent codex --machine mac-mini --json       # filter by linked agent / machine
yatd add "Implement feature X !h" --wait --json       # add task (auto-detects bound repo or Global)
yatd start <ID> --agent codex --session <ID> --wait --json
yatd attach <ID> --agent antigravity-cli --session <ID> --model gemini-2.5-pro --wait --json
yatd detach <ID> --session <ID> --wait --json
yatd --resume <ID>                                     # launch the linked agent CLI for a task's session
yatd resume <ID> --agent codex --print                 # filter or dry-run when multiple sessions exist
yatd sub <PARENT_ID> "Subtask title" --wait --json    # add subtask under any parent task
yatd sub <PARENT_ID> "Confirm X" --status review --note "Details" --wait --json
yatd slice <PARENT_ID> "Subtask title" --wait --json  # alias of `sub`
yatd status <ID> blocked --note "Reason" --wait --json
yatd status <ID> review --note "Summary" --wait --json
yatd done <ID> --wait --json                          # mark Done & record finish timestamp
yatd show <ID> --json                                 # inspect full details & child slices
yatd rm <ID> --wait --json                            # trash task in Notion (inspect with show first)
```

---

## 5. Quick Health Check & Troubleshooting

```sh
yatd auth status                                      # check Notion credentials
yatd config show                                      # check poll interval & config path
yatd sync                                             # test Notion sync & daemon IPC
yatd skill status                                     # verify installed agent skills
ps aux | grep -E "yatd|Electron" | grep -v grep       # confirm daemon & GUI processes are running
tail -n 30 /tmp/yatd-desktop.log                      # inspect Electron desktop logs
```
