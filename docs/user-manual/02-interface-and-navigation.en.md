# 02 · Interface Layout, Shortcuts & Navigation System

<p align="center"><a href="02-interface-and-navigation.md">中文</a> · <b>English</b></p>

This chapter describes the spatial zones of the ZhuYe main window, the title bar and status bar indicators, the inbox mechanism, appearance and language settings, platform menus and tray hotkeys, the command palette, and every view route entry.

---

## 2.1 The Four-Zone Main Interface Layout

The main window uses a typical desktop engineering workbench four-zone layout, plus a top title bar and a bottom status bar:

```
+-----------------------------------------------------------------------------+
| [Sidebar] [Logo/Home]  Session title      [Pending badge] [Rate] [Terminal] [Dock] [Settings] |
+-----------------+---------------------------------------+-------------------+
| Left Sidebar    |           Main Content Area (Main)    | Right Dock (Dock) |
| (Sidebar)       | - Hero home / chat view               | - Inspector       |
| - New chat      |   (+ optional side-by-side Diff)      |   Overview        |
| - Session search| - Or a full-screen feature page       | - Changes / Files |
|   box           |   (one of the 18 routes)              | - Browser / Agents|
| - Workspaces &  |                                       | - Usage / Plan    |
|   sessions      |                                       | - Model           |
| - Workbench nav:|                                       |   Leaderboards    |
|   Automation /  |                                       |                   |
|   Plugins       |                                       |                   |
| - Import/Refresh|---------------------------------------|                   |
|   /Settings     |      Bottom native terminal drawer    |                   |
|                 |              (Terminal)               |                   |
+-----------------+---------------------------------------+-------------------+
| Status bar: workspace name · directory path · current model · Git branch · status hint |
+-----------------------------------------------------------------------------+
```

All shell toggles and dimensions (sidebar open/collapsed, right Dock open/collapsed, width and widescreen state, the set of open right-side tabs and the currently active tab, bottom terminal open/collapsed and height, the semantic color toggle, etc.) are automatically atomically saved to **`~/.zhuye/gpui-prefs.json`** and restored directly on the next launch.

---

## 2.2 Top Title Bar, Global Inbox & Bottom Status Bar

### Top Title Bar

- **Left area**:
  - **Collapse/expand sidebar button** (equivalent shortcuts `Cmd/Ctrl+/` or `Cmd/Ctrl+B`);
  - **Home / Logo button**: click to return to the Hero home page (`NavRoute::Home`);
  - **Current view / session title**: shows the session title on the chat page and the current page name on secondary pages.
