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
stores an encrypted credential for voice independently of the text agent. For
Qwen, choose the region or enter the HTTPS compatible-mode URL from the
official workspace. **Test Connection** performs the provider handshake with
the selected model and tool schema. It sends no recorded audio or video. A
paired phone uses connections stored on the desktop. Local Android chat uses
connections stored on the phone. Both prefer the saved voice choice and can
automatically match a compatible account when that choice is unavailable.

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
microphone. Choose a camera or screen from **Take screenshot** before starting
a video-capable call. On a phone, open that menu from the attachment controls.
The standalone phone stores its default under **Settings → Duplex voice models**.

Replies play automatically. Speak during a reply to interrupt. **Mute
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

For longer requests, voice can start the selected chat agent and announce its
run ID, approval requests and completion while you continue speaking.

Select **End voice chat** to hang up. Nexa stops the microphone, playback, and
any visual sharing. The chat shows **Voice chat ended** and keeps the transcript
from the last call. Completed turns are saved during the call. Select
**Start voice chat again** in the same chat to reuse its voice settings and
restore context from its saved messages, available summary and task results.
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

## Connection modes

| Mode | Execution and requirements |
| --- | --- |
| Native realtime | OpenAI Live and Realtime, Gemini Live, Qwen Omni and Qwen Audio Realtime, and Qwen Audio 3.1 Live on a supported provider endpoint |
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

GPT-Live-1.1 and GPT-Live-1 listen while speaking over an audio-only primary
WebSocket. When a chat is attached, a spoken request can start a task in that
chat through the service's session delegation. The desktop host runs the task
even when you start it in the Live workspace. Local Android chat and older
paired desktops can also return a task result through the chat composer.
[OpenAI session delegation](https://developers.openai.com/api/docs/guides/live-delegation)

The microphone keeps sending PCM during playback. OpenAI Realtime
and Gemini Live also accept visual context. [OpenAI Live WebSocket](https://developers.openai.com/api/reference/resources/live/primary-websocket)
and [Gemini Live API](https://ai.google.dev/gemini-api/docs/live).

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

### Speaker attribution (verified 2026-09-13)

The current Nexa speech adapters do **not** provide live speaker diarization.
Utterance IDs identify transcript segments, not people. Nexa does not infer
speaker numbers or identities from wording or AI observations.

This distinction applies to the current presets in
[the speech catalog](../../shared/stt-provider-presets.json), plus native Live.
A text-model integration does not imply access to a company's separate speech
products.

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

Reliable live attribution needs a dedicated streaming diarization adapter or a
local segmentation/embedding pipeline. It must carry session-scoped speaker IDs
and timestamps through events, reconnects, archives, summaries, and remote
clients, and retain unknown/overlapping voices explicitly. Real multi-speaker
audio must validate it before release; offline diarization is not a substitute.

The [core Live manager](../../crates/core/src/live_analysis/mod.rs) owns session
state, input bounds, observations, and lifecycle. Desktop and phone frontends
use transport adapters to reach the same desktop-hosted service.

- Input is submitted to the model only after it reports ready.
- Audio is queued within explicit bounds. Remote acknowledgements can be in
  flight concurrently while preserving ordered delivery; they are not a reason
  to retain unbounded audio.
- Pending frames are replaceable: a newer frame supersedes stale work instead
  of growing a backlog.
- Capture pauses during transport loss. Reconnection can resume the same
  session within its lease; expiration ends that capture session and requires
  a new start. Interruptions remain visible in the observation record.
- On desktop, navigating away from Live keeps the current session running. A
  persistent banner provides Return to Live and Stop. Use Stop to end sharing;
  closing the app ends the session. Browser/phone route unmount, device revocation
  and capture failure still release their acquired resources. Cleanup also covers
  inputs acquired while an asynchronous start is pending.
- Connection, model, protocol/endpoint, purpose, microphone and interval settings
  are remembered per host. Source selection and capture/control permissions are
  never restored automatically after restart.
- Stop persists bounded text observations and summaries, not raw audio/video.
  Records retain at most 160 entries of at most 8,000 characters each and report
  omitted older entries. Summaries must account for gaps and truncation.

Transient frames and audio still travel to the selected provider when its mode
uses them. Text-only local persistence is not a claim that no media left the
device or that the external provider has the same retention policy.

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
