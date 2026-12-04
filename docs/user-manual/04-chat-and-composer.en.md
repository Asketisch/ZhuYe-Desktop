# 04 · Chat, Markdown Rendering & Composer

<p align="center"><a href="04-chat-and-composer.md">中文</a> · <b>English</b></p>

This chapter details everything from starting a session on the Hero home page, streaming output and code/diagram/formula/Lightbox rendering, per-turn file changes (TurnChanges), and per-turn conversation actions, to all quick-input features and slash commands of the Composer input area.

---

## 4.1 Hero Home and Dual Conversation Views

### Hero home page (`Home`)

After launching the app or creating a new session (`Cmd/Ctrl+N`), you land on the home page:
- **Time-of-day greeting and shortcut hints**: a centered welcome message with common tips (e.g., command palette `⌘K`, new session `⌘N`);
- **4 quick starter cards**: clicking one auto-fills and submits a preset prompt so you can get to work immediately:
  - `Explain project architecture`
  - `Refactor oversized modules`
  - `Review uncommitted Git diff`
  - `Run and debug failing tests`
- **Recent sessions list**: cards of recently used historical sessions; clicking one returns directly to that session.

### Dual views of the conversation area: Chat / Trajectory

Once inside an active session, the top of the conversation area offers a view mode switch:
- **Chat (default)**: a rich-media bubble stream oriented toward human reading, containing user input, Thinking blocks, grouped tool activity, structured cards, and the TurnChanges card;
- **Trajectory**: a raw trajectory view oriented toward engineering troubleshooting, showing the underlying event timeline and call-chain details.

---

## 4.2 Streaming Rendering and Rich Media

ZhuYe's message renderer (`MessageMarkdownView`) is built on `pulldown-cmark` streaming chunking with native GPU texture caching, so an unclosed code block at the tail of streaming output never flashes syntax errors:

### 1. Code blocks and language aliases

- All fenced code blocks are syntax-highlighted by Tree-sitter, with normalization of common abbreviations (e.g., `rs`→`rust`, `ts`→`typescript`, `js`/`mjs`/`cjs`→`javascript`, `sh`/`zsh`→`bash`, `yml`→`yaml`, `py`/`pyi`→`python`, `golang`→`go`, `c++`→`cpp`, `cs`→`csharp`, `kt`/`kts`→`kotlin`, `rb`→`ruby`, `md`→`markdown`, `mmd`→`mermaid`);
- Every code block has a **copy button** in its top-right corner; clicking it copies the raw code and shows a success state on the button (auto-resetting after 1.5 seconds).

### 2. Mermaid vector diagrams (zero JS engine)

Closed ```` ```mermaid ```` / ```` ```mmd ```` code blocks are automatically rendered as SVG raster images matching the current `ZhuyeTheme` light/dark theme, with a **"Diagram / Source" toggle** in the top-right corner:
- `flowchart` / `graph` (supports `LR` / `RL` / `TD` / `TB` / `BT` directions, `[rectangle]` / `(rounded)` / `{diamond}` nodes, labeled solid/dashed arrows);
- `sequenceDiagram` (participant lanes + solid/dashed message arrows);
- `pie` (title + pie sectors + palette legend).

### 3. LaTeX math formulas

