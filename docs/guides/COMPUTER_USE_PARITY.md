# Computer Use capability review

[Documentation](../README.md) / [Computer Use](COMPUTER_USE.md)

## Fast mode design review, December 24, 2026

[OpenAI describes Skydive](https://openai.com/index/meet-skydive/) as a
continuous audiovisual inference system. Nexa can stream frames to a compatible
voice endpoint, sample images for a vision model, or use ordinary tool calls
with post-action evidence. A chat endpoint's latency and context window still
govern its speed. The following implementation choices also apply to Standard.

| Question | Implementations reviewed | Nexa decision |
| --- | --- | --- |
| When should a screen reach the model? | [Freefall](https://github.com/walidboulanouar/freefall/blob/88520b21c6afdb85ad616d3486ca6cf988a40eeb/app/Sources/FreefallClient/FrameGate.swift#L4-L57) explains why sparse samples can miss text. [MiniSkydive](https://github.com/MiG-NJU/MiniSkydive/blob/71742efba690059208d39fcbf070f58c3f7e0af2/src/skydive_agent/agent/runtime.py#L707-L740) compares encoded frames. [Valen](https://github.com/Valen-Team/open-skydive/blob/52e78fef45a4aafe35f137cf60fb84a0a8ff514a/desktop/visual-stream.mjs#L111-L172) checks capture generation and freshness. | Start immediately after readiness. Compare encoded screen bytes, recheck connection ownership after each asynchronous read, periodically refresh a static screen and let the newest frame replace queued work. Keep window and tab input tokens separate from Live. [Sender](../../apps/desktop/src/features/live/captureVideoFrame.ts) · [Host](../../crates/core/src/live_analysis/mod.rs) |
| How much context should survive? | [Hermes](https://github.com/NousResearch/hermes-agent/blob/a223631c1d15aa3224aebdb64eb627aaaf1b00c9/tools/computer_use/tool.py#L1497-L1546) addresses repeated screens and auxiliary vision. [Browser Use](https://github.com/browser-use/browser-use/blob/68dd14f0b5203a086dac0f50acee6b3322e4bd7f/browser_use/agent/loop.py#L88-L96) considers the effect of historical image removal on caching. [Codex](https://github.com/openai/codex/blob/c958862a7e88a64c8d3e5854a85a870d8fde3d0f/codex-rs/core/src/tools/handlers/view_image.rs#L196-L214) resolves image detail against model support. | Keep the newest complete observation. Retire old model-only screens and their text interpretations by assistant round. Preserve file evidence, user uploads and multi-image groups. Live gets whole controls within its smaller response envelope. [Tool dispatch](../../crates/core/src/agent/tool_dispatch.rs) |
| Which control should receive input? | [UI-TARS](https://github.com/bytedance/UI-TARS-desktop/blob/3ac2cb8d946d78d5ff92ad17b318eaafa18c178c/multimodal/agent-tars/core/src/environments/local/browser/browser-control-strategies/browser-hybrid-strategy.ts) combines DOM and visual targeting. [Agent S](https://github.com/simular-ai/Agent-S/blob/ddf7faad737160c3656a11ce447aae2040a99087/gui_agents/s3/agents/grounding.py#L229-L255) separates coordinate grounding. [UFO](https://github.com/microsoft/UFO/blob/eae3c0a8d168c47cb10df0652e293e092eda1078/ufo/automator/ui_control/control_filter.py) filters accessibility candidates. | Prefer a current ref. Map explicit image or normalized browser points at the host using the captured viewport. Recheck hit target, identity and user ownership. A visible guide cannot activate a control. [Tab runtime](../../apps/desktop/src-tauri/src/browser/interaction_runtime.js) · [Windows control](../../crates/core/src/tools/computer_use_tool/windows.rs) |
| What happens when a user interrupts? | [MiniSkydive](https://github.com/MiG-NJU/MiniSkydive/blob/71742efba690059208d39fcbf070f58c3f7e0af2/src/skydive_agent/agent/runtime.py#L557-L594) handles interruptions. [Freefall for Windows](https://github.com/helihui/freefall-win/blob/40b9f8e084f84ab498eb65a51ba672bb65593c8a/freefall_win/ui/overlay.py) separates guidance from execution. [Haarness](https://github.com/haarness/haarness/blob/49f3e51fa99362917720e97fa49430f33dac115f/crates/haarness-computer/src/tools.rs#L1344-L1388) ties observations to an active lease. | Serialize direct voice controls. Interrupt the pending call on a speech interruption. Keep an uncertain effect pending until the original target is checked. Show recent gesture icons without typed content. [Voice loop](../../crates/core/src/live_analysis/native.rs) · [Stop panel](../../apps/desktop/src-tauri/src/desktop_control_status.rs) |

Retry and Resume have separate identities. [Pi](https://github.com/earendil-works/pi/blob/a6f957f279b5ae6285b0e72070719d962ba17c20/packages/agent/src/agent-loop.ts#L208-L221)
rechecks steering after long preparation. [DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness/blob/e018ed8b99eca2bef24dcd5299146e4e9ab002c4/packages/core/agent-loop/src/inbox.ts#L159-L180)
tracks consumed inputs. [Zed](https://github.com/zed-industries/zed/blob/61d40031a8a0ff4e5ed3cdecdcdc406c4a4336c5/crates/acp_thread/src/acp_thread.rs#L8499)
handles ACP rewinds and [Hermes](https://github.com/NousResearch/hermes-agent/blob/a223631c1d15aa3224aebdb64eb627aaaf1b00c9/gateway/session_retry_admission.py)
separates retry admission. Nexa checks the replacement range and commits the
new turn in one transaction. A phone retry identifies the source run so that
a lost acknowledgement cannot repeat the replacement.

### Interaction and model requirements

[Skydive's user guide](https://help.openai.com/en/articles/20001745-using-skydive-on-mac-and-windows)
describes typing mid-task, a movable bar, voice, visual annotations, custom
instructions and stopping. These are useful interaction tests. Its continuous
model, service latency and billing are specific to that service.

| Interaction | Implementation evidence | Nexa behavior and boundary |
| --- | --- | --- |
| A small control stays on screen | [MiniSkydive's adaptive bar](https://github.com/MiG-NJU/MiniSkydive/blob/71742efba690059208d39fcbf070f58c3f7e0af2/app/Sources/MiniSkydiveApp/FloatingCompanionView.swift#L71-L126) measures its changing height. [Freefall's overlay](https://github.com/walidboulanouar/freefall/blob/88520b21c6afdb85ad616d3486ca6cf988a40eeb/app/Sources/FreefallClient/UI/Overlay.swift#L54-L118) separates the character, message and controls. | A one-line editor opens below the top edge. The selected desktop pet can reflect task state. Replies, approvals and controls expand as needed. The chat owns the credentials and capture. Private display updates use a channel bound to the local webview. [Bar](../../apps/desktop/src/features/computerUse/ComputerUsePanel.tsx) · [Window](../../apps/desktop/src-tauri/src/desktop_control_status/panel.rs) |
| Speech or typing with a chat model | [Freefall's ordinary and Live routes](https://github.com/walidboulanouar/freefall/blob/88520b21c6afdb85ad616d3486ca6cf988a40eeb/README.md) and [Codex's realtime loop](https://github.com/openai/codex/blob/main/codex-rs/core/src/realtime_conversation.rs) separate audio, text and tool work. | Dictation supplies one final transcript. The user can review it or enable sending after speech and a pause. Partial hypotheses cannot issue commands. A supported Live session accepts text while muted. Ordinary models act after receiving the request. Acting before the utterance ends depends on the live provider. [Recorder](../../apps/desktop/src/features/computerUse/usePanelDictation.ts) · [Controller](../../apps/desktop/src/features/computerUse/ComputerUseController.tsx) |
| A small text model selects a visible control | [Playwright MCP snapshots](https://github.com/microsoft/playwright.dev/blob/main/mcp/snapshots.mdx) and [BrowserGym's action space](https://github.com/ServiceNow/BrowserGym/blob/main/docs/src/core/action_space.rst) describe acting by short element references. | Fast can offer a short ID after one successful tab, window or phone observation. A sealed single call expands before approval. Raw provider replay keeps the original sample. No lookup by label, stale ID, alternate app or free-form answer is available. [Binding](../../crates/core/src/agent/observed_controls.rs) · [Agent test](../../crates/core/src/agent/tests/observed_control.rs) |
| Abort a launch before the first reply | [MiniSkydive's interruption handling](https://github.com/MiG-NJU/MiniSkydive/blob/71742efba690059208d39fcbf070f58c3f7e0af2/src/skydive_agent/agent/runtime.py#L557-L594) and [Freefall's stop controls](https://github.com/walidboulanouar/freefall/security) make cancellation available during work. | The bar can abort creation before sending. After sending it targets the exact launch key, then the confirmed run if the first lookup missed. Another chat's active desktop session retains a separate Stop. [Launch](../../apps/desktop/src/lib/useAgentStream.ts) · [UI tests](../../apps/desktop/e2e/chat-steering.spec.ts) |

### Non-duplex calibration

The reference implementations vary in how they read the screen.
[Freefall](https://github.com/walidboulanouar/freefall) resolves controls
through accessibility before visual grounding. [Microsoft UFO](https://github.com/microsoft/UFO/blob/main/documents/docs/ufo2/core_features/control_detection/overview.md)
supports UI Automation, visual detection and a combination.
[UI-TARS](https://github.com/bytedance/UI-TARS/blob/main/codes/ui_tars/prompt.py)
and [MiniSkydive's control plugin](https://github.com/MiG-NJU/MiniSkydive/blob/main/plugin/skydive-computer-use/skills/skydive-computer-use/SKILL.md)
can work from screenshots. [Valen](https://github.com/Valen-Team/open-skydive/blob/main/docs/benchmark.md)
compares an OCR plus text-model route with a model that accepts pixels.
Nexa preserves the native image route and skips automatic secondary image
processing for eligible, named controls on a text-only route. When a visual
question needs the rest of the image, the user's image policy still applies.
[Vision routing](../../crates/core/src/vision_router/classifier.rs) · [Tool results](../../crates/core/src/agent/tool_dispatch.rs)

Screen understanding, speech and interruption are separate capabilities. The
following source checks help distinguish what can be implemented in the host
from what depends on a particular trained model or transport.

| Implementation | Behavior checked in source | Consequence for Nexa |
| --- | --- | --- |
| [OpenSky](https://github.com/saadkamal/opensky/blob/20b21ac1b82d2a05b92a70ff3d1d26b76f81ac3a/app/gemini.js#L383-L405) | A [matching OCR label](https://github.com/saadkamal/opensky/blob/20b21ac1b82d2a05b92a70ff3d1d26b76f81ac3a/app/gemini.js#L555-L568) can refine a pointer or highlight. [Chat models](https://github.com/saadkamal/opensky/blob/20b21ac1b82d2a05b92a70ff3d1d26b76f81ac3a/app/chat-completions.js#L158-L177) can receive images directly. | Keep OCR optional. An OCR label cannot confer input authority. |
| [DeskDive](https://github.com/lymvista/DeskDive/blob/0baa3fe55e14b1707b11973ef3cca96ea41c6b5a/src/models/routing.rs#L724-L756) and [DiveMakeup](https://github.com/web-casa/divemakeup/blob/4241d9255f8bfbc97f3abdc9b57f09b711dd5395/internal/engine/classic/providers.go#L688-L725) | Transcription, planning and targeting can take different routes. The Classic provider handles image-capable and text-only calls separately. | Dictation can feed an ordinary chat. The host retains approvals and limits the images sent to each route. |
| [localdive](https://github.com/EschatiaLabs/localdive/blob/d7b161f789077078527242b2f942d705ac7f26b2/src/localdive/session/duplex.py#L452-L554) and [Oxidive](https://github.com/nhtera/oxidive/blob/fc28f2787a0904b9e82238cf23cb31ff64740a4c/core/src/engine.rs#L4691-L4738) | A stop can be recognized in a partial transcript. More speculative actions require additional checks and restrictions. | A standalone addressed stop can cancel hands-free dictation and its own run early. Only a final transcript may start an action. |
| [iCode Dive](https://github.com/icodehq/icode-dive/blob/519717061c2f8e941ddf4bcd544c2bb482f7e14f/desktop/src/renderer/live/liveController.ts#L470-L498) and [DiveMakeup's bar](https://github.com/web-casa/divemakeup/blob/4241d9255f8bfbc97f3abdc9b57f09b711dd5395/internal/ui/livebar.go#L466-L490) | An interruption belongs to a specific exchange. [iCode uses a realtime service](https://github.com/icodehq/icode-dive/blob/519717061c2f8e941ddf4bcd544c2bb482f7e14f/sidecar/internal/service/service.go#L38-L43). | The bar separates live speech, the current reply and a typed draft. Retired captions cannot overwrite a correction. |
| [NanoSkydive](https://github.com/TianyuCodings/NanoSkydive/blob/2b945f06a3acd4b567d4beb5f7590cbd526807ac/nano.py#L358-L405), [SkyDuplex](https://github.com/lose4578/skyduplex/blob/2acfc179dca7a5f73ee80f2c3b89018030367fea/src/skydive/mac/voice.py#L691-L738) and [Skydive-Neo](https://arxiv.org/html/2612.36607v1#S3) | Streaming actions, streaming visual observations with separate speech recognition, and jointly processing audio and images have different timing. | Do not infer the ability to act mid-utterance from tool calling, vision support or low latency alone. |

### Small-model trials

A local CPU run used [Qwen3-0.6B Q8_0](https://huggingface.co/Qwen/Qwen3-0.6B-GGUF/tree/23749fefcc72300e3a2ad315e1317431b06b590a)
with [llama.cpp function calling](https://github.com/ggml-org/llama.cpp/blob/master/docs/function-calling.md),
reasoning off and temperature zero. A disposable Chromium page exposed three
or four real buttons per trial through Nexa's interaction runtime. The model
received their structured descriptions, no pixels or audio. The test checked
the requested control and action before delivering input, then read the
page's own click record and result.

| Fixture | Correct action and exact binding | Observed result |
| --- | --- | --- |
| Original full-target prompt | 0 of 4 | The action verbs were correct. Every response omitted the observation ID. No incomplete action ran. |
| Short control IDs in the page data with full browser parameters available | 4 of 4 | One click each on Calendar, Save draft and a Chinese preview control. Highlighting New note produced zero clicks. |

In a separate run, the same local model supplied the choice inside Nexa's
agent loop. A three-button test adapter generated a new reference on each
attempt. Five of five attempts triggered exactly one approval and one Calendar
click. The test failed on any attempt to call an image processor. The checked-in
regression uses a deterministic provider for the same approval and replay path.

An expanded browser exercise with four to twelve controls per page used
English, Chinese, French and Japanese labels. The compact text projection
and a local test driver delivered seven correct single clicks in eight trials.
For “Next page” the model proposed navigating to an invented address. That
response lacked the required target and the driver sent no input. A separate
wording experiment still failed on English and Chinese pagination. These
small, single-step exercises do not predict success on an arbitrary site, a
long task, a live voice call or a different model.

Across 35 adapter combinations and three provider projections, the compact
Fast descriptions preserved structural constraints after removing annotations
and repeated identical alternatives. For the Windows browser, native window
with OCR and paired phone together, the local OpenAI-compatible object-root
declaration fell from 3,326 to 2,359 o200k_base tokens at this measurement.
Adding the same guide label and explicit image-analysis fields to the saved
projections yields 3,400 and 2,433 tokens respectively. Both counts measure
one tools payload before the observation-specific short references.
It excludes images, page data, reasoning, model output and cache discounts.

### Local measurements

An offline fixture with 180 visible and offscreen buttons changed its heading
before each pair of checks. Each engine ran 15 pairs at a 1280 × 800 viewport
with 1.25 device scale. The table reports one serialized result and the median
page-side call plus serialization time after three warmups on Windows.

| Engine | Full DOM observation without coordinate grid | Settle probe |
| --- | --- | --- |
| Chromium | 95,594 bytes, 21.7 ms | 102 bytes, 8.5 ms |
| Playwright WebKit | 96,319 bytes, 50 ms | 102 bytes, 26 ms |

Both paths yielded matching URL, content fingerprint and user epoch for
each pair. The guide caused zero clicks, disappeared after target removal and
rejected a covered target. The measurements exclude inference, native screen
capture and network latency. A settle probe cannot authorize input or replace
the final screenshot. [Browser exercises](../../apps/desktop/e2e/browser-agent-interaction-runtime.spec.ts)

At 150% desktop scaling, a separate WinForms fixture observed a 73 × 73
physical-pixel guide at (1230, 787). The system pointer stayed at (1088, 919)
while the guide was present. The subsequent click reached (1230, 787).
The native inventory also dropped duplicate tokens and JSON indentation.
For synthetic inventories of 1, 5, 20 and 50 windows, the same fields used
187, 383, 1,118 and 2,588 tokens with o200k_base, down from 304, 608, 1,748
and 4,028. This measures only inventory text. Frequent visual calls can raise
total cost even when individual responses are smaller.

## DeepSeek Harness comparison, December 14, 2026

The [Harness Windows driver](https://github.com/deepseek-ai/deepseek-harness/blob/5cbf6b8d614020bb10f4c1343b0f26c61a40767f/packages/computer-use/cua-windows/native/entry/Accessibility.cs#L23-L78)
binds accessibility elements to a traversal and rechecks the window.
Its [operation preparation](https://github.com/deepseek-ai/deepseek-harness/blob/5cbf6b8d614020bb10f4c1343b0f26c61a40767f/packages/computer-use/cua-windows/native/entry/OperationPrepare.cs#L43-L54)
also checks the pixel rectangle and display scale before input. Nexa now
includes window DPI in the same checks as geometry. If pixels change while
Windows enumerates controls, Nexa discards those mappings and can use the
verification frame for one more read of the same window. A second mismatch
keeps the screenshot without actionable elements. Only observation can repeat.
The existing input monitor, foreground checks and post-action verification
still apply. See [Windows observation and control](../../crates/core/src/tools/computer_use_tool/windows.rs).

An isolated Windows fixture reproduced an extra source of false changes.
The same window yielded an initial 640 × 330 texture, then a 626 × 323 visible
frame. The first texture had transparent padding along the right and bottom.
The [capture adapter](../../crates/core/src/tools/computer_use_tool/windows/capture.rs)
now trims only zero-filled padding when the texture matches the full
[window rectangle](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowrect)
and the visible dimensions are smaller. Other mismatches still invalidate raw
coordinates. This keeps the initial observation, the wait probe and the
action readback in the same coordinate space.

Harness [returns tool evidence under its call ID](https://github.com/deepseek-ai/deepseek-harness/blob/5cbf6b8d614020bb10f4c1343b0f26c61a40767f/packages/llm/llm-deepseek/src/serialize.ts#L117-L143).
For DeepSeek Flash, Nexa now sends each marked screenshot and description with
the matching [Responses function output](https://api-docs.deepseek.com/guides/responses_api/#image-input).
This preserves attribution when several windows return images out of order.
User uploads and unmatched evidence stay in the original message. Nexa uses
its existing computer tools, permissions and coordinate conventions.

On November 14, 2026, we compared the Windows window API and browser contracts in the local reference archive with Nexa desktop 0.19.9 and Android 0.3.9 (baseline `b28b5d74`). The following differences are tied to that baseline so the review can be repeated against another release.

## What an agent could do in those releases

| Task | Behavior found in Nexa source | Reference and implementation |
| --- | --- | --- |
| Choose a target | The built-in skill uses the session's advertised window and browser actions. Windows inventory can be filtered and paged. A window capture uses a token from the page containing that window. Installed-app discovery and approved launch use `desktop_automation`. The Browser Workspace uses its own session and tab identities. | Reference window API and guidance. [Skill](../../crates/core/assets/skills/computer-use/SKILL.md), [public action routing](../../crates/core/src/tools/unified_control.rs), [app catalog](../../crates/core/src/tools/desktop_app_catalog.rs) |
| Observe an obscured window | The native adapter captures the selected window with Windows Graphics Capture and has a same-window PrintWindow fallback. Model-image pixels map to physical frame bounds. The reference window API can return transient images with their origins and stacking order. Its unified Windows screenshot wrapper accepts one region and reports an error for multiple regions. Nexa returns one target image and can identify the owner of a closed modal. A separately hosted menu can require another window observation. | Reference API types `WindowState` and `Screenshot`, and unified client notes listed below. [Capture backends](../../crates/core/src/tools/computer_use_tool/windows/capture.rs), [capture and modal-owner receipts](../../crates/core/src/tools/computer_use_tool.rs) |
| Read document context | The Windows projection exposes element labels, focus, value, selected state and control bounds. A selected list item and a range of selected text are distinct. At baseline the agent could receive the former and could not request the text range selected inside a rich editor. The reference exposes optional document text and selected text. | Reference API type `AccessibilityState`. [Element projection](../../crates/core/src/tools/computer_use_tool/windows.rs), [Microsoft UI Automation text ranges](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nn-uiautomationclient-iuiautomationtextpattern) |
| Apply input and verify a result | The Windows adapter can click, drag, scroll, press keys, type, invoke a control and set a value. Semantic invocation chooses a supported pattern. The reference also exposes named secondary actions such as Expand and Collapse. The Nexa receipt records input delivery, changed evidence and verification of the requested condition separately. A post-action capture can be reused for the next decision. | Reference window API and act-and-refresh guidance. [Windows actions](../../crates/core/src/tools/computer_use_tool/windows.rs), [shared receipt](../../crates/core/src/observed_interaction.rs) |
| Interrupt or take over | The native Stop control and physical Escape apply to the Windows work owned by that turn. Other turns and chat can continue. Browser Workspace has a separate control lease. User takeover or workspace collapse invalidates the page action. The native Stop token is checked by the Windows adapters and desktop approval callback. The reference also documents browser interruption separately. | Windows guidance and browser interruption contract. [Input monitor](../../crates/core/src/tools/computer_input.rs), [desktop Stop](../../apps/desktop/src-tauri/src/desktop_control_status.rs), [approval callback](../../apps/desktop/src-tauri/src/desktop_agent_session/dependencies.rs), [browser lease](../../apps/desktop/src-tauri/src/browser/state.rs) |
| Follow the pointer | Windows desktop control uses the system cursor. The Browser Workspace displays a tab-local cursor by default and supports explicit system pointer input on Windows. The browser verifies tab bounds and hit targets before native input. Switching windows pauses foreground input. Explicit background actions use the visible selected tab. | [Windows mouse delivery](../../crates/core/src/tools/computer_use_tool/windows.rs), [WebView2 pointer delivery](../../apps/desktop/src-tauri/src/browser/system_pointer.rs) |
| Operate a phone or another computer | A paired phone can view a selected display or window. Windows application windows support separately enabled control. To operate Android apps, Nexa uses `phone_control` with the device, package and current observation. Android 11+ captures mask pixels outside the app and keyboard regions. macOS/Linux native app-window control and iOS cross-app input are absent. Browser support is provided by the separate WebView backend. | [Screen grants](../../apps/desktop/src-tauri/src/remote_screen.rs), [Android input](../../crates/core/src/tools/phone_control_tool.rs), [Android capture](../../apps/mobile/src-tauri/gen/android/app/src/main/java/com/nexa/mobile/PhoneScreenCapture.kt), [platform support](remote-access.md#paired-screens) |

## Gaps with operational consequences

1. **Idle and superseded Windows observations.** The baseline advertised a 30-minute lifetime. It removed expired entries when inserting a new one. An idle store could still find an expired token for readback, approval or control. A newer capture of the same window also left earlier, unused captures eligible for input, subject to live target checks. Tests for a fix should distinguish an input token from a consumed token used to request fresh evidence and preserve independent windows, conversations and paged inventories. [Observation store and admission](../../crates/core/src/tools/computer_use_tool.rs), [existing receipt tests](../../crates/core/src/tools/computer_use_tool/tests.rs)
2. **Incomplete accessibility searches.** Both the observation and live target resolver requested a full descendant cache before applying local scan limits. The resolver inspected up to 2,000 entries and could treat a match in that prefix as unique without checking the rest. In a large grid this costs provider work and can hide duplicate targets. A bounded walk should report partial coverage and preserve proof of target identity on the action path. [Windows observation and resolution](../../crates/core/src/tools/computer_use_tool/windows.rs), [Microsoft element retrieval guidance](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-obtainingelements)
3. **Physical-input monitor unavailable.** The baseline reported monitor availability and detected a change in its generation. When a monitor remained unavailable throughout observation and action, input could continue with instantaneous checks and the Stop control, without a retained history of user takeover or physical Escape. The reference window helper rejects guarded input in this state. Observation can remain available while the monitor recovers. [Monitor capabilities](../../crates/core/src/tools/computer_input.rs), [commit-time checks](../../crates/core/src/tools/computer_use_tool.rs)
4. **Rich text and popup evidence.** Document ranges, selected text and a separately rendered popup each need explicit source identity. Capturing text for every control or reading pixels outside a shared window could disclose unrelated content. Representative acceptance cases are a focused rich editor with a selection, a password editor, an owned transient and an overlapping unrelated window. [Windows observation](../../crates/core/src/tools/computer_use_tool/windows.rs), [paired-window grant](../../apps/desktop/src-tauri/src/remote_screen.rs)
5. **What the model receives.** The internal model received a bounded projection of complete Windows controls. External agents received the display summary from the shared dispatcher, losing semantic element IDs and state even when the window capture held them. Separately, large Android node arrays went through generic text truncation, which could split JSON between nodes. Both paths need the same observation handles and explicit omission information as their source, within the model's budget. [Tool dispatcher](../../crates/core/src/agent/tool_dispatch.rs), [external callbacks](../../crates/core/src/agent/external_tools.rs), [interactive projection](../../crates/core/src/agent/tool_scheduler/interactive_context.rs), [phone result](../../crates/core/src/tools/phone_control_tool.rs)

## Changes following the baseline review

- Window observations check their lifetime at read, approval and dispatch. A newer capture of the same window supersedes earlier input tokens independently of callback completion order. An unexpired historical token can still identify the window for a fresh observation. [Observation store](../../crates/core/src/tools/computer_use_tool.rs)
- Window observation and semantic target resolution walk the control view incrementally. When the walk ends early, observation reports incomplete coverage and a semantic input cannot rely on an unproven unique match. Native input requires a working physical-input monitor. Approved observation remains available during monitor recovery. [Windows implementation](../../crates/core/src/tools/computer_use_tool/windows.rs)
- A Windows observation can request bounded selection or visible text from an editor or document through UI Automation. The evidence identifies its source element. Actual availability depends on the application's text provider. [Computer Use guide](COMPUTER_USE.md)
- The live external-agent callback now receives the model-facing observation text. The desktop transcript and duplicate-call receipt retain their display summary. Large Android results preserve complete node IDs, native sensitivity flags and an explicit count of nodes omitted from model context. [External callbacks](../../crates/core/src/agent/external_tools.rs), [context projection](../../crates/core/src/agent/tool_scheduler/interactive_context.rs)
- Windows now supports explicit Expand and Collapse through the observed control's pattern. The parent and its native Win32 popup menus can be observed together and an observed menu item can be clicked with parent readback. Other independently hosted custom popup windows depend on their accessibility and ownership contracts. Native macOS and Linux app-window control and iOS cross-app input remain platform differences. [Windows controls and menu targeting](COMPUTER_USE.md#coordinates-and-recovery)

The Windows acceptance test exercised a real WPF text editor and password field.
It read the fixture's selected substring and visible text through the window
capture path. A native Win32 EDIT control tested on this machine did not expose
TextPattern. Applications that only expose ValuePattern still return their
existing value evidence. [Native fixtures](../../crates/core/src/tools/computer_use_tool/windows.rs)

## Evidence and replay

Reference archive locations below are relative to its root. The bundled API and skill describe what a client can request. The reverse-engineering reports describe a particular build. The fixture implements selected behaviors independently.

- `agent-desktop/evidence/docs/computer-use/` contains the window skill plus `docs/api.md`, `docs/guidance.md` and `docs/confirmations.md`. The last file records the reference product's approval policy. Nexa has its own admission and permission scopes.
- `agent-desktop/evidence/docs/cua/cua-repl/instructions/windows/` describes the unified client. `agent-desktop/evidence/docs/cua/docs/tinysky-alt-core-cua-repl.md` records the single-region screenshot restriction and platform-specific action support. `agent-desktop/evidence/docs/browser/docs/browser-control-interruption.md` covers browser user takeover.
- `AgentShell-Agent-全量逆向-ComputerUse-Skills-Cursor-换肤.md` §§3–5 covers skill discovery, window control and cursor feedback. §9 records limits on helper selection and cursor evidence. The two supporting reports are `agent-desktop/evidence/REPORT-v3-agent-desktop-deep-anonymized.md` §§3–5 and `agent-desktop/evidence/REPORT-agent-desktop-computer-use-browser-use.md` §§2–3. Application skins and document templates in §6 serve a separate purpose.
- In `sky-cursor-lab`, `lib/helper-io.mjs` models target revisions and bounds, and `lib/arrival-bridge.mjs` models visible-tab arrival. Running `npm test` in the fixture directory for this review passed all 92 tests.
- Five existing Edge browser tests passed against Nexa's production page script. They exercised capture without decoration, pointer presentation, nested capture cleanup, click delivery and drag with takeover. This exercises the page script in a browser. It supplies no measurement of native desktop latency or Android device behavior. [Browser tests](../../apps/desktop/e2e/browser-agent-interaction-runtime.spec.ts)

## Waiting for a native window across multiple agent steps

On November 29, 2026, we compared Nexa at `6d089caf` with the source revisions linked below. The local run exercised Windows. macOS and Linux findings come from the adapter source.

| Project | Behavior relevant to Nexa |
| --- | --- |
| cc-haha on desktop | Windows verifies the target before and after its bounded UI Automation walk. macOS retries a transient live accessibility read within the original deadline. Linux selects a window-specific X11 capture or a consented Wayland portal capture. An exact window request on Wayland returns an error. [Windows target and walk](https://github.com/NanmiCoder/cc-haha/blob/b374c9ef2628844ce8d283eb38b6bc07972a2bab/native/agent-desktop/crates/windows/src/tree/observe.rs#L46-L69) · [Windows readback](https://github.com/NanmiCoder/cc-haha/blob/b374c9ef2628844ce8d283eb38b6bc07972a2bab/native/agent-desktop/crates/windows/src/tree/observe.rs#L97-L105) · [macOS AX recovery](https://github.com/NanmiCoder/cc-haha/blob/b374c9ef2628844ce8d283eb38b6bc07972a2bab/native/agent-desktop/crates/macos/src/actions/post_state.rs#L54-L94) · [Linux capture routing](https://github.com/NanmiCoder/cc-haha/blob/b374c9ef2628844ce8d283eb38b6bc07972a2bab/native/agent-desktop/crates/linux/src/system/capture/screenshot.rs#L63-L78) |
| cc-haha on a phone | The composer reads the connected host's status and app permissions. Opening the Mac permission card waits for a person at the computer, then refreshes that status. Nexa separately offers Android app control on the selected device. [Phone client](https://github.com/NanmiCoder/cc-haha/blob/b374c9ef2628844ce8d283eb38b6bc07972a2bab/mobile/src/core/computerUse.ts#L35-L55) · [Nexa phone control](../../crates/core/src/tools/phone_control_tool.rs) |
| cc-haha waits | An element wait keeps the last live predicate result. It polls again while time remains and returns success with the exact observed value that matched. [Element wait loop](https://github.com/NanmiCoder/cc-haha/blob/b374c9ef2628844ce8d283eb38b6bc07972a2bab/native/agent-desktop/crates/core/src/commands/wait_element.rs#L48-L98) |
| Pi | The loop records each tool result, lets the turn policy request continuation and checks queued steering and follow-up messages before deciding the next turn. [Pi agent loop](https://github.com/earendil-works/pi/blob/4a5b4a0f05301292954cead3b31c7bfe1b080172/packages/agent/src/agent-loop.ts#L280-L320) |
| Codex | A terminal output wait has its own yield deadline. A running process returns the same process ID for a later read. An exited process returns its exit code. [Read deadline](https://github.com/openai/codex/blob/8b2a4a40a9fd10b7371ceaaf4d9b3d2cdcdef4df/codex-rs/core/src/unified_exec/process_manager.rs#L1038-L1041) · [Process result](https://github.com/openai/codex/blob/8b2a4a40a9fd10b7371ceaaf4d9b3d2cdcdef4df/codex-rs/core/src/unified_exec/process_manager.rs#L1066-L1084) |
| Hermes | After a successful action, the optional follow-up capture uses the exact process and window when both are known. Hermes checks for takeover again before attaching the frame to the action verdict. [Action readback](https://github.com/NousResearch/hermes-agent/blob/0e389af6fa8095b2da4e2e948271154f8eced678/tools/computer_use/tool.py#L699-L718) |
| DeepSeek Harness | The agent loop distinguishes a claimed message for an unopened step from one the step consumed. An interrupted turn can restore the former to its queue and deduplicate by message ID. [Step and turn events](https://github.com/deepseek-ai/deepseek-harness/blob/841f76d3c51966375ebed9b25512ebce4ac02079/packages/core/agent-loop/src/inbox.ts#L105-L117) · [Interrupted claim recovery](https://github.com/deepseek-ai/deepseek-harness/blob/841f76d3c51966375ebed9b25512ebce4ac02079/packages/core/agent-loop/src/inbox.ts#L159-L185) |
| Haarness | This independent project is one possible reading of “Harness” in earlier Nexa research. A pause after the last observation invalidates a pending Mac action. During an admitted long action, the implementation renews its screen lease. [Project naming](../development/MODEL_CATALOG_AND_TPS_REFERENCES.md) · [Mac action and lease](https://github.com/haarness/haarness/blob/18f7f3c8db27f357d2edbc1d47c1b63ff0cd620a/crates/haarness-computer/src/tools.rs#L1344-L1376) |
| Zed | Its terminal tool races completion against user cancellation and an optional execution timeout. A timeout kills the process, awaits exit and records the cause in the result. [Terminal execution](https://github.com/zed-industries/zed/blob/9fa23a0cf0d173f29afc19998b029855ba298326/crates/agent/src/tools/terminal_tool.rs#L764-L806) |

Nexa's default window wait samples pixels first, then obtains a screenshot with accessibility data before returning it. At baseline an animation could change the first sample and disappear before that second capture. The wait immediately returned an unchanged frame, even when the requested interval had barely begun. In the isolated Windows fixture, a black rectangle appears, disappears during the semantic read and subsequently stays visible. The repaired wait observes the second appearance and returns its annotated frame. A raw pixel-only wait can return its first matching frame. If the window closes, the wait returns the usual `computer_target_gone` recovery receipt. [Window wait](../../crates/core/src/tools/computer_use_tool.rs) · [Frame regressions](../../crates/core/src/tools/computer_use_tool/tests.rs) · [Disposable native window](../../crates/core/src/tools/computer_use_tool/windows.rs)

Slow app startup and rendering can now use a single explicit window wait of up to 60 seconds. Its default polling interval grows from 100 ms for a 10-second wait to 600 ms for a 60-second wait. An explicit polling interval takes precedence. Stop still cancels further probes. An in-flight native capture can finish after the polling deadline. The browser already accepts a 60-second polling budget, and the scheduler allows native observation at least 120 seconds when an outer timeout is configured. [Window wait parameters](../../crates/core/prompts/tools/computer_observe.json) · [Browser wait](../../apps/desktop/src-tauri/src/browser/agent_tool.rs) · [Tool scheduling](../../crates/core/src/agent/tool_scheduler.rs)

On this Windows host the native wait fixture failed at the change assertion before the fix and passed after it. The background input fixture also set a real edit control and toggled a checkbox. Its native check state, one application notification and the next model-visible observation agreed. Run these checks from the repository root on an interactive Windows desktop. [Native input fixture](../../crates/core/src/tools/computer_use_tool/tests.rs)

```powershell
cargo test --locked -p nexa-core --no-default-features --features desktop-control --lib computer_wait
cargo test --locked -p nexa-core --no-default-features --features desktop-control --lib windows_same_process_host_observation_keeps_pixels_when_semantics_change -- --ignored --test-threads=1
cargo test --locked -p nexa-core --no-default-features --features desktop-control --lib windows_semantic_observations_are_actionable_smoke_test -- --ignored --test-threads=1
```

Nexa still registers native window observation and input on Windows. A separate macOS or Linux adapter would need to supply target identity, exact capture scope and post-action evidence for the operations it advertises. The Wayland exact-window example above shows why access to the entire display cannot stand in for a grant to one window. [Platform adapter](../../crates/core/src/tools/computer_use_tool.rs) · [Paired screen grants](remote-access.md#paired-screens)

## Browser pointer coordinates and hit verification

On November 29, 2026, a Windows Edge fixture placed two buttons inside a translated, scaled modal on a page with 125% CSS zoom and 250 CSS pixels of scroll. The page recorded its own click target, coordinates, trust flag and click count. A separate SVG measurement projected the arrow path's first point into the viewport, and a screenshot checked pixels immediately inside that tip. The button center was (245.05, 156.05) in CSS pixels. [Executable fixture](../../apps/desktop/e2e/browser-agent-interaction-runtime.spec.ts)

| Measurement | Before | After |
| --- | --- | --- |
| Painted arrow tip | (481.62, 314.93) | (245.05, 156.05) |
| Portable DOM click received by the button | (0, 0), detail 0 | (245, 156), detail 1 |
| Browser-delivered click received by the button | (245, 156), detail 1 | (245, 156), detail 1 |

The runtime formerly positioned the arrow's outer box inside the dialog using viewport numbers. That applied the containing block's transform a second time. It also used the HTML activation method for an ordinary primary click, which supplies no pointer coordinates. The runtime now maps the arrow tip and ring center through the inverse SVG screen matrix. Both native and portable pointer preparation check which element is under the requested point. The portable click event carries the target document's client coordinates. Keyboard activation still follows its own event path. [Nexa runtime](../../apps/desktop/src-tauri/src/browser/interaction_runtime.js) · [SVG viewport transform](https://svgwg.org/svg2-draft/types.html#__svg__SVGGraphicsElement__getScreenCTM) · [HTML activation](https://html.spec.whatwg.org/multipage/interaction.html#dom-click)

### Upstream implementations

- cc-haha's Windows renderer subtracts the scaled arrow-tip offset from the requested screen point and centers the ripple there. Its macOS adapter posts mouse movement, then samples the operating system's pointer location. Its Linux mouse plan rounds the target once, moves there, and retains those coordinates for button release. [Windows hotspot](https://github.com/NanmiCoder/cc-haha/blob/b374c9ef2628844ce8d283eb38b6bc07972a2bab/native/agent-desktop/crates/windows/src/system/cursor_overlay/geometry.rs#L18-L36) · [macOS verification](https://github.com/NanmiCoder/cc-haha/blob/b374c9ef2628844ce8d283eb38b6bc07972a2bab/native/agent-desktop/crates/macos/src/input/mouse/mouse_move.rs#L15-L60) · [Linux click plan](https://github.com/NanmiCoder/cc-haha/blob/b374c9ef2628844ce8d283eb38b6bc07972a2bab/native/agent-desktop/crates/linux/src/input/mouse/pointer_plan.rs#L39-L64)
- Cua implements a click-through, nonactivating Windows overlay with a dedicated render thread. Nexa's tab feedback uses its existing page presentation, capture exclusion and cancellation. It measures the SVG transform when it places the cursor or click ring. [Cua overlay](https://github.com/trycua/cua/blob/5274342fbf66ca2998325be5e900299406ca8650/libs/cua-driver/rust/crates/platform-windows/src/overlay.rs#L1-L20) · [Nexa presentation lifecycle](../../apps/desktop/src-tauri/src/browser/presentation.rs)

### Native verification

The WinForms fixture captured an isolated window, clicked a hover-sensitive panel, and read back its changed title and color. A second input selected a button through UI Automation, checked the new title and tested the system cursor against the button's screen bounds. [WinForms fixture](../../crates/core/src/tools/computer_use_tool/windows.rs)

In a background WebView2 tab, the painted tip and button center both measured (42.6875, 22.3333). The button recorded one trusted click at (42, 22). In the foreground fixture, Control-wheel changed the device scale to 1.65. A fresh observation located the button at (42.4953, 22.5379), and it again received one trusted click at (42, 22). The fixture also read the physical Windows pointer position, the nested container's scroll offset and canvas drag events. Edge exercised the shared DOM input path used by the macOS and Linux WebViews. Native execution was verified on Windows with WinForms and WebView2. [WebView2 fixture](../../apps/desktop/src-tauri/src/browser/native_smoke.rs) · [Windows viewport conversion](../../apps/desktop/src-tauri/src/browser/system_pointer.rs)
