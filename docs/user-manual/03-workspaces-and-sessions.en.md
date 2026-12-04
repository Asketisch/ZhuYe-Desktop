# 03 · Workspaces, Git Worktree & Session Management

<p align="center"><a href="03-workspaces-and-sessions.md">中文</a> · <b>English</b></p>

ZhuYe organizes all development work around a two-level structure of "**workspace (Workspace) → session (Session)**", while also supporting lightweight conversations that are not bound to any specific directory, Git Worktree branch-isolated development, and multiple sessions running concurrently in the background.

---

## 3.1 Workspace (Project) Management

### Adding & Switching Workspaces

- Click **"Open Project…"** at the top of the workspace list in the left sidebar (a native system directory picker pops up) to add any local folder to the workspace list; it is persisted to **`~/.zhuye/workspaces.json`**.
- At app startup, the host state module automatically restores from `workspaces.json` the most recently used workspace that is non-hidden and whose directory still exists, as the default current workspace.
- If the selected path happens to be the operating system's user home directory (`$HOME`), the left sidebar shows a clear marker or hint (helping you distinguish the global home directory from a concrete code repository).

### Workspace Action Menu

Hovering over or expanding the action controls of a workspace row lets you perform the following actions:

1. **New chat (`+`)**: opens a new-chat entry directly under that workspace (automatically binding the working directory and the project-level `.zhuye/` configuration).
2. **Rename alias (Edit / Alias)**: sets a friendly display alias for long-path projects (saved in `gpui-prefs.json` under `workspace_aliases`, without renaming the folder on disk).
3. **Pin workspace (Pin)**: pins frequently used projects to the very front of the workspace list (saved in `gpui-prefs.json` under `pinned_workspaces`).
4. **View workspace directory / files**: clicking a workspace expands its session groups; you can also check the path via the workspace icon / status bar.
5. **Remove project (Remove)**: only removes the project's registration from the left sidebar list, and only after confirmation; **it does not delete any project files on disk, nor any existing historical session files**. If the removed workspace is the current one, the UI automatically returns to the home page.

### Unassigned Mode (Unassigned Sessions)

Not every question requires opening a code repository. Clicking "New session without workspace" in the left sidebar, or simply asking a question while no specific project is selected, creates an "**unassigned (No Workspace)**" session:
- It is grouped under the sidebar's "Unassigned" group;
- It suits general Q&A, document organization, script brainstorming, or cross-project analysis.

### Additional Readable Directories (Additional Directories)

When a task needs to reference other local repositories or documentation directories beyond the main workspace at the same time, you can configure **additional directories** (`add_dir`) in the relevant input-area tools, enabling the Agent to search and read related material across directories without having to merge them into a single folder.

---

## 3.2 The Git Worktree Isolation Workflow

When the main workspace is running tests or editing large amounts of uncommitted code, or when you need the Agent to safely experiment with high-risk refactors on a fresh branch without polluting the current working tree, you can use **Git Worktree isolation**:

### 1. Creating an Isolated Working-Tree Conversation

Enable **Worktree mode** in the Composer's bottom/mode control area or in the workspace new-session options (available when the current workspace is a valid Git repository):
- When the first message is submitted, the host backend calls Git to create a separate worktree working directory (deriving a new branch, avoiding file-write conflicts with the main workspace);
- Once created, an independent session opens automatically with that worktree directory, and the corresponding sidebar group or tag clearly marks its relationship to the worktree branch.

### 2. Viewing, Merging & Cleaning Up Worktrees

In the Worktrees tab of the **Git view (`⌘K` → Git)** (see [06 · Right Dock Workbench, Native Terminal, Browser & Model Leaderboards](06-right-dock-and-workbench.en.md)):
- You can view all active worktree paths under the current repository, their branches, and their modification status;
- From the Worktrees tab you can switch directly to and open the corresponding branch diff, and clean up temporary worktrees that have already been merged or are no longer needed (before cleanup, it is advisable to confirm that all important changes have been committed or merged back into the main branch).

> The engine also ships the `EnterWorktree` and `ExitWorktree` tools, so in multi-branch tasks the Agent can also enter/exit a temporary worktree via model tool calls when needed.

---

## 3.3 The Sidebar Session List & Full Lifecycle Operations

### Search, Time Buckets & Collapse

