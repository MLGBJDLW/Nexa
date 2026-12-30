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
view and checks a proposed early answer against each verified position.
If the model stops twice after a verified desktop step, the host may
refresh the view once at that position. It never replays the gesture.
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

## Screen lookups

Requests such as “open the console, check my remaining credits and box the
number” describe a result without listing every click. The local Windows
vision route tracks this [screen goal](../../crates/core/src/nexa_mode/screen_goal.rs)
within one ordinary request. It keeps the original objective through page
changes, checks for a current tool image, and withholds premature final
answers. A search or navigation receipt alone cannot satisfy a numeric
lookup. If a mark is requested, the host checks the drawing receipt and
shape before accepting a claim that it appeared. A failure to draw can
still return a reading with a warning.

For a current-page lookup, the [Windows locator](../../crates/core/src/tools/computer_use_tool/fast_live/locator.rs)
can search the approved foreground image and visible UI Automation controls
in parallel. The controls probe reserves part of its 90 ms budget for the
document beneath the browser toolbar. When OCR is enabled, an installed
Windows recognizer has up to 140 ms to locate matching labels. Normally
it receives the visible foreground crop with occluders removed. For a
verified Windows shell layer in a full desktop share, the same approved
composite also supplies coarse region matches outside the menu. Those
matches carry no names, coordinates or control handles. A disabled or
missing recognizer, a busy worker or a timeout leaves the original image
available. Targeted hints contain only a match category, role and center
on that numbered image. They expire with the view and grant no input.
One result per matching category is retained before filling the remaining
slots. A group of open browser tabs cannot crowd out a unique page match.
For a plan balance query, the locator also looks for the usage details
entry. The controller checks the projected message for this exact call and
frame before telling the model that a hint is available.

To measure the local stages on Windows with English OCR installed, run
`cargo test -p nexa-core --lib --no-default-features --features desktop-control -- --ignored fast_locator_reads_synthetic_windows_dashboard_without_desktop_capture fast_desktop_codec_benchmark --test-threads=1 --nocapture`.
The fixtures use generated images and private offscreen WPF controls.
They measure JPEG encoding, Base64 and parallel local probes on a dashboard
and a blank page. The timings exclude desktop capture, model latency,
network activity and input. The Windows JPEG path has a 110 ms wait limit
before falling back to the portable encoder. This limit does not include
the fallback's work.

To check browser coordinates, install the desktop Playwright dependencies,
Chromium and the Windows English OCR language. Run
`cargo test -p nexa-core --release --lib --features video -- --ignored fast_locator_follows_a_plan_from_a_real_browser_render_without_desktop_input --nocapture`.
An isolated Chromium instance renders this [offline dashboard](../../apps/desktop/e2e/fixtures/usage-dashboard.html)
at two widths. The [fixture runner](../../apps/desktop/scripts/capture-usage-fixture.mjs)
follows the links, while the Windows locator processes the resulting images
using only the end goal. Each label's center must land inside the element
measured by Chromium. This test checks localization. The executor test
`control_task_screen_goal_keeps_navigating_and_checks_the_box_receipt`
separately checks model requests, action ordering, early answers and drawing
receipts. Neither test uses a paid model or a personal browser profile.

The model interprets the pixels. The host checks the answer format and
the source of the observation. It does not independently verify the number
with OCR. A login, CAPTCHA, missing permission or ambiguous account can end
the run with a specific explanation. The host permits up to two corrections
without progress and eight overall, subject to the existing tool budget.
User intervention cancels the outstanding plan. The lookup itself grants
no cross-turn authority.

The [report checks](../../crates/core/src/nexa_mode/screen_goal/report.rs)
exclude interim narration and retry counts. When a user asks for Token Plan
credits, a cash balance alone cannot satisfy the lookup. The controller
can ask for the next relevant view or return an explicit blocked state.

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

### Starting from an open tab

See [screen recovery and evaluation](../development/SCREEN_AGENT_RECOVERY.zh-CN.md)
for the navigation state, evidence boundaries and offline fixtures.
The normal bar does not show workflow enrollment. Enter sends a regular
task. Explicit cross-request grants remain in the avatar or logo menu.

For an eligible local Windows vision request, the controller can ask for
the first numbered view before the first provider sample. This removes a
model round trip when the only proposal would be to observe. A current-page
search uses the local view. An explicit public search followed by a request
to paste the result into the current window keeps its original search route.

The [scope rules](../../crates/core/src/nexa_mode/screen_goal/scope.rs)
distinguish reading visible table rows, scrolling for more, locating an
entry and searching within the current page. A request to find a button
keeps the user in control. A scoped search can use the supplied query in a
verified search field. A bare Enter, unrelated text and cross-window input
are outside that scope. A correction retires the previous lookup directive
and reading. A changed image also invalidates the previous mark.

For a short follow-up such as “那你查一下”, the private bar can recover the
subject of a pending lookup from the previous completed run. The sealed
note holds only an origin turn, a digest and an outcome. The controller
checks the immediately preceding user request, provider, model, privacy
revision and control route before reading the original user message. This
lookup reference expires 30 minutes after the original run finished.
The new run starts with fresh pixels and a foreground window binding.
It cannot reuse the prior action, type text or submit. An answered query
requires an explicit recheck, and a sign-in blocker requires the user to
say they have signed in. Missing or stale context prompts for the subject.

On Windows, run the `screen_goal`, `control_task_screen_lookup` and
`control_task_ambiguous_followup` tests with the `desktop-control` feature.
The executor fixtures use synthetic frames, host receipts and scripted
model replies. They cover the sequence of actions and model requests.
They do not measure provider latency or access a live account.

### Preserving the scene through a system menu

[Shell scene tracking](../../crates/core/src/tools/computer_use_tool/fast_live/shell_scene.rs)
distinguishes Start, Search, the taskbar and the tray. A temporary detail
view anchored to one foreground owner expires across a shell transition.
Explicit display peeks remain display-scoped. The compositor uses the
latest masked pixels. No earlier screenshot fills a hidden region.

The [desktop controller](../../crates/core/src/agent/turn_loop/desktop_progress.rs)
checks the image attachment, originating tool ID and message revision after
dispatch and again before a vision sample. If projection loses a required
image, the host discards stale gestures, expires obsolete pictures and may
take one fresh observation. A second loss ends the attempt with a report.
The [projection fixture](../../crates/core/src/agent/tests/observed_control/projection.rs)
checks the actual PNG bytes in the provider request and counts gestures.

For a verified application-name entry in Windows Search, the host can
withhold a provisional negative answer and request one full-desktop read
after 450 ms. It checks the receiver, input epoch, image revision and
remaining budget again. A prior recovery for a lost image disables this
retry. Repeating Win, the application name or Enter is prohibited. The
fresh frame may support a result click in the original receiver. A
read-only taskbar label can rank visible matches on an approved system
layer and never supplies permission to switch or launch an app.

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
The tool schema follows the current step, offering observation and the
permitted single action. A progress refresh updates matched step counts
without acquiring another ticket.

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
