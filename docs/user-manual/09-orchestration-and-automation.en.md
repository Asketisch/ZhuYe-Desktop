# 09 · Multi-Agent Orchestration, Automation & Goals

<p align="center"><a href="09-orchestration-and-automation.md">中文</a> · <b>English</b></p>

When a single conversation is not enough for a large-scale refactor, scheduled inspections, multi-perspective reviews, or a loop that keeps fixing bugs automatically, you can use ZhuYe's multi-agent (Multi-Agent) and automation orchestration capabilities, including **Agent/Subagent definition management**, the **Tasks and Teams task boards**, **Squad delegation**, **Cron and Autopilot autopilot cruising**, **Discussion multi-party discussion and DAG Pipeline**, **Side-Channel side-channel concurrent queries**, and the **Goals self-verifying goal loop**.

---

## 9.1 Agent Definitions and Subagents (`Settings → Subagents`)

Open **Settings → Subagents (`agents`)**, which contains three sub-tabs: `Defs` (agent definitions), `Subagents` (subagent specs), and `Lanes` (real-time swimlane monitoring):

### 1. Agent Definition CRUD and Active Agent Switching (`Defs`)

- **Active agent switching**: The top shows the **active agent** bound to the current session (defaults to `"default"`, persisted in the `active_agent` field of `~/.zhuye/desktop.json`, ensuring the same agent definition and its private `.zhuye/agent-memory/<name>/MEMORY.md` memory path stay fully aligned with the CLI `--agent` flag); click the **"Set Active"** button on a list card to switch the active agent and immediately rebind the current session;
- **Creating and editing definitions**: Click the create button to fill in the following fields and save them as `.zhuye/agents/*.md`:
  - **Name (`name`)** & **Description (`description`)**;
  - **Dedicated model (`model`, optional)**: Pin a specific model group or model to this role (leave empty to inherit the global active model);
  - **Spawnable (`spawnable`)**: Whether the main coordinator is allowed to spawn it as a subagent;
  - **Read-only (`readonly`)**: When set to read-only, the agent can only explore code and report back, with no permission to modify files (suited for code review / architecture probe roles);
  - **System prompt (`system_prompt`)**: The agent's role persona and instruction body.

### 2. Subagent Markdown Specs and Async Execution (`Subagents` & `Lanes`)

- In the `Subagents` tab you can manage user-level (`~/.zhuye/subagents/*.md`) and project-level (`<workspace>/.zhuye/subagents/*.md`) subagent spec files;
- Clicking **"New"** presets a YAML frontmatter + body template (with fields such as `name`, `role`, and `mode`); once saved, it becomes available for the main conversation to spawn, or for editing/deleting project-level specs;
- **Async subagents (`mode = async`) and dynamic tools (`call_<role>`)**: After the model dispatches subagents asynchronously on demand during a conversation, you can track each subagent's running status and iteration rounds in real time — or stop it manually — in the right Dock's **`Agents` tab** and the settings **`Lanes` sub-tab**, and click a subagent row in the sidebar to read its full reasoning history in read-only mode.

---

## 9.2 Tasks Kanban, Teams and Squad (`Automation → Tasks / Squad`)

Click **Automation (`NavRoute::Automation`)** at the bottom of the left sidebar, or open **Settings → Automation**; the first two tabs focus on team-level task breakdown and division-of-labor execution:

### 1. Tasks Board (List / Three-Column Kanban)

- **Isolation by task list ID (List ID)**: The input box at the top is bound to the current active session ID by default, and you can switch it to view any specified list;
- **Dual view switching**: Switch between the **three-column Kanban board** (Pending / In Progress / Completed) and the **checklist list**;
- **Full task card controls**:
  - Click the create button to create a task (title `subject`, description `description`, assignee `owner`);
  - For each task card, perform actions according to its status: **Claim**, status transitions (`Pending` ↔ `In Progress` ↔ `Completed`), **Stop (force stop)**, **Release (release a claim)**, **Output (preview the results produced by the task)**, and **Delete**.
- **Quick team creation (Team)**: On the same page as the task board, enter a team name to generate a `TeamFile` in one click (auto-configuring `team-lead@<name>`), making team collaboration context tracking easy.

### 2. Squad and Automatic Leader Delegation (`Squad`)

When you want to organize a persistent coding squad with a leader and several dedicated members:
1. Enter a squad name in the **Squad** tab to create a Squad (a squad spec with `leader_actor` is generated automatically), or click to select one from the existing squad list;
2. The panel shows the squad's members and structure, and you can click **Delegate Next (one-click delegation)** — the system automatically picks an unclaimed task with a matching priority from the pending queue and assigns it to the squad's `team-lead` for execution;
3. Squads that are no longer needed can be removed by deleting their Squad spec.