- **Instant filtering**: "Search sessions…" at the top of the sidebar quickly filters by session title keywords;
- **Time buckets**: sessions are automatically bucketed by last-active time into five time buckets — **Now** (currently streaming or just active), **Today**, **Yesterday**, **This Week**, and **Earlier**; each time bucket and each workspace can be collapsed independently, or you can "collapse/expand all workspace sessions" with one click;
- **Load more**: each group shows recent sessions in a compact list by default; click **"Show more / collapse"** to expand the full history;
- **Pinned sessions**: pinned sessions are shown first at the top of the list, persisted to `gpui-prefs.json` under `pinned_sessions`.

### Per-Session Right-Click / Inline Actions

1. **Rename**: sets a custom readable title for the session to make it easy to find (you can also use `/rename <new title>` in the conversation).
2. **Fork**: branches off a brand-new independent session from the session's latest state or from a particular historical conversation entry. After forking, the two timelines do not interfere with each other — ideal for A/B comparing different implementation approaches.
3. **Export as Markdown (Export)**: exports the session as a readable `.md` file containing role markers, thinking summaries, tool summaries, the full Markdown body, and Token statistics, saved to **`~/.zhuye/exports/`** with a Toast popup showing the full file path.
4. **Delete session (Delete)**: after a second confirmation, permanently deletes the session's rollout JSONL file from disk; if the deleted session is the one currently being viewed, the main area automatically returns to the home page.

### Viewing Subagent Conversations

When the main session spawns subagents during a run (such as a code reviewer or an exploration assistant), the sidebar lists the associated **subagent sub-entries** below the current main session:
- Clicking a sub-entry opens a **read-only view** in the main content area where you can inspect that subagent's full chain of thought, tool call records, and returned conclusions;
- The top of the main area shows a "read-only subagent session" banner and a "Back to main session" button; one click switches back to the parent session (or click the parent session to refocus it).

---

## 3.4 Importing External Agent Sessions (Import)

If you have valuable conversation history preserved in other command-line/desktop Agent tools, you can use the built-in import wizard to migrate it seamlessly into ZhuYe's local session history:

### Opening the Import Wizard

- Click the **"Import Sessions…"** button at the bottom of the left sidebar;
- Or press `Cmd/Ctrl+K` and search for **"Import external Agent sessions"**.

### Import Wizard Steps

1. **Automatic scanning and manual file selection**:
   - When the dialog opens, it automatically scans the machine's common history directories for external session JSONL files;
   - If your logs live in a custom path, click **"Choose Files…"** to manually check one or more `.jsonl` files, or click "Rescan" to refresh the list.
2. **Source filtering and keyword filtering**:
   - The top supports filtering by source format (it recognizes `HarnessKind` history formats such as `claude_code` and `"codex"`);
   - The input box supports instant filtering by session title, workspace path, or model name.
3. **Bulk selection shortcut buttons**:
   - Provides **"Select all"**, **"Select unimported only"** (automatically skipping entries already badged "already exists"), and **"Clear"**.
4. **Import option toggles**:
   - **"Dry run only (no disk writes)"**: runs a trial parse first to verify the entry count and compatibility;
   - **"Overwrite existing sessions with the same ID"**: by default, existing sessions are skipped; when checked, imported content forcibly overwrites records with the same ID;
   - **"Preserve thinking process"**: when checked, the original session's reasoning/Thinking content is migrated as well (when off, only the regular conversation flow is kept).
5. **Running the import and jumping straight into sessions**:
   - Click the primary button at the bottom (it shows "Dry run (N)" for a dry run and "Import (N)" for a real import);
   - After the import completes, result badges are shown ("N succeeded" / "N failed") and a Toast reports the total successes; each successful row in the list offers an **"Open session"** button on the right, which drops you directly into the conversation to continue using it.

---

## 3.5 Multi-Session Background Concurrency & State Restoration

The ZhuYe desktop host maintains active sessions and background threads inside `MinimalAgent`:
- **Switching never interrupts**: while session A is generating code or running a time-consuming tool, you can switch straight to session B to ask questions or review code; session A keeps running in the background, and its corresponding sidebar row keeps the streaming indicator dot;
- **State sync and restoration**:
  - Every time you switch back to a session, the UI immediately consumes the host's and the local rollout JSONL snapshot, restoring in sync the historical messages, this turn's file changes (TurnChanges), pending questions/approvals, and draft content;
  - If the current session enters a waiting-for-approval, question, or pending-decision Plan state while you happen to be looking at another session, the **inbox badge** in the top title bar reminds you in real time and supports one-click jumping.
- **Automatic input draft saving**: text you have typed but not yet sent in any session's input box is saved as a draft in real time by session ID (the `drafts` in `gpui-prefs.json`), so switching away and back never loses it.
