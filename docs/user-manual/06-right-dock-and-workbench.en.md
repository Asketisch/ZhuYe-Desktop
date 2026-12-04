# 06 · Right Workbench, Native Terminal, Browser & Model Leaderboards

<p align="center"><a href="06-right-dock-and-workbench.md">中文</a> · <b>English</b></p>

Beyond the central main conversation area, ZhuYe natively integrates file review, code editing, Git version control, an interactive terminal, a CDP-controlled browser, and open/closed-source model benchmark leaderboards into the **right Dock workbench**, the **bottom PTY terminal**, and **fullscreen workbench pages**, delivering an integrated engineering experience with zero external window switching.

---

## 6.1 Right Dock Workbench Basics

Click the **Dock toggle icon** at the right of the title bar (or press `Cmd/Ctrl+K` and search "Inspector / Toggle Inspector") to expand or collapse the right panel.

### Multi-tab management

The top of the right sidebar provides a complete multi-tab management strip:
- **Available panel types**:
  1. `Inspector` (Inspector / Overview)
  2. `Review` (code diff review / Changes)
  3. `Files` (quick workspace file tree and preview, **supports opening multiple independent file tabs simultaneously**)
  4. `Browser` (built-in CDP-controlled browser)
  5. `Agents` (active subagent and execution activity monitoring)
  6. `Usage` (real-time usage overview of the current session)
  7. `Plan` (read the live plan body and submit revisions)
  8. `Leaderboards` (global LLM cost and capability leaderboards)
- **Tab bar controls**:
  - **`+` new tab launcher**: pick the feature page to open in an empty panel;
  - **Reopen Closed Tab**: restore the most recently closed tab with one click after an accidental close;
  - **Quick switch buttons**: jump straight to the model leaderboard or the browser;
  - **Wide mode (Wide)**: switch between the standard width and a wider review view;
  - **Jump to fullscreen page**: open the currently associated workspace view (e.g., Files / Git) as a fullscreen page occupying the entire main window;
  - **Drag the left edge to resize**: hold and drag the left edge of the right Dock to freely adjust the width between **280 px – 960 px**; **double-click the left edge** to instantly restore the default width (440 px).

---

## 6.2 The Inspector and the 3D Silicon Core Context Visual

The default-active `Inspector` tab is the session's "health dashboard" and contains several coordinated subviews (`Overview`, `Changes`, `Diff`, `Plan`, `Browser`, `Sessions`):

### 1. The Context Window 3D Silicon Core context visual (Context Die)

At the top of the Inspector "Overview", a pure-Rust vector-drawn **2.5D Silicon Core / 400-cell Waffle Grid** visual context monitor is rendered:
- **Spatial allocation visualization**: the entire context window (e.g., `128K` / `200K` / `1M`) is divided into 400 lattice cells, proportionally and intuitively colored to show **system prompt + tool architecture**, **historical conversation text**, **live cache hits (Cached)**, and **remaining free space**;
- **History sparkline (Sparkline)**: tracks the token growth trajectory across recent turns;
- **Four-way token breakdown and per-compaction log**: shows `Input`, `Output`, `Cache hits`, `Cache writes`, and `Total`; after each context compaction (Compaction), it lists "tokens saved by compaction" and the trigger reason one entry at a time.

### 2. Pending queue, MCP/LSP, Todo, and the Git summary

Below the Inspector overview, the following are aggregated in sync:
- **Pending counts**: a quick hint of whether approvals, questions, or input requests are currently waiting;
- **MCP and LSP status at a glance**: the online status of the enabled MCP services and language servers;
- **Todo task list and execution steps**: the progress list updated by the Agent via Todo/Plan tools;
- **Git workspace overview**: the current dirty-file count and recent commits;
- **Quick changes preview**: browse the current Git Diff directly under the Inspector's "Changes / Diff" tab.

---

## 6.3 The Bottom Native Interactive Terminal (PTY Terminal)