- **Right toolbar**:
  - **Global pending inbox button** (Inbox): shows a prominent badge count when there are unhandled approvals, questions, human input requests, or plans awaiting a decision; clicking it opens the global inbox drawer (Inbox Overlay), where you can review items across sessions and click "Jump to session to handle" or close the drawer;
  - **Live rate/usage badge**: shows the current session's streaming output rate or a usage summary;
  - **Bottom terminal button**: one-click expand/collapse of the bottom PTY terminal drawer (shortcut `` Cmd/Ctrl+` ``);
  - **Right Dock button**: one-click expand/collapse of the right Workbench panel;
  - **Settings gear button**: opens or returns to the two-column system settings (shortcut `Cmd/Ctrl+,`).

### Bottom Status Bar

The bottom status bar always shows the current working context:
- The active workspace name and path (a corresponding hint is shown in unassigned mode);
- The currently selected model and provider information;
- The current workspace's Git branch name and repository status hints;
- It reflects status changes in sync when the app has important connection or runtime notifications.

---

## 2.3 Appearance Theme, Color Mode, Layout Density & Bilingual UI

In "Settings → Appearance" and "Settings → General", every UI option takes effect in real time and supports hot switching:

### Appearance Settings (`appearance`)

1. **Theme (Theme)**:
   - `Follow System` (System): switches automatically with the operating system's light/dark mode;
   - `Dark` (Dark): a low-glare dark workbench theme;
   - `Light` (Light): a bright daytime theme.
   - *Quick switch*: you can also switch quickly via the command palette `Cmd/Ctrl+K`, or use the system menu `View -> Toggle Theme`.
2. **Semantic colors / Monochrome mode (Semantic / Monochrome)**:
   - **Semantic colors (default)**: uses semantic colors such as the theme accent, success green, warning orange, and danger red to distinguish tool states, Diff added/removed lines, Mermaid diagrams, and badges;
   - **Monochrome mode**: converges the UI's primary palette to a minimal grayscale contrast to reduce visual distraction (can also be toggled with one click from the command palette).
3. **Layout density (Density)**:
   - `Comfortable` (Comfortable): roomier padding and line spacing;
   - `Compact` (Compact): compresses vertical whitespace so more messages and list items fit on the same screen.
4. **Workspace Diff and chat split view (Chat Diff Split)**:
   - `Unified` (Unified, default): diffs are viewed only in in-place cards or dedicated panels;
   - `Split` (Split): when enabled, a live workspace code-diff panel is shown side by side to the right of the chat view (inside the main content area).

### General Settings, Language & Updates (`general`)

- **UI language**: one-click switching between **Simplified Chinese (`zh-CN`)** and **English (`en`)**, covering 2,900+ UI strings;
  - When switching the UI language, not only does the GPUI interface redraw instantly, the `menu_locale` field in `~/.zhuye/desktop.json` is also written in sync, so the native menus and tray follow the same language.
- **Config health check (Config Health)**: shows the parse/validation result of the current `~/.zhuye/config.toml` and the config file path; if a hand-edited TOML contains errors, the specific cause is reported here.
- **App update check**: click manually to check for the latest Release version.

---

## 2.4 Global Shortcuts & System Menus

### Global Shortcuts (While the Window Is Focused)

| Shortcut (macOS / Windows & Linux) | Function |
|---|---|
| `Cmd+K` / `Ctrl+K` | Open / close the "command palette" |
| `Cmd+/` / `Ctrl+/` | Expand / collapse the left sidebar |
| `Cmd+B` / `Ctrl+B` | Expand / collapse the left sidebar (system menu binding) |
| `` Cmd+` `` / `` Ctrl+` `` | Expand / collapse the bottom native PTY terminal drawer |
| `Cmd+,` / `Ctrl+,` | Open "System Settings" |
| `Cmd+N` / `Ctrl+N` | New session / return to the Hero home page |
| `Cmd+Shift+I` / `Ctrl+Shift+I` | Force-interrupt (Interrupt) the currently running Agent turn |
| `Cmd+Shift+R` / `Ctrl+Shift+R` | Cycle the reasoning depth `reasoning_effort` (`low` → `medium` → `high` → `xhigh` → `max` → `ultra` → `low`) |
| `Cmd+W` / `Ctrl+W` | macOS: hide the window to the tray and keep running in the background; Linux/Windows: close the current window |
| `Cmd+M` / `Ctrl+M` | Minimize the window |
| `Cmd+Q` / `Ctrl+Q` | Quit the app completely |
| `Esc` | **Tiered exit**: 1) if the command palette is open, close the command palette; 2) if the global inbox is open, close the inbox; 3) on the chat page, if a floating capsule/Lightbox/dialog is present, close that overlay first; otherwise send an interrupt signal to stop the current streaming turn |

### macOS System Tray & Global Hotkey

When running on macOS, the app creates a **tray icon (System Tray)** in the top system status bar:
- Left-clicking the tray icon pops up the menu or activates the window;
- The tray menu supports: **show/hide the main window**, **new chat**, **open settings**, and **quit**;
- A system-level global hotkey **`Cmd+Shift+Space`** is registered: no matter which external app currently has focus (e.g. Xcode, a browser, a terminal), pressing `Cmd+Shift+Space` immediately summons or hides the ZhuYe main window.

### Native Top Menu Bar

The native app menu bar (the macOS top system bar / the equivalent menu on other platforms) contains:
- **ZhuYe / File**: About ZhuYe, Check for Updates, Settings (`Cmd/Ctrl+,`), New Chat (`Cmd/Ctrl+N`), Close Window (`Cmd/Ctrl+W`), Hide/Quit (`Cmd/Ctrl+Q`);
- **Edit**: standard system editing actions — undo, redo, cut, copy (effective in the terminal and code areas), paste (in the Composer, images and file paths are automatically intercepted and staged as attachments), select all;
- **View**: toggle sidebar (`Cmd/Ctrl+B`), toggle terminal (`` Cmd/Ctrl+` ``), toggle theme;
- **Agent**: interrupt the current turn (`Cmd/Ctrl+Shift+I`), cycle thinking effort (`Cmd/Ctrl+Shift+R`).

