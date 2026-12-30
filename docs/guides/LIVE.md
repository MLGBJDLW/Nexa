# Voice and Live

[Documentation](../README.md) / [Category overview](README.md)

Dictation writes recognized speech into the editable chat composer. Live is a
separate observation session using microphone, camera, or screen input with a
configured model connection. Both depend on actual adapter capabilities and
browser/device permissions.

## Dictation

On desktop, hold the left mouse button in the message field to start dictating;
on Android, press and hold the field. Release to finish and review the editable
draft. The microphone button remains available for tap-to-start recording. Neither
gesture sends the message.

Configure speech recognition in desktop Settings, then use the composer
microphone. An interim-capable adapter updates the draft during recording;
a final-only adapter publishes text only when its operation finishes.

Manual edits own the text the user corrected. Later provider hypotheses must
not overwrite that correction or duplicate already finalized utterances.
Changing a model name cannot turn a batch HTTP adapter into a realtime stream.
Browser-based phone dictation uses the paired desktop speech configuration and preserves recognized
text if the microphone transport is interrupted.

Recording duration is independent of a provider socket. PCM accepted by the
microphone is retained in the native recording spool; temporary upload pressure
does not end capture. A stalled renderer preview can fall back to that saved
recording without retaining a second unlimited PCM copy. The realtime owner
retains unconfirmed audio on disk, reconnects, and replays only the unconfirmed
tail. OpenAI sockets rotate before their provider lifetime expires. Finalized
recording recovery uses this same segmented session owner and preserves the
original file when an outage requires retry. No transcript character cutoff is
applied. Disk failures and the WAV container's actual format boundary remain
actionable storage failures.

Short upload stalls batch contiguous microphone frames within the existing
memory byte budget instead of permanently disabling live text after a small
number of frames. Qwen task transcripts use sentence IDs when available and
sentence start timestamps for older models, so the first finalized sentence
cannot suppress later live hypotheses.

OpenAI live transcription uses client commits. Gemini Transcribe Live uses its
native text-only setup with manual activity boundaries; Qwen retains its native
VAD/task protocols. A completed utterance advances the transcript checkpoint and
does not stop the recording. Native Google and Meta file-ASR presets use the
existing segmented-file path; their final-only delivery is shown in Settings.

## Voice conversation in Chat

On the desktop, go to **Settings → Providers → Duplex voice models**. Choose a
connection and model. Under **Voice**, select a supported voice or keep the
provider default. Models with custom voices also accept a provider voice ID.
Save the selection to use it on the next call. **Dedicated voice key**
stores an encrypted credential for voice independently of the text agent.
**Test Connection** performs the provider handshake with
the selected model and tool schema. It sends no recorded audio or video. A
paired phone uses connections stored on the desktop. Local Android chat uses
connections stored on the phone. Removing or losing a dedicated voice key
requires a new selection before calling. Ordinary chat accounts can match
another compatible route when the old chat connection disappears.

### OpenRouter voice conversations

In **Settings → Providers → Duplex voice models**, choose **OpenRouter
Realtime**, select an existing OpenRouter API account, then choose the model
and save. The current reviewed catalog includes 18 conversational models.
An individual account may have fewer usable routes. A saved OpenRouter
selection stays tied to that account. A different account requires a new
choice.

Start an ordinary call with the microphone button. To let a supported model
use chat tools, open the wrench and enable **Voice tools** before this call.
In Live, select the chat as well. Changing the account, model or chat resets
the opt-in. Voice tools can require a separate caller transcription capability
and may incur additional charges. A successful audio call does not establish
permission for transcription, screen sharing or computer control.