Press **`` Cmd/Ctrl+` ``** or click the "Terminal" button in the title bar to open a high-performance GPU terminal driven by pure Rust GPUI below the main content area (based on `alacritty_terminal` + `portable-pty`, no Electron/WebView, and no Base64 JSON serialization in between):

- **Multi-tab independent Shell instances**: click `+` at the top to create multiple terminal tabs (working directory bound to the current workspace by default); click a tab's close icon to destroy the corresponding PTY process;
- **Draggable height**: drag the terminal's top border up or down to adjust the panel height between **120 px – 520 px** (default 220 px); the open/closed state and height are automatically persisted;
- **Full terminal capabilities**:
  - Supports ANSI / VT and **xterm-256 true color** (automatically matching the current light/dark theme palette);
  - Mouse wheel scrolling backed by a 5,000-line scrollback history buffer;
  - Mouse drag selection + system copy (`Cmd/Ctrl+C` to copy the selection / the `Copy` action), with bracketed paste (Bracketed Paste) support;
  - SGR mouse reporting and automatic `pty_resize` sync on window size changes.

---

## 6.4 The Fullscreen Files Workbench and Code Review

Open the fullscreen file workbench via **`Cmd/Ctrl+K` → Files**, or from the right Quick Files panel:

### 1. Directory tree and full-text search (BM25 search)

- The left sidebar renders the current workspace's file tree (automatically skipping over-limit redundant cache directories);
- The top search supports **fuzzy filename filtering** and **BM25 relevance full-text/regex search** over workspace code, jumping straight to matching code lines.

### 2. Source preview, dual Diff modes, and Hunk-level adjudication

- **Read-only source with syntax highlighting**: rendered by `CodeViewerView` (Tree-sitter based) with line numbers and syntax coloring (with automatic preview protection limits for extremely long lines and large files);
- **Unified / Split Diff toggle**: seamlessly honors the global `chat_diff_split` setting; oversized patches beyond 2,000 lines automatically skip expensive word-level inline highlighting to maintain 120Hz scroll smoothness;
- **Hunk-level precise adjudication**: when the current file has unconfirmed Agent change Hunks, an action bar pops up at the top of the file — supporting **Accept All**, **rejecting/reverting a single Hunk (Reject Hunk)**, or **reverting all modifications in this file**;
- **LSP live diagnostics panel**: if the workspace has the matching language server configured (and that language's diagnostics are enabled in the panel), an Error / Warning diagnostic list is shown live at the bottom of the file, flagging syntax and type errors.

---

## 6.5 The Fullscreen Git Workflow (`NavRoute::Git`)

Enter the fullscreen Git center via **`Cmd/Ctrl+K` → Git** or the top-right capsule / Worktree entry:

- **Branches switching**: a branch dropdown at the top for one-click branch creation or switching;
- **Changes staging and committing**:
  - The left side lists changed files as unstaged / staged; check single or multiple files and click **Stage / Unstage**;
  - The right side renders the selected file's changes live as Split / Unified Diff;
  - Type a commit message at the bottom left and execute **`git commit`** with one click;
- **Log history and the PR list**: browse recent Commit records, authors, times, and the corresponding Pull Request status;
- **Worktrees page**: centrally view all Git Worktree branches and paths of the current repository, with quick cleanup and management.

---

## 6.6 The Built-in CDP-Controlled Browser Panel

The `Browser` tab in the right Dock provides a controlled browser view that can be used embedded right at the side of the workbench (via Chromium CDP screenshot frame streaming + normalized-coordinate mouse/keyboard forwarding, driven by the local `browser_backend`):

### Core interaction controls

- **Start/stop controls and address bar**: start/stop the controlled browser instance with one click; type a URL in the address bar (e.g., `http://localhost:3000`) and press Enter to navigate;
- **Standard browsing navigation**: **Back**, **Forward**, and **Reload/Refresh** buttons;
- **Three device viewport emulation presets**: one-click switching of responsive layout debug sizes at the top:
  - `Desktop` (1280 × 800)
  - `Tablet` (768 × 1024)
  - `Phone` (390 × 844)
- **One-click local dev port scan**: scans common local Dev Server listening ports (e.g., Vite/Next/Cargo web services); click a detected port to navigate straight to its preview;
- **120Hz frame-stream canvas**: click web page elements, scroll with the wheel, and type input directly inside the Dock.

> ⚠️ **Web viewing channel vs Agent automation channel**:
> The browser viewing, address bar navigation, and manual mouse/keyboard controls above are driven directly by the host's `browser_backend` and **work without installing any external plugin**; if you want the **Agent to automatically operate web pages in the background via MCP tools such as `navigate` / `click` / `fill` / `snapshot`**, see [Chapter 08](08-extensions-and-knowledge.en.md) to compile and enable the `zhuye-agent/plugins/browser` plugin (`browser@inline`).

---

## 6.7 Model Leaderboards and the Pareto Cost Frontier (Leaderboards)

In the right Dock's **`Leaderboards`** tab (or opened via `⌘K`):
- Live-fetches and locally caches the **Top 50 mainstream LLM rankings** from public benchmark suites (e.g., Arena / coding benchmarks + a composite cost index);
- **Pareto cost-capability frontier chart**: plots the "high value-for-money Pareto-optimal frontier models" on a 2D coordinate plane with price on the horizontal axis and composite capability on the vertical axis;
- **Input Share slider**: drag the expected "share of input tokens out of total tokens" in your conversations to dynamically recompute each model's blended cost in real time, helping you pick the most cost-effective model for your actual coding/Q&A scenario.