---

## 9.3 Cron Scheduled Tasks and Autopilot Cruising (`Automation → Schedule`)

In the third tab of the automation center, **Schedule (scheduled tasks and autopilot cruising)**:

### 1. Cron Scheduled Tasks (Schedule)

- **Standard 5-field cron expressions**: e.g. `0 * * * *` (every hour), `*/15 * * * *` (every 15 minutes), etc.;
- **Task form**: Fill in the task name (optional), the cron expression, and the prompt that will be automatically delivered to the agent for execution when the schedule fires;
- **Status and actions**:
  - The badge at the top summarizes `enabled / total · scheduler status`;
  - Each task supports one-click **enable / pause**, **Run Now (trigger once immediately)**, and **Delete**.

### 2. Autopilot Cruising

- **Cruising configuration**: Set a dedicated cron expression (e.g. `0 */2 * * *`) and a cruising prompt template (Prompt Template, e.g. periodically checking unhandled repository issues or running test sweeps automatically), then click save;
- **Run history**: The list below shows in real time the time, status, and summary results of every past Autopilot run that was automatically kicked off.

---

## 9.4 Multi-Agent Discussion and DAG Pipeline (`Automation → Workflows`)

The fourth tab, **Workflows (discussion and pipelines)**, provides two structured multi-agent collaboration flows:

### 1. Multi-Agent Discussion (Discussion)

- Click to select a local discussion configuration file (TOML/JSON defining the parties' roles, positions, and turn rules);
- After clicking run, multiple agents take turns speaking around the topic, cross-questioning each other and converging; when the run finishes, the page directly presents the full **Markdown discussion transcript report** and archives it into the history list.

### 2. DAG Pipeline (Directed Acyclic Graph Pipeline)

- **TOML orchestration and saving**: In the built-in pipeline form, fill in the pipeline name and the dependency-topology TOML definition (declaring the upstream/downstream dependencies of the multi-step nodes and the agent roles), then click save;
- **One-click execution with a topic**: Enter the current input topic `topic` and click run; the system advances each stage's tasks concurrently or sequentially according to the DAG dependencies and shows the per-stage output after the run.

---

## 9.5 Side-Channel Engine Concurrent Bypass Queries (`Automation → SideChannel`)

The fifth tab, **SideChannel**, lets you launch **independent side-channel queries** to the kernel while the main session is busy — and without interrupting the main context history:

- **Starting a side-channel task**: Specify the target agent name (e.g. `explorer`), enter a read-only analysis task prompt, and click start;
- **Real-time queries and cancellation**: The panel lists all current side channels with their `running` / completed status and IDs; you can click **Cancel** on a running side channel (`Op::CancelSideChannel`);
- **Strict design constraint**: Side channels **do not write to the main session's rollout conversation log**; therefore, if `[tool_journal].strict = true` is enabled in `config.toml`, any attempt to run a non-read-only tool inside a side channel will be strictly rejected by the kernel — use side channels for read-only exploration, code searches, or auxiliary analysis.

---

## 9.6 Goals Mode (`/goal` and `NavRoute::Goals`)

When facing closed-loop engineering tasks that require "write the code → run the tests → fix failures yourself → until everything is green", ordinary single-turn Q&A tends to stop early midway; enabling **Goals Mode** hands continuous loop advancement and self-verification over to the kernel:

### 1. Entering Goals Mode

- **Method A**: Type `/goal <your goal description>` in the composer, or type just `/goal` to jump to the full-screen goal control page;
- **Method B**: Click the **Goal capsule** shown at the top-right of the conversation while a goal is active to enter the goal monitoring view.

### 2. Parameter Configuration and Console

In the **Goals full-screen page (`NavRoute::Goals`)**:
- **Goal description (required)**: Clearly define the completion criteria (e.g. "fix all clippy warnings in `zhuye-gpui` and pass the tests");
- **Auto verification command (`verify_cmd`, optional)**: e.g. `cargo test -p zhuye-gpui --features test-support` — before each round wraps up, the agent automatically runs this command to verify whether the result truly meets the bar;
- **Max rounds / budget cap (`budget`, optional)**: Limits how many rounds can be advanced automatically, preventing endless idle spinning.

### 3. Runtime Controls and Verification Log

After entering Goal mode:
- A floating **Goal capsule** appears at the top right, showing the status in real time: `advancing`, `paused`, `blocked`, `budget reached`, `completed`;
- The page supports **Pause**, **Resume**, and **Exit Goal Mode**;
- The bottom records, round by round, each **verification verdict (`GoalVerdict`)** along with failure logs, making it easy to trace which issues the agent fixed in which round and which test it got stuck on.
