# YATD Evolution Plan — Multi-Machine, Multi-Project, Herdr Panels + Native GUI

Evolve **YATD** into a cross-machine task manager (**macOS**, **Windows**, and **iPhone**) backed by **Notion** as the zero-server source of truth. The design combines:

- **Multi-project hierarchy**: Long-term project milestones/goals alongside 1-day daily execution tasks.
- **First-class `Global` & `Personal` lists**: Dedicated reminder scopes for minor tasks that stay visible regardless of work-hour schedules.
- **Multiple concurrent Herdr panels**: Independent, scoped `yatd tui` panes running across Ghostty + Herdr workspaces, tabs, and splits (fixing `tsk`'s single-board, non-shared, and no-GUI limits) backed by a single local sync daemon.
- **Native GUIs**: Full Board + floating panel on macOS, native SwiftUI + WidgetKit on iPhone, and Tauri v2 desktop GUI on Windows.

---

## 1. Current YATD Audit & Gap Analysis

### What Already Exists
- **Notion Transport & API**: `NotionHTTP` (`YATDCore/Sources/YATDCore/NotionHTTP.swift`, Notion API `2026-03-11`), `NtnCLI` (`YATDCore/Sources/YATDCore/NtnCLI.swift`), and `NotionSource` (`YATDCore/Sources/YATDCore/NotionSource.swift`) with automatic property migration via `ensureSchema()`.
- **UI-Free Core Package**: `YATDCore` (`YATDCore/Package.swift`) encapsulates `TodoTask`/`Schema` (`Models.swift`), `Planner` (`Planner.swift`), `QuickAdd` (`QuickAdd.swift`), `Project`/`ScheduleRule` (`Projects.swift`), and `NotionCoding` (`NotionCoding.swift`).
- **Shared Settings in Notion**: `SharedSettings` & `NotionSettingsDocument` (`YATDCore/Sources/YATDCore/SharedSettings.swift`) store projects, schedule rules, and `dayStartHour` in a collapsed `YATD settings` toggle JSON block on the root Notion page.
- **macOS Menu Bar & Floating Panel**: `YATDApp` (`YATD/YATDApp.swift`), `FloatingPanel` (`YATD/FloatingPanel.swift`), `PanelView` (`YATD/PanelView.swift`), and `TaskStore` (`YATD/TaskStore.swift`).

### Gap Analysis

| Requirement | Current YATD State | Gap to Close |
|---|---|---|
| **Long-term vs. Daily (1-day) tasks per project** | `TodoTask` in `Models.swift` has only `done`, `date`, `priority`, `repeat`, `order`, `startedAt`, `finishedAt`, `plannedStart`. | Add `Horizon` (`Daily` \| `Long-term`), `Status` (`Open` \| `Ready` \| `Started` \| `Blocked` \| `Review` \| `Done`), `Parent` linkage, `Notes`, and short IDs. |
| **Global & Personal minor task lists** | Flat `[Project]` list; `ProjectScheduler` (`Projects.swift`) hides non-matching projects during scheduled hours. | Introduce `kind: global \| personal \| project` so `Global` and `Personal` are never suppressed by work-hour rules. |
| **Many concurrent Herdr panels** | No CLI or TUI; macOS has one hardcoded `FloatingPanel` (`"YATDPanel"`) pinned to `.canJoinAllSpaces`. | Build `yatd tui` + `yatd daemon` + `yatd herdr panel` so any number of scoped TUI panes can run across Herdr workspaces/tabs with 0 extra Notion requests. |
| **Full Desktop & Mobile GUI** | macOS Top-3 / Schedule floating panel only; no full board editor, no Windows client, no iOS target. | Add macOS Full Board window, `YATDiOS` (SwiftUI + WidgetKit), and Windows `yatd-desktop` (Tauri v2). |
| **Multi-machine scale & offline safety** | In-memory `pending` dictionary and `lastPoll` sequential full-fetch loop in `TaskStore.swift`. | Add delta sync (`last_edited_time`), `429` backoff + bounded concurrency, and disk-persisted offline write queue. |

---

## 2. System Architecture

> **Note (Desktop GUI Update):** `desktop/` implements the unified **macOS + Windows GUI in Electron** (Full Board + Floating Mini Panel + System Tray) connected over IPC to the local `yatd daemon`, replacing the separate macOS-only / Tauri v2 desktop split below while keeping `YATDCore` available for iPhone (`YATDiOS`).

```text
                    ┌──────────────────────────────────────────┐
                    │         Notion (Single Source)           │
                    │  • Root "YATD" Page                      │
                    │    ├─ YATD settings (JSON v2 block)      │
                    │    ├─ Global (Tasks DB)                  │
                    │    ├─ Personal (Tasks DB)                │
                    │    └─ Project A / B / C (Tasks DBs)      │
                    └────────────────────┬─────────────────────┘
                                         │ HTTPS (Integration Token)
          ┌──────────────────────────────┼──────────────────────────────┐
          │                              │                              │
          ▼                              ▼                              ▼
┌───────────────────┐          ┌───────────────────┐          ┌───────────────────┐
│  Desktop Sync     │          │  iPhone Native    │          │  Windows Desktop  │
│  Daemon           │          │  App (`YATDiOS`)  │          │  (`yatd-desktop`) │
│  (`yatd daemon`)  │          │  SwiftUI +        │          │  Tauri v2 +       │
│  • 1 Notion poller│          │  `YATDCore`       │          │  `yatd-core`      │
│  • SQLite WAL     │          │  • Direct HTTPS   │          │  • Connects to    │
│  • Offline Queue  │          │  • Offline Queue  │          │    local daemon   │
│  • IPC Socket /   │          │  • Widgets +      │          │    Named Pipe     │
│    Named Pipe     │          │    App Intents    │          │  • Full Board +   │
└─────────┬─────────┘          └───────────────────┘          │    Floating Panel │
          │ Local IPC (0 extra Notion API calls)              └───────────────────┘
          ├──────────────────────────────┐
          ▼                              ▼
┌───────────────────┐          ┌───────────────────┐
│  Herdr Multi-Pane │          │  macOS Native App │
│  TUI + CLI        │          │  (`YATD`)         │
│  (`yatd` Rust +   │          │  SwiftUI/AppKit + │
│   `ratatui`)      │          │  `YATDCore`       │
│  • Workspace A:   │          │  • Liquid Glass   │
│    `yatd tui -p .`│          │    FloatingPanel  │
│  • Workspace B:   │          │  • Full Board GUI │
│    `yatd tui -p .`│          │  • IPC bridge (or │
│  • Sticky pane:   │          │    direct HTTPS   │
│    Global+Personal│          │    in AppStore)   │
│  • Agent `--json` │          └───────────────────┘
└───────────────────┘
```

### Why This Architecture
1. **Why a Local Sync Daemon (`yatd daemon`) is Critical for Many Herdr Panels**:
   - Notion enforces ~3 requests/second. If 6–10 Herdr panes across workspaces each polled Notion independently, you would hit `429 Too Many Requests` immediately.
   - Instead, `yatd daemon` owns the single Notion poller, a SQLite WAL cache, and a persistent offline write queue, broadcasting delta events over a Unix domain socket (`~/.yatd/ipc.sock` on macOS) or named pipe (`\\.\pipe\yatd` on Windows).
   - Opening 10 `yatd tui` panes across Herdr workspaces causes **0 extra Notion API calls**, and completing or adding a task in any Herdr pane or GUI updates every other pane instantaneously.
2. **Why Rust (`yatd-core` + `ratatui` + Tauri v2) for CLI, Herdr TUI & Windows**:
   - One Rust core powers the `<15ms` CLI, the cross-platform Herdr TUI (`ratatui`), the local sync daemon, and the Windows desktop app (`yatd-desktop`).
   - **Why Tauri v2 instead of a static web PWA on Windows**: `api.notion.com` does not return browser CORS headers, so a browser PWA cannot query Notion directly without hosting a backend proxy. Tauri v2 runs `yatd-core` natively in Rust (zero proxy server), renders a lightweight WebView2 UI, and integrates cleanly with Windows Credential Manager, system tray, and always-on-top windows.
3. **Why Swift `YATDCore` Remains for macOS & iPhone**:
   - Adding `.iOS(.v18)` to `YATDCore/Package.swift` and wrapping `NtnCLI.swift` in `#if os(macOS)` lets the macOS app keep its native Liquid Glass `NSPanel` UX while sharing business logic directly with `YATDiOS`, WidgetKit, and TestFlight (`fastlane/`).
4. **Cross-Language Parity (`spec/fixtures/`)**:
   - A shared JSON fixture suite (`spec/fixtures/`) validates identical ranking, rollover, `QuickAdd` parsing, and Notion JSON coding across both Swift `YATDCoreTests` and Rust `yatd-core` tests.

---

## 3. Data Model & Notion Schema Evolution (Backward-Compatible)

All new task columns are added non-destructively to existing Notion databases via `Schema.addedProperties` and `NotionSource.ensureSchema()` (`Models.swift`, `NotionSource.swift`).

### A. Task Properties (per Notion Database)

| Property | Notion Type | Purpose & Compatibility |
|---|---|---|
| *(existing)* `Name`, `Done`, `Date`, `Priority`, `Repeat`, `Order`, `Started`, `Finished`, `Plan Start` | *(unchanged)* | Full backward compatibility with existing data and older builds. |
| **`Horizon`** *(new)* | `select`: `Daily` \| `Long-term` | Separates 1-day execution items from multi-day milestones. Empty values infer `Daily` if dated, `Long-term` if undated. |
| **`Status`** *(new)* | `select`: `Open` \| `Ready` \| `Started` \| `Blocked` \| `Review` \| `Done` | `tsk`-inspired human/agent workflow. Automatically kept in sync with `Done` (`Status == Done ⇔ Done == true`) and `Started` timestamp. |
| **`Parent`** *(new)* | `relation` (self-relation) *or* `Parent ID` (`rich_text`) | Links daily tasks to a parent long-term task so GUIs/TUIs compute progress (`3/5 daily done`) and support one-action `Long-term → Today` slicing. |
| **`Notes`** *(new)* | `rich_text` | Concise context, block reason, or next step without leaving the TUI/GUI. |
| **`ID`** *(new where supported)* | `unique_id` (prefix e.g. `YATD`, `G`, `P`) | Human-readable short ID (`YATD-12`, `G-4`) for Herdr/Ghostty CLI. *Note*: Notion restricts adding `unique_id` via `PATCH` to legacy DBs; newly created DBs include it, and legacy DBs fall back to a 6-char page UUID prefix. |

### B. `SharedSettings` v2 (Projects, Global/Personal, Git Binding)

Extend `SharedSettings` (`SharedSettings.swift`) and `Project` (`Projects.swift`) with backward-compatible optional fields:

```json
{
  "version": 2,
  "updatedAt": "2026-12-02T13:00:00Z",
  "dayStartHour": 4,
  "projects": [
    {
      "dataSourceID": "...",
      "name": "Global",
      "kind": "global",
      "shortKey": "g",
      "alwaysSurfaceReminders": true
    },
    {
      "dataSourceID": "...",
      "name": "Personal",
      "kind": "personal",
      "shortKey": "p",
      "alwaysSurfaceReminders": true
    },
    {
      "dataSourceID": "...",
      "name": "yatd",
      "kind": "project",
      "shortKey": "yatd",
      "gitRemotes": ["github.com/shonenada/yatd"],
      "color": "blue"
    }
  ],
  "rules": []
}
```

- **First-class `Global` & `Personal` scopes**:
  - Identified by `kind: "global" | "personal" | "project"`.
  - Never hidden by `ScheduleRule`s: surfaced in dedicated `Global` / `Personal` drawers, mobile `Inbox` tab, or a persistent compact Herdr pane.
- **Cross-OS Git-Remote Binding (`gitRemotes`)**:
  - Matches normalized `git remote get-url origin` instead of local filesystem paths, so the same project auto-resolves identically on macOS (`/Users/...`) and Windows (`C:\Users\...`).
- **Conflict-Safe Merge**:
  - Merge `SharedSettings` v2 per entry (`projects` by `dataSourceID`, `rules` by `id`) using `updatedAt`, preventing concurrent edits on different machines from clobbering one another.

### C. `Planner` & `QuickAdd` Updates

- **Daily Focus (`horizon == .daily`)**:
  - Ranked by: `Blocked / Review (needs you)` → `In Progress` → `Now` → `Overdue (yesterday's unfinished daily)` → `Today` → `Later`.
  - **Morning Daily Triage**: Unfinished daily tasks from past days appear in an explicit triage strip with one-click **Carry over to Today**, **Snooze**, or **Demote to Long-term**.
- **Long-term View (`horizon == .longTerm`)**:
  - Sorted by `Status` (`Started` → `Blocked / Review` → `Ready` → `Open`), then target `Date`, then `Priority`.
  - Computes linked daily child progress (`doneDailyCount / totalDailyCount`).
  - One-click / one-command **"Slice into Today"** creates a `Daily` task dated today linked to the long-term parent.
- **Extended `QuickAdd` Syntax (`QuickAdd.swift`)**:
  - Keep existing: `@HH:mm[-HH:mm]`, `^HH:mm`, `!h/!m/!l`, `*daily/*weekdays`, `#project`
  - Add: `+lt` or `~` (`Long-term`), `#g` (`Global`), `#p` (`Personal`), `>YATD-12` (link parent), `?blocked` (initial status).

---

## 4. Multi-Panel Herdr TUI & CLI Design (`yatd`)

### A. Many Concurrent Herdr Panels
Any Herdr workspace, tab, or split pane can run an independent `yatd tui` instance with its own scope, horizon, and density — all backed by the single local `yatd daemon`:

- **Per-workspace project panel**:
  `yatd tui --project .`
  Auto-detects the repo in Workspace A via `git remote get-url origin` and shows Project A's tasks. Workspace B runs `yatd tui --project .` and tracks Project B independently.
- **Persistent Global & Personal reminder pane**:
  `yatd tui --scope global,personal --compact`
  Fits in a narrow side split to keep minor reminders visible in every layout.
- **Dual split inside one workspace**:
  Left/top pane `yatd tui --project . --horizon daily` alongside `yatd tui --project . --horizon long-term`.
- **Cross-project attention queue**:
  `yatd tui --all --needs-me`
  Aggregates `Blocked`, `Review`, and overdue tasks across all projects.

### B. Herdr CLI Integration (`yatd herdr`)
- **`yatd herdr panel`** (`[--split right|down] [--scope .|global|personal|all] [--horizon daily|long-term] [--compact]`):
  - Checks `HERDR_ENV=1`, then orchestrates `herdr pane split`, `herdr pane rename`, and `herdr pane run` to spawn a live, scoped YATD panel next to your current Ghostty/Herdr pane in one command or keybinding.
- **Herdr Sidebar Metadata**:
  - Periodically reports compact task counts/active task title via `herdr pane report-metadata` so Herdr's workspace/pane UI can surface live status.
- **Remote / Multi-Machine Parity**:
  - Works seamlessly across local macOS Herdr, Windows Herdr, and `herdr --remote` / `herdr --machine` SSH sessions.

### C. Agent-Friendly CLI (`tsk`-inspired)
- `yatd ls [--project . | --global | --personal | --all] [--daily | --long-term] [--needs-me] [--json]`
- `yatd add "..."` (defaults to `Daily`, today, current repo's project — or `Global` outside Git)
- `yatd add --long-term "..." --due YYYY-MM-DD`
- `yatd add -g "..."` / `yatd add -P "..."` (quick capture to `Global` / `Personal`)
- `yatd slice <ID> "1-day task title"` (creates a `Daily` child task linked to long-term `<ID>`)
- `yatd status <ID> open|ready|started|blocked|review|done [--note "..."]`

---

## 5. Native GUI Surfaces (macOS, iPhone, Windows)

### A. macOS (`YATD` App — SwiftUI / AppKit + `YATDCore`)
- **Keep & Upgrade `FloatingPanel`**:
  - Preserve the Liquid Glass always-on-top panel (`FloatingPanel.swift`, `PanelView.swift`).
  - Add a horizon/scope switcher (`Daily` | `Long-term` | `Global & Personal`), status badges, and morning rollover triage strip.
  - Optionally support multiple `FloatingPanel` instances via a `PanelManager` (with per-panel `pinToAllSpaces` so panels can stay local to a macOS Space when outside Herdr).
- **Add Full Board Window (`Window("YATD Board", id: "board")`)**:
  - **Sidebar**: `Today` (cross-project daily queue), `Global`, `Personal`, and `Projects` (showing `daily / long-term` open counts).
  - **Project Split View**: `Today's Daily` column + `Long-term` milestones column with child progress bars and a **`+ Today`** slice action.
  - **Full Inline Editor**: Edit title, horizon, status, priority, date/time block, planned start, notes, and parent link without opening Notion.
- **Daemon Bridge**:
  - Non-sandboxed Homebrew builds connect to `yatd daemon` over `~/.yatd/ipc.sock` for instant sync with Herdr panes; sandboxed App Store / TestFlight builds continue using direct `NotionHTTP`.

### B. iPhone (`YATDiOS` App — SwiftUI + `YATDCore`)
- **Shared Core**: Enable `.iOS(.v18)` in `YATDCore/Package.swift` (wrap `NtnCLI.swift` with `#if os(macOS)`) and add an iOS app target in `project.yml`.
- **4 Tabs**:
  1. `Today` — cross-project daily queue + morning rollover triage.
  2. `Projects` — each project's Daily + Long-term tasks and progress.
  3. `Inbox` — `Global` & `Personal` minor tasks.
  4. `Schedule` — time-blocked daily timeline.
- **Mobile Capture & Widgets**:
  - Persistent `+` `QuickAdd` sheet, **Share Extension**, and **App Intents / Shortcuts** (bindable to the iPhone Action Button or Lock Screen).
  - Interactive **WidgetKit** Home Screen & Lock Screen widgets for checking off top daily tasks or personal reminders.
- **Seamless Sign-In & Distribution**:
  - Sync the Notion Integration Token across Mac ↔ iPhone via iCloud Keychain (`kSecAttrSynchronizable = true` in `YATD/Keychain.swift`).
  - Ship via the existing `fastlane/` pipeline by adding an `ios beta` TestFlight lane alongside `mac beta`.

### C. Windows (`yatd-desktop` — Tauri v2 + Rust `yatd-core`)
- Connects to the local `yatd daemon` named pipe (`\\.\pipe\yatd`) — instant live updates with Windows Herdr/CLI panes.
- Provides the **Full Board GUI**, optional frameless **always-on-top floating panel(s)**, **system tray**, **global hotkey**, and **Windows Credential Manager** token storage (`keyring`).

---

## 6. Sync Engine Hardening & Multi-Machine Safety

1. **Universal Auth**: Standardize on **Notion Integration Token** (`NotionHTTP`) across macOS, Windows, iPhone, and CLI (keep `ntn` CLI as an optional macOS fallback).
2. **Delta Sync + Periodic Reconcile**:
   - Store `lastSyncCursor[dataSourceID]`. Regular polls query `last_edited_time >= cursor` for fast, low-bandwidth updates.
   - Run a full reconcile every 10 minutes (and on launch) to detect pages trashed/archived directly in Notion.
3. **Rate-Limit Protection**:
   - Bounded concurrency (`max 2` in-flight Notion requests per daemon/device), `429` exponential backoff respecting `Retry-After`, and jittered poll intervals (`60s ± 10s`) across devices.
4. **Persistent Offline Write Queue**:
   - Replace `TaskStore`'s in-memory `pending` dictionary with an atomic disk/SQLite WAL queue carrying idempotency keys — essential for iPhone cellular connections and sleeping laptops.
5. **Cached Schema Versioning**:
   - Persist `schemaVersion` per `dataSourceID` locally so `ensureSchema()` only runs when `Schema` advances, not on every launch.

---

## 7. Phased Implementation Roadmap

| Phase | Scope | Deliverables & Verification |
|---|---|---|
| **Phase 1: Core Model & Sync Hardening** | `YATDCore` + Notion Schema + `spec/fixtures/` | Add `Horizon`, `Status`, `Parent`, `Notes`, `unique_id` support in `Models.swift` & `NotionCoding.swift`; `SharedSettings` v2 (`kind`, `gitRemotes`, per-item merge); `Planner` Daily/Long-term ranking + triage; delta sync, `429` backoff, persistent offline queue; shared `spec/fixtures/` JSON test vectors. **Verify**: `just test` and `just test-live`. |
| **Phase 2: Rust Core, Daemon, CLI & Herdr Multi-Pane TUI** | `yatd-core`, `yatd daemon`, `yatd` CLI/TUI | Rust core passing `spec/fixtures/` contract suite; SQLite WAL + IPC daemon (`~/.yatd/ipc.sock` & `\\.\pipe\yatd`); `ratatui` `yatd tui` with per-pane scoping; `yatd herdr panel` + `herdr pane report-metadata`; `--json` CLI; Homebrew & Scoop packaging. **Verify**: open 3 simultaneous Herdr panes (`Project A`, `Project B`, `Global+Personal`) and confirm live cross-pane updates with 1 Notion poller. |
| **Phase 3: macOS GUI Upgrade** | `YATD` (macOS) | Add `Window("YATD Board", id: "board")` with sidebar (`Today`, `Global`, `Personal`, `Projects`), Daily + Long-term split view with `+ Today` slicing, inline editor, morning rollover triage, optional daemon IPC bridge. **Verify**: `just build`, `just test`, manual walkthrough. |
| **Phase 4: iPhone App** | `YATDiOS` | Enable `.iOS(.v18)` in `YATDCore/Package.swift` (`#if os(macOS)` around `NtnCLI`); add `YATDiOS` target in `project.yml`; 4-tab SwiftUI UI; iCloud Keychain token sync; WidgetKit + App Intents; `fastlane ios beta` TestFlight lane. **Verify**: Xcode iOS build/tests + TestFlight run. |
| **Phase 5: Windows Desktop App** | `yatd-desktop` (Tauri v2) | Tauri v2 shell over `yatd-core` + `yatd daemon` named pipe; Full Board GUI + always-on-top floating panel + system tray + global hotkey + Windows Credential Manager. **Verify**: Windows 11 build + live sync check against macOS Herdr & iPhone. |

---

## 8. Open Decisions to Confirm Before Phase 1

1. **CLI/TUI & Windows Engine**: Proceed with **Rust (`yatd-core` + `ratatui` + Tauri v2)** for one shared cross-platform engine across macOS Herdr, Windows Herdr, CLI, and Windows GUI (recommended), or start with a **Swift CLI inside `YATDCore`** first and build Windows separately later?
2. **Long-term ↔ Daily Linking in Notion**: Use a **Notion self-relation (`Parent`)** (enables native sub-item rollups inside Notion UI, requires relation property creation) or a lightweight **`Parent ID` (`rich_text`)** property (simpler API payloads, works uniformly across every DB immediately)?
3. **Database Layout for `Global` & `Personal`**: Keep them as **two dedicated YATD databases** (`Global` and `Personal` pages under the root `YATD` page — recommended, matches existing per-project layout and requires zero data migration), or merge all projects into one master database with a `Project` select property?
