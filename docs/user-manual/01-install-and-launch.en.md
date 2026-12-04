# 01 · Installation, Build & Directory Structure

<p align="center"><a href="01-install-and-launch.md">中文</a> · <b>English</b></p>

This chapter explains how to install and run ZhuYe Desktop from build scripts or from source, how to handle platform security prompts, how to understand the command-line launch arguments, and what every file in the user-level and project-level data directories does.

---

## 1.1 System & Environment Requirements

### Running the Desktop App

| Platform | Graphics & System Backend Requirements | Notes |
|---|---|---|
| **macOS** | Apple Silicon (arm64) or Intel (x86_64) with Metal support | Recommended system: macOS 13+; the source ships with `Info.plist` and `.entitlements` |
| **Linux** | Vulkan GPU driver + an X11 / Wayland session | The system sandbox is based on Landlock (a status diagnostic is provided when the kernel does not support it); distro packaging requires `dpkg-deb` (`.deb`) or the optional `appimagetool` (`.AppImage`) |
| **Windows** | A DirectX 12 (DX12) compatible GPU driver (Windows 10/11) | The optional WiX Toolset is used to generate `.msi` installers |

### Building from Source or Running Extension Plugins

- **Rust toolchain**: Rust 1.85+ (the workspace uses `edition = "2024"`);
- **Basic tools**: `git`, a C/C++ compiler (`cc` / Xcode Command Line Tools / MSVC), plus `cmake` / `pkg-config` as required by some native dependencies;
- **Browser**: to use the built-in controlled browser panel (or the `browser` plugin), a Chrome / Chromium browser must be installed on the machine;
- **Submodule initialization**: before building, make sure the `zhuye-agent/` submodule has been initialized (if it has not been checked out yet, run `git submodule update --init --recursive`).

---

## 1.2 Running from Source & Packaged Installation

### Direct Run for Daily Development

Run the following from the repository root:

```bash
cargo run -p zhuye-gpui --bin zhuye-desktop
```

### Using the Build Script `scripts/build.sh`

`scripts/build.sh` automatically detects the current operating system, compiles `zhuye-gpui` (the executable artifact is named `zhuye-desktop`), and packages it into native distribution artifacts for each platform:

```bash
# Default packaging for the current platform (macOS: app,dmg | Linux: deb | Windows: exe)
bash scripts/build.sh

# Use the release-fast profile (LTO disabled, roughly 2x faster compilation, ideal for frequent local debugging)
bash scripts/build.sh --fast

# Offline build with locked dependencies
bash scripts/build.sh --offline --locked

# Build a macOS universal binary (arm64 + x86_64 Universal)
bash scripts/build.sh --universal

# Override the list of packaging targets
# macOS options: app,dmg | Linux options: deb,appimage | Windows options: exe,msi
bash scripts/build.sh --bundles=app,dmg

# Specify the rustc target triple
bash scripts/build.sh --target=x86_64-apple-darwin

# On macOS, quickly replace the binary inside an existing ZhuYe.app and re-sign it (speeds up dev iteration)
bash scripts/build.sh --sync-app

# Print commands only, without executing them
bash scripts/build.sh --dry-run
```

Common environment variable overrides:

- `SIGNING_IDENTITY`: the macOS code signing identity, defaults to `-` (ad-hoc local signing);
- `CARGO_BUILD_ARGS`: extra arguments appended to `cargo build` (space-separated).

> Note: the `--no-frontend` flag from older script versions is no longer needed; if passed by mistake it only prints a notice and is ignored.

### Using the Install Script `scripts/install.sh`

After packaging, you can install the binary and the macOS `.app` into user directories:

```bash
# Installs the executable to /usr/local/bin/zhuye-desktop by default,
# and on macOS copies ZhuYe.app to ~/Applications/ZhuYe.app
bash scripts/install.sh

# Custom install paths
bash scripts/install.sh --prefix=$HOME/.local/bin --app-dir=/Applications

# Dry-run mode (prints commands only)
bash scripts/install.sh --dry-run
```