The [OpenRouter Realtime service](https://openrouter.ai/docs/guides/overview/multimodal/realtime)
uses a dedicated WebSocket API. Its catalog includes transcription-only and
speech-only models. Choose those capabilities in their own settings. Only
models with compatible frame input can receive screen images. Some voice
models do not accept typed messages. An upstream policy rejection can leave
ordinary voice available while preventing the requested tool session. Nexa
does not switch accounts or weaken the required transcription checks.

The desktop and Android settings use the same [duplex catalog](../../shared/duplex-provider-presets.json).
Choose **Grok Voice** or **StepAudio Realtime** for an audio-only call.
For a dedicated key, select the API host that issued it before entering
the key. The Step voice list follows that region. A custom voice ID must
belong to that account. Test the connection, then save the choice.
The upgrade suggestion changes the form until you save it. Existing
model choices remain available while the host advertises them.
See the [provider review](../development/R7_DUPLEX_MODELS.zh-CN.md) for
model IDs, visual input, tools and retirement notices.

For **Qwen Omni Realtime**, select **Dedicated voice key**, choose Beijing or
Singapore and enter the corresponding Model Studio workspace ID and API key.
The ID field also accepts the matching API host or HTTPS compatible-mode URL.
Select **Add**, then **Test Connection** and **Save**. New workspace connections
default to `qwen3.8-omni-flash-realtime`. Leaving the ID blank uses a regional
endpoint with 3.5. A saved model stays selected until you change it.
Omni uses its built-in transcription model even if you use a different ASR
for dictation. [Workspace requirements](https://help.aliyun.com/zh/model-studio/omni-realtime-websocket-access)
and [client events](https://help.aliyun.com/zh/model-studio/client-events).

For **Qwen Audio 3.1 Live**, choose Beijing or Singapore, enter your Alibaba
Model Studio workspace ID and use an API key from that workspace. Select
`qwen-audio-4.0-realtime-preview` for full duplex or
`qwen-audio-3.1-realtime-flash` for the service's default turn detection.
In the Live workspace you can talk directly or select a chat to use its
tools. A spoken task goes to the selected chat. On local Android, the phone
can start that task while the native voice session continues to handle local
lookups. This service takes microphone audio and bills by connected time.
[Workspace endpoints](https://help.aliyun.com/en/model-studio/qwen-audio-live-websocket-access) ·
[Session models](https://help.aliyun.com/en/model-studio/qwen-audio-live-client-events) ·
[Pricing](https://www.alibabacloud.com/help/zh/model-studio/qwen-audio-3-1-live).

In Chat, an empty message box shows **Start voice chat** in the send button's
place. Select it once to call with the matched settings. If
your device asks for microphone access, allow it and wait for the call to
connect. A drop of particles lands on a topographic map as the call opens. The
microphone and reply audio send ripples through its dotted contours. Tap or
click the water to send out another ripple. The water scene selector switches
between a sunlit shoal, a forest stream and a moonlit pool during a call.
Your device remembers the selection. Drag a finger or move the pointer
across the surface to leave a wake. The waves meet in the same water. Expand
**Transcript** to read or scroll through earlier turns during the call.
The water, ripples and controls
follow the active theme on desktop and phone, including during a call. Reduced
motion keeps a still view. Minimize the call to work in the chat, or end it to release the
microphone. Choose a camera or screen from **Take screenshot** and start a
video-capable call inside that picker. Closing the picker and pressing the
ordinary voice button starts an audio-only call. On a phone, open that menu
from the attachment controls.
The standalone phone stores its default under **Settings → Duplex voice models**.

Replies play automatically. Fast bursts wait in a bounded, in-memory PCM queue.
The player schedules about half a second ahead and releases each block after
playback. A normal provider close lets the final audio finish. **End voice chat**
clears it immediately. Speak during a reply to interrupt. **Mute
microphone** pauses your microphone input while the call stays connected and
replies can still play. Select **Unmute microphone** to speak again. You can
review tool approvals and follow background work in the same chat, using its
selected agent and workspace.

With a function-capable voice model, the host can search linked knowledge
sources, retrieve cited evidence, inspect indexed document metadata and list or
read files inside the bound workspace. The local Android app uses its own
workspace. On desktop and paired phones, spoken requests can also edit or create
workspace files, run a command in the selected project, search the web, use
memory, inspect the conversation's terminal, and operate supported desktop
controls. The current chat's Plan
mode, tool permissions and Attention Inbox govern these calls. A desktop
observation can return textual UI state. Share a screen or camera when the
voice model needs live pixels.

For [Computer Use](COMPUTER_USE.md), a visual chat call with a supported
function model can also use the desktop host's visible Browser Workspace
and enabled paired phone. Window, browser and phone tools require fresh
target-specific observations. Only one Computer Use call can be pending in
a voice session. When the provider reports a speech interruption, Nexa cancels
that call and preserves the host's action record. An input already sent
may have taken effect. Verify the result before asking for another action.

**Fast** initially samples a shared screen once per second and can use
tokens and plan quota quickly. The host can send the first frame as soon as
the model is ready. A slow connection keeps only the latest queued frame.
Screen sharing compares the actual encoded frames and refreshes an unchanged
screen after about ten seconds at the default intervals. Reconnecting drops
in-flight samples from the previous connection. End a minimized screen call
with its Stop button or press Escape twice while the chat has focus.

### Nexa Mode voice control

On Android, open the [Nexa Mode panel](MOBILE_APP.md#nexa-mode-on-a-phone)
on the chosen device. System dictation and a compatible phone realtime
connection can each supply final utterances. Reading a reply pauses capture
to avoid feeding playback into the next command.

The [Nexa Mode bar](COMPUTER_USE.md#realtime-control) has its
own microphone setting. Automatic mode inherits the saved compatible
duplex selection. On Windows, ordinary microphone sessions with correlated
OpenAI or Qwen transcripts pass instructions to the configured visual agent.
For Live screen + voice (Ctrl+Shift+D), confirm the receiving model and
desktop scope first. A supported realtime connection then handles both
voice and frames, without duplicating the feed to the text model. Gemini
Live uses video frames, OpenAI Realtime receives image messages and Qwen
Omni pairs the latest picture with an audio buffer. New speech interrupts pending
input. During a model wait, a short correction such as “the left one”
can reuse the current turn after the host verifies the same window, input
state and model. A different task starts a new turn. The audio-only,
translation and delegation-only
models are excluded. Nexa Mode has its own session owner. Chat text, external image
uploads, other tools and a general conversation archive cannot enter it.

Nexa Mode checks microphone audio for sustained speech before interrupting a
task. The local detector filters brief knocks, chimes and steady noise. Up to
320 ms of recent audio preserves the start of a word. When a correlated
transcript identifies only a background sound, a paused desktop request can
continue after the host checks the target again. Clear stop commands still
cancel. The detector cannot identify speakers or tell which way they face.

OpenAI Realtime and Qwen Omni use explicit audio commits after detected
phrases. Standard Gemini Live receives activity boundaries. Gemini Live Duplex
keeps its native stream and automatic turn detection. The host keeps reading
the microphone during inference and can revoke a pending call locally.
A short pause after a single syllable allows extra time for the target.
The model uses conversational context to distinguish a direct request from
an aside. There is no required form of address. The optional local Mandarin recognizer can stop an action. It does not
select a UI control. Playback levels never silence realtime microphone data.

Windows desktop sessions expose a single visual input tool. A numbered
active-monitor image preserves detail. `look` can request the full virtual
desktop or a native 2× crop. Each coordinate is relative to the numbered
image and excludes the frame label after conversion. The next image can
carry a red pointer marker that never appears on the physical desktop.

The remaining direct multimodal path samples the selected region directly, targeting 125 ms on
an active desktop and backing off to about 500 ms on a static one.
Speech and input wake it early. Changed frames normally publish every
375 ms. A readback subscribes to the same stream. The next scheduled
upload skips an already delivered numbered view.
Media and network protocols can impose additional pacing.

The bar and direct multimodal sessions allow up to 96 steps per request.
Smaller configured limits still apply. Closing items has a separate limit of 24.
Browser sessions permit only the advertised pointer actions on the selected
tab. The host checks a fresh numbered view between actions. On Windows,
a click can include text. An explicit search can include one
Enter. Each follow-up checks the same receiver and stops on takeover.
All steps of one request share a turn ledger with separate call IDs.
The provider can correct up to two malformed proposals before dispatch.
Neither a correction nor a prior conversation extends the caller's authority.
After an action, a short selection such as “第二个” can identify a visible
result. A bare confirmation such as “好” still needs a preceding question.
On Windows a named, uniquely identified running app can be brought forward
with a host-verified switch. For new apps, inspect Start or Search. Open web
addresses with the browser address bar. A plain click can invoke a verified
control through UI Automation before any mouse input is needed.

An omitted continuation flag allows visual verification. Repeated ineffective
actions, user takeover and unconfirmed delivery stop the sequence. A new
utterance revokes pending actions. Qwen Omni commits a JPEG with its audio
buffer for typed turns and action readbacks. A short silent buffer avoids
resubmitting previous speech. [Qwen buffer protocol](https://help.aliyun.com/zh/model-studio/client-events)

Shared browser tabs retain single-input semantics. Stop or collapse the
controller to end sharing. The shared visual agent follows the normal
control bar tool budget and captures images on demand.

### Type during a call

Use the input field below the Live conversation. The standalone Nexa Mode bar
routes typed corrections to the same visual agent on supported Windows
connections. Other sessions use their own socket when that model accepts
text. It keeps listening after an acknowledged correction.
Press Enter to send or Shift+Enter for a new line. Typing works while muted.
The correction goes to that same session. If delivery fails, your draft
remains editable. Check the transcript after a lost acknowledgement on a
paired device before sending the same words again.

The host advertises text input for incremental observation, supported
OpenAI Realtime conversations, standard Gemini Live, Qwen Realtime and
Qwen Audio Live. A meeting, translation, Gemini Live Duplex or an audio-only
client-delegation connection such as GPT-Live does not expose this control.
Starting an ordinary chat, typing into the floating bar and dictating through
speech-to-text work independently of duplex voice. See [Computer Use](COMPUTER_USE.md).

For longer requests, voice can start the selected chat agent and announce its
run ID, approval requests and completion while you continue speaking.

Select **End voice chat** to hang up. Nexa stops the microphone, playback, and
any visual sharing. The chat shows **Voice chat ended** and keeps the transcript
from the last call. Completed turns are saved during the call. Select
**Start voice chat again** in the same chat to reuse its voice settings and
restore context from its saved messages, available summary and task results.
You can also start a call after a text conversation with a different model.
Nexa prioritizes the latest question and answer over the tool trace. It sends a
limited, redacted selection from this chat to the selected voice provider.
[Qwen Omni](https://help.aliyun.com/zh/model-studio/client-events) uses a
read-only history tool on the first request, so recall depends on the model
calling that tool.
If an active Gemini Live call loses its provider connection between turns,
Nexa uses the latest resumable checkpoint to reconnect when available. After
you hang up, the microphone stays off until you start another call.
If the phone loses its connection to the desktop, reconnect it before
calling again. If the saved provider connection or model is unavailable, choose
an available connection and model in desktop Settings and save the new default.

## Start a Live session

1. Open Live on the desktop or a [paired phone](remote-access.md).
2. Select an available connection and input mode. For a spoken session with
   local tools, choose a function-capable native model, then select a chat in
   **Voice conversation**. Its workspace and linked sources apply to the call.
   Leave **Observation** selected for ordinary capture.
3. Grant browser/OS microphone or camera permissions. On Windows desktop,
   select a numbered screen to share that entire monitor, including the desktop
   and switching applications, or select an application window in Nexa's native
   source picker. These Windows sources do not open a localhost browser prompt.
   Other platforms and phones use their browser's supported capture sources.
4. Start and wait for the model connection to become ready. Inspect connection
   state and observation text while capturing.
5. Stop capture, review the text record, and request a summary or continue in Chat.

Microphone and camera access in the phone browser require a secure context.
Use a trusted public HTTPS route, trusted LAN certificate, or the documented
localhost forwarding setup. An untrusted LAN certificate is not enough to
enable microphone capture.

## Meeting assistant

Open **Live** and select **Meeting assistant**. On a paired phone, the desktop
must advertise the meeting capability. Update both apps if the choice is missing.
Choose the output language separately from the language spoken into the microphone.

| Skill | During capture | After stopping |
| --- | --- | --- |
| Minutes | Follow decisions and changes in direction | Review decisions, reasons and unresolved issues |
| Live translation | Read new speech in the selected language | Translate the corrected record in order |
| Action items | Track commitments and changes | Check owners, deliverables and deadlines against the source |
| Open questions | Follow answers and blockers | Separate resolved questions from outstanding ones |

Open the model details to check where audio goes **before** starting. Obtain
permission from everyone whose voice or screen will be captured.

- Desktop, paired clients and standalone Android can use streaming speech
  with a separate analysis model. Choose **Transcription service (ASR)** and
  **Speech recognition model** before starting. These choices do not change
  dictation settings. Only compatible saved accounts appear. A paired client
  uses the host's credentials. The incremental path processes stable new or
  corrected lines. It checks for translation work every second, action items
  and questions every ten seconds and minutes every thirty seconds. Completion
  time depends on the network and model. Switching tasks or languages bypasses
  the previous interval. A failed analysis backs off while captions continue.
- Minutes, action items and questions each show one updated document. Copy
  takes the current draft. Close hides it until the next update and Undo
  restores it. The previous draft stays readable if generation is interrupted.
  Live translation keeps individual turns in order. The transcript is separate
  from both. Generate a full report after stopping to include the final words.
- Native realtime models receive the microphone directly. Choose the task
  before starting. Check the selected model's media support before sharing
  a camera or screen.
- For translation, the **Gemini 4 Live Translate** and **GPT Realtime Translate**
  selectors use dedicated microphone-only services. Nexa displays text and
  discards translated audio. These paths do not bind chat tools or accept
  custom meeting instructions. OpenAI uses a single Chinese output code.
  Check account access and pricing with [Google](https://aistudio.google.com/docs/live-api/live-translate)
  or [OpenAI](https://developers.openai.com/api/docs/guides/realtime-translation).
- **Record on this device only** works without a model connection. It captures
  microphone audio without sending it to a model. Captions and reports are
  unavailable during offline capture. A paired web app must already be open
  to use this offline.

### Standalone Android meetings

Open **Meeting assistant** from initial setup or the **This phone** drawer.
You can record immediately without pairing or adding an account. Online
features use the connections saved on the phone.

1. For automatic speaker labels, open **Settings → Speech → Meeting transcription
   and speakers**. Choose a supported 16 kHz service, check the language
   and region, test the connection and save it. Testing opens a connection
   without sending microphone audio. This account is separate from dictation.
2. Select **Phone transcription with speaker labels**, an analysis model, a
   skill and the output language. The speech service receives audio. The model
   receives text. You can switch skills or languages during this meeting.
   Dedicated translation models receive audio directly. The 24 kHz OpenAI
   transcription route requires a desktop or paired host.
3. Start with Nexa visible. Allow microphone access and notifications. For
   microphone-only meetings you can choose **Continue in background**, switch
   apps or lock the screen. Tap the notification to return. You can mute or
   stop there. Resume after unlocking. Muting releases the microphone.
   If meeting notifications are blocked, keep Nexa in the foreground. Camera,
   screen sharing and browser meetings also require the foreground on a phone.
4. Choose **Save microphone audio on this device** before starting if you
   need playback during a network outage. Recording is optional in online
   meetings. Under memory or storage pressure Android may end capture.
   Reopen the library to review the last saved block. Nexa marks interrupted
   recordings and requires a new start to open the microphone again.

The phone buffers up to two minutes of unconfirmed streaming speech in
memory and retries delivery to the same recognizer. Watch the queue and gap
indicators. Speaker numbers can change after reconnection. Dedicated OpenAI
and Gemini translation retry temporary disconnects with new audio only.
A longer outage can leave missing captions. Saved audio remains playable
even when a speech or translation service stops.

For a **Record on this device only** session, set up cloud dictation when
you have connectivity. In the audio library, select **Transcribe and review**,
check the destination and choose **Send and transcribe**. Audio leaves the
phone only after confirmation. Nexa saves each completed segment locally.
Pause or leave the page to stop after the current segment. After an interruption,
review the destination again to resume at the first unfinished segment.
This route returns timed text with manual speaker assignment. Review the
transcript and choose **Generate from record** to send text to a report model.
Dictation and report generation can incur separate charges.

### Correct and review

Use the microphone button to pause audio input. Screen or camera sharing can
continue while the microphone is muted. Narrow screens have separate transcript
and results views. The stop control stays in reach while scrolling.

Models marked **Built-in speaker labels** provide their own speaker groups.
For other microphone streams, Nexa estimates groups from pitch and spectral
features of voiced audio on the device running transcription. The short
feature history and group centers stay in memory for that session. No extra
audio service receives the recording. Brief, overlapping or similar voices can
be unassigned or grouped incorrectly. Speaker numbers do not identify people.

Select a labeled line and enter a name once. It applies to earlier and future
lines with that label in this meeting. Add a person, rename
one throughout the meeting, reassign just one line, or review the affected lines
before merging labels. Undo reverses the most recent saved edit. Review automatic
labels carefully, especially after a reconnect. A repeated number on another
connection does not establish identity. Use the bookmark on a line to flag it,
then filter highlights or search by name or text. Copy uses the current filter.

**Stop capture** turns off microphone input before final speech processing
and saving finish. Use **Mute microphone** to pause and resume instead.
Stop capture before generating a full result. Choose the task, language and
report model, then select **Generate from record**. Changes invalidate the old
result. Generating again can incur provider charges. Check the result against
the source, especially where a label is uncertain or capture was interrupted.
Continue in Chat uses the full report if available. Otherwise it includes the
last complete live draft and the corrected transcript. On Android, **Meeting notes** also
supports quick typed or dictated notes with a title, time markers, highlights
and action items. Draft handoff is explicit.

### Local audio and recovery

**Save microphone audio on this device** is a per-meeting choice. Online
capture still sends data to the selected services. Android microphone meetings
store encrypted blocks and partial transcription checkpoints in a local
SQLite database. Each meeting uses its own derived AES-GCM key protected by
a secret wrapped with Android Keystore. Desktop, web and older recordings use
IndexedDB with a separate non-exportable Web Crypto key per recording.
Code with access to the app's origin can still request playback. Other devices
that can read the transcript do not receive this audio. Clearing app or site
data, denied storage or insufficient space can interrupt capture or remove recordings. At 16 kHz, mono 16-bit PCM uses about 115 MB per hour
before storage overhead. Higher sample rates use proportionally more space.

To check a speaker while recording, mute the microphone and select a
transcript time. Nexa plays up to five seconds of saved audio. Unmuting
stops playback and resumes capture. After stopping, use the recording
controls or a transcript time to listen on the recording device. Seek times are approximate. Recognition delays and
network gaps can affect alignment. If the app closes unexpectedly, reopen
Live to recover completed audio chunks. Check partial recording and caption
gap indicators. Select a marked caption gap to hear the corresponding audio.
Audio that missed transcription is not automatically uploaded.
Delete audio in the local library. Deleting a record also attempts to remove
its audio on the current device. Delete copies on other devices separately.

## Connection modes

| Mode | Execution and requirements |
| --- | --- |
| Native realtime | OpenAI Live and Realtime, Gemini Live, Qwen Omni and Qwen Audio Realtime, Qwen Audio Live, Grok Voice and StepAudio Realtime on a supported provider endpoint |
| Vision plus transcription | A configured API vision model observes selected frames and streaming transcription supplies speech text |
| Summary/handoff | The observation and final summary models can be selected separately; a subscription agent can receive the record through Continue in Chat |

The voice model picker uses the saved connection's API key and endpoint to
identify compatible models. Account access is checked by the provider when
the session opens. Desktop and paired phones use the same server-side connection.
Subscription-agent logins use their own [execution path](SUBSCRIPTION_AGENTS.md).

In **Duplex models**, select the Gemini account and model and use **Test connection**.
This opens the same WebSocket and sends the same tool declarations as a call, with
the microphone and camera off. Native Live connections use the system proxy and
TLS settings used by chat. An HTTP status identifies an upgrade failure. If Google
accepts the connection and then rejects the setup, Nexa shows the model, WebSocket
close code and Google's reason when supplied. [Google WebSocket setup guide](https://aistudio.google.com/docs/live-api/get-started-websocket)

For a spoken request that needs several tools, the voice model can use each result
to choose the next lookup or action. Tools return error details so the model can
correct a failed call or ask for the missing information. A model-only turn keeps
the original spoken request available. An interruption clears it, and tools that require approval
continue to use the chat's approval flow. [Gemini Live tool calling](https://aistudio.google.com/docs/live-api/tools)

GPT-Live-1.2, GPT-Live-1.1 and GPT-Live-1 listen while speaking over an audio-only primary
WebSocket. When a chat is attached, a spoken request can start a task in that
chat through the service's session delegation. The desktop host runs the task
even when you start it in the Live workspace. Local Android chat and older
paired desktops can also return a task result through the chat composer.
[OpenAI session delegation](https://developers.openai.com/api/docs/guides/live-delegation)

The microphone keeps sending PCM during playback. OpenAI Realtime
and Gemini Live also accept visual context. [OpenAI Live WebSocket](https://developers.openai.com/api/reference/resources/live/primary-websocket)
and [Gemini Live API](https://ai.google.dev/gemini-api/docs/live).

[Gemini Live Duplex 1](https://aistudio.google.com/docs/live-api/duplex)
uses Live Interactions with a silent initial chat archive. It is optimized
for English. While muted, Nexa sends silence to keep the session connected.
The provider still bills connected time. End the call to stop it.

The player tracks audio separately from captions, following the
[OpenAI Live session guide](https://developers.openai.com/api/docs/guides/live-conversations).
Interruptions discard pending audio and report the heard position on protocols
that support it. Related implementations include
[LiveKit's playout tracking](https://github.com/livekit/agents/blob/main/livekit-agents/livekit/agents/voice/agent_activity.py)
and [Pipecat's output transport](https://github.com/pipecat-ai/pipecat/blob/main/src/pipecat/transports/base_output.py).

Qwen Audio Realtime 3.1 and 3.0 support voice conversation. Qwen Omni also accepts
camera or screen frames. Qwen3.8 Omni requires a Beijing or Singapore
workspace-specific connection. Earlier Omni models and Qwen Audio Realtime can also
use the corresponding regional DashScope endpoint. The chat picker offers
Qwen models with function calling. The older `qwen3-omni-flash-realtime-2025-09-15`
remains available for observation through the Live model field. [Qwen Omni WebSocket](https://www.alibabacloud.com/help/en/model-studio/omni-realtime-websocket-access)
and [Qwen Audio WebSocket](https://www.alibabacloud.com/help/en/model-studio/audio-realtime-websocket-access).

## Runtime contract

### Reading a session

Live separates the microphone transcript, AI observations, and capture notices.
Transcript and observation panels follow new content until the user scrolls up.
The summary has its own panel and an expandable, keyboard-accessible reading
window. Stop capture before generating a summary. Desktop and paired-phone
clients share this layout. Copy buttons export the summary as Markdown, an
individual entry as text, or a whole transcript/observation panel with timestamps
and in-progress markers. The expanded summary window has the same copy action.

### Capture a screenshot in Chat

The composer screen button captures one image and adds it to the current draft,
including before the first message and while another reply streams. Windows
offers connected monitors and application windows through Nexa's native picker;
other hosts use their system picker. The thumbnail can be removed before sending.
Capture releases its tracks immediately after the image is ready, or on cancel
or navigation. It does not create a conversation or start a model turn. The
same menu links to Live for continuous screen observation and meeting capture.

### Speaker attribution

For experimental automatic labels on desktop or a paired microphone, select
incremental analysis and configure one streaming service in desktop speech settings.
On [standalone Android](#standalone-android-meetings), configure the service on the phone.
Changing the output language does not switch services or send audio to a second region.

**Tencent Cloud · ASR V2** uses the Chinese and English speaker model.
Enter the AppID, SecretId and SecretKey of a Tencent Cloud account with ASR
enabled. The host signs the WebSocket request. Reconnects use a fresh voice ID
and do not request reusable voiceprint contexts. See the [Tencent V2 protocol](https://cloud.tencent.com/document/product/1093/131127).

**Deepgram Nova-3 · Live** reads timed words and speaker numbers from one streaming
recognizer. Confirm the [input language](https://developers.deepgram.com/docs/models-languages-overview)
for your model. Auto uses the multilingual setting, which covers a subset of
languages. Final words without a label remain unassigned. Speaker numbers are
scoped to each recognizer connection. They never become a cross-meeting identity.
See [Deepgram diarization](https://developers.deepgram.com/docs/diarization)
and the [streaming API](https://developers.deepgram.com/reference/speech-to-text/listen-streaming).
Other routes still support manual attribution in meeting mode.

| Existing route | Live speaker labels | Other capability / boundary |
| --- | --- | --- |
| OpenAI file / Live transcription / native Realtime | Not supported by the current live interfaces | The separate `gpt-4o-transcribe-diarize` file endpoint returns speaker segments; changing a Realtime model name does not enable it. [Official guide](https://developers.openai.com/api/docs/guides/speech-to-text#speaker-diarization) |
| Alibaba Qwen3 ASR / realtime ASR / Qwen Omni realtime | No supported speaker-label contract in the current adapters | Alibaba documents diarization for file transcription and offline Fun-ASR; its streaming ASR matrix marks diarization unsupported. [Model matrix](https://help.aliyun.com/en/model-studio/asr-model/) |
| Gemini Live | No speaker labels from Nexa's input transcription adapter | Google's live transcription guide directs diarization to its non-streaming endpoint. [Live transcription](https://ai.google.dev/gemini-api/docs/live-api/live-transcribe) |
| Groq Whisper | No live adapter or documented speaker-label option in the current file API | Word/segment timestamps are not speaker IDs. [Speech API](https://console.groq.com/docs/speech-to-text) |
| SiliconFlow SenseVoice / TeleSpeech | No live adapter or speaker metadata in the documented endpoint | Its response is a text string. [Transcription API](https://docs.siliconflow.cn/docs/api/audio-transcriptions-post) |
| Local Candle Whisper | No speaker model in Nexa's implementation | Speech recognition alone does not perform diarization. |
| Local sherpa SenseVoice / Zipformer | No speaker model in Nexa's adapters | Upstream offers a separate pipeline needing segmentation and embedding models. [Speaker diarization](https://k2-fsa.github.io/sherpa/onnx/speaker-diarization/index.html) |
| Custom OpenAI-compatible transcription | Provider capability unknown; Nexa accepts final text only | HTTP transcription compatibility does not establish live speaker-label support. |

The [core Live manager](../../crates/core/src/live_analysis/mod.rs) owns session
state, input bounds, observations, and lifecycle. Desktop and paired clients
use the desktop host. Standalone Android runs that manager on the phone.

- Input is submitted to the model only after it reports ready.
- Audio is queued within explicit bounds. Remote acknowledgements can be in
  flight concurrently while preserving ordered delivery; they are not a reason
  to retain unbounded audio.
- Pending frames are replaceable: a newer frame supersedes stale work instead
  of growing a backlog.
- Paired capture pauses during transport loss. Reconnection can resume the same
  session within its lease; expiration ends that capture session and requires
  a new start. Interruptions remain visible in the observation record.
- On desktop, navigating away from Live keeps the current session running. A
  persistent banner provides Return to Live and Stop. Use Stop to end sharing;
  closing the app ends the session. Browser route unmount, device revocation
  and capture failure still release their acquired resources. Cleanup also covers
  inputs acquired while an asynchronous start is pending.
- Connection, model, protocol/endpoint, purpose, microphone and interval settings
  are remembered per host. Source selection and capture/control permissions are
  never restored automatically after restart.
- Active snapshots hold up to 160 recent entries. The host journals entry
  revisions separately in SQLite. Stopping drains pending speech and flushes
  journaled updates. Reopening an archived record loads the available history.
  Long reports use bounded batches, each with a separate model deadline.
  Previously omitted entries in older records cannot be reconstructed.
- The host saves text and corrections. Optional audio is stored separately on
  the device that captured it. Temporary processing buffers and provider
  retention are independent of this setting.

## Troubleshooting and verification

| Symptom | Next check |
| --- | --- |
| No microphone permission | Check browser/OS permission and trusted HTTPS/localhost context |
| No suitable connection | Configure the actual native protocol or a vision model plus streaming speech recognition |
| Capture ends after switching networks | Check lease expiry and desktop availability, then start a new session if recovery expired |
| Missing observations | Inspect interruption/truncation markers and provider capability before treating a summary as complete |

Implementation: [desktop commands](../../apps/desktop/src-tauri/src/commands/live.rs),
[native protocol normalization](../../crates/core/src/live_analysis/protocol.rs),
[desktop/phone transport interfaces](../../apps/desktop/src/features/live/liveTransport.ts),
and [composer speech projection](../../apps/desktop/src/features/voice/voiceDraftProjection.ts).

Contract tests include [core Live tests](../../crates/core/src/live_analysis/tests.rs)
and [audio delivery tests](../../apps/desktop/tests/live-delivery.test.ts).
Native microphone quality, physical phone browser support, and live provider
entitlement require separate acceptance; mocked transport tests cannot prove them.
