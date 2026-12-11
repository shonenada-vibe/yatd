---
name: yatd
description: Manage and automatically synchronize YATD (Yet Another ToDo) tasks with the user's shared Notion task database using the `yatd` CLI. Check `yatd context --json` first: when the current repo has a bound project library, track both questions/Q&A and short or long tasks; when no project is bound, track only actionable tasks and skip Q&A completely. When finishing work, set the task status to `review` by default (`yatd status <ID> review`) — never automatically mark a task `done` unless the user explicitly tells you to.
---

# YATD CLI Skill

Use `yatd` to read and mutate the user's shared Notion-backed todo list from any machine (headless servers, SSH sessions, or desktops).

## 1. Preflight & Auth Check

Before mutating tasks, verify `yatd` is installed and authenticated:

```sh
yatd auth status
```

- If not authenticated, ask the user to configure Notion credentials (`yatd auth set-token <token>` or export `YATD_NOTION_TOKEN`), or run `ntn login`.
- **Never** print, echo, or log `YATD_NOTION_TOKEN`, `config.toml` tokens, or raw credentials.

## Automatic Agent Task Sync

Always check `yatd context --json` before starting work and apply this exact policy based on whether the current repository has a bound YATD project task library (`hasProjectLibrary`):

- **Bound project (`hasProjectLibrary: true`):** Always track **both questions/Q&A/investigations and short or long tasks** in the bound project library (skip only trivial mechanical commands such as a standalone `git commit`).
- **Unbound directory (`hasProjectLibrary: false`):** Track **only actionable task types** (feature work, bug fixes, refactors, multi-step deliverables — falls back to `Global` when `agentSyncScope` is `all`, or skips when `agentSyncScope` is `bound-project` unless explicitly targeted with `-g`/`-P`/`-p`). For **Q&A / questions / pure explanations / read-only lookups**, do **not** associate or create/track any task.
- **Avoid duplicates:** Check current tasks first (prefer `yatd ls -p . --done --sync --json` when bound, or `yatd ls --all --done --sync --json`) and reuse an existing matching task ID instead of creating a duplicate. If the lookup fails, do not blindly add another task. After an ambiguous write failure, check the existing task and pending sync before retrying.
- **On task creation / start:** Create the task with `yatd add "<concise title>" --wait --json` (omit `-p` so `yatd` auto-detects a bound git repo project; with `agent_sync_scope = "bound-project"`, agent-linked adds outside a bound project will fail safely instead of polluting `Global`). When starting execution, run `yatd start <ID> --wait --json` to set status `Started` and record the `Started` timestamp.
- **Link your agent session & machine:** Pass `--agent <agent> --session <conversation-or-thread-id> [--model <model>]` on `add`, `start`, or `sub` — or run `yatd attach <ID> --agent <agent> --session <id> [--model <model>] --wait --json` whenever an agent joins or works on an existing task. `machine` is auto-populated from `YATD_MACHINE`, `config.toml`, or the OS hostname (and multiple agents/machines can be attached to the same task; `--thread` aliases `--session`, and `CODEX_THREAD_ID` / `CLAUDE_SESSION_ID` / `GROK_SESSION_ID` / `YATD_*` env vars are detected automatically when present).
- **On subtasks & confirmation items:** When working on a large requirement that spawns subtasks or items needing user confirmation, create subtasks under the parent task with `yatd sub <PARENT_ID> "<title>" --wait --json` (or `yatd sub <PARENT_ID> "<title>" --status review --note "<what to confirm>" --wait --json` to surface it in **Needs Me**). Both `sub` and `subtask` alias `slice` and work on any Daily or Long-term parent.
- **On blocked:** Update status with `yatd status <ID> blocked --note "<reason>" --wait --json`.
- **On finishing work (default to `review`, NEVER auto-`done`):** Before ending the turn once work is implemented/verified or a tracked question is answered, move the task to `Review` with `yatd status <ID> review --note "<concise summary>" --wait --json`. **Do NOT run `yatd done <ID>` or `yatd status <ID> done` automatically** — only mark a task `Done` when the user explicitly asks to complete/close it.
- **Sandbox execution:** `yatd` connects to the host daemon (`~/.yatd/ipc.sock`) and local YATD data dir (`~/Library/Application Support/yatd` on macOS). When running inside a sandboxed agent (Codex, Antigravity, etc.), execute `yatd` outside the sandbox (escalated/host permissions) so IPC and Notion sync succeed.
- **Fail gracefully:** If `yatd` is unavailable, unauthenticated, or offline, warn briefly and continue the user's work without blocking.

## 2. Reading Tasks

Always pass `--json` when parsing output, and pass `--sync` when you need the freshest state from Notion:

```sh
yatd ls --all --sync --json            # all projects + Global + Personal
yatd ls --daily --json                 # Daily (1-day) tasks only
yatd ls --long-term --json             # Long-term milestones only
yatd ls --needs-me --json              # Blocked, Review, or Overdue tasks
yatd ls --global --json                # Global minor reminders
yatd ls --personal --json              # Personal minor reminders
yatd ls -p <project> --json            # Specific project (name, ID, or "." for git repo)
yatd ls --agent codex --json           # Filter by linked agent name
yatd ls --machine mac-mini --json      # Filter by linked machine hostname
yatd show <ID> --sync --json           # Full task details, linked agent sessions, parent, and child slices
yatd projects list --json              # List available projects and short keys
yatd context --json                    # Check bound project library & shouldAutoSync policy
```

Task IDs accept the `shortId` (e.g. `YATD-12` or `550e84`), unique hex prefix, or full UUID.

## 3. Creating & Slicing Tasks

Always pass `--wait --json` on writes so the local `yatd daemon` flushes the mutation to Notion before returning:

```sh
yatd add "Fix OAuth refresh !h" --wait --json
yatd add "Ship v2 milestone" --long-term --due 2026-12-20 --wait --json
yatd add "Renew domain" -g --wait --json                    # Global list
yatd add "Buy coffee beans" -P --wait --json                # Personal list
yatd add "Write migration" -p backend --notes "Add index" --wait --json
yatd add "Build feature" --require-project --wait --json    # fail if cwd has no bound project
yatd sub <PARENT_ID> "Write token tests" --wait --json      # 1-day subtask under any parent
yatd sub <PARENT_ID> "Confirm API fields" --status review --note "Check payload" --wait --json
yatd slice <PARENT_ID> "Write token tests" --wait --json    # alias of `sub`
```

Supported quick-add tokens inside the title string:
- `@HH:mm` or `@HH:mm-HH:mm` (time block today), `^HH:mm` (planned start)
- `!h` / `!m` / `!l` (priority), `*daily` / `*weekdays` (repeat), `~` (no date)
- `+lt` (Long-term), `#g` (Global), `#p` (Personal), `#<project>`, `><PARENT_ID>`, `?<status>`

## 4. Updating Status & Fields

Valid task statuses: `open`, `ready`, `started`, `blocked`, `review`, `done`.

```sh
yatd status <ID> started --wait --json
yatd status <ID> blocked --note "Waiting on API key" --wait --json
yatd status <ID> review --wait --json
yatd start <ID> --wait --json
yatd done <ID> --wait --json
yatd reopen <ID> --wait --json
yatd attach <ID> --agent antigravity-cli --session <CONVERSATION_ID> --model gemini-2.5-pro --wait --json
yatd detach <ID> --session <CONVERSATION_ID> --wait --json
yatd --resume <ID>                     # launch/resume the linked agent CLI session
yatd resume <ID> --agent codex --print # print or filter resume command (`--index`, `--session`)
yatd edit <ID> --title "New title" --priority high --horizon daily --due 2026-12-10 --wait --json
yatd note <ID> "Updated context" --wait --json
yatd carry-over <ID> --wait --json
```

## 5. Deleting Tasks

Deletion trashes the task in Notion. **Always inspect the exact task first** (`yatd show <ID> --json` or `yatd ls --all --json`) so you never delete the wrong item:

```sh
yatd show <ID> --json
yatd rm <ID> --wait --json
```

## 6. Sync & Configuration

```sh
yatd sync --json                       # delta sync with Notion
yatd sync --full --json                # full reconcile across all Notion databases
yatd config show --json                # inspect masked auth mode, pollSeconds, dayStartHour, resolvedMachine, agentSyncScope
yatd config set --poll-seconds 15      # tune daemon background sync interval (min 5s)
yatd config set --machine mac-mini     # override auto-detected OS hostname ("auto" resets)
yatd config set --agent-sync bound-project   # only auto-sync in repos with a bound project ("all" allows Global fallback)
```

## 7. Guardrails

- Always use `--json` when reading or updating tasks from an agent.
- **Never** automatically mark a task `Done` (`yatd done` / `yatd status <ID> done`); default to `yatd status <ID> review --note "<summary>" --wait --json` unless the user explicitly instructs you to mark it done.
- Always use `--wait` on mutating commands (`add`, `slice`, `status`, `start`, `attach`, `detach`, `done`, `reopen`, `edit`, `note`, `carry-over`, `rm`) on headless or ephemeral machines so changes reach Notion immediately instead of sitting only in the local queue.
- Never leak or print Notion tokens (`config.toml` or `YATD_NOTION_TOKEN`).
- Verify task IDs with `yatd ls` or `yatd show` before calling `yatd rm`.
