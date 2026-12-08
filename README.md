# YATD — Yet Another ToDo

A macOS menu bar app that shows your **top 3 tasks for today** from a Notion database, in a panel that can float above every window and Space.

## Requirements

- macOS 15+
- [`ntn`](https://developers.notion.com) (Notion CLI), logged in: `ntn login`, or a Notion integration token (see below)
- Xcode + `xcodegen` (`brew install xcodegen`) to build

## Install

```sh
brew install --cask shonenada/tap/yatd
```

## Build & run

```sh
just run        # build Debug, launch, stream logs (Ctrl-C quits)
just install    # build Release into /Applications
just test       # unit tests
```

On first launch, click **Create “YATD” page in Notion**, or paste an existing database URL. The app creates a `YATD` page with an inline **Tasks** database:

| Property | Type | Meaning |
|---|---|---|
| Name | title | the task |
| Done | checkbox | completed |
| Date | date | day it's due; add a time (and end) to put it on the schedule |
| Priority | select | High / Medium / Low |
| Repeat | select | Daily / Weekdays |
| Order | number | manual tie-break |
| Started | date & time | when you pressed ▶ on a one-time task |
| Finished | date & time | when you ticked off a one-time task |
| Plan Start | date & time | when you intend to start; set with the clock button on a task or `^14:30` |

Databases created by older versions get `Started`/`Finished`/`Plan Start` added automatically on the next sync.

## Connecting to Notion

- **ntn CLI** (default for builds from source): reuses `ntn login`. Needs no setup beyond the CLI.
- **Integration token** (always used by the TestFlight / App Store build, optional elsewhere in Settings):
  1. Create an internal integration at https://www.notion.so/profile/integrations and copy its token.
  2. In Notion, open the page that holds (or will hold) YATD → ••• → Connections → add the integration.
  3. Paste the token in YATD. It's stored in Keychain. Then pick the database it finds, or paste that page's URL to create YATD inside it. Integrations can't create workspace-level pages.

## Releasing

The regular build runs `ntn` as a subprocess, so it isn't sandboxed. The **`AppStore`** build configuration is sandboxed (network client only) and uses the integration token instead, which is what TestFlight requires.

```sh
bundle install                 # once; fastlane goes to vendor/bundle
cp .env.example .env           # fill in ASC key, match repo, optional GITHUB_TOKEN
```

**TestFlight** (sandboxed `AppStore` build):

```sh
just sync-appstore-certs       # once: Mac App Store distribution + installer certs, profile
just beta                      # build .pkg → upload to TestFlight, tag build-<n>
just distribute [build]        # send an uploaded build to the external "Public" group
```

The app record must exist in App Store Connect first (＋ → New App → macOS, bundle ID `com.shonenada.yatd`). The API can't create it.

**Homebrew** (Developer ID, notarized):

```sh
just sync-certs                # once: create/fetch the Developer ID certificate via match
just release                   # build → sign → notarize → staple → build/release/YATD-<version>.zip, tag v<version>
just publish                   # push the tag, attach the zip to the v<version> GitHub release
just tap                       # open a PR on shonenada/homebrew-tap updating Casks/yatd.rb
```

Each release needs a new `MARKETING_VERSION` in `project.yml`. `just tap` hashes the zip users will actually download, renders `packaging/homebrew/yatd.rb.erb`, refreshes the tap README and opens the PR. Once it's merged:

```sh
brew install --cask shonenada/tap/yatd
```

The version comes from `MARKETING_VERSION` in `project.yml`; the build number defaults to the git commit count. Regenerate the icon with `swift scripts/make-icon.swift`.

## How the top 3 is picked

Open tasks are ranked by bucket, then priority, then Order, then creation time:

1. **In progress**: one-time tasks you've started
2. **Now**: timed today and started, or starting within the hour
3. **Overdue**: dated before today
4. **Today**: all-day today
5. **Later**: timed later today
6. **Someday**: no date

The first three show; the rest is "+N more".

## Daily schedule

- **Rollover:** the day starts at 04:00 (configurable). One-off tasks from past days show as *Overdue*. Undone recurring tasks move forward to today.
- **Recurring:** completing a `Daily`/`Weekdays` task creates the next occurrence, keeping its time block.
- **Timeline:** the second tab lists today's time-blocked tasks and highlights the current one. Optional notifications fire at each start time.

## Projects

Each project is its own Notion page with a tasks database, created inside your YATD page. Your first database is the first project.

- **Create:** Settings → Projects → New project (or "New Project…" in the panel's title menu). Existing YATD databases can be added from the same tab.
- **Switch:** click the panel's title. Choose **Auto (by schedule)**, or tick projects by hand. With several active, Top 3 ranks across them and each card names its project.
- **Schedule:** Settings → Schedule. Rules like *Weekdays 09:00–18:00 → Work, Side Project* and *Every day 21:00–02:00 → Home*. The first matching rule wins, and outside every rule all projects show. A rule ending before it starts runs past midnight. The panel switches on its own when a rule starts or ends.
- **Quick add** goes to the first active project. Add `#name` to pick one, for example `Fix login #side !h`.

**Shared between Macs:** the project list, schedule rules and day-start hour live in a collapsed **YATD settings** toggle on your YATD page, as JSON. Every Mac reads it on each sync and writes its own changes back after a 2-second pause. On a new Mac, connecting any YATD database brings in the rest. A Mac's first sync merges its local projects and rules into the shared ones. Later, if two Macs edit at once, the latest local edit wins. Panel position, opacity, the connection method and projects picked by hand stay per Mac. You can edit the JSON in Notion; invalid JSON is replaced on the next save.

## Time tracking (one-time tasks)

Press ▶ on a task to record **Started**; ticking it off records **Finished**. The row then shows the start–finish range and its duration. Reopening a task clears Finished and keeps Started. Recurring tasks don't record times.

## Using more than one Mac

Tasks live in Notion; each Mac syncs every minute. On a new Mac, log in with `ntn login`. The setup screen then lists any YATD-shaped database already in your workspace, so connect to that instead of creating another. Settings (panel position, day start hour, reminders) stay on each Mac.

If two Macs complete the same recurring task, only one next copy is created. The app checks Notion first, and trashes any duplicate copy that slips through on the next sync.

## Planned start

Click the clock on a task (or right-click → Plan Start Time…) to set when you mean to start it, or type `^14:30` when adding. The card shows `Plan 14:30`, and after you start, `Plan 14:30 · ▶ 14:42`. A one-time task still not started 10 minutes after its plan shows **Late** in orange. Planned tasks rank like timed ones: they join the top group an hour before their time. They also appear on the Schedule tab and get a reminder. Repeating tasks keep the same planned time on each new day.

## Quick add

Type in the panel's field (focus it from the menu bar → *Add Task…*):

```
Standup @10:00-10:15 !h *weekdays
Write report !m
Someday idea ~
```

`^HH:mm` planned start · `@HH:mm[-HH:mm]` time block · `!h/!m/!l` priority · `*daily/*weekdays` repeat · `~` no date · `#project` target project

## Shortcuts

- **⌥⌘Y**: show/hide the panel (global)
- Pin button: toggle always-on-top
- Chevron button: minimize the panel to one line (title and your top task); click it again to restore

## Layout

- `YATDCore/`: Swift package with the models, Notion JSON coding, `Planner` (ranking/recurrence/rollover), `QuickAdd` and `NtnCLISource`. All UI-free and unit-tested.
- `YATD/`: the SwiftUI/AppKit app (`TaskStore`, floating panel, menu bar, settings).
- `cli/`: Rust workspace (`yatd-core` + `yatd-cli`) providing the standalone `yatd` CLI, local sync daemon, real-time TUI, and optional Herdr integration.
- `skills/yatd/SKILL.md`: Agent Skill definition embedded into `yatd skill` for AI agents on headless machines.
- `scripts/install-cli.sh`: Standalone headless CLI installer (no GUI, Herdr, or Xcode required).
- `desktop/`: Electron + React + TypeScript GUI for macOS, Windows, and Linux with bundled `yatd` daemon.
- `herdr-plugin.toml`: Optional Herdr plugin manifest.

Data access goes through the `TaskSource` protocol, so a direct REST/OAuth source can replace `ntn` later. The app is unsandboxed because it runs `ntn` as a subprocess.

## Herdr Plugin & CLI (`yatd`)

Run multiple live-synced YATD panels simultaneously across Ghostty + Herdr workspaces, tabs, and split panes (backed by one local `yatd daemon` so opening many panels makes zero extra Notion API calls).

### Install & Link

```sh
just cli-build        # builds cli/target/release/yatd
just cli-install      # optional: installs `yatd` into ~/.cargo/bin
just herdr-link       # runs `herdr plugin link .`
```

### Auth & Setup

- If you already signed in to the YATD macOS app with an integration token or `ntn login`, `yatd` picks up your macOS Keychain token / `ntn` automatically.
- Otherwise (e.g. on Windows or headless setups): `yatd auth set-token ntn_...`
- Sync, initialize `Global` & `Personal` reminder lists, and bind a Git repo to a Notion project:

```sh
yatd sync
yatd projects init-lists
yatd projects bind-repo
```

### Opening Multiple Herdr Panels

```sh
yatd herdr panel --placement split --direction right --scope .     # project panel for current repo
yatd herdr panel-pair --scope .                                     # stacked Daily + Long-term panels
yatd herdr panel --placement split --scope global,personal --compact
yatd herdr panel --placement overlay --scope all                    # full board overlay
```

Or print and append conflict-free keybindings for `~/.config/herdr/config.toml` (use `--windows` on Windows):

```sh
yatd herdr config-template
yatd herdr config-template >> ~/.config/herdr/config.toml
herdr server reload-config
```

```toml
[[keys.command]]
key = "prefix+y"
type = "plugin_action"
command = "yatd.panel-project"
description = "Open YATD Project Panel"

[[keys.command]]
key = "prefix+shift+y"
type = "plugin_action"
command = "yatd.panel-daily-longterm"
description = "Open YATD Daily + Long-term Panels"

[[keys.command]]
key = "prefix+m"
type = "plugin_action"
command = "yatd.panel-reminders"
description = "Open YATD Global & Personal Panel"

[[keys.command]]
key = "prefix+shift+o"
type = "plugin_action"
command = "yatd.open-board"
description = "Open YATD Board Overlay"

[[keys.command]]
key = "prefix+shift+a"
type = "plugin_action"
command = "yatd.quick-capture"
description = "YATD Quick Capture"
```

### CLI & Agent Usage

```sh
yatd ls --all --sync --json                     # all projects + Global/Personal, synced from Notion
yatd show <ID> --json                           # inspect full task details, parent, and child slices
yatd add "Fix OAuth refresh !h" --wait --json   # Daily task today, flushed to Notion immediately
yatd add --long-term "Auth v2" --due 2026-12-20 --wait --json
yatd add -g "Renew domain" --wait               # Global minor task (#g)
yatd add -P "Buy coffee beans" --wait           # Personal minor task (#p)
yatd slice <ID> "Write token tests" --wait      # 1-day child slice linked to a Long-term task
yatd status <ID> blocked --note "Waiting on API key" --wait
yatd edit <ID> --priority high --due 2026-12-10 --wait
yatd rm <ID> --wait --json                      # trash task in Notion
```

## Headless CLI & Agent Skill (no GUI / no Herdr)

Install only the standalone `yatd` CLI + background daemon on headless Linux/macOS machines (no desktop GUI, Herdr, or Xcode required):

```sh
./scripts/install-cli.sh --token ntn_... --with-skill
# Or customize skill target / install prefix:
yatd skill install --target all                 # installs to ~/.agents/skills & ~/.claude/skills (plus codex/grok/antigravity/antigravity-cli/antigravity-ide if present)
yatd skill status                               # inspect installed SKILL.md status
yatd config show                                # verify auth mode (masked token) and poll interval
yatd config set --poll-seconds 15               # adjust daemon background Notion poll interval (min 5s)
```

Agents on headless machines can use the installed `yatd` skill (`skills/yatd/SKILL.md`), passing `--json` for structured output and `--wait` (or `YATD_WAIT=1`) on mutations so changes flush to Notion before the command exits.

## Standalone Real-Time TUI

Run `yatd` (with no arguments) on any machine to open the standalone live-synced TUI across all projects (`yatd tui --scope .` scopes to the current git repo):

- **Live sync & auto-reconnect:** header displays `● live` / `○ offline`, last sync timestamp (`HH:MM:SS`), pending count, and active filters; if the daemon restarts, the TUI automatically reconnects.
- **Two-pane inspector:** terminals `>= 90` columns wide show a live **Task Details** pane on the right (narrow panes/splits automatically stay single-column).
- **Keybindings:** `j`/`k` move · `Tab`/`1-4` switch views · `Space`/`x` done/reopen · `p` start · `s` cycle status · `!` cycle priority · `h` toggle Daily/Long-term · `a` quick-add · `e` edit title · `n` edit note · `S` slice · `c` carry over · `d`/`Del` delete (with confirmation) · `/` search/filter · `f` Needs-Me · `P` cycle project · `r`/`R` sync/full reconcile · `?` help · `q` quit.

## Electron Desktop App (macOS, Windows & Linux)

`desktop/` provides a self-contained desktop GUI (Full Board + Always-on-Top Floating Mini Panel + System Tray) that bundles `yatd` inside its installer (`desktop/scripts/stage-daemon.mjs`) so work computers only need the desktop app installed:

```sh
npm install --prefix desktop   # first time
just desktop-dev               # launch Vite + Electron dev window
just desktop-build             # typecheck + bundle main/preload/renderer
just desktop-test              # run Vitest unit tests
just desktop-package-mac       # stage daemon + build macOS .dmg / .zip in desktop/release/
just desktop-package-win       # stage daemon + build Windows NSIS / portable in desktop/release/
just desktop-package-linux     # stage daemon + build Linux AppImage / .deb in desktop/release/
```

Shortcuts: **⌥⌘Y / Ctrl+Alt+Y** toggles the floating mini panel, **⌥⌘B / Ctrl+Alt+B** focuses the main board. You can configure the daemon's real-time sync interval (`10s`–`60s`) inside **Settings**.