`install.sh` supports specifying the source paths of cross-compiled artifacts via the `ZHUYE_INSTALL_BIN` and `ZHUYE_INSTALL_APP` environment variables; if the target binary has not been built yet, the script prompts you to run `bash scripts/build.sh --bundles=app` first.

---

## 1.3 macOS First-Launch Gatekeeper Handling

After building with the default ad-hoc signature (`SIGNING_IDENTITY=-`) or downloading an `.app` / `.dmg` that has not been notarized by Apple, the first double-click open may show a "The application is damaged" or "Cannot verify the developer" prompt. In that case, simply clear the quarantine attribute in a terminal and reopen:

```bash
xattr -cr ~/Applications/ZhuYe.app
```

(If you installed to `/Applications/ZhuYe.app`, substitute the path accordingly.)

---

## 1.4 Launch Arguments & Window Behavior

### Command-Line Arguments

The `zhuye-desktop` binary supports the following arguments:

```bash
zhuye-desktop --help      # or -h: print version and usage, then exit
zhuye-desktop --version   # or -V: print the current version number (e.g. zhuye-desktop 0.0.8), then exit
zhuye-desktop             # launch the desktop GUI window
```

### Window & Process Behavior

- The initial window defaults to a size of **1280 × 840**, positioned at screen coordinates `(120, 80)` (the title bar and window controls adapt natively per platform; on macOS the standard title bar is hidden and a custom-drawn traffic-light area is merged in).
- **On macOS, closing the window does not quit the process**: pressing `Cmd+W` or closing the main window hides the app (`cx.hide()`) and keeps it resident in the menu bar tray and the Dock, while background sessions and scheduled tasks keep running; clicking the tray icon, using the tray menu's "Open Main Window", or pressing the global hotkey `Cmd+Shift+Space` summons it back at any time. To quit completely, press `Cmd+Q` or choose quit from the tray.
- **On Linux / Windows, closing closes the window**: in the current implementation, pressing `Cmd/Ctrl+W` removes the main window.

---

## 1.5 Data Directory Structure (User-Level & Project-Level)

Every persisted file in ZhuYe takes `zhuye_config::paths` and `zhuye_rollout::path::default_base()` as its single source of path truth:

- **User-level data root**: the non-empty environment variable **`$ZHUYE_HOME`** is read first; when unset, it defaults to **`~/.zhuye/`** (the `.zhuye` folder in the user's home directory);
- **Project-level configuration directory**: **`<workspace>/.zhuye/`** under any workspace root (project-level definitions usually take precedence over user-level ones, or are merged with them).

### File Inventory of the User-Level `~/.zhuye/` Directory

| Path | Purpose | Written By |
|---|---|---|
| `~/.zhuye/config.toml` | Main configuration file (active group, model groups, routing, sandbox, Hooks, MCP, LSP, plugin enablement/parameters, etc.) | Settings UI / manual editing (supports hot reload) |
| `~/.zhuye/gpui-prefs.json` | Desktop UI preferences (theme, language, UI layout state, drafts `drafts`, per-language LSP toggles, pinned lists, workspace aliases, per-session approval policy/mode/prompt selection, sound effects, etc.) | Client automatic atomic writes |
| `~/.zhuye/desktop.json` | Desktop host-level preferences: `active_agent` (defaults to `"default"`), `agents_md_max_bytes` (per-file injection cap for `AGENTS.md`), `menu_locale` (native menu & tray language) | Client settings page / switching the active Agent |
| `~/.zhuye/workspaces.json` | The list of added workspaces and the most recent workspace record (at startup, restores the most recent non-hidden workspace whose directory still exists) | Workspace operations |
| `~/.zhuye/permissions.toml` | User-level persisted tool permission rules (`allow` / `ask` / `deny`) | Permissions page / approval "Always Allow" |
| `~/.zhuye/approval_allowlist.json` | Legacy approval allowlist records | Approval service |
| `~/.zhuye/AGENTS.md` | Global user instructions (edited in Settings → Personalization; merged and injected together with the workspace `AGENTS.md`) | Settings → Personalization / manual editing |
| `~/.zhuye/persona.toml` | User-level persona profile (`name` / `voice` / `principles` / `soul`) | Manual editing |
| `~/.zhuye/preferences.json` | User preferences automatically learned by the model and their confirmation states (`pending` / `active` / `rejected`) | The `preference` tool / CLI |
| `~/.zhuye/agents/*.md` | User-level Agent definition documents (Markdown + YAML frontmatter) | Settings → Subagents |
| `~/.zhuye/subagents/*.md` | User-level subagent spec documents | Subagents panel / manual authoring |
| `~/.zhuye/prompts/*.md` | User-level custom prompt templates | Prompts page / manual authoring |
| `~/.zhuye/commands/*.md` | User-level custom `/` slash command templates | Manual authoring |
| `~/.zhuye/skills/` | User-level skills directory (including locally installed and `skills.sh`-installed skill folders) | Extension Hub → Skills / placed in manually |
| `~/.zhuye/plugins/` | Plugins directory: `installed_plugins.json` (installation ledger), `marketplaces.json` (registered marketplaces), `cache/` (installed plugin source/binaries/WASM) | Plugin system |
| `~/.zhuye/exports/` | Session export directory (default save location for the sidebar's export as Markdown) | Session export feature |
| `~/.zhuye/notes/` | Read-only session notes storage directory | Session notes service |
| Session archive directory (the rollout archive root under `~/.zhuye/`) | Each session's complete JSONL conversation and tool/trajectory event streams | Written to disk automatically by the engine |

### File Inventory of the Project-Level `<workspace>/` Directory

| Path | Purpose |
|---|---|
| `<workspace>/AGENTS.md` | Workspace-level project description (can be auto-generated or incrementally updated by the Agent via the `/init` command) |
| `<workspace>/.zhuye/permissions.toml` | Project-level permission rules (take effect merged with the user-level rules) |
| `<workspace>/.zhuye/persona.toml` | Workspace-level Persona (takes precedence over the global `~/.zhuye/persona.toml`) |
| `<workspace>/.zhuye/agents/*.md` | Workspace-level Agent definitions |
| `<workspace>/.zhuye/subagents/*.md` | Workspace-level subagent Markdown specs |
| `<workspace>/.zhuye/prompts/*.md` | Workspace-level prompt templates |
| `<workspace>/.zhuye/commands/*.md` | Workspace-level custom `/` slash commands |
| Related files inside `<workspace>/.zhuye/` (including `.agents/skills/`) | Workspace-level common skills directory (both `.agents/skills/` and `~/.zhuye/skills/` are scanned by skill discovery) |

> 💡 **Migrating or backing up data**: all personal configuration, session records, memory, plugins, and custom rules live inside `~/.zhuye/` (or `$ZHUYE_HOME`). Backing up that directory in full preserves all your data when reinstalling or switching machines.

---

## 1.6 Automatic Update Check

The desktop app ships with a lightweight update checker (the card at the bottom of "Settings → General", plus "Check for Updates" in the native app menu):

1. The app accesses the Release API through the system `curl` (the default address is `https://api.github.com/repos/Asketisch/ZhuYe-Desktop/releases/latest`).
2. To point at a self-hosted mirror or private release manifest, set the environment variable **`ZHUYE_UPDATE_URL`** before launching.
3. The client compares the remote version number (skipping prereleases) against the current version `0.0.8`:
   - If a newer version exists, the card shows the available version number and a button that jumps to the release page (opening the Release page in the system default browser to download the new package);
   - When the current version is already the latest, or the check fails, a corresponding status message is shown.

---

## 1.7 Build Cache Cleanup & Uninstallation

- **Cleaning Rust build caches and redundant artifacts**: the repository ships a disk housekeeping script:
  ```bash
  bash scripts/gc.sh --help
  ```
- **Uninstalling the desktop app and its data completely**:
  1. Delete the application bundle or executable (e.g. `~/Applications/ZhuYe.app`, `/usr/local/bin/zhuye-desktop`);
  2. To wipe all local configuration, session history, caches, and plugins, delete `~/.zhuye/` (or the directory your custom `$ZHUYE_HOME` points to).
