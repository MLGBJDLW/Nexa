# Architecture decision for verified control tasks

[Runtime and architecture](README.md) · [Documentation home](../README.md)

## Decision

The local host owns scheduling and completion of explicit multi-step control
requests. A normal request can perform several verified gestures without a
workflow grant. The task persists operation
classes, counts and uncertainty across an explicit continuation. It never
stores a replayable proposal, raw input, target locator, previous observation
or grant in the checkpoint.

For typed navigation, the host recognizes ordered clauses and numbered
lists of up to 24 steps in English and Chinese. It obtains the first fresh
view and checks a proposed early answer once per verified position.
Guidance, observation-only requests and conditions do not authorize the
task driver. The operation list supplies progress hints only. Each model
proposal still passes the native adapter and the user's approval policy.

The [turn loop](../../crates/core/src/agent/turn_loop.rs) writes a sealed
uncertainty fence before dispatch. The [task controller](../../crates/core/src/control_history/task.rs)
matches ordered steps against host receipts. A verified transition reuses
the current view when available, otherwise it schedules one fresh read within
the existing budget. A paused task accepts no late progress. Matching all
operation classes requests a final review. Only a fully verified local
batch can answer directly. A class match alone cannot prove the user's
broader objective.

An explicit “continue” can only resume the immediately preceding, finished
control request in the same conversation with the same model, provider,
privacy revision, surface and paired target. The host observes the current
state before planning input. An unknown prior effect requires the user to
clarify what remains. A correction cancels proposed gestures and the pending
automatic read. It does not reset the input ledger.

Each continuation resolves the original user message by its task owner,
checks the request digest and current route, and includes the complete
request as quoted user context alongside the next operation number.
The active request survives trimming of the five-turn panel history.
A missing or modified original requires a fresh instruction.

## Opt-in continuation in an interactive Windows session

The [native panel](../../apps/desktop/src-tauri/src/desktop_control_status/panel.rs)
binds a single user confirmation to the submitted text, owner and panel
epoch. Only the main webview can consume that confirmation. The
[workspace controller](../../apps/desktop/src/features/computerUse/useFastWorkspace.ts)
requests a one-use ticket and submits it through the normal agent launch.
The launch removes this private field before message storage or model
projection. The bar requests another ticket when the stream settles. A fallback timer handles missed notifications.
Closing the panel, losing its renderer or rotating its epoch revokes the
in-memory lease independently of delivery of the frontend cancellation.

The [control scheduler](../../crates/core/src/task_orchestrator/control.rs)
uses the shared task orchestrator transitions. A
[separate sealed row](../../crates/core/src/migrations/v199_control_workflows.sql)
binds the request digest, account configuration, privacy revision, model,
ordered operation classes, receiver identity and remaining allowance.
The host assigns a lifetime of 75 seconds per requested step, bounded
between five and thirty minutes. The continuation allowance is the step
count with a minimum of three and a maximum of 24. This accommodates a
provider that ends each run after one verified operation. Already issued
grants keep their remaining allowance and original deadline.
A fresh ticket costs one continuation even if the client disappears
before dispatch. Individual actions within a run spend no continuations.
The scheduler consumes a ticket under an immediate SQLite transaction.
Only the latest run can advance its owner. There is no cron entry point,
credential transfer, application launch or stored coordinate macro.

The runtime admits only the local `computer_use` adapter, keeps the
`DenyWrites` workspace policy and requires a successful foreground
observation in each turn. The first observation binds a non-shell window
handle, process ID and process start time. The next gesture must match
that receiver and the next operation class, using a later frame than the
previous gesture. Only one input can be in flight. The task approval
covers ordinary clicks, moves and scrolls. Drag, text input and an
explicit request to press Tab or Shift+Tab require fresh review even with
Allow All. A focus step must match the exact requested chord and produce
a verified focus change in the same foreground receiver. Recognized submission targets,
combined actions, extra tools and app switches are rejected. Deny All,
archival, attachment to a project and changes in privacy revision or account
prevent dispatch. These checks also apply when Allow All is selected.

The verification gate checks the host receipt, remaining workflow IR
obligations, cancellation and action reconciliation. Each newly matched
step releases the next step in the same run. A transient capture failure
or stale target can trigger at most two recovery reads per position if the
host confirms that no input was sent. A completed run with no progress pauses until
an explicit retry. Unverified effects block the workflow. A late receipt
cannot reopen a paused lease. An expired grant or a new owner requires
another user decision.

A network interruption parks the workflow and exposes Retry. A process
restart drops the native mount. Use **Continue previous task** to inspect
the original request and remaining step count, then **Authorize and run**
to resume a verified prefix. A history read cannot grant control.
The host checks the current owner, route, sealed task, latest run,
recipient, deadline and remaining allowance again. A fresh single-use
confirmation binds the new mount to this checkpoint. It invalidates
any lost ticket and charges one continuation. A parked run closes in
the same transaction so its old checkpoint cannot resume separately.
The next run requests a new view and may act only in the original
window. User takeover, unresolved actions or an in-flight gesture block
recovery. The panel never resends the original task as a continuation.

## Batches and task pages

The [batch parser](../../crates/core/src/tools/verified_sequence.rs) accepts
two to six explicitly named fields or Windows selection and editor actions.
Unbound navigation remains limited to three steps. The host charges each
child step and journals the verified prefix, an interrupted step and any
unstarted suffix. Revalidating identity, foreground and input ownership at
each step is essential because the first input can rearrange a window.

The [task owner migration](../../crates/core/src/migrations/v197_control_task_owner.sql)
projects the first turn's ID from the sealed checkpoint. The local Windows
panel can expose named pages on eligible multi-step tasks if agent memory
is enabled. The [page store](../../crates/core/src/agent/scratchpad/pages.rs)
validates the sealed owner on binding and checks the active run again on
every access. No path can select a different task. Recovery advertises
availability only. Page contents are untrusted context and never authorize
input. Inactive pages expire after 30 days. Cleanup retains a page while
an admitted continuation is running, even if the original turn has finished.

## Verification and rollback

Run the `control_task`, `control_workflow`, `verified_sequence`, `hybrid_task_notes` and
`scratchpad_pages` filters with `cargo test -p nexa-core --features desktop-control --lib`
on Windows. Include stale observations, cancelled or ambiguous batches, late
receipts, route changes, expiry and attempts to swap notebook owners.

Run `cargo test -p nexa-core --lib control_workflow -- --nocapture`
for permission checks and the paired dispatch fixture. Both arms use the
same scripted native receipt and intentionally end the first run after
one step. This isolates cross-request handoff. Separate tests cover six
steps in one authorized run, a database reopen with a real durable pause
and a normal ungranted request with a scripted
early answer (`control_task_default`). They measure dispatch behavior only.
In `apps/desktop`, run
`npx playwright test e2e/chat-steering.spec.ts -g "Fast interactive workflow"`
to exercise the panel and workspace against a simulated native channel.

Set `NEXA_CONTROL_WORKFLOWS=0` before starting Nexa to disable task grants
and return to explicit continuation. No schema rollback is required.

Set `NEXA_CONTROL_TASK_DRIVER=0` before launching Nexa to disable automatic
observation scheduling, the terminal task gate and literal Android scroll
batches. Existing per-request checks, explicit continuation and sealed
storage remain active. The switch never converts protected pages to the
ordinary chat scratchpad.
