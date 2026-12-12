---
name: yatd
description: Manage Notion-backed tasks with the yatd CLI. Use for explicit YATD requests and automatic tracking of agent work, including Q&A in bound projects. Reuse one parent task per conversation, session or thread and track distinct outcomes as subtasks.
---

# YATD

**One tracked conversation has one top-level task.** Reuse it across turns, topic changes, days and resumes. Only the coordinating agent creates the parent. Keep the confirmed parent and active child IDs in conversation context and handoffs.

## Decide what to track

For explicit YATD requests, operate directly on the requested items. Never create extra tracking tasks for managing the task list itself.

For automatic tracking, run `yatd context --json` first.

- If `shouldAutoSync` is false, skip tracking. Also skip purely mechanical commands such as a standalone commit.
- In a bound project (`hasProjectLibrary` is true), track questions, investigations and work of any size.
- In an unbound directory, track only actionable work. Skip Q&A and read-only lookups.

Check `yatd auth status` before writing. Never expose credentials. Use `--json` for task reads and `--wait --json` for task writes. If authentication, CLI access or sync fails, report the gap briefly and continue the user's work without guessing or creating a fallback task.

## Find the parent before creating anything

Use the original agent name and full conversation ID as `$agent` and `$session`. Common pairs are `codex` / `$CODEX_THREAD_ID`, `claude` / `$CLAUDE_SESSION_ID` and `grok` / `$GROK_SESSION_ID`. The CLI also accepts `YATD_AGENT` and `YATD_SESSION_ID`. Never infer identity from title, machine, model or date.

1. **Known task.** Inspect `yatd show "$id" --sync --json`. Follow `task.parentId` to the root if starting from a child. Reuse a verified conversation parent even in Review. If the user designates an existing parent, use `yatd attach "$parent" --agent "$agent" --session "$session" --wait --json` to link it when needed.
2. **Unknown parent.** Search the synced snapshot across projects. Match the agent (case-insensitive) and exact session ID in the same `agentSessions` entry. This jq example returns candidate IDs, collapsing direct siblings into one parent.

   ```sh
   yatd sync --json | jq -e --arg a "${agent:?}" --arg s "${session:?}" '
     (.open + .doneToday)
     | map(select(any(.agentSessions[]?;
         (.agent | ascii_downcase) == ($a | ascii_downcase) and .sessionId == $s)))
     | map(.parentId // .id) | unique'
   ```

3. **Verify matches.** Inspect candidates with `yatd show` and follow any further parent links. Reuse the single root. If multiple roots remain, a known parent is closed or missing, or identity is uncertain, pause automatic writes and flag the issue. Never replace a missing parent. The snapshot covers open tasks and today's completions only.
4. **First tracked request only.** Create one parent only after a successful lookup returns `[]` and there is no previous parent. Choose a concise overall goal distinct from unrelated open tasks. Target the bound project with `-p .` or substitute `-g` for Global when unbound.

   ```sh
   yatd add -p . "$goal" --agent "$agent" --session "$session" --wait --json
   ```

Even with `--wait`, creation can return a temporary `local-…` ID. Re-read the session matches or the parent's children to get the persisted ID. After an uncertain write, check the synced snapshot and `pendingCount`. Never retry a create while its outcome is unclear.

## Track distinct outcomes as direct children

Inspect `children` in `yatd show "$parent" --sync --json`. Reuse the matching child for clarifications, corrections, retries and progress updates. Create a child only for a distinct deliverable, independent question or decision, including the first outcome.

```sh
yatd sub "$parent" "$outcome" --agent "$agent" --session "$session" --wait --json
```

For example, fixing an import bug and adding an export option are siblings. Retesting the import fix stays on the first child.

## Update progress

- Start or resume the parent and active child with `yatd start "$id" --wait --json` as needed. Leave unrelated siblings unchanged.
- Use `yatd status "$id" blocked --note "$reason" --wait --json` when work cannot proceed. Use `yatd status "$id" review --note "$summary" --wait --json` for a verified result, answered question or decision ready for the user.
- Keep the parent Started while any work continues. Set it to Blocked if blockers prevent further progress, or Review when all children are in Review or Done.
- Both `--note` and `yatd note` replace existing notes. Preserve existing content when adding context, or omit `--note` for status-only changes. Only mark Done or reopen a closed task when explicitly requested.

## Direct task operations

Use `yatd ls --all --done --sync --json` to list visible tasks, including today's completions. Inspect the exact target with `yatd show "$id" --sync --json` before deletion. `yatd rm "$id" --wait --json` trashes it in Notion.

Preview a linked session with `yatd resume "$id" --print`. Launch it with `yatd --resume "$id"` only when requested. See `yatd <command> --help` for other options.
