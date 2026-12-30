# Computer Use and local visual evidence

[Documentation](../README.md) / [Category overview](README.md) / [Computer Use capability review](COMPUTER_USE_PARITY.md) / [Nexa Mode 中文说明](NEXA_MODE.zh-CN.md)

## Choose how to work

Open **Settings → Computer Use** on the device running the task.

| Desktop entry | Standard (default) | Nexa Mode |
| --- | --- | --- |
| Ordinary chat | Use the chat model, selected tools and conversation context. | The same ordinary chat workflow remains available. |
| Bottom-left control bar | Hidden | Type, dictate or select an independent realtime voice model on Windows. |
| Screen and voice | Available separately from chat. | Remains separate from the control bar. |

On Android, [Nexa Mode on a phone](MOBILE_APP.md#nexa-mode-on-a-phone) can
target the phone itself or a compatible paired computer. Check the device
name on the panel before speaking.

On desktop the shortcut, tray, pet, sidebar and
settings button all open the same controller over the current page. Opening
it never navigates to Chat. A command sent from the normal Chat composer
still belongs to that chat, with its original project, approvals and Stop.

Typed and dictated Nexa Mode commands use the default model connection until you
select a **Nexa Mode control model**.
Choose a saved API connection and model in the Nexa Mode settings. This preference
is local to the device. A command uses a run-only model choice and leaves
the conversation model unchanged. If its saved connection disappears or
changes provider, select it again. Image processing and disclosure policies
still apply. Pick **Use the chat model** to remove the override.

For a built-in model connection the bar
offers visual desktop control through `computer_use`. It skips
connector startup, automatic skill selection, unrelated chat history and
personal memory. The same bar can carry up to five recent exchanges across
typed requests and microphone restarts. Previous dialogue can clarify an
edit. It never authorizes a new action or brings along images, tool payloads
or approvals.
**Minimize thinking** requests reasoning off or the lowest available effort.
Switch it off to use the configured reasoning policy. External agents control
their own inference. Image requests can use tokens and plan quota quickly.

## Use the floating bar

Enable **Nexa Mode** to open the bar from the lower left, tray or desktop pet.
The bar defaults to the selected pet even when the standalone pet window is
off. Drag the character to reposition the bar. Click to expand or focus the
editor. Right-click the character or press Shift+F10 while it has focus to
pet it, change the selected pack or open the standalone companion.
You can assign a system shortcut under **Computer Use**. Drag the Nexa mark
or the selected pet to move the bar. Opening it starts no capture or microphone.
Enter sends a command and Shift+Enter adds a line. The bar preserves the
composer draft and attachments. It shows action state and returns to the
editor when finished. The first request allocates a separate durable owner
for the action log and its cancellation token. It does not
append to the current chat or appear in ordinary chat history and search.

**Nexa Mode runs device actions without per-step confirmation.** This includes
typing, opening links, sending messages and submitting forms, even when chat
uses **Ask**. Stop interrupts the current request. It cannot undo delivered
input. **Deny all**, disabled tools, read-only restrictions, system permissions
and session sharing controls still apply. Ordinary chat retains its own policy.

### Desktop and phone actions

Windows first tries a verified UI Automation action for a plain click on a
supported control in the numbered image. This can operate a visible button in
another window without moving the mouse. A control can itself take focus or
open a dialog. If no usable pattern exists, Nexa checks the same target again
before using the pointer. A missing acknowledgment after invocation never
causes a second click. Dragging, modified clicks, hovering and clicks needed
to focus an editor keep their pointer behavior.

On Android the local service can open a uniquely named app from the current
launcher inventory. It prefers accessible controls and uses screen gestures
when no suitable action is available. See [phone permissions and verification](MOBILE_APP.md#nexa-mode-on-a-phone).

For a previous window, press Alt+Tab once and inspect the new view. Use
Ctrl+Tab for browser tabs. For an explicitly named running application, use
the verified window switch when offered. If multiple windows match, inspect
the desktop or taskbar previews. To open a new application, show Start and
choose its visible icon or a verified app result in Windows Search.
The [interaction review](NEXA_MODE_VERIFICATION.zh-CN.md) explains focus and
post-switch checks for both typed and spoken requests.
Web addresses use the visible browser address bar. The text bar and realtime session share desktop camera and same-window input checks.
An explicit single-display inspection can include read-only hints from up to 28 visible
control candidates. Names and centers refer to the current numbered image.
The host skips protected or cropped images and falls back to pixels when the
90 ms probe budget expires. Full and active views can be requested without a
frame number. A detail view needs the original frame and center point.
After six seconds, a text request must pass a new pixel, window and
input check. Its frame expires at 24 seconds. A realtime frame expires
after six seconds without a matching sample on Windows. A tab binding
expires after five seconds. A fresh capture cannot extend an old input binding.

On Windows, the local bar follows the entire visible desktop during a visual task
after the first authorized observation. The host keeps one unpublished
candidate, including changes in unfocused windows, menus and other displays.
It checks the candidate again against the current window stack, privacy masks and
physical input, and gives a changed view its own frame number. A late page
load can trigger one extra model assessment before a final answer. Ordinary
chat, remote phone requests and direct video sessions do not start this loop.
Stop and turn completion discard the candidate.

Desktop captures bind each monitor to its physical rectangle. Changing the
display layout invalidates old points even if the outer bounds stay the same.
Windows checks the input queue, mouse capture, menu owner and process
integrity before input. For a layered tool window, its rectangle can include
transparent pixels. The exact [Windows hit test](https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features#layered-windows)
must agree with the receiver in the captured stack. A protected or elevated
target requires a handoff. Reopen an elevated app with ordinary permissions
if appropriate. A small hand movement during a hover withholds the
click. A key, button or larger movement interrupts the gesture. The model
can request `wait_for: "change"` on a pointer gesture to wait up to
`wait_ms` (1,200 ms by default) for new pixels without repeating the action.

Use `highlight` with a ring, box or arrow to point without taking focus.
For tiny controls, `look` with view `aim` adds a blue marker to the
candidate in a 2× crop. A `pointer` view enlarges the area around the
actual mouse. Both observations leave the cursor in place.
The guide uses an already shared frame. Ctrl, Shift and Alt can be held
for one click or drag. Draft line breaks use Shift+Enter, so check that
the current editor treats that chord as a line break. For a protected draft,
a possible send needs a fresh decision even if ordinary clicks are allowed.
A model may choose Ctrl+T, Ctrl+W
or Ctrl+Shift+T to open, close or recover a tab. Playback can be controlled
with the media play/pause key or a visible button. Keyboard focus is returned
to the previous external window only while Nexa's own bar still has focus.

The cursor reply follows the compositor, avoids nearby floating windows and
types text progressively unless reduced motion is enabled. A red cross marks
the last pointer destination on the provider image only.

### Draw on the Windows desktop

In the Windows Nexa Mode text bar, try “Draw a box around the search field,
label it Search, and draw an arrow to the filters.” For a temporary pointer,
ask for a highlight. For a diagram, ask to move, copy or erase an item by
name, or use the drawing controls to undo, redo, clear a display or dismiss
all drawings. Clearing a display can be undone. Dismissing the drawings
also discards their local history.

The local `computer_use` tool offers `annotate` alongside `highlight` when
desktop observation and control are both available. Use the latest published
full frame, with `display_index` on a multi-monitor desktop. Alternatively,
first request `look` with `view=display` and the desired monitor index. The
following example uses normalized 0–1000 coordinates in the resulting frame.

```json
{
  "action": "annotate",
  "frame": 412,
  "edits": [
    {"op":"put","id":"search","kind":"rect","points":[[180,300],[480,390]],"fill":true},
    {"op":"put","id":"note","kind":"label","points":[[740,210]],"text":"Search","font_size":18},
    {"op":"put","id":"link","kind":"polyline","source":{"id":"note","port":"bottom"},"points":[[740,345]],"target":{"id":"search","port":"right"},"arrow":true}
  ]
}
```

Each batch contains up to 16 edits. Each display holds up to 64 shapes
and 32 changes. Use `put` with the same ID to replace a shape, `move` with
an absolute `to` point, or `copy` with a `new_id` and `to`. A connected
line follows its anchors. Erasing an anchor removes its connectors.
Use `undo` or `redo` alone. Keep captions public and short, up to 40
characters. The Ask setting requests approval for new captions.

The click-through layer leaves the pointer and keyboard focus alone.
Drawing operations never create an input grant. Nexa checks the entire
stroke and caption against the frame's masks and excludes the overlay
from capture. Drawings live in memory for up to ten minutes after the
last edit. Changing the monitor layout invalidates them. To disable the
layer and keep temporary highlights, set `NEXA_DESKTOP_ANNOTATIONS=0`
before starting Nexa.

### Reading a control receipt

The bar and direct voice routes enforce a per-request sequence of up to
96 steps. A new user request starts a new sequence. A tab accepts only its
advertised pointer actions. Desktop-only commands stay unavailable in the tab.
An unstable tab gets two short observation retries under its original lease.
Taking control or switching tabs stops the old request.

Direct voice receipts identify the source and next frame, input delivery,
remaining steps, and separate execution and readback times. A changed image
can be a clock, animation or an unrelated update. Verify the requested result
in the new image. The tab also reports counts of added and removed controls
and changes to enabled or checked state, without sending control labels or
values in this summary. The host only marks verified effects it can establish
independently. If delivery is uncertain, inspect before doing anything else.

Tab sharing stops when Nexa detects a visible password field or a marked
payment or one-time-code field. The checks include open shadow roots and
accessible subframes. The model image masks inaccessible embedded frames.
Custom widgets and unmarked fields may be impossible to classify. Hide sensitive information before
sharing any application or tab.

### Realtime control

Select **Nexa Mode realtime voice** in **Settings → Computer Use**. Its choices
come from saved connections that accept images and support function calls.
By default it follows the compatible saved duplex selection or a compatible
model on the same connection. No Live meeting or separate voice chat is
needed. You can pin a different realtime model for Nexa Mode or choose
**Dictation only**. When no compatible route is available, the bar uses
dictation. Its automatic send and hands-free options can be changed separately.

1. On Windows, open Nexa Mode from any app, including Nexa. Ordinary
   microphone input on compatible OpenAI and Qwen connections sends the
   final transcript to the control agent. Choose **Live screen + voice**
   or press **Ctrl+Shift+D** for the direct visual route. Check the model
   and desktop scope in the sharing dialog. Compatible realtime models
   receive both audio and frames from all visible Windows displays.
   Hide sensitive content before starting. On macOS and Linux, open the
   visible Nexa Browser Workspace, select a tab and release manual control.
   Those platforms share the selected tab only.
2. Press the mic button or Ctrl+D. Approve sharing if prompted. Wait for
   the live waveform. Hover to reveal the controls. Check the selected
   model under **Settings → Computer Use**. Click the field to type. A
   connection can consume quota even while you are waiting.
3. Describe the task. For example, say “Open Chrome and click the address bar.”
   The [control agent](LIVE.md#nexa-mode-voice-control) uses the same screen
   observation and model settings for typed turns and compatible voice turns.
   It waits for the final transcript before acting on speech.
   There is no guaranteed deadline or click before the end of every sentence.
4. Speak again to interrupt a pending action. An input already delivered
   can take effect. To end the session use Stop, the mic button or Escape
   with the bar focused. On Windows, pressing and releasing Escape twice
   within 550 ms also stops an active local bar task or voice session
   while another application is focused. Holding one key does not count
   as two presses. You can type in the same session when its protocol
   supports text. Other voice models stop on typing. Collapsing the bar
   ends capture. Switching Windows apps leaves the session running.

On Windows the model can point to a visible control in another app.
Typing and key presses target the focused app. A drag must stay in one
window. Nexa Mode checks each action against its numbered image, the current
window and physical input state. An outdated action can be refused while
the microphone stays connected. Nexa and protected system windows cannot
receive input. Nexa Mode excludes ordinary Chat history. The host keeps the normal
tool action record, including the caller's request, for review.
The session does not create an additional Live meeting or chat follow-up.
Disabled computer tools prevent control. A failed connection
never switches to dictation or a different model by itself.

Once you start the mic, speak naturally. No wake word or extra setting is
needed, even if an older version required one. Nexa Mode uses the conversation
and the screen to judge whether a request is directed to it. For example,
“你帮我打开日历” is a request, while “小王，你帮我打开日历” addresses
someone else. If Nexa Mode asks which item you meant, you can answer “第二个”.
It can misinterpret nearby voices and cannot verify a speaker's identity.

The bars show input volume. The status line distinguishes a missing
transcript, an unmatched command, a stale view and a failed launch.
A short clarifying question may
appear beside the pointer. The [optional local Mandarin recognizer](../../apps/desktop/scripts/fast-voice/README.md)
can detect a stop request without selecting or clicking a control. The host checks the target before sending input.

Realtime microphone input stays available during playback. WebView microphone
echo cancellation and noise suppression depend on device support. They
cannot verify a speaker or exclude all background audio.

The Windows bar can keep listening while the model works. An acoustic
onset alone is a candidate for transcription. A confirmed stop still
interrupts the task. A recognized correction can supersede a pending
proposal. While the host resolves an interruption, it can hold one
uncommitted provider event and release it only after revalidation.
Do not rely on speaker identification or on a voice command being heard.
The Stop control and double Esc remain available.

### Dictation

Use the microphone button or Ctrl+D (Command+D on Mac) to dictate. The bars
show measured input level. The final words are available for review unless
you enabled automatic sending after a pause. **Hands-free dictation** starts
a new recording after acceptance. Type, minimize or stop to end listening.
Saying “Nexa, stop” on its own can cancel a running command. Partial speech
never starts an action. Speech recognition can use quota during listening.

The recorder requests echo cancellation and noise suppression. During
automatic submission on Windows, the host also checks the active output
devices' peak levels while speech is detected. Overlap leaves a manually
started utterance for review and suppresses a hands-free continuation.
The meter reads levels only. It cannot identify speakers or prevent a
separate nearby device from being picked up. The playback guard applies to automatic dictation only on Windows. Browser microphone echo cancellation is requested on all systems.

Ordinary questions do not capture the screen. For an explicit desktop
task, the Windows bar can take the first authorized view without a
separate request for a screenshot. The bar can
remember which app had focus so the keyboard can return to it. That focus
hint grants no permission to capture or interact with the window.

When available and allowed, a title-free list of visible windows can identify
a target for observation. Input still needs an approved current view and a
fresh target check. The host returns a readback after an action. On moving
surfaces the image may arrive before motion stops.

During a browser action the Nexa pointer can take the place of the page
cursor. Taking over, losing visibility, cancellation and a timeout release
that override. On Windows the expanded bar and active native control temporarily
replace standard arrow, link, text and busy cursors. A helper restores the
saved system cursors when control ends or the host exits. Custom cursors in
some applications, precision and resize cursors can still look different.

## Complete several steps

You can describe the result from an open page or app. For example, ask
“Switch to the project history tab.” Nexa checks the visible controls and
the effect of a selection. If it asks about two matching tabs, you can
reply “the right one.” It locates both again on the current screen.

Give actions in order, for example “Open Calendar then click Week then scroll
down.” For ordinary tasks, press **Send**. Nexa can work through several
steps in that request without a separate workflow approval. It uses confirmed
results to track the remaining work. If an action
is uncertain, check the screen and specify the next unfinished step. To resume
a paused task, use “continue” in the same control conversation with the same
model and device. Changing targets or starting another request ends that
continuation path.

For a form with two to six visible blank fields, use
`Fill: Title=April; City=Venice; Country=Italy; Year=2027`. On Windows,
`click "Drafts"; click "Search"; type "April"` can also use a single verified
batch when the named controls have unambiguous native bindings. On the local
Android device, “scroll down twice” or “scroll up three times” can run in a
single visible scroll pane. Nexa checks each effect before moving on. These
batches cannot submit the form or switch apps.

See the [control task decision](../runtime/CONTROL_TASKS.md) for the
verification boundary, protected pages and recovery behavior.

### Let the Windows bar continue across requests

In the native Windows bar, use **Auto** without a project. Describe 2–24
actions in one foreground window. You can use a numbered list or type
“click History, then scroll down and select May”. To let Nexa continue if
the current run ends early, right-click the bar's avatar and open
**Task and drawing controls**. With the pet off, right-click the Nexa logo.
Keyboard users can focus the same control and press Shift+F10.
Read the scope and choose **Authorize and run**.
To review the text before authorizing, open **Task and drawing controls**,
check **Continue this task automatically** and send the draft for review.
Editing the draft invalidates that confirmation. Approval applies to this
task only.

Nexa checks each step and obtains a fresh view before the next one. It can
perform several steps in a single run. The allowance scales with task length
from 3 continuations in 5 minutes up to 12 in 30 minutes, including retries.
Ordinary clicks, moves and scrolling are covered by your approval. Dragging
or typing requires another review. A key shortcut, app switch, form submission or direct file
operation needs a separate request. Use the normal bar for those tasks.

- **Pause** stops scheduling. **Resume** requests a fresh view when the
  previous step has settled safely.
- **Retry** is for a stopped turn with no confirmed progress. If input
  may have been sent, inspect the current state before giving another
  instruction. Nexa withholds automatic retries for uncertain effects.
- **Stop** revokes the current task. Closing the native panel or changing
  the model or surface also retires the active permission. Automatic
  continuation needs the original panel and the same direct model
  connection with screen input. A saved task cannot run unattended after
  restarting Nexa.

## Choose a model and source

| Available input | What you can do |
| --- | --- |
| Text with tools | Type, dictate through a separate speech service, and select observed browser, Windows or Android controls by reference. An auxiliary visual interpreter can describe screenshots. |
| Text without tools | Ask questions about supplied text or an explicitly processed image. A response in plain text cannot issue computer actions. |
| Image input with tools | Combine current screen pixels with the control list. Prefer an exact control for a form and image coordinates for a canvas. |
| Compatible live audio or video | Talk while the provider streams a response. Use the session's text field when the transport advertises keyboard input. |

Nexa Mode also works with non-duplex chat models. In the built-in agent loop,
small models can select a short `control` ID from one approved observation.
The next model step can name that control for a click, supported highlight
or text action. The host expands the choice to the exact target and receipt
before checking target identity and permissions. Changing targets, steering, replacing
the current evidence or supplying conflicting IDs invalidates the shortcut.
Large lists retain the original controls when adding IDs would exceed the
observation budget.

### Is OCR required?

No. A compatible vision model can inspect the image directly. Browser
controls, Windows UI Automation elements and Android accessibility nodes
already carry text, roles and identifiers. In **Auto**, ordinary text-model
interactions can use named controls without asking a second image processor
to read the same screen. This also works in Standard. The host still takes
the approved observation and checks the target before acting.

A chart, canvas, screenshot-only app or request for exact visual details
can need pixels. Browser and window observations support
`include_visual_analysis: true` to request the configured image path.
Android has a separate `screenshot` action. The Windows option
`include_visual_text: true` requests local OCR for the chosen window.
The user's explicit OCR, auxiliary model and local-only choices still apply.
Live video sends frames on its own connection, without an OCR stage per frame.

### Choose a surface

1. For a typed task, describe the app or page in chat. To work with an existing
   page, open **Browser Workspace** from the trail menu and select the tab.
   The agent can use visual and semantic evidence through the same tool.
2. For guidance, ask “Show me where the export button is without clicking it.”
   A supported browser tab or Windows window can show a ring, box or arrow using
   `highlight`. It takes a current observation and a visible control or a
   supported point. The guide sends no mouse or keyboard input. Inspect the
   returned observation before choosing a subsequent action.
   An optional `guide_label` can explain the target using a short public
   caption. Anyone watching the display may see it. Keep private data out.
   Captions must be public and non-sensitive. Use **Clear visual guides** to dismiss them early.
3. For a live conversation, configure a [duplex voice model](LIVE.md), open
   **Screen and voice**, choose a source and start the call in that picker.
   The ordinary voice button starts without video. In Nexa Mode the shared screen
   call starts minimized. The chip shows sharing and offers a stop button.
   Press Escape twice in the focused chat to end a screen call. On a phone
   the source picker is in the attachment controls.
4. For a read-only explanation, open **Live observation**. A vision model
   without native duplex support can analyze selected frames. It can also
   work in an ordinary tool-capable chat using observation results. An
   observation-only session does not acquire input authority.

The host advertises only the available adapters. Vision-capable chat models
receive the current tool images. A text model can use structured controls
and an available visual interpreter. ACP and subscription agents depend on
the capabilities of their own bridge. Native window input requires Windows.
The browser and phone paths have their own capabilities and consent. A frame
from a camera or Live screen share never substitutes for an input token.

## Retry an interrupted answer

After stopping, choose **Retry** to use the original prompt, attachments and
saved bar instructions. This replaces the selected answer and later messages.
**Resume** continues from the saved checkpoint. The shared replacement check
also covers ACP and subscription agents. A phone retry uses the original
connection and model. You can switch a normal retry to Plan on a compatible
host. A saved Plan cannot be widened. If another client resumed or replaced
the turn, review the refreshed conversation before trying again. A Live
transcript is a recording of a conversation. Start a new message to follow up.
Active work, pending writes and unresolved child
or scheduled work can still block a replacement. Check for completed side
effects before asking an agent to repeat an operation.

On Android, remote control requires accessibility and the **Task notifications**
channel. Dismissing the Stop notification or disabling its channel ends the
grant. After restoring the notification, explicitly enable the paired computer
again in **Settings → Computer Use**.

The paired-device Screen viewer reuses these observation, target-validation and
action-receipt paths. A local user grants one Windows window, with a separate
control toggle, from Connect. Human input is checked against its displayed
observation; failed or uncertain input is not replayed. Grants survive desktop
navigation with a global Stop indicator, but disconnect/restart and explicit Stop
invalidate both active and pending grants. Phone viewing similarly uses the
existing phone tool receipt path and a cancelable viewer session. Durable receipts
are execution history, not reusable authorization or persisted screen pixels.
See [paired screens](remote-access.md#paired-screens) for current platform limits.

Computer Use is one observe–act–verify workflow. Consecutive native observation,
control, application-launch and Browser Workspace receipts appear in one
expandable chat record, using the same screenshot presenter and interaction
receipt states. Only a verified requested condition gets a green success state;
input delivery, observed change and uncertain results remain distinct.
The built-in [Computer Use skill](../../crates/core/assets/skills/computer-use/SKILL.md)
uses the model-facing `computer_use` tool for browser and native targets.
Windows observation and input route to `computer_observe` and `computer_control`.
They keep distinct permission boundaries while sharing the observation store,
input arbiter, action journal and completion checks. The semantic observation
reports when the UI Automation scan or output limit truncated the controls list.
A raw pixel-only wait returns the frame that satisfied the wait. Requests for
accessibility elements or annotations acquire and verify an enriched frame.

Observation includes Nexa's own top-level windows. Such snapshots carry
`observationOnly: true`; fresh native identity checks continue to reject control
input to the host, including its approval surfaces. Both Nexa's former host filter
and [windows-capture's convenience enumeration](https://github.com/NiiightmareXD/windows-capture/blob/f41142cd5c6c101ee35c032211843d54aa58b6f8/src/window.rs#L269-L278)
excluded the host. Native `EnumWindows` now supplies the shared window inventory
without dropping the current process; visibility and protected-surface filters remain.
Screenshots use the existing [Windows Graphics Capture](https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/screen-capture)
worker, with UI Automation on a separate MTA worker as recommended by
[Microsoft's threading guidance](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-threading).
Capturing the host retains the geometry, process-identity and input-epoch checks.
If host pixels change while UI semantics are collected, the valid screenshot is
returned with the mismatched elements removed and a `semanticError` explanation.
Other windows still reject mixed frame/semantics observations before control.

For a read-only overview on Windows, use `{"action":"observe","target":{"kind":"desktop"}}`.
The screenshot covers every active display. Windows may omit applications that request
[capture exclusion](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity).
In Ask mode each desktop observation has its own full-screen prompt.
The result contains one JPEG scaled to at most 1,568 pixels on the
longest edge and carries no input token. Select and observe an individual window to
interact with it. The native capture backend uses the
[Win32 virtual screen](https://learn.microsoft.com/en-us/windows/win32/gdi/the-virtual-screen)
and the [screen device context](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getdc).

For a multi-step window task, **Allow for session** carries the chosen tool's
grant across fresh observations of that window and its verified same-process
modal dialogs. **Allow once** approves only the pending call. A dialog handoff
returns an inventory token. Observe that dialog before clicking one of its
controls. When it closes, observe the identified owner to verify the outcome.
Window grants expire with the current task.

For continuous Windows assistance across applications, set
`approval_scope: "window_screen_session"` on each window observation, wait
or control request. In Ask mode this has its own approval. Previously granted
window-only access cannot authorize it. The final window observation includes
the visible desktop as a separate `desktop.jpg` when available. Only final
frames are captured for this purpose. The Stop window remains available,
moves clear of the target and requests Windows capture exclusion.

The first attachment always uses the window coordinate system. Use
`coordinate_space: "desktop_pixels"` only for the desktop attachment on that
same window observation. The host maps its image dimensions to the physical
virtual desktop, including negative display origins, and rejects points
outside the current window. A standalone desktop overview carries no such
input authority. For small controls, request `detail_region` and pass
`detail_pixels` measured from the crop's top left. Do not add the crop
offset manually. Both drag endpoints must use the same coordinate system.

When input claims a frame, or a newer capture replaces it, the Windows
observation store releases the control tree and the pixel samples used to
guard input. An in-flight worker retains its own reference until it finishes.
The window identity and a compact image signature remain available for
recapture and change detection. Cancelling one call stops its pending work.
The desktop **Stop** button also blocks subsequent actions in the same turn.

Pointer locations use the first window image's pixels by default. A model
that reports coordinates on a 0 to 1000 grid can set
`coordinate_space: "normalized_0_1000"`. Use the observed menu item ID
for a separate popup-menu image.

Browser text waits query the complete accessible text independently of the
bounded preview, including same-origin frames and open shadow roots. Cross-origin
frames and custom elements without an accessible shadow root make an absence
check incomplete, with a reason in the observation. A closed shadow root created
on an ordinary element before inspection cannot reliably be detected through DOM
APIs; use screenshot evidence for such interfaces rather than treating the DOM as
proof of every visible word. Canvas changes also contribute screenshot evidence
to action receipts without claiming that a requested condition was satisfied.

Browser frame coordinates share one forward/inverse conversion for borders,
padding and positive axis-aligned scaling. Rotated, skewed, mirrored or perspective
frames reject trusted pointer positioning rather than sending guessed coordinates.

On Windows browser coordinates default to `viewport_css_pixels`. A model can
also send `captured_image_pixels`, `normalized_0_1` or `normalized_0_1000`
in `coordinate_space` for the current screenshot. Both endpoints of a drag
use that same space. The host maps the image size, visual zoom and pan from
the claimed observation once. For example, this points to the middle of the
visible tab image using a thousand-unit grid.

```json
{"action":"highlight","target":{"kind":"browser","session_id":"<session>","tab_id":"<tab>"},"observation_id":"<current observation>","coordinate_space":"normalized_0_1000","point":{"x":500,"y":500}}
```

Windows observations can request `text_context: "selection"` or `"visible"`.
The focused editor or unique visible document can return `state.textRanges` on
its element. A successful empty list distinguishes a caret from an unavailable
provider. Each observation reads up to eight ranges and 1,024 UTF-16 units in
total. Password fields and ranges containing embedded controls are excluded.
[Selection](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nf-uiautomationclient-iuiautomationtextpattern-getselection)
and [visible text ranges](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nf-uiautomationclient-iuiautomationtextpattern-getvisibleranges)
use the Windows UI Automation TextPattern.

The newest capture of a window supersedes its previous input token within the
same conversation. Capture start order also applies to overlapping reads. An
older unexpired token can still identify the window for a separately approved
read. The 30-minute retention limit is checked on lookup and claim.

## Choosing a surface on macOS and Linux

On macOS 14 or later, ask Nexa to observe the desktop to share one image of the main display with your configured model. Enable Nexa in System Settings → Privacy & Security → Screen & System Audio Recording, then reopen it. Nexa asks for approval for each image. The result identifies the main display with `displayScope: "main_display"` and reports the screenshot dimensions. This desktop target supports observation only. [macOS capture adapter](../../crates/core/src/tools/computer_use_tool/macos_desktop.rs) · [Apple screen recording settings](https://support.apple.com/guide/mac-help/mchld6aa7d23/mac)

The desktop agent can use the Browser Workspace and a paired Android phone. For a browser, use `list_sessions` and `list_tabs` with `target.kind=browser`, then observe the selected session and tab. Use a DOM `target_ref` from that observation for a click or text entry. macOS captures the WebView with WKWebView and Linux uses WebKitGTK. These operations stay within the selected browser tab. Windows also offers separate native desktop and window targets. [Nexa browser host](../../apps/desktop/src-tauri/src/browser/webview_host.rs) · [WKWebView snapshots](https://developer.apple.com/documentation/webkit/wkwebview/takesnapshot%28with%3Acompletionhandler%3A%29) · [WebKitGTK snapshots](https://webkitgtk.org/reference/webkit2gtk/stable/method.WebView.get_snapshot.html)

On a local Linux X11 session, ask Nexa to observe the desktop or use `{"action":"observe","target":{"kind":"desktop"}}`. The approval covers one image of the host's default X11 screen, including its visible apps. Displays in a separate X11 screen are outside that image. The result contains pixels and grants no native mouse, keyboard or window access. A Wayland or Xwayland session can still use the Browser Workspace and paired phone targets. [X11 desktop adapter](../../crates/core/src/tools/computer_use_tool/x11_desktop.rs)

On Linux with Xvfb and xauth installed, the following opt-in regression creates a temporary 320 × 200 X11 screen, draws a known window and checks its decoded pixels through the public `computer_use` tool. The test also checks the approval scope and rejects an input request.

```sh
xvfb-run -a -s '-screen 0 320x200x24 -nolisten tcp' sh -c '
  unset WAYLAND_DISPLAY
  export XDG_SESSION_TYPE=x11 NEXA_X11_FIXTURE_DISPLAY="$DISPLAY"
  cargo test --locked -p nexa-core --no-default-features --features desktop-control \
    --lib dedicated_x11_screen_returns_only_approved_desktop_pixels -- --ignored'
```

For Android, first pair the phone and enable **Allow this computer to control this phone** on the device. In `computer_use`, send `{"action":"list_devices","target":{"kind":"phone"}}` and choose an entry with `connected` and `controlEnabled`. The local Android host instead returns the device ID `local`. To inspect one specific app, send the following using the selected device ID and an app package from `list_apps` or a previous observation. [Paired device inventory](../../crates/remote/src/server.rs) · [Local Android host](../../apps/mobile/src-tauri/src/phone_host.rs)

```json
{"action":"observe","target":{"kind":"phone","device_id":"<device id>","package_name":"<app package>"}}
```

`observe` returns accessibility nodes. `screenshot` requests a frame under the phone's existing approval rules. If the active app differs from the requested package, Nexa discards the tree and image before building the model result. A targeted input carries the same device and package, the fresh `observation_id` and, for a node click, its `node_id`. Input uses the registered phone host and its durable action receipt. [Unified routing](../../crates/core/src/tools/unified_control.rs) · [Phone observations and input receipts](../../crates/core/src/tools/phone_control_tool.rs)

cc-haha's mobile composer reads the connected desktop's Computer Use status and can open its Mac permission card. Nexa's phone target selects the Android device that will execute the accessibility operation. This target is independent of a desktop screen shared with a paired viewer. [cc-haha mobile implementation](https://github.com/NanmiCoder/cc-haha/blob/b374c9ef2628844ce8d283eb38b6bc07972a2bab/mobile/src/core/computerUse.ts#L33-L53) · [Android AccessibilityService](https://developer.android.com/reference/android/accessibilityservice/AccessibilityService) · [Paired viewer](remote-access.md#paired-screens)

On November 29, 2026, a Windows loopback run connected Nexa's tool registry to its authenticated pairing server. A simulated Android peer enabled control, returned an app observation, acknowledged one text input, and revoked control. The same run checked that a duplicate input stayed undelivered and another app's frame stayed out of the result. Three Edge tests exercised Nexa's browser page script with real form controls, including selection and observation references after screenshot confirmation. The macOS and Linux capture paths were reviewed in source. [Phone routing tests](../../crates/core/src/tools/unified_control.rs) · [Pairing protocol test](../../crates/remote/tests/remote_protocol.rs) · [Browser runtime tests](../../apps/desktop/e2e/browser-agent-interaction-runtime.spec.ts)

## Coordinates and recovery

Android accepts screenshot taps only inside the visible app area, excluding
system bars and masked keyboard regions. Nexa recaptures the target before
dispatch. A replacement control can look identical while having a different
native identity. If the response reports `stale_observation`, inspect the
new screen before choosing a target. An interrupted capture returns no image.
After interrupted input, verify the outcome before taking another action.
[Android screen evidence](../../apps/mobile/src-tauri/gen/android/app/src/main/java/com/nexa/mobile/PhoneScreenEvidence.kt)

Windows `expand` and `collapse` target one observed element that advertises the
requested action. Both read back the state from the same UI Automation provider.
A control already in the requested state returns a matched condition without
sending input. [Microsoft ExpandCollapsePattern](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nn-uiautomationclient-iuiautomationexpandcollapsepattern)

A semantic observation returns the parent screenshot and separate images of
its open Win32 menus, WPF context menus and selectable popups associated with
the approved window. This includes native combo lists and the open month
calendar of a Windows date picker. An autocomplete panel can appear visually
attached to a field while Windows supplies no ownership or accessibility
relationship. In that case, use the approved field's keyboard controls.
Each `menuImages` entry identifies its attachment,
physical screen bounds and image dimensions. Menu item bounds are local to
their `menuImage`. Use the current parent token and the item's `element_id` to
click. Input checks the active menu owner, popup identity, current command and
position, and the window and item under the click point. A click can request
`expected_window_title` to verify an exact parent title in the resulting capture.
Menu dismissal and other visual changes are reported independently of that condition.
For paired window sharing, each image stays within the granted window's frame.
[Windows menu ownership](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-guithreadinfo)

Window screenshots and UI Automation use physical pixels. Native workers enter
a scoped per-monitor DPI context and restore the previous context on exit. The
window snapshot uses the compositor's visible frame bounds; `GetWindowRect` can
include invisible resize borders or DPI-virtualized dimensions and is not the
coordinate authority for a screenshot. Model pixels are mapped through the
captured image dimensions, without guessing a DPI multiplier. Semantic element
IDs remain scoped to the exact observation.

Arguments and captured-image bounds are checked before claiming the observation.
An out-of-bounds point therefore does not consume a valid token. Once a worker
claims an observation, the token stays consumed even if a subsequent precondition
fails. Typed failures distinguish coordinate bounds, transform mismatch, capture,
target identity, occlusion, focus, freshness and takeover. Diagnostics contain
fixed reason codes, never raw screen text, typed text or native error payloads.

An action that crossed its commit boundary returns `computer_action_uncertain`
with `sideEffect: may_have_occurred` and a diagnostic `causeCode`. Inspect fresh
state before any further input. Neither a retryable precondition nor a consumed
token authorizes replay of an uncertain click or keystroke. A successful control
result already contains a fresh observation: use it for the next step instead of
capturing the same window again.

## Visible control and Stop

The status window appears at the top center of the target monitor's work area,
including negative monitor origins and mixed scaling. Only `computer_control`
starts this indicator; standalone observation and Browser Workspace operations
never announce desktop takeover. It remains available across desktop readback,
read-only helper calls, and the interval before the next input. A phase change
updates the existing surface in place. If the next click would hit Stop, the
panel moves out of the way and stays there on that monitor. A subsequent target
on another monitor gets its own placement. It hides when the run switches to
other mutating tools, pauses, waits for user input,
fails, finishes or stops its desktop session. Stop closes only that turn's
Computer Use scope: it cancels pending observations/input, denies pending desktop
permissions and blocks later desktop calls in the same turn. The model receives a
tool receipt and can continue chatting or using other tools. A new user turn gets
a fresh desktop scope. Run identities prevent a stale Stop click or another task's terminal event from clearing
the current activity.

The banner enters with a short eased slide/scale and uses the shared Nexa logo
with a flowing orbit and soft accent light. Reduced motion removes those effects.
The window stays non-activating, with transparency around its rounded surface.
Its trail shows up to three recent gestures for the current run. It never
displays typed text, paths, coordinates or titles.

Choose pointer delivery according to what the target needs.

| Target and action | What moves | When to use it |
| --- | --- | --- |
| Built-in browser, ordinary page interaction | Nexa draws a white arrow with a charcoal outline and theme-colored mark inside the tab. The physical pointer stays with the user. | Use the default for links, forms and browser drags. Check the receipt for the actual delivery route. |
| Windows control with a UI Automation action | Explicit background delivery invokes the control. A visible control gets the same drawn arrow at its location. An obscured control leaves the Stop banner as the activity indicator. | Choose this for a button or checkbox when the user wants to keep using the physical mouse. |
| Windows foreground window | The system pointer approaches the verified location. A click-through ring marks the destination and yields when the user moves away. | Use foreground delivery for hover-sensitive controls, native drags or a coordinate-based click. It is the default for native clicks. |

While the agent keeps control, the arrow or ring stays at the last visible target
between actions. A short-lived badge shows the action, including a wheel with
the active scroll direction highlighted, a four-way drag symbol, and distinct
text and shortcut indicators. The badges never contain typed text or key names.
Taking over, ending the turn or leaving the target document retires the marker.
Browser screenshots temporarily hide feedback before capturing page pixels.

Before a native click on an observed element, Nexa resolves its live location
and verifies the control under that point. The next observation checks the result.

Four narrow, input-transparent native surfaces illuminate the active monitor's
edges using the theme accent. They share the banner's ownership and lifecycle,
do not activate windows, and need no full-screen renderer or animation polling.
The independent surfaces remain outside the target window's capture surface, so
window screenshots remain clean evidence.

Foreground moves and drags check the actual cursor position between steps.
For a screenshot-coordinate click, the cursor approaches the target and pauses
before entering the receiving control. Nexa checks the target pixels again,
then sends the final placement and button events together. This allows ordinary
hover styling while detecting controls replaced during the approach. Physical takeover interrupts further input.

If the Stop banner covers an admitted pointer target, only that registered,
process-verified Nexa window moves temporarily to the opposite edge of the same
work area. Its original placement is restored on worker exit without reopening
a hidden banner. Other windows and overlays still fail the normal input ownership
check.

## Shared interaction facts and ownership

Desktop and Browser Workspace actions share `observed_interaction` for observation
consumption, the possible-effect boundary, result facts and presentation phases.
Their platform adapters retain separate permission, target identity, capture and
input mechanisms. The existing activity journal remains the durable receipt;
presentation updates never grant authority or trigger an action replay.

An action's `interaction` receipt separates three facts. Confirmed delivery is
recorded after dispatch; an already satisfied checkbox/select reports no input,
while failed preparation retains the conservative possible-effect fence:

- `delivery`: `notCommitted`, `inputSent`, or `mayHaveOccurred`.
- `evidence`: `changed`, `unchanged`, `targetClosed`, or `unavailable`.
- `condition`: `notRequested`, `matched`, or `pending`.

Changed pixels or DOM content alone do not prove the user's goal. Browser form
actions report a matched condition only after checking the requested checkbox,
selection or uploaded-file state against the fresh observation. Explicit browser
waits still recheck their condition against their final visual observation.

On Windows, a dedicated input thread records physical-input revisions and Escape
without retaining key text. Window observations bind the revision from capture;
input during capture or before a later action requires fresh evidence. Foreground
actions also watch physical input anywhere on the desktop, while background UIA
actions watch the target window's conservative revision bucket. Injected input
does not advance physical revisions. Nexa pointer movement uses injected absolute
motion across the virtual desktop and verifies the resulting physical position.
Existing focus, target, cursor and button checks remain in force.

The monitor reports readiness and checks its message-loop heartbeat. Startup or
thread failure permits a bounded later retry; it cannot permanently cache success.
Capture and control receipts expose `inputGuards`. Observation remains available
while the physical-input monitor is offline. Native input returns a recoverable
error. Once monitoring resumes, take a fresh observation before acting.

Physical Escape stops only the Computer Use turn whose worker currently owns
desktop input. Queued calls and other chats do not acquire a stop signal. The
worker retains ownership while releasing buttons and finishing cleanup. Status
phases come from the executing worker: moving, sending input and observing the
result; a heartbeat cannot overwrite that phase.

The Browser Workspace shows an in-page pointer at the agent's target. On
Windows, the default route sends input directly to the visible foreground
WebView2 tab. Moving the physical mouse alone lets the agent continue. Clicks,
typing, user takeover and focus changes invalidate the observed state. Explicit
`delivery: "foreground"` uses the Windows system pointer, including physical
Control/Shift clicks and Control + vertical wheel. Explicit background
operation uses `delivery: "background"` on the visible selected tab. Read
`pointerDelivery` for the actual route.

The browser validates each action against its current observation. Captures
temporarily hide Nexa's cursor and click feedback. Native window capture obtains the
selected window surface. To inspect all displays, request a desktop observation.

The native Windows adapter and its interactive fixtures live separately from the
tool admission/receipt module. The browser interaction script is a standalone
source file loaded by both the production host and browser regressions.

## Inspecting a local image

Use `read_file` or `read_files` with `image_mode: "native"` and no line parameters.
This requests raw-image disclosure through the normal approval/full-access policy;
source scope and path validation still apply. Text redaction cannot redact pixels,
so an ordinary read under privacy redaction remains text-only unless this explicit
mode is admitted. `image_mode: "text"` always uses local extraction. OCR remains
available for requested text extraction and configured fallback processing.

Both file tools share one bounded decoder and the existing tool visual channel.
PNG/JPEG/WebP are decoded and normalized; GIF returns its first frame. Oversized,
corrupt and unsupported images are rejected before they can claim to be visual
evidence. Decoders run with bounded concurrency, and batch results identify native
evidence omitted by the request byte budget. Large transparent images are flattened
on white for JPEG output.

The exact model/endpoint capability and frozen vision routing permission jointly
decide whether the primary model receives pixels. OCR-only, local-only, disabled,
ask and auxiliary-vision selections remain authoritative, including when a worker
selects another model. Otherwise the configured visual interpreter handles a
text-only route. No second vision runtime is introduced. Pixel attachments are
removed before durable tool artifacts are persisted and are added to model context
only after the complete tool-result batch, preserving provider message ordering.

## Source references and verification

Pi applies the active model's image resize profile during file reads. Codex
reads an image through the selected environment's filesystem sandbox and checks
the model's support for original detail. Nexa checks source scope, disclosure
permission and the frozen vision route before sending image attachments.
[Pi image processing](https://github.com/earendil-works/pi/blob/42a3497d03ad17e308a2299fa824727894f2c0ec/packages/coding-agent/src/core/tools/read.ts#L122-L147),
[Codex image admission](https://github.com/openai/codex/blob/322bbf4d8486efd7dbbcf49598711a9e3fefc282/codex-rs/core/src/tools/handlers/view_image.rs#L147-L200).

Hermes checks action effects before choosing the next step. When a follow-up
capture is requested and the target identifiers are available, it captures the
same process and window and checks its session fence again before returning
the pixels. In Nexa the returned observation ID binds the next action to the
captured window, and an uncertain outcome calls for inspection before more
input. [Hermes action verdicts](https://github.com/NousResearch/hermes-agent/blob/422ad1861856dd9b80b947fbad9f39d1580f6b41/tools/computer_use/tool.py#L521-L560),
[Hermes follow-up capture](https://github.com/NousResearch/hermes-agent/blob/422ad1861856dd9b80b947fbad9f39d1580f6b41/tools/computer_use/tool.py#L742-L760),
[Cua's Windows pointer overlay](https://github.com/trycua/cua/blob/5274342fbf66ca2998325be5e900299406ca8650/libs/cua-driver/rust/crates/platform-windows/src/overlay.rs).

Core regressions cover fresh-token retention, safe failure diagnostics, real local
image reads, native/interpreted routing and privacy. Interactive Windows helper
tests cover physical screenshot-coordinate clicks, semantic value/checkbox effects,
clean capture evidence, input-transparent monitor edges and worker cleanup. Frontend
tests cover grouped live receipts, compact layout, waiting status and Stop.

### Window detail and observation history

On Windows, `computer_use` with `target.kind=window` and `action=observe` can
include `detail_region` with `x`, `y`, `width` and `height` in native window
pixels. The original capture supplies both the overview and the 1:1
`window-detail.png` attachment. Each side of the crop can be up to 1,568
pixels. Read the native frame dimensions in the observation when choosing a
region. Subsequent pointer input uses the overview's coordinate space or an
observed element ID.

For a custom-drawn interface, add `"include_visual_text": true` to a window
observation. Nexa reads visible labels with the local OCR models configured in
Settings. When a detail crop is present, it reads that crop at native resolution.
Each text box uses `captured_image_pixels` in the overview, so its position can
be compared directly with the screenshot. Recognized text is a visual hint.
Input still requires a fresh observation and a verified target.

Within a running turn, the host keeps the latest complete visual batch.
Identical older batches and expired screen interpretations give way to short
receipts. File evidence and images attached by the user remain available.
After a pause or handoff, inspect a fresh observation before acting.

## Turn a completed browser task into a local practice

Choose **Handoff practice** beside the Browser Workspace action trail.
**Build from completed actions** offers eligible recent receipts and the
observed control label when available. Select the steps, describe each
situation with fictional examples, and enter the expected action or text
and feedback for a mistake. Pick a step to replace for the exception case.
For each change to the simulated business record, enter the field and value
written by that action. In a text-entry step the learner's input becomes the
value. Specify the target record separately for the normal and exception
cases, with one `field=value` per line. The exercise stores the author-entered
labels and values locally.

Run either case. Choosing a wrong action gives feedback and allows a retry.
A nonempty entry in a simulated business field becomes the recorded value.
The final result compares the actual business record to the target
for that case and shows the first differing step. Older version-one exercises
retain their original step-by-step scoring.
Use **Export practice** to share the JSON file. Another Nexa desktop can
open **Import practice file** and complete both cases locally. Practice
controls operate on the exercise and require no connection to the original site.
