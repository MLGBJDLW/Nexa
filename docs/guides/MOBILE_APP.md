# Native mobile application

[Guide index](README.md) · [Documentation home](../README.md)

Nexa Mobile is a native Android application in
[`apps/mobile`](../../apps/mobile/README.md). It has two explicit execution targets.

| Target | Runtime and credentials | Files and history |
| --- | --- | --- |
| This phone | Shared Rust agent core hosted on Android; use a saved or synchronized model connection | Android app-owned workspace and SQLite conversation/run ledger |
| My computer | The paired computer's existing agent and provider connections | Remain on that computer; the phone receives chat, approval and preview projections |

Phone execution does not require a running Nexa computer. It still needs network
access to its configured model unless the user supplies a model server on the
phone. This release does not bundle an offline model, Linux environment or shell.
Cloud provider URLs require HTTPS; loopback HTTP is permitted for a model server
on the phone itself. A pairing connection always requires trusted HTTPS.

## Setup and use

1. Install the signed ARM64 APK from the matching `nexa-mobile-v*` release.
2. Choose **This phone**, **Connect computer**, or **Set up later** on first launch.
   For **This phone**, open phone settings and add a provider/model and API key,
   or pair with Desktop 0.18 or later to synchronize saved connections. The model catalog is shared with desktop. Enable task
   notifications to keep an active run reachable when another app opens. With notifications disabled, text chat works while Nexa stays in the foreground.
3. Ask the agent to create or edit a file. Phone tasks use the existing scoped
   file tools; the folder action shares workspace outputs through Android's
   chooser with a temporary content grant.
4. For **My computer**, enable public Phone access on the computer, then scan
   its QR code with the in-app scanner or paste its complete HTTPS pairing link.
   The scanner works without Google Play Services. The link includes both a one-use code and
   the expected computer identity. Select a saved computer to reconnect.

API keys and per-host pairing tokens are encrypted with a key held by Android
Keystore. They are not stored in WebView local storage or returned by the native
state API. Changing the provider or endpoint requires the corresponding key;
a saved key is retained only for the same account endpoint. Android backup is
disabled so encrypted records cannot be restored without their keystore key.
Forgetting a computer removes this phone's saved token; revoke the device on the
computer to invalidate any other saved copy.

## Model connection synchronization

Pairing the native app with Desktop 0.18 or later grants bidirectional sharing of
portable model connections and API keys. Existing pairings need a fresh pairing
grant; browser companion tokens do not gain credential export. Sync runs after
pairing, reconnecting, foregrounding, and connection changes. **Sync now** in phone
settings retries explicitly. Both devices retain their own active/default model,
workspace, tools and approval policy. Copy a conversation, collection or file explicitly from the paired workspace.

Connections use stable shared identities and compare the last synchronized
revision. Simultaneous edits become separate named connections, preserving both
versions. OAuth sessions, external agent runtimes, device-local endpoints and
other device-specific authentication stay on their original device and remain
usable through computer mode. Portable connections require cloud HTTPS endpoints.

Keys cross only the authenticated native sync route and stay in the existing
encrypted desktop and Android stores. The renderer receives connection metadata
and sync counts, never saved keys. Removing a connection on the phone removes its
local copy and suppresses reimport. Deleting a desktop connection prevents the
phone from recreating it on that desktop; the phone keeps its independent copy.
Forgetting or revoking pairing stops future synchronization but does not erase
keys already copied to another device. Remove those copies or rotate the provider
key when needed.

## Meetings without a computer