- Supports block formulas `$$ ... $$` and inline math expressions (compiled into adaptive vector SVG that matches the current theme's foreground/background colors).

### 4. Markdown images and the fullscreen Lightbox

- Renders safe inline images (`data:image/*`, `http(s):`, relative paths; unsafe protocols such as `javascript:` are blocked automatically);
- Clicking an image inside a message or the thumbnail of an attachment you uploaded opens the **fullscreen image Lightbox**: exit via `Esc`, clicking the blank area of the translucent overlay, or the close button in the top-right corner; the image resolution and caption text are displayed.

---

## 4.3 Thinking, Tool Grouping, and the TurnChanges Card

### Thinking and tool activity collapsible groups

- **Thinking blocks**: show the model's internal reasoning (preserving the raw streaming output) and can be collapsed to save viewport space;
- **Tool grouping**: consecutive same-type exploration/file-reading tool calls within one Turn are automatically folded into an expandable group showing call counts and result summaries, so dozens of `read`/`grep` calls don't flood the screen;
- **Subagent activity rows**: show the execution status, iteration count, and final report of spawned subagents;
- **Hook checks and context compaction cards**: when a Hook blocks/rewrites or the engine triggers `/compact` / auto-compaction, a structured status card (including token-savings statistics) appears in the timeline.

### The TurnChanges card

When a Turn contains file creation, editing, deletion, or Patch writes, a **TurnChanges summary card** is automatically aggregated at the end of that turn:
- Shows the list of affected files with per-file `+added / -removed` line-count statistics;
- Clicking a file name switches to an **in-place code/Diff preview** within the card;
- Supports **reverting a single Hunk in reverse** or **reverting all changes of the turn**;
- Supports one-click jumps to the right Changes Dock or the fullscreen Files workbench for fine-grained review.

---

## 4.4 Conversation Message Actions (Revert / Regenerate / Continue / Fork)

On historical conversation turns, the following high-precision control actions are available:

1. **Copy the entire turn's message**: copy the raw text of an assistant reply or user input with one click;
2. **Rewind & Edit**: modify a historical user question and resend it; the engine reverts the subsequent turn state and re-derives from the new prompt;
3. **Regenerate**: have the model regenerate a reply from the same input;
4. **Continue**: when a long reply was truncated by the output limit, trigger continuation writing;
5. **Fork the session from this node**: branch a brand-new independent session from a given turn's context, handy for trying a completely different change approach.

---

## 4.5 The Complete Composer Input Area Guide

The Composer at the bottom of the conversation area integrates input, attachments, mode switching, queue steering, and slash commands:

### Send controls, Enter lock, and drafts

- **Enter to send (enabled by default)**: press `Enter` to send a message, `Shift+Enter` for a newline;
- **Disable Enter-to-send (input lock against accidental sends)**: after turning off "Enter to send" in the input bar action menu or in settings, `Enter` only inserts a newline; submit with **`Cmd+Enter` (macOS) / `Ctrl+Enter` (Windows/Linux)** or by clicking the send button — ideal for writing long, structured prompts;
- **Automatic draft saving**: unsent text is written in real time, keyed by session ID, into `drafts` in `~/.zhuye/gpui-prefs.json`.

### Queue / Steer and the background strip

- **Input behavior while running**: while the Agent is executing the current turn, further messages submitted in the Composer enter the **Queue Strip** and wait in order;
- **Steer (immediate redirect)**: clicking "Steer" on the queue strip injects the new instruction immediately into the turn currently streaming or sitting in a gap between tool executions, letting the model correct course in real time without interrupting and restarting from scratch;
- **Background task strip (Background Strip)**: when `bash` starts a long-running background process or there are active subagents/async operations, a status strip of active background tasks appears above the Composer.

### The `+` quick menu

Click the **`+`** button to the left of the input box to trigger common input actions quickly:
- **Add file / image attachments**: opens the system file picker (single-file limit **64 MiB**);
- **Clipboard images & drag-and-drop upload**: paste a system screenshot directly (`Cmd/Ctrl+V`) or drag local images/files into the window; PNG, JPEG, WebP, GIF, BMP, and TIFF are supported (non-PNG bitmaps or clipboard images are automatically transcoded to PNG and submitted with the request, persisted in the JSONL history with the source tag `[图片 #N: ...]`).

### `@` fuzzy references (files and Git context)

Type **`@`** in the input box to bring up a fuzzy autocomplete overlay:
- **Workspace files and directories**: type file-path keywords to pick a file directly, inserting it into the message as an explicit context reference;
- **Git branches and commits**: reference recent commits (Commit) or branch names as a review baseline.

### The `!` prefix for inline local Shell

Start a message with an exclamation mark **`!`** (e.g., `!git status` or `!cargo check -p zhuye-gpui`) and submit:
- The Shell command runs directly in the local workspace, **consuming no LLM tokens**;
- Its output and exit code are displayed inline in a conversation-stream card.

### Input bar selectors (Model / Effort / Permissions / Prompts / Worktree)

The configuration strip around the input box can be adjusted for the current session in real time:
1. **Model & provider selector**: switch the active model group and the specific model;
2. **Reasoning Effort selector**: adjust the `reasoning_effort` for this turn/session (the shortcut `Cmd/Ctrl+Shift+R` also cycles through the levels);
3. **Work/permission mode selector**: switch `auto` / `prompt` / `plan` or adjust the permission policy (see [Chapter 05](05-approvals-plans-and-questions.en.md) and [Chapter 10](10-security-observability-and-config.en.md));
4. **Two-level Prompts selector**: quickly pick built-in presets or custom `.zhuye/prompts/*.md` prompts;
5. **Worktree mode toggle** (on the home page or when creating an isolated task): once enabled, submitting the first message automatically creates an independent Git worktree.

---

## 4.6 The Complete `/` Slash Command Reference

Typing `/` in the Composer opens an interactive slash command menu that consolidates **built-in client commands**, **plugin-mounted commands (`/plugin:cmd`)**, and **user-defined commands (`~/.zhuye/commands/*.md`, `<workspace>/.zhuye/commands/*.md`)**:

| Command | Alias / Arguments | Description |
|---|---|---|
| `/plan` | `/plan [task description]` | Enter Plan mode (optionally with initial requirements), letting the model do read-only research and produce an implementation plan first |
| `/exit-plan` | `/exitplan` | Exit the current Plan mode and restore normal execution permissions |
| `/goal` | `/goal [goal description]` | Enter or jump to Goal mode (the `Goals` view) |
| `/compact` | `/compact [compaction focus]` | Manually trigger context window summary compaction (e.g., `/compact keep database schema decisions`) |
| `/init` | `/init [additional instructions]` | Have the Agent scan the current workspace's tech stack and directory structure, then automatically create or incrementally update the root `AGENTS.md` |
| `/btw` | `/side [question]` | Side-channel follow-up command (forwarded to the engine and handled with lightweight side-channel context, without polluting the main plan cadence) |
| `/effort` | `/effort <low\|medium\|high\|xhigh\|max\|ultra>` | Set the current session model's reasoning depth |
| `/mode` | `/mode <auto\|prompt\|plan>` | Switch work/permission mode (`auto` auto-approves by default except restricted actions / `prompt` strict per-action prompting / `plan` read-only planning) |
| `/model` | `/provider`, `/prov` | Jump to the model and capability catalog page (view groups, quotas, capabilities, and switch groups quickly) |
| `/prompt` | — | Open the fullscreen prompt library page to preview and manage global and custom prompt templates |
| `/status` | `/usage`, `/context` | View the current session's context and token usage status (jump to the usage overview / show statistics) |
| `/rename` | `/rename <new title>` | Rename the current session to the given title and refresh the sidebar |
| `/export` | — | Export the current session as a Markdown file to `~/.zhuye/exports/` |
| `/interrupt` | `/stop` | Immediately stop the turn currently streaming or executing tools |
| `/resume` | — | Refresh/restore the session list state |
| `/clear` | — | Clear the currently selected session and return to the Hero home page to start a new conversation |
| `/help` | `/?` | Show the quick reference of available `/` commands in the conversation |
| `/<plugin>:<cmd>` | Defined per plugin | Slash commands dynamically sourced from enabled plugins' `commands/*.md` (categorized as plugin commands) |
| `/<user_cmd>` | Defined per user template | Personal/team quick prompt commands from `~/.zhuye/commands/*.md` and `<ws>/.zhuye/commands/*.md` |
