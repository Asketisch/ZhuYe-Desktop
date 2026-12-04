# 05 · Approvals, Questions, Plan Mode & the Floating Capsule

<p align="center"><a href="05-approvals-plans-and-questions.md">中文</a> · <b>English</b></p>

When the Agent needs to perform a sensitive operation, obtain a subjective decision from you, request MCP external interaction, or enter read-only "Plan mode" to reason through an architecture proposal, ZhuYe provides controllable human-machine collaboration through unified **takeover cards (Takeovers)**, the **Plan workspace**, the **top-right floating capsule**, and the **global inbox**.

---

## 5.1 The Global Pending Inbox

When you have multiple sessions running concurrently in the background, session B or session C may be waiting in the background for your authorization or answer:
- As long as any session has an unprocessed **permission approval**, **Agent question**, **human input request**, or **plan pending decision**, the **inbox icon** at the right of the top title bar shows a badge with the total pending count;
- Click the badge to open the **Inbox Overlay**:
  - Each entry shows the pending item type, its session, and a brief description;
  - Click any entry to immediately switch to and focus that session for handling;
  - Press `Esc` or click the inbox button again to close the drawer.

---

## 5.2 Tool Approvals, Hook Interception, and MCP Elicitation

### 1. Tool and Hook approval cards

When the permission level a tool requires exceeds what the current approval policy allows, or a custom Hook (e.g., `PreToolUse`) demands human adjudication, a prominent approval takeover card pops up above the Composer (showing the tool name, a command/argument summary, and workspace info):
- **Approve Once**: allow only this specific call;
- **Approve Always / Session (write a rule)**: remember the same kind of tool or command pattern (persisted into `~/.zhuye/permissions.toml` or the current session's allowlist), so later calls of the same kind no longer interrupt repeatedly;
- **Deny**: refuse this execution (a denial explanation may be attached; the model receives the denial reason and switches to another approach rather than crashing outright).

### 2. MCP external service interaction (Elicitation)

When a connected MCP Server needs you to complete OAuth authorization in the browser or fill in a dynamic structured form, the conversation area shows an MCP Elicitation card:
- For URL/OAuth-style requests: the target link and a confirm button are shown; after you agree, the authorization flow is allowed through;
- For form-field requests: a fillable form is generated according to the schema declared by the server; submit it, or click cancel to return a `decline` status to the MCP Server.

---

## 5.3 Agent Questions and Human Input (`ask_user` / `ask_user_question` / `request_human_input`)

When the Agent encounters requirement ambiguity or needs a human to enter credentials, it calls the corresponding tool to block the current turn and wait for your reply:

### 1. Free-text / secret questions (`ask_user` & `request_human_input`)

- The takeover card shows the question text together with a single-line/multi-line input box;
- If the tool is marked `secret = true`, the input box automatically masks the characters, and the value is desensitized for protection in session history and records;
- After entering your answer, click send (or submit); the Agent immediately resumes the current turn and continues execution.

### 2. The multi-question structured questionnaire wizard (`ask_user_question`)

- When the model issues 1–4 multiple-choice questions at once (each with 2–4 recommended options plus "Other (custom input)"):
  - The UI presents each question in turn with its stem, recommended option cards, and a free-form supplement box;
  - Once all questions are answered, click submit and the structured answers are passed straight back to the model;
- **Historical Q&A review**: answered questions never disappear; they remain in the conversation timeline as concise structured "historical Q&A cards", making it easy to look up later what decision was made at the time.

---

## 5.4 The Full Plan Mode Lifecycle

For medium-to-large changes spanning multiple files, we strongly recommend going through **Plan mode** first — let the Agent survey the repository read-only and produce a complete executable plan without breaking any code, then start writing code only after you approve it.

### Step 1: Enter Plan mode

Three trigger methods are supported:
1. Type `/plan` (or `/plan <task requirement>`) in the input box and send it directly;
2. Switch the mode to `plan` in the input bar's work mode selector (equivalent to `/mode plan`);
3. When the model proactively decides planning is needed and calls the `EnterPlanMode` tool, an **"Agent requests to enter Plan mode"** banner card pops up in the conversation area — click **"Enter Plan mode"** to confirm, or click **"Not now"** to politely decline.

### Step 2: Read-only research with live draft sync

While in `plan` mode:
- The Agent may only use read-only tools (`read` / `grep` / `glob` / retrieval, etc.) plus **`PlanWrite`** to draft/update the plan;
- Every `PlanWrite` call syncs the plan body in real time to the **right Dock's "Plan" tab** and to the **plan draft** in the status capsule.

### Step 3: The decision once the plan is ready (`ExitPlanMode`)

When the Agent finishes planning and calls `ExitPlanMode`, a **"Plan is ready"** action card pops up in the conversation area; you can also expand the full Markdown text for review in the right Dock's "Plan" tab:
- **Auto Approve Execution (approve the plan)**: approve the plan, immediately exit read-only mode, and start automatic modification and verification according to the plan;
- **Manual Approve (item-by-item confirmation)**: approve the plan and switch to manual item-by-item approval; every modification tool call pops up a dialog for your confirmation before executing;
- **Send back for revision (Revise)**: type revision suggestions in the Composer and send them directly (or click to submit revision feedback in the right Plan tab); the Agent stays in planning state and keeps revising the plan until you are satisfied.

> 💡 If at any moment you want to end planning yourself and return to normal mode, type `/exit-plan` (or `/mode auto` / `/mode prompt`).

---

## 5.5 The Top-Right Floating Capsule (Todo / Goal / Plan Capsule)

At the top-right of the conversation interface, when a Todo task list exists, Goal mode (Goals) is active, or Plan mode is active, an adaptively colored **status capsule trigger** appears:

- **Todo capsule**: shows live completion progress, e.g., `Todo 3/5` (turns green when everything is complete; highlighted while items are in progress);
- **Goal capsule**: in Goal mode, shows the goal's current stage (`In progress` / `Paused` / `Blocked` / `Budget reached` / `Completed`);
- **Plan capsule**: in Plan mode, or whenever a draft/finalized plan exists, shows `Plan · Draft` or `Plan · Ready`.

### Expanding the floating work panel

Clicking any capsule or the workspace button expands a **floating status panel** at the top-right of the conversation (press `Esc` or click the capsule again to collapse it; the open/closed state is also saved in preferences):
- **Independently collapsible sections**: expand/collapse the Todo list, plan progress, goal progress, Git summary, and context usage separately, or collapse/expand everything with one click;
- **Goal quick controls**: view the goal's turns and verification status directly, or jump to the fullscreen `Goals` page with one click;
- **Git quick jump**: view the current branch's dirty-file statistics directly and open the Git view with one click;
- **Continue to the next step / one-click wrap-up**: convenient trigger actions when the queue or the Todo list has tasks waiting to advance.