Open [Meeting assistant](LIVE.md#standalone-android-meetings) from setup or
the **This phone** drawer. For background recording allow microphone access
and notifications, start an audio-only meeting and use the notification to
mute, stop or return. You can record offline and approve transcription later.
For live speaker labels configure **Meeting transcription and speakers** in
Speech settings and select a model for translations or meeting minutes.

## Working with documents and field notes

In **This phone**, open Files to import a document with the Android file picker. You can also share a PDF, Office document, text or image from another app and confirm the import. Shared text and links open as an editable draft. The phone indexes supported documents in its own Inbox. Tap a file to preview it, or use its share action to send a copy to another app.

Open Meeting notes from the conversation drawer or the Android Field notes tile. Dictate or type, add timestamped bookmarks, and attach photos. Drafts follow the conversation when you close and reopen the sheet. Save the note as Markdown alongside its photos in the phone Inbox, or insert the transcript into a chat for review. The 2×2 home-screen widget opens a new voice draft, field notes, QR pairing, or today’s scheduled task results.

A paired workspace can show computer projects, conversation source scope, pinned chats and collections. Choose a collection to keep a verified copy on the phone. Offline search uses the local index, and opening a citation checks the saved original. Transferring a conversation copies its transcript into the destination workspace. Continue the new conversation there when ready.

## Nexa Mode on a phone

Choose **This phone** and open **+ → Computer Use → Nexa Mode**. Selecting
the mode opens a dedicated panel. Use the composer shortcut or the drawer
to return to it. The device name at the top identifies the execution target.
The panel keeps the normal chat draft and its Stop button independent.
Use the target selector to move between this phone and paired computers.
Switching stops the current command and clears the panel's draft, reply and
approval. Wait for the previous run to stop before issuing a new request.
A computer with `fast-target-v1` reports screen, input and Live capabilities
through `chat.fastTarget`. The phone checks the paired server identity again
at launch. A failed check blocks the request. A legacy computer shows a
compatibility notice and uses its existing `chat-fast-v1` route.

**Ask mode can require a separate decision for a sensitive action.** This
decision applies to one operation. Full Access runs directly. The execution host enforces **Deny all**,
disabled tools and explicit instructions such as “just show me where to tap.”
System access must be enabled separately.
Use **Stop** to interrupt the task. Input already sent can still take effect.

* Type a request or tap the microphone to start. System dictation needs an
  installed Android recognition service. With a compatible phone connection
  you can choose OpenAI Realtime or Qwen Realtime instead. Partial speech
  can interrupt the previous request. Only a final transcript starts work.
* To talk while using another app, allow **Task notifications** and microphone
  access. In the Nexa Mode panel, enable **Hands-free dictation** and **Keep
  voice active in the background**, then tap the microphone while Nexa is
  visible. Wait for the listening notification before switching apps. Enable
  **Read replies automatically** to hear replies and continue after playback.
* Background voice is off by default. The preference belongs to the selected
  device. A new call always requires a user start. Use the notification to
  stop listening or return to the panel. Closing the panel also requests
  cancellation of its own pending command. Without an active background call,
  switching apps ends listening.
* [Android requires a microphone foreground service](https://developer.android.com/develop/background-work/services/fgs/service-types#microphone)
  for background recording. Nexa shares its recorder with meetings, so only
  one recording can own the microphone at a time. A permission change, force
  stop or device battery restrictions can end a call. Only the selected paired
  computer keeps a voice subscription. Voice never enables reverse phone control.
* Spoken and typed questions work without granting screen access. For phone
  actions, enable **Phone control access** and **Task notifications** in
  Phone settings. Keep the screen unlocked. Ask for guidance without
  tapping when you want to perform a step yourself. Nexa Mode has no separate
  read-only setting. Input and background work still depend on
  the grants described below.
* On a paired computer, enable Nexa Mode in the computer settings too.
  The peer must offer `chat-fast-v1`. The phone never falls back to an
  ordinary chat run or overrides the computer’s approval policy. Selecting
  the computer does not give it permission to operate the phone.
* **Response timing** shows per-phase sample counts, P50 and P90 from at most
  50 commands in this app session. Clearing the measurements leaves the
  conversation history unchanged.

In **This phone → Nexa Live → Observation**, choose a visual connection that
can work without audio, select **Android · Screen**, set the interval and press
Start. Choose the app or screen in Android's consent dialog. The chosen view
is sent to the model at that interval even after switching apps. Stop it from
the notification or the Live panel. This source has no microphone, chat tools
or input authority. Each session requires a new system grant. A local overlay
preview, dictation or a one-time screenshot does not enable this stream.

## Optional phone control

On **This phone**, say “Open Settings” or “打开设置”. A direct request for
one app uses the Android launcher inventory without waiting for a model to
choose a tool. To check availability without opening the app, use “Find app
Settings” or “查找应用 设置”. Android can also match a translated launcher
label if the installed app supplies the corresponding English or simplified
Chinese resource. Only an exact, unique match to a user-named entry can
return `canOpen`. The host rechecks its exported activity before `open_app`.
If the app has a single launcher and is already in front, Nexa keeps the
current page and returns a fresh observation. Otherwise it verifies the
foreground package after launch. A selection expires after one use or a new
search. To page through `list_apps`, keep the query and pass `nextOffset`
as `offset`. Paired Nexa Mode uses visible icons in Home or Recents.
See [Android package visibility](https://developer.android.com/training/package-visibility/declaring).

The accessibility service prefers the app's click, text and scroll actions.
The first local screen command waits for the foreground task's Stop action.
It can also recognize a single projected button center or scroll pane in a
fresh screenshot. A missing action can use a checked gesture. A delayed
acknowledgement never triggers a second tap. On Android 11 and
later, a screenshot tap uses the returned image's pixel grid. A node's
display bounds may be larger than the screenshot. Use its `tapPoint` or
`screenshotBounds` for a pixel gesture. Use `clickNodeId` to activate
a row whose label is a child, and `scrollNodeId` for a scrolling parent.

For several actions on **This phone**, name the visible controls in order.
For example, ask “Tap Customer, type Hangzhou, then scroll down” or
“点击客户；输入杭州；向下滚动”. A chain can also start with a named app,
as in “Open Clock, then tap Alarms”. For a missing named row immediately
after opening an app, Nexa checks the screen again. If visible rows identify
one native scrolling list, it can move down up to twice and check each
scroll receipt. It never types the label into an arbitrary search box.
Nexa resolves each control again from
the latest Android view. The phone checks the clicked receiver, editor focus,
exact text readback or the scroll event from that pane before taking the next
step. Renumbering the controls during a layout change is fine.

The local controller handles up to 24 explicit operations within the current
turn and its remaining tool budget. It fills only an empty, focused field
matching the previous click. A stale target can trigger one fresh read if
Android confirms that no input was sent. Ambiguous targets return to ordinary
planning. An uncertain delivery stops the local chain. System permissions,
submissions and destructive actions stay outside this shortcut. The Stop
notification and normal approval settings still apply. Setting
`NEXA_CONTROL_TASK_DRIVER=0` disables this controller in a test build.

For a short form on this phone, type `Fill: Title=Example; City=Hangzhou`
or `填写：标题=示例；城市=杭州` using the exact visible field labels. A
`verified_sequence` can fill two to six blank native text fields. Each
step checks the same app, window, field identity, focus and value before
continuing. Missing evidence, sensitive fields or changed labels interrupt
the sequence. Submission is a separate operation. The same tool can scroll
an identified pane in one direction and return a final screenshot.
Each step has its own receipt. Review partial results before resuming.

For full-screen games, the feedback border follows the complete display,
including the status-bar area. Only the app's visible area can receive taps.
The assistant hides its own floating controls during capture. The phone masks
keyboards, system bars and small passive system handles along an edge. If
Android displays its full-screen tutorial, review it on the phone and request
a fresh observation. A focused dialog, an unknown accessibility overlay,
a protected screen or a change of foreground can still prevent capture.

Nexa rechecks the foreground window, display orientation, keyboard masks,
editor and native controls at the actual point of contact. A clock or
animation elsewhere can change without interrupting a tap. A named button
can also change color while retaining its native click action. Coordinate
gestures compare fresh image tiles around the tap with a 12 dp margin.
Swipes check the entire path with a 44 dp margin. A replacement control
or an overlapping window requires a fresh observation. See
[Android display cutouts](https://developer.android.com/develop/ui/views/layout/display-cutout)
and [window capture](https://developer.android.com/reference/android/accessibilityservice/AccessibilityService#takeScreenshotOfWindow(int,%20java.util.concurrent.Executor,%20android.accessibilityservice.AccessibilityService.TakeScreenshotCallback)).

The v2 pairing protocol supports a two-tap gesture, Recents and scrolling
from a validated screenshot point. A legacy peer can still handle a
single tap and node scrolling. Unsupported gestures return without input.
Never emulate a double tap by replaying an uncertain single tap.

Enable Nexa's accessibility service explicitly in Android settings. The adapter
reads visible controls on demand, omits password fields, and exposes observation,
click, text, scrolling, back/home and installed-app search/launch. Android 11 and
later also support screenshots and coordinate taps using the captured image's
pixel coordinates. Captures are resized before entering the shared vision/tool
pipeline; use a model that accepts images. Targeted input and Back require
the current observation ID and check the foreground package and target again.
Home and explicit app launches remain available without an observation ID when
an app temporarily exposes no accessible UI. Read operations wait briefly for
transitions and refresh Android's accessibility cache; recovery never replays a send.
Each action returns a new observation. Text input is read back and reported as
verified only when it matches. Android 13+ also supports native editor input when
an app rejects accessibility text replacement. Coordinate taps revalidate app
pixels, target controls, rotation and foreground identity; model latency alone
does not expire an unchanged screen. Changed targets return fresh evidence
without performing the old action. Permission loss and locked/unavailable screens
stop input.

With Desktop 0.19 or later, open phone settings and explicitly enable **Allow this
computer to control this phone** beside the paired computer. The desktop agent
can then use `computer_use` with `target.kind=phone` and `action=list_devices`
to discover that device. Its actions use the same native phone adapter.
Only one computer or local phone task owns input at a time. Existing Phone access
routes, including public HTTPS, carry this traffic; no inbound phone port is
required. Stop, revocation and process restart disable control. A temporary
reconnect retains the enabled session, cancels outstanding requests and never
automatically repeats a click, text entry or send whose outcome is uncertain.

Phone settings distinguish a disabled service, an enabled service that has not
connected, notification access, battery restrictions and a locked/asleep screen.
On Android 13 and later, a sideloaded APK can be subject to **Restricted settings**.
Open Nexa's system App info, use **Allow restricted settings** in the overflow
menu when offered, then return to Accessibility and enable Nexa. Samsung and
other vendors may place this control differently. Device policy can prohibit
the change; the app cannot bypass that restriction. Settings provides the relevant
system pages and vendor-aware guidance. If a service was reclaimed, toggle it
off/on and review the app's battery restrictions. No extra permission can
guarantee survival of force-stop or vendor background restrictions.

In ordinary chat, actions use the existing approval path. Approval notifications let the user
approve once or deny without switching away from the target app. The task's
persistent notification provides Stop silently. Routine progress does not alert;
approval requests and a final reply received while Nexa is in the background use
the attention channel. A foreground service and a task-scoped
wake lock support user-started work. Phone control keeps an already-active screen
visible during its task but never unlocks or wakes a deliberately locked screen.
An optional draggable assistant bubble opens Nexa; hold it to reveal Stop.
It uses the enabled accessibility service's overlay and requires no separate
draw-over-other-apps permission. The app does not promise survival of a
force-stop, reboot, vendor power restriction or permission revocation.

The bubble's screen and translation actions open an image panel over the current
app, with a compact question field and optional continuous preview. Translate
submits a frozen screenshot and places translated text over its original regions;
tap a translated region to reveal the original briefly. Translation quality and
positioning depend on the chosen vision model. Submitting a question sends the
selected screenshot to your configured vision provider. The screenshot and
answer stay in memory until you choose **Continue in chat**, which saves both
in a conversation. Closing the panel discards the result and cancels any
pending answer. Screen assistance runs without tools.

A non-touchable animated border shows when Nexa is applying phone input. The
feedback and assistant panel are hidden during capture. Screenshots require one
unobstructed app with a complete non-sensitive accessibility tree; close split
screen, picture-in-picture and overlapping system panels when requested. Pixels
outside the observed app and keyboard pixels are masked, preserving focused text
entry. Protected content cannot be translated or shared through this panel.

Paired desktop users can open **View phone screen** in Connect after Android has
enabled that computer's phone control. The phone's screen tab can view a display
or window shared from Connect, including the desktop when the user switches
applications. Windows application windows support separately enabled input.
These views refresh roughly once per second and offer pause, zoom and Stop.
Stopping, collapsing or disconnecting a phone
viewer cancels its pending control session. Input is never replayed automatically.

The distribution target is a signed GitHub APK. This is not a claim of Google
Play acceptance for autonomous accessibility-based control. iOS and native
HarmonyOS need their own platform adapters, signing and device validation;
the Android APK does not establish support for either platform. Secure system
screens, password input and apps that prohibit capture remain protected.

## Chat and assistant capabilities

Phone tasks share desktop model discovery and searchable provider/model choices,
web search and URL fetching, image and document attachments, follow-up suggestions and saved
thinking history. Long thinking blocks load on demand. Tap **+ → Tool Approval**
to change how the agent requests permission. A shield shortcut stays on the
toolbar when you choose **Allow all** or **Deny all**. When supported by the host,
the Plan icon switches between planning and execution. Plan mode still excludes mutating tools even
when Allow all is selected. Each conversation retains its own model and reasoning
intensity while connection credentials can continue to synchronize. Supported
models reason by default; the picker offers intensity controls.

Use **+** to select photos, take a picture or attach documents. Review the
previews above the draft, swipe across them to see more, tap a photo to zoom
or use **×** to remove an item. A message can carry eight files totaling 8 MiB.
If the selection exceeds that budget, Nexa can resize and compress selected
PNG, JPEG and WebP images locally (up to 32 MiB and 48 megapixels each).
The draft marks compressed copies. The original files on the phone stay
unchanged. GIFs and documents count at their original sizes.

Interactive chart requests prefer inline `nexa-ui` components. Completed answers
have local follow-up choices when the model omits valid suggestions. These choices
are inert until the user selects them.

To dictate into a draft, tap the microphone beside the composer. Review or edit the transcript before pressing Send. A long press in the native message field opens the system text menu. Phone settings independently select the dictation and read-aloud service. System
dictation uses an installed Android recognizer or an on-device engine. Empty
recognition results and activity interruptions are explicit errors, and first-use
permission results wait until the activity resumes. A failed system service can
fall back once to an available on-device engine. System read-aloud uses Android TTS.

Alternatively configure a provider, model and endpoint for each direction. Leave the speech key blank to reuse a compatible saved phone connection, or set a separate key to override it.
Custom dictation records mono PCM16 at 16 kHz in the foreground, then calls the
same complete-file transcription adapters as desktop. Tap Stop to submit, or
Cancel while transcribing to discard the pending result. Recordings are bounded
to 60 seconds and are not saved as chat files. Supported presets include OpenAI,
Groq, Qwen file transcription, SiliconFlow, Mistral, Google, Meta and compatible
custom endpoints; desktop-only executable and realtime-only input adapters are
not offered. Custom read-aloud uses shared provider synthesis with native Android
playback, without putting audio or credentials in the WebView. Saved speech keys
use the Android-keystore-wrapped settings key and remain local to this phone.

Both modes request microphone permission only when needed. Tests and system
configuration links are available in phone settings. Language preferences survive
restart. Read-aloud speaks the answer and descriptive link labels. URLs,
citations, footnotes, tool output, thinking and follow-up suggestions stay silent.
Stop/cancel and activity teardown release speech sessions. Live voice
conversation and desktop-only terminal/browser automation are not local phone tools.
Opening another app and interacting with its visible controls is supported;
completion, such as sending a message, must be verified from a fresh observation.

The optional floating assistant snaps to either edge after dragging and restores
its position. Releasing near the center produces a quicker, larger rebound; at the edge it settles gently. Idle floating pauses while suspended and honors Android's animation setting.
Storage settings show measured database, chat, knowledge, file, model and cache
categories. The conversation manager selects across pages for batch archive or
confirmed deletion. Running tasks must be stopped first. Archiving changes
visibility; reclaiming SQLite's reusable pages is a separate compaction action.

## Runtime and recovery

The local host uses `ExecutorAgentSession`, the shared durable launch transaction,
run-event outboxes and cancellation token. Both phone and computer modes use the
same chat timeline, bounded message/run replay and approval UI. The native bridge adapts
transport; it does not implement another model/tool loop. Phone file access is
confined to its app-owned workspace. One local task runs at a time to avoid two
agents competing for the foreground app.

Renderer reload and foregrounding replay the durable ledger. Interrupted tasks
become explicit recovery checkpoints after process restart; they do not silently
repeat a possibly completed phone action. **Resume task** starts the shared
checkpoint continuation path, retaining the original run identity. An explicit
Stop remains available while the task is active.
Continuation restores the original connection, selected model and execution
policy; a renderer restart cannot change a Plan task into a write-capable task.

Choose **Retry** beside the latest reply status to start again from the
original prompt. The host keeps the complete text, attachments and original
connection. It replaces the interrupted answer and clears that run's Resume
checkpoint. Retrying does not undo file edits or actions already taken.
Use **Resume task** to continue from saved progress.

Standalone Retry, Resume and answers use the stricter of the saved and current
tool approval settings. Plan stays active if either choice requires it.
Paired hosts advertising `chat-retry-v1` use the conversation ID and displayed
run ID to recover the prompt. Approval policy stays on the computer.
A lost acknowledgement can be retried
without adding a second turn. If another device has moved the chat forward,
refresh before choosing an action. Older hosts retain text-only resend.

An unanswered question can travel with its archived conversation. Restore the
chat to answer it. If the last question expired or its continuation failed,
Nexa reconciles the old waiting state with the saved run. The error and
conversation history remain visible after restoration. Archiving never
resubmits an answer. A running task in the chat or one of its delegated chats
must finish or be stopped before the archive can proceed.

With `chat-stop-run-v1`, Stop targets the displayed task. A delayed request
cannot stop a replacement task in the same conversation. Older paired hosts
still accept the original conversation-level Stop request.

## Chat and web settings

A new phone chat stays a local draft until its first send. Repeated New taps do
not create empty database rows. The composer uses one Send/Stop control; the
conversation drawer reveals Archive progressively as you swipe left. The archived
list supports Restore and confirmed deletion across all pages. Chats restored or
already removed by another client are skipped. Running-task checks still apply. Remote desktop chat
management requires the advertised `chat-management-v1` capability; bulk archived
deletion requires `chat-delete-archived-v1`. Completed replies keep the final
answer visible. Inline HTML, Nexa UI and Mermaid previews keep their place when
later tools run. The folded activity header shows a short progress note or
reasoning excerpt and opens the underlying steps on demand.
The phone generates an initial chat title without replacing a manual rename.

Phone settings support search and collapsible sections. Web settings use a touch layout of the shared web search panel, including provider-native
search, provider ordering, DeepSeek Search & Fetch with image queries, and Alibaba Cloud
Model Studio Search. Enabling Model Studio Search can link a single compatible
pay-as-you-go connection. Expand the row to choose between several accounts.
Native requests share the
core search/fetch adapters. Saved keys are masked in the WebView and encrypted
with a random settings key wrapped by Android Keystore; existing desktop
ciphertext remains compatible. Connection sync still covers model connections
only, so web-search credentials remain local to the phone. An explicit **Use this
connection for Search & Fetch** action can reuse an official DeepSeek connection's
key and prioritize its Search/Fetch API; hosted DeepSeek models do not qualify.

Markdown tables, code and math scroll inside their own containers. Narrow-screen
charts place labels and values above the bars; tabs and table filters remain
touchable. Mermaid can switch between fit and scrollable original size. Static
HTML previews constrain fixed-width layouts to the frame's viewport while keeping
the existing script/network sandbox. Storage management uses phone bottom sheets.

## Continuous context

Mobile defaults to continuous context; desktop offers it as an experimental
context-management choice. The existing history checkpoint path archives and
verifies the complete window before replacing it, preserves current user
instructions and adds bounded excerpts of recent progress. It makes no extra
summary model request, starts at no more than 80% of the usable context budget,
and keeps the same conversation, run and device-control session. Exact older
constraints/results remain accessible through `context_history`. Mobile reloads
the durable projection rather than resurrecting the archived context.

Custom system prompts are retained in full, without the previous fixed 256 KB
ceiling or fractional policy truncation. Generated skill scaffolding still uses
remaining context capacity; a request beyond the selected model's real window
is rejected explicitly rather than silently cutting instructions.

Routine automatic checkpoints do not emit compaction UI messages. Approvals,
actions, cancellation and actionable failures remain visible. This mode uses
extractive evidence, not a background LLM summary; excerpts can omit details, so
exact evidence must be retrieved when needed. Explicit manual maintenance and
hard-overflow safety retain their existing guarded paths.

## Conversation controls and scheduled tasks

Open **Scheduled tasks** in the conversation drawer to create a five-field cron job in an IANA timezone. The phone and each paired computer keep separate schedules. Jobs deliver replies to the chat where they were created. The editor supports previewing the next five occurrences before saving, editing, pause/resume, deletion, occurrence history, and approval decisions. Android persists the next wake with JobScheduler. An eligible job can start the Nexa process, obtain the configured connection from Android Keystore and deliver its reply with the screen off. The system may defer work for network availability, battery policy or app standby. After an explicit Android **Force stop**, open Nexa to rearm background work. Missed occurrences use the saved catch-up policy. On a paired computer, the desktop scheduler continues while the phone is disconnected. Chat can also create jobs through the same automation tool. See [Scheduled tasks](SCHEDULED_TASKS.md) for occurrence, retry and overlap behavior.

Type during a running turn to steer it, or leave the composer empty to stop it. On Android the microphone expands into a live input-level meter. The pairing scanner follows the system rotation preference. Swipe an active chat left to expand its archive button. In the archive, swipe right to restore or left to confirm deletion. The archive heading also has a confirmed bulk-delete action.

## Build and release

Use the commands and prerequisites in the [application README](../../apps/mobile/README.md).
The [Mobile workflow](../../.github/workflows/mobile.yml) builds Android separately
from desktop. PRs validate the mobile frontend and version contracts without
installing an Android toolchain or packaging an APK. Content-verified Release
Please metadata updates skip the redundant mobile frontend build. Full signed
Android builds run only for a `nexa-mobile-v*` tag or an explicit release-tag
dispatch. Shared core changes retain the desktop core checks. Native Android
compilation and signing remain required before mobile release publication.

The [Mobile Release workflow](../../.github/workflows/mobile-release.yml) maintains
its own release PR, configuration and version manifest inside `apps/mobile`.
Merge that reviewed PR to create the `nexa-mobile-v<version>` draft and start
Android delivery. The release PR synchronizes the mobile npm, Tauri, Cargo and
lockfile versions and generates an English changelog. It does not change the
desktop version or start desktop packaging. For a manual release, update those
same versions and `apps/mobile/.release-please-manifest.json`, write the English
mobile changelog, run `node scripts/sync-workspace-lock-versions.mjs --write`,
then merge and tag the reviewed commit.

The workflow resolves one immutable source SHA for checks and packaging,
validates version/tag identity and ancestry on master, builds the ARM64 APK, verifies the
signature against the committed public certificate fingerprint, and publishes
the APK, SHA-256 manifest and certificate receipt. Mobile releases use
`latest=false` so desktop updater discovery keeps its existing release identity.
A failed draft can be resumed through the workflow's `release_tag` input.
Its release body contains only the exact current mobile changelog entry, including
on a draft retry. Desktop publication removes dedicated mobile sections and omits
mobile-only pull requests from its generated release notes.

Desktop release-please excludes the `apps/mobile`, `docs` and `.github`
directories, so phone changes accompanied by documentation or CI changes do
not cause a desktop version bump. Mobile workflow changes still run the mobile
checks. Shared Rust runtime and imported desktop UI changes continue to validate
their actual consumers; shared changes can require releases of both products.
When releasing a shared-only mobile fix, include a mobile changelog/source change
so the independent mobile release stream records it.

This follows release-please's [directory-based commit exclusions](https://github.com/googleapis/release-please/blob/main/src/util/commit-exclude.ts),
[per-package manifest configuration](https://github.com/googleapis/release-please/blob/main/docs/manifest-releaser.md)
and [path-prefixed release outputs](https://github.com/googleapis/release-please-action#path-outputs).
File names cannot be used as exclusion directories. CI-only and documentation-only
commits do not themselves ship desktop application changes.

Signing requires repository secrets `NEXA_MOBILE_KEYSTORE_B64`,
`NEXA_MOBILE_KEY_PASSWORD` and `NEXA_MOBILE_KEY_ALIAS`. Keep the private keystore
and its password outside the repository; retain the same signing identity for
upgrades. PR jobs never load release signing secrets.

## Acceptance boundaries

Compilation proves the dependency and packaging boundary. Browser tests prove
UI projections. Emulator runs can exercise the native bridge, keystore, task
notifications, owned-file tools and accessibility behavior. None of these proves
physical-phone battery behavior, every vendor WebView, real account entitlement
or paid model inference. Record those separately with the exact tested build.

Implementation owners: [local runtime](../../apps/mobile/src-tauri/src/local.rs),
[native remote transport](../../apps/mobile/src-tauri/src/remote.rs),
[Android device adapter](../../apps/mobile/src-tauri/gen/android/app/src/main/java/com/nexa/mobile/PhoneAccessibilityService.kt),
and [shared chat](../../apps/desktop/src/features/remote/RemoteChat.tsx).
## Offline field work orders

On the desktop, open an XLSX preview and choose **Field work orders**. Choose
the worksheet, its unique record key, and the field to collect. The first data
row supplies the column headers. Preview the empty cells, select the record
keys to share, optionally require a field photo, and send them to a paired
Android phone with workspace access.
Workbook inspection uses Nexa's Office Python runtime or an available Python
interpreter. The phone receives the selected identifiers and field names.

On Android, open **Working sets**, choose the paired computer, and expand
**Field work orders**. Check assigned orders and save the order offline before
leaving the network. Select an identifier, enter its value, attach a photo if
the order requires one, and tap **Save**. If the value cannot be identified, choose **Unable
to identify** and enter a reason. The desktop keeps this note for review and
excludes it from the values available for export. Saved orders remain available under **This phone**
through an offline restart. Use **Send saved answers to computer** once the
desktop is reachable. A retry acknowledges an identical response.

Reopen the workbook preview on the desktop and select **Review returned
answers**. Review photos where available, then select the responses to export.
Nexa reads the current worksheet again, matches records by key, and writes a
new XLSX draft. A changed value, repeated key or missing row requires review.
If the workbook changes after you select responses, Nexa clears the selections
and asks you to review the new version before exporting a draft.
Formulas and merged cells are excluded from automatic filling.
The new draft switches to automatic calculation, clears worksheet formula result
caches, and requests a full recalculation when Excel opens it. This also applies
if the source workbook uses manual calculation.