> 💡 Note: the native menu reserves a `Cmd/Ctrl+Shift+M` (cycle model) menu item; in the current version that shortcut only logs a debug message. To actually switch models quickly, use the model selector at the bottom of the input box or type `/model`.

---

## 2.5 Command Palette (`Cmd/Ctrl+K`)

Pressing `Cmd/Ctrl+K` summons the quick command palette at the center of the window; it supports fuzzy search over Chinese and English keywords, arrow-key selection, and Enter to execute:

| Category | Command | Action |
|---|---|---|
| **Sessions** | New session | Clears the current selection and enters the new-chat home page |
| **Sessions** | Import external Agent sessions | Opens the external JSONL session scan and import dialog |
| **Sessions** | Compact context (`/compact`) | Triggers a manual context compaction immediately for the current active session |
| **Sessions** | Stop the current task (`/interrupt`) | Interrupts the turn currently streaming |
| **Navigation** | Go home | Jumps to the Hero home page (`NavRoute::Home`) |
| **Navigation** | Settings | Opens the two-column system settings (`NavRoute::Settings`) |
| **Navigation** | Automation | Opens the multi-agent automation and orchestration hub (`NavRoute::Automation`) |
| **Navigation** | Plugins & Skills | Opens the extensions and marketplace hub (`NavRoute::Marketplace`) |
| **Navigation** | Files | Opens the full-screen Files workbench (`NavRoute::Files`) |
| **Navigation** | Git | Opens the full-screen Git workflow view (`NavRoute::Git`) |
| **Navigation** | Open Memory | Opens the Memory view (`NavRoute::Memory`) |
| **Navigation** | MCP | Opens the MCP server management view (`NavRoute::Mcp`) |
| **Navigation** | Permissions | Opens the permission policy and Prompt Guard view (`NavRoute::Permissions`) |
| **Navigation** | Usage | Opens the Token usage statistics and heatmap (`NavRoute::Usage`) |
| **Right Dock** | Inspector | Opens and focuses the right-side Inspector tab |
| **Right Dock** | Browser | Opens and focuses the right-side controlled browser tab |
| **Right Dock** | Plan | Opens and focuses the right-side Plan tab |
| **Right Dock** | Leaderboards | Opens and focuses the right-side Leaderboards model leaderboard tab |
| **Workbench controls** | Toggle sidebar | Expands/collapses the left sidebar |
| **Workbench controls** | Toggle inspector / right panel | Expands/collapses the right Dock |
| **Workbench controls** | Terminal | Expands/collapses the bottom PTY terminal drawer |
| **Appearance** | Theme: dark / light / follow system | Sets the theme directly to the specified mode |
| **Appearance** | Monochrome | Toggles between monochrome mode and semantic colors |

---

## 2.6 Overview of All 18 App View Routes and 15 Settings Sections

### All 18 Routes (`NavRoute`) and How to Enter Them

1. **Home (`Home`)**: the title bar Logo, `Cmd/Ctrl+N`, the sidebar's "New Chat", `⌘K` "Go home";
2. **Chat (`Chat`)**: click any session in the left sidebar or on the home page's "Recent sessions", or it is entered automatically upon sending the first message;
3. **Automation (`Automation`)**: "Automation" at the bottom of the left sidebar, `⌘K` "Automation", Settings → "Automation";
4. **Extensions & Marketplace (`Marketplace`)**: "Plugins" at the bottom of the left sidebar, `⌘K` "Plugins & Skills", Settings → "Plugins" / "Skills";
5. **Full-screen Files workbench (`Files`)**: `⌘K` "Files", clicking a file in the right Files Dock to open full screen, or jumping from a chat change card;
6. **Full-screen Git (`Git`)**: `⌘K` "Git", or jumping via the right-side capsule or a Worktree entry;
7. **Memory (`Memory`)**: `⌘K` "Open Memory", Settings → "Memory";
8. **Models & capability catalog (`Models`)**: the input box slash command `/model`;
9. **Prompts library (`Prompts`)**: the input box slash command `/prompt` (or jump to manage it from the top-right Prompts selector);
10. **MCP servers (`Mcp`)**: `⌘K` "MCP", Settings → "MCP Servers";
11. **Permissions & Guard (`Permissions`)**: `⌘K` "Permissions", embedded in Settings → "Behavior & Tools" or reached via a route jump;
12. **Goal mode (`Goals`)**: the input box slash command `/goal`, or the "Goal" entry in the top-right Todo/Goal capsule;
13. **Usage statistics (`Usage`)**: `⌘K` "Usage", Settings → "Usage Statistics";
14. **System settings (`Settings`)**: the title bar/sidebar gear, `Cmd/Ctrl+,`, `⌘K` "Settings", or the provider configuration jump in the `/model` details;
15. **Hooks management (`Hooks`)**: Settings → "Hooks" (also the standalone route `NavRoute::Hooks`);
16. **Trace observability (`Trace`)**: a full-screen observability page that can be opened via code/routes (containing LLM Calls / the Span tree / the Activity stream / Media);
17. **OS sandbox (`Sandbox`)**: the system sandbox diagnostics and control panel (the standalone route `NavRoute::Sandbox`; common sandbox toggles are also provided in "Settings → Behavior & Tools");
18. **Remote access (`Remote`)**: the remote device access / Tailscale / SSH remote session control view (currently present as a backend compatibility and experimental channel; `NavRoute::Remote` is archived by group in Settings).

### The 15 Settings Sections (`Settings → Left Group Navigation`)

- **Basic settings**
  - `General` (language switching, config health status, the `config.toml` path, check for updates)
  - `Appearance` (theme, semantic/monochrome colors, layout density, chat split Diff)
  - `Model Settings` (provider list management, the model capability edit dialog, the smart routing subview)
- **Agent capabilities**
  - `Personalization` (the Persona toggle + the global `~/.zhuye/AGENTS.md` editor)
  - `Behavior & Tools` (the OS sandbox toggle, the sandbox network toggle, prompt injection defense, output sanitization, built-in skill packs, runtime plugin gating toggles: `tool-defer` / `read_before_edit` / `[cache_warming]` / `[tool_results]`, plus an embedded permission policy and rules editor)
  - `Memory` (project-level & user-level `MEMORY.md` editing + refresh)
  - `Knowledge Base` (KMS multi-Wiki search, wiki creation, page editing, and `/dream` insight synthesis)
  - `Subagents` (Agent definition CRUD & active switching, `.zhuye/subagents/*.md` Specs, live swimlane monitoring)
  - `Automation` (embedded Tasks / Squad / Schedule & Autopilot / Workflows / Side-Channel)
  - `Plugins` (embedded configuration and toggles for the 9 built-in plugins + installed plugins + installing local/repo plugins)
  - `MCP Servers` (embedded configured instances / an offline curated catalog / Resources & Prompts)
  - `Skills` (embedded loaded skills + `skills.sh` online search and GitHub `owner/repo` installation)
  - `Hooks` (management of registered Hook toggles and a reference table of the 15 Hook events)
- **Data & statistics**
  - `Usage Statistics` (embedded summary metrics, the 91-day heatmap, per-model usage bar charts)
  - `Advanced` (a raw `config.toml` editor with server-side `ZhuyeConfig::load_from_str` validation, live credential pool health diagnostics, and a viewer for the effective system prompt hierarchy)
