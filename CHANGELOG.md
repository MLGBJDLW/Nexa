# Changelog

## [0.22.33](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.32...nexa-monorepo-v0.22.33) (2026-12-31)

### Highlights

- Drag the markers along the right edge of a conversation to preview a turn and release to jump. On long threads, drag left for finer steps. Keyboard navigation includes Home, End and Page Up or Down.
- Choose system, full or reduced motion in Display settings. Open conversations keep their drafts when the preference changes. Animations resume after a window wakes, and the companion keeps its own motion setting.
- Follow each advisor in chat and read its recommendation. If a reviewer times out, Nexa shows which replies arrived and lets the main agent continue with the available evidence.
- Give workers short names in chat. The board keeps those names when you reopen a task and numbers duplicate names so you can tell them apart.
- Saved research and review assignments can start alongside the main agent on eligible tasks. Copilot, Codex, ACP and API connections use the same role assignments.
- Send a correction during a tool call, approval or worker wait. Nexa stops supported work, including host-managed ACP terminals, keeps completed results and checks uncertain actions before continuing.
- Chat spends less time preparing history, tools and model details. Large archives and long tool histories render with less work while keeping the original text animation.
- Compatible ACP agents can reuse an initialized process. Each new tool session receives fresh access, and the model picker reuses recent results for the same connection.
- Updated model availability and retirement notices, refreshed ACP adapters and added Baseten and TokenHub options. Team settings flag models that the active subscription no longer offers.
- The Office editor keeps scratch files and automatic checks in .nexa. It applies ordered operations to a candidate, verifies the selected file version and preserves unrelated content when editing existing Word, Excel and PowerPoint files.
- Preview Word headers, footers, pictures and merged tables. Jump to a sheet, cell or slide by number, inspect formulas and cached chart data, or open a CSV or TSV in the grid. Desktop builds with PDF rendering can load individual pages.
- New Qwen Audio 4 options cover live conversation, streaming transcription and speech synthesis. Existing defaults are unchanged. OpenRouter’s retired Fish Audio Transcribe 1 and S1 remain identifiable in older settings and cannot be selected for new work.

### Features

* **agent:** speed up first replies, show advisor feedback and interrupt active work ([#729](https://github.com/MLGBJDLW/Nexa/issues/729)) ([2d2e8ef](https://github.com/MLGBJDLW/Nexa/commit/2d2e8ef86e059db28a571f3e9f32049bbc0688ab))
* **office:** preserve existing documents, isolate scratch files and improve previews ([#731](https://github.com/MLGBJDLW/Nexa/issues/731)) ([9b6748c](https://github.com/MLGBJDLW/Nexa/commit/9b6748cc9c71e2bce6a2eafb5b223768602b5ecf))
* **speech:** support Qwen Audio 4 and retire expired OpenRouter speech routes ([#730](https://github.com/MLGBJDLW/Nexa/issues/730)) ([748e383](https://github.com/MLGBJDLW/Nexa/commit/748e3830adb405a802818183dfbb5ced8194abe3))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 2d2e8ef86e059db28a571f3e9f32049bbc0688ab -->

### What's Changed
* feat(speech): support Qwen Audio 4 and retire expired OpenRouter speech routes by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/730
* feat(office): preserve existing documents, isolate scratch files and improve previews by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/731
* feat(agent): speed up first replies, show advisor feedback and interrupt active work by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/729


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.32...nexa-monorepo-v0.22.33
<!-- nexa:merged-prs:end -->

## [0.22.32](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.31...nexa-monorepo-v0.22.32) (2026-12-30)

### Highlights

- Nexa Mode keeps working when a menu opens but the requested result is still missing. It checks the latest screen, respects task limits and reports the verified steps if it has to pause.
- The control bar shows the final answer without replaying narration from tool calls. Pausing, cancelling or timing out a task no longer turns an unfinished reply into a caption.
- Supported single clicks can finish as soon as Nexa verifies the result. Browser buttons still get an independent check. Uncertain input stays blocked to prevent duplicate actions.
- Continuous dictation handles consecutive keyboard, chime and fan captions more reliably. Short stop and takeover commands remain available in multiple languages.
- Short chat answers appear sooner once the first text arrives. Long requests reuse more of the work needed to prepare context and select skills.
- Choose compatible OpenRouter Realtime models for duplex calls and opt into voice tools for an individual call. Alibaba Model Studio Token Plan connections now use a supported reasoning setting instead of treating the context size as the thinking budget.
- Assign separate models to research, execution and review, then save those choices with a team. Windows users can configure and check isolated ACP workers in WSL.
- Mark the desktop with a pen, arrow or highlighter. Keep the marks visible while using the underlying app, then clear them from the toolbar.
- Added Qianfan embedding options, updated model lifecycle notices and refreshed external agent versions.
- Fixed a Windows crash when delegated workers retried a failed model route, and prevented the context popover from covering the chat when the composer moves in narrow windows.

### Features

* **nexa-mode:** improve task continuity, voice, chat and worker controls ([#726](https://github.com/MLGBJDLW/Nexa/pull/726)) ([2c7440b](https://github.com/MLGBJDLW/Nexa/commit/2c7440b2c773bbc0eadd765b19fa04bcfcd7ed1c))

### Bug Fixes

* **chat:** keep the context popover closed when the composer moves under a stationary pointer ([efb9a57](https://github.com/MLGBJDLW/Nexa/commit/efb9a57bf20e56db978ce2654c7d76ccf4477ce6))
* **mobile:** load all pages of long control replies before display and speech ([c053436](https://github.com/MLGBJDLW/Nexa/commit/c05343625191b7860d19b5ee481165844750faf6))
* **runtime:** pin nested execution futures before entering worker and model scopes ([34e52a0](https://github.com/MLGBJDLW/Nexa/commit/34e52a0d367a93c5f941b7bec5ab2172b95279b3))
* **workers:** reserve stack space for isolated model retries on Windows ([57f3198](https://github.com/MLGBJDLW/Nexa/commit/57f31989e53ff2f29506ddf8ee5b669ca0c58a0d))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 2c7440b2c773bbc0eadd765b19fa04bcfcd7ed1c -->

### What's Changed
* feat(nexa-mode): keep long tasks moving and improve voice, chat and worker controls by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/726
* chore(catalog): reconcile R7 model coverage and advisory lifecycle by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/725

**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.31...nexa-monorepo-v0.22.32
<!-- nexa:merged-prs:end -->

## [0.22.31](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.30...nexa-monorepo-v0.22.31) (2026-12-29)

### Highlights

- Customize up to eight advisors, save teams with their review cadence and execution settings, and follow results in Live Fleet.
- Start a Windows task of up to 24 steps with one confirmation. Nexa Mode keeps the original instructions and verified position across turns. Stop stays available between steps. After a restart or disconnection, review the checkpoint before resuming.
- Correct a destination by voice while Nexa is planning. Supported corrections trigger a fresh check of the same window. Reply timing now waits for the caption to appear.
- Draw on a paired screen locally. Touch gestures deliver one tap even on browsers that omit the follow-up click.
- Open Duplex models to use Grok Voice or StepAudio Realtime, review upgrades and choose a regional voice. Desktop and Android share one catalog for voice models, tools and retirement notices.
- Use Deepgram Aura for speech, source media with six more OpenRouter video models, or a Beijing pay-as-you-go account for seven direct Seedance models. Retired routes remain identifiable in saved settings.
- Updated bundled SQLCipher. Windows keeps existing databases with their original keys and recovery journals. Privacy filters now apply to the contents of protected control records.

### Features

* **nexa-mode:** verify continuous control, voice corrections and model routes ([#721](https://github.com/MLGBJDLW/Nexa/issues/721)) ([c3fb4d6](https://github.com/MLGBJDLW/Nexa/commit/c3fb4d6c9f4677b6ec18d3079c5e1f15eb779ab2))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at c3fb4d6c9f4677b6ec18d3079c5e1f15eb779ab2 -->

### What's Changed
* chore(catalog): reconcile expired routes and refresh ACP pins by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/720
* feat(nexa-mode): verify continuous control, voice corrections and model routes by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/721


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.30...nexa-monorepo-v0.22.31
<!-- nexa:merged-prs:end -->

## [0.22.30](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.29...nexa-monorepo-v0.22.30) (2026-12-28)

### Highlights

- In Nexa Mode on Windows, select a named option, focus a blank field and enter text in one request. Nexa checks the foreground window and reads back each step. If you take over or the target changes, it stops before sending more input.
- Continue unfinished steps from the same control session. The progress summary distinguishes verified, unconfirmed and skipped actions. Pending workers now finish before the main agent publishes its final answer.
- Live Fleet opens cleanly over custom backgrounds. Late reasoning updates no longer restart the thinking indicator after an answer.
- Pin personal preferences in Settings and keep named notes with a goal. On Windows, new checkpoints, archived context, selected diagnostics and large image chunks use local protection. Back up your data before moving to a different device.
- Compatible live observation sessions can send the next screen image while an answer is being generated. Disconnecting a paired device stops its own active control request.
- The model picker includes additional Step and account-specific OpenAI configurations. Existing custom routes keep their own protocol settings.

### Features

* **nexa-mode:** verify desktop actions and resume work across agent and device handoffs ([#717](https://github.com/MLGBJDLW/Nexa/issues/717)) ([e8d7c05](https://github.com/MLGBJDLW/Nexa/commit/e8d7c05cfe3fdbc482b065d316f61c47e80077d0))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at e8d7c05cfe3fdbc482b065d316f61c47e80077d0 -->

### What's Changed
* chore(catalog): refresh verified ACP release pins by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/716
* feat(nexa-mode): verify desktop actions and resume work across agent and device handoffs by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/717


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.29...nexa-monorepo-v0.22.30
<!-- nexa:merged-prs:end -->

## [0.22.29](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.28...nexa-monorepo-v0.22.29) (2026-12-27)

### Highlights

- Nexa Mode can continue working after opening Start, the taskbar or the notification center. It checks which window actually receives a click, even when a transparent utility covers the display.
- For a supported button, link or checkbox, Nexa can use Windows UI Automation without moving the mouse. It checks the result before continuing and avoids a second click when delivery is uncertain.
- Ask to return to a running app by name. Nexa can switch directly when one window matches and uses the visible desktop to distinguish multiple windows. Protected targets now get a clear handoff.
- Longer control requests have room for up to 96 steps, with lower configured limits and separate safeguards against repeated submissions and closes.
- New model options include Muse Glimmer 1.5 TEE on OpenRouter and Macaron Venti Max and Ultra on Alibaba Cloud's Singapore endpoint. Existing Decisions selections are preserved. New configurations ask for a model when the previous recommendation is retiring.


### Features

* **nexa-mode:** prefer native actions and keep Android voice active across apps ([#713](https://github.com/MLGBJDLW/Nexa/issues/713)) ([98355ef](https://github.com/MLGBJDLW/Nexa/commit/98355efbfe1327752b2752714f9ab217f1742e0d))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 98355efbfe1327752b2752714f9ab217f1742e0d -->

### What's Changed
* chore(catalog): refresh verified TEE routes and ACP pins by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/709
* feat(nexa-mode): prefer native actions and keep Android voice active across apps by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/713


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.28...nexa-monorepo-v0.22.29
<!-- nexa:merged-prs:end -->

## [0.22.28](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.27...nexa-monorepo-v0.22.28) (2026-12-27)

### Highlights

- Nexa Mode follows the visible Windows desktop across app switches. It can restore a minimized window, verify the app in front and use the Start menu when a new launch is needed.
- Use familiar shortcuts to find text, move between worksheets, navigate folders and switch tabs. Nexa checks the foreground and focus first. If an action did not reach its target, it can inspect the changed screen before choosing a different route.
- Desktop and paired commands no longer start in a separate read-only mode. Ask for guidance when you want to click yourself, give a correction while Nexa is working or request an unsent draft.
- Short replies omit internal plans and tool details. Voice controls filter brief background noise, and taskbar and notification clicks use the actual visible target.
- Choose an orchestration preset while a task is running. Sidebar icons respond to hover and clicks.


### Features

* **computer-use:** unify desktop navigation, voice controls and mobile gestures ([#710](https://github.com/MLGBJDLW/Nexa/issues/710)) ([6afe997](https://github.com/MLGBJDLW/Nexa/commit/6afe9976f0eeae6a2f2071f8ba6c52d738a71542))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 6afe9976f0eeae6a2f2071f8ba6c52d738a71542 -->

### What's Changed
* feat(computer-use): unify desktop navigation, voice controls and mobile gestures by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/710


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.27...nexa-monorepo-v0.22.28
<!-- nexa:merged-prs:end -->

## [0.22.27](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.26...nexa-monorepo-v0.22.27) (2026-12-27)

### Highlights

- Open Nexa Mode from your Desktop Pet. Drag the Pet to move the bar, type a longer request to expand it, or right-click to change pets and start **Live screen + voice**.
- Ask where a control is to see an arrow or circle without clicking it. On Windows, Nexa can point to three places in the same window with numbered arrows. Clear the guides or change the reply's size and colors by voice or text.
- Get local answers for simple arithmetic, unit conversions and the device clock. Eligible Qwen4 Max connections can use Qwen4 35B A3B for short, standalone questions. Turn off **Faster short answers** in **Settings → Computer Use** to keep using your main model.
- See provisional calculations while speaking. On supported Windows voice connections, you can opt in to prepare a screen view locally while you speak. Nexa waits for your final instruction and rechecks the target before acting.
- Review response timing, stop a pending launch and retry without losing your draft. Improved focus checks and submission safeguards help prevent duplicate actions after an interruption.

### Features

* **computer-use:** add Pet controls, faster answers and Android voice guidance ([#706](https://github.com/MLGBJDLW/Nexa/issues/706)) ([44a91e7](https://github.com/MLGBJDLW/Nexa/commit/44a91e7941b7ba974f8dc679c297184eab917c53))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 44a91e7941b7ba974f8dc679c297184eab917c53 -->

### What's Changed
* feat(computer-use): add Pet controls, faster answers and Android voice guidance by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/706


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.26...nexa-monorepo-v0.22.27
<!-- nexa:merged-prs:end -->

## [0.22.26](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.25...nexa-monorepo-v0.22.26) (2026-12-26)

### Highlights

- Keep working while long shell commands run. Follow a job with its activity ID and read new output without restarting it. PowerShell and terminal results preserve multilingual text across reads and omit formatting codes.
- Use Nexa Mode from the desktop control bar by typing, dictating or speaking with a supported realtime model. Select a separate control model, correct an instruction or stop a pending gesture.
- Fast Computer Use rechecks screen layout, focus and pointer ownership before input. Browser actions use fresh numbered views and report control changes. If text may have reached a draft, Nexa still asks before sending it.
- Check progress with `/goal`, pause with `/goal pause`, and continue with `/goal resume`. Use `/goal --turns N <objective>` to set a continuation allowance. Completion checks use the latest work and verification results.
- Updated Kimi and Hy4.1 routes, voice limits and external agent presets reflect provider availability. Some models require separate account access.

### Features

* **agent:** run shell jobs concurrently, verify Fast actions and resume goals ([#703](https://github.com/MLGBJDLW/Nexa/issues/703)) ([0391f64](https://github.com/MLGBJDLW/Nexa/commit/0391f64eabb723bd0249ded4fb56ab9b4e3cdf3a))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 0391f64eabb723bd0249ded4fb56ab9b4e3cdf3a -->

### What's Changed
* feat(agent): run shell jobs concurrently, verify Fast actions and resume goals by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/703


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.25...nexa-monorepo-v0.22.26
<!-- nexa:merged-prs:end -->

## [0.22.25](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.24...nexa-monorepo-v0.22.25) (2026-12-24)

### Highlights

- Choose **Retry** after stopping an ACP, subscription or API chat. Retry keeps the prompt and attachments and replaces the selected answer and later messages. **Resume** continues the existing task from its checkpoint. Nexa checks for newer activity before replacing history.
- Choose Standard or Fast under **Settings → Computer Use**. Standard remains the default. Fast reduces feedback delays and samples shared screens more often, which can use tokens and plan quota quickly. Both modes keep your approval settings.
- Open a movable bar from your chat, tray, shortcut or Desktop Pet. Type corrections, review a screenshot, or dictate a request without disturbing your chat draft. Check the current task’s reported token count in More options.
- Use hands-free dictation with ordinary chat models. Say “Nexa, stop” on its own to stop the task and turn off dictation. Supported voice calls also accept typed corrections while the microphone is muted.
- Ask Nexa to point at a control with a ring, box, arrow or short label without clicking. Text models can use named controls directly. Compatible vision models can inspect approved images without a separate OCR step.
- Windows screen capture is more stable. Browser targeting handles zoom, dialogs and embedded pages more reliably. The updated catalog reflects regional model availability and newer external agent versions.

### Features

* **computer-use:** add Fast controls and retry interrupted turns ([#700](https://github.com/MLGBJDLW/Nexa/issues/700)) ([ac968fd](https://github.com/MLGBJDLW/Nexa/commit/ac968fdb4bf7f81b4759a98c61e416a61b16d07f))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at ac968fdb4bf7f81b4759a98c61e416a61b16d07f -->

### What's Changed
* feat(computer-use): add Fast controls and retry interrupted turns by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/700


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.24...nexa-monorepo-v0.22.25
<!-- nexa:merged-prs:end -->

## [0.22.24](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.23...nexa-monorepo-v0.22.24) (2026-12-22)

### Highlights

- Hear long voice replies through to the end when audio arrives in bursts. Interrupt a reply without ending the call. Hanging up still stops playback immediately.
- Continue a text chat by voice, even after switching models. Recent questions and answers take priority over long tool traces, and supported voice models can retrieve earlier details from the same chat.
- Cancel a read-aloud request while it is starting. If the system blocks playback, press play to use the prepared audio without requesting another synthesis.
- Track work in the chat's progress checklist. Agents keep handoff notes separate from the visible steps and the read-only planning mode.
- Watch the Nexa mark disperse and regroup during startup. The animation pauses when hidden and honors reduced motion.
- Choose Gemini Live Duplex 1, Claude Opus and Sonnet 5.6 on supported routes, and new Voxtral speech models. The catalog also includes updated Bedrock profiles and external agent releases.

### Features

* **live:** preserve duplex replies and chat history, improve read-aloud, progress and model support ([#697](https://github.com/MLGBJDLW/Nexa/issues/697)) ([7474ca4](https://github.com/MLGBJDLW/Nexa/commit/7474ca4f2261bc500911ae53efd4ac47d8db0e13))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 7474ca4f2261bc500911ae53efd4ac47d8db0e13 -->

### What's Changed
* chore(catalog): verify December 21 routes and ACP pins by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/695
* chore(catalog): add verified December 22 gateway routes by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/696
* feat(live): preserve duplex replies and chat history, improve read-aloud, progress and model support by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/697


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.23...nexa-monorepo-v0.22.24
<!-- nexa:merged-prs:end -->

## [0.22.23](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.22...nexa-monorepo-v0.22.23) (2026-12-20)

### Highlights

- Search local files by exact filename or ask a question in Chinese. Jump between highlighted matches, expand the indexed passage, open its source location, or continue in Chat with the selected sources.
- Browse large folders in pages. Check keyword, embedding and compilation coverage separately. Renames and filter changes now remove outdated index entries, and older scans cannot put them back.
- Explore documents, tags, entities and typed connections together. Search the full scope, follow neighbors, and switch between the canvas and the relationship list. New compilations keep source-specific subtypes, aliases and directed relationships in the original language.
- Read consecutive remarks from the same speaker together. Provisional captions update in place and each original segment keeps its timestamp, edits and bookmarks. Capture controls stay above the conversation.
- Follow computer actions with a pointer that remains visible between steps and signals scrolling, clicking, dragging and typing. Desktop Companion and computer control load their windows on demand.
- Select additional Ollama chat and embedding models, use updated OpenCode and Qwen Code adapters, and reset a paired phone conversation to its connection default.

### Features

* **knowledge:** improve local answers, meeting captions, computer control and mobile model selection ([#692](https://github.com/MLGBJDLW/Nexa/issues/692)) ([15f6f1c](https://github.com/MLGBJDLW/Nexa/commit/15f6f1c64124e8f2b9c04d02379a4fec2e2176f9))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 15f6f1c64124e8f2b9c04d02379a4fec2e2176f9 -->

### What's Changed
* chore(catalog): refresh OpenCode and Qwen ACP pins by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/691
* feat(knowledge): improve local answers, meeting captions, computer control and mobile model selection by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/692


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.22...nexa-monorepo-v0.22.23
<!-- nexa:merged-prs:end -->

## [0.22.22](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.21...nexa-monorepo-v0.22.22) (2026-12-19)

### Highlights

- Closing the last browser tab releases its session. Closing a terminal stops the selected shell, even during startup. Other workspaces and their sign-in data stay available. Collapsing a panel keeps its session open.
- ACP agents, including Antigravity, receive the current request ahead of prior context. Large skill catalogs no longer displace follow-ups. If a connection is still starting, your correction stays in the composer for retry.
- Stop follows the task you selected, including when a new task opens in the same chat. An accepted correction is saved before an interrupted external task is checkpointed.
- Archive conversations with failed or expired questions, restore unanswered questions and retry a saved answer on the original task. Attachments stay with their original message when you retry.
- Reopen long conversations with less copying. Streamed replies keep nested JSON intact, and idle views avoid repeated catalog and history reads.
- Select additional chat, voice, image, video and embedding models where available. Model choices follow the selected account and endpoint. Local-only image requests check whether Ollama forwards inference to the cloud.

### Bug Fixes

* **agent:** preserve ACP follow-ups, close workspace sessions and recover failed chats ([#688](https://github.com/MLGBJDLW/Nexa/issues/688)) ([90b9a5c](https://github.com/MLGBJDLW/Nexa/commit/90b9a5cc62bd86e84c8391edf513d5ec8786dfab))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 90b9a5cc62bd86e84c8391edf513d5ec8786dfab -->

### What's Changed
* fix(agent): preserve ACP follow-ups, close workspace sessions and recover failed chats by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/688


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.21...nexa-monorepo-v0.22.22
<!-- nexa:merged-prs:end -->

## [0.22.21](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.20...nexa-monorepo-v0.22.21) (2026-12-19)

### Highlights

- During Windows Computer Use, you can share the visible desktop alongside the active window. The Stop panel moves out of the way. Clicks target the verified window using the selected screenshot, including a zoomed detail or a display to the left of the primary monitor.
- Answer a question from a paired phone to continue the same task. Retrying after a lost connection returns the existing result when the answer already went through.
- The chat checklist appears when the agent creates a plan. File links, web sources and evidence references now share a quieter style with visible keyboard focus.
- History search returns nearby excerpts and message IDs from the current project. Skip personal notes for a single turn, review memory sources, search older procedures and correct expired or disputed project notes. Removing a positive rating withdraws its learned example.
- Review suggestion counts by type and compare recent results with or without a saved skill. Restore previously approved skill instructions as an editable draft.
- Reopen long conversations without repeatedly summarizing the same history. The archive menu distinguishes recoverable branches from read-only model summaries.
- Choose additional models for chat, media and real-time audio, including Gemini Helium, GPT-Live 1.2 audio and Deepgram Flux. Provider and regional access requirements still apply.

### Features

* **agent:** improve screen control, mobile answers and memory reliability ([#686](https://github.com/MLGBJDLW/Nexa/issues/686)) ([747789a](https://github.com/MLGBJDLW/Nexa/commit/747789a102b09b517c27102367432616684e615d))
* **catalog:** update provider models, real-time audio, video and ACP support ([#684](https://github.com/MLGBJDLW/Nexa/issues/684)) ([fc56434](https://github.com/MLGBJDLW/Nexa/commit/fc564342893ef6d893158bc317c672c24cb11114))


### Bug Fixes

* **catalog:** refresh provider routes and authorize Vercel tool continuations ([#683](https://github.com/MLGBJDLW/Nexa/issues/683)) ([1889ab0](https://github.com/MLGBJDLW/Nexa/commit/1889ab05cc12197ffc0f9b7ade2e2631a50ea44c))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 747789a102b09b517c27102367432616684e615d -->

### What's Changed
* chore(catalog): verify OpenRouter lifecycle and ACP registry changes by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/683
* feat(catalog): verify provider routes, reasoning, media and ACP distributions by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/684
* feat(agent): improve screen control, mobile answers and memory reliability by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/686


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.20...nexa-monorepo-v0.22.21
<!-- nexa:merged-prs:end -->

## [0.22.20](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.19...nexa-monorepo-v0.22.20) (2026-12-14)

### Highlights

- Choose the speech service and model for a meeting independently of the analysis model. Check which models provide speaker labels. Nexa estimates missing labels locally, and naming a group updates earlier and future lines in the same meeting.
- Keep one current set of minutes, action items or open questions. Copy the latest draft without copying every previous update. Transcripts and live translations remain available separately.
- Mute or stop capture while speech recognition catches up. The microphone turns off before pending captions and recording data finish saving.
- Use DeepSeek V4.1 Flash 1214 with screenshots linked to their original tool calls. Windows Computer Use rechecks unstable frames, handles transparent capture padding and detects display scale changes before input.
- Refresh verified model and regional service choices, including MiniMax M4 Highspeed, OpenRouter and GLM routes. Free model variants use their own supported request parameters.

### Features

* **meetings:** Add speaker grouping, rolling notes, responsive capture and DeepSeek Flash 1214 support ([#680](https://github.com/MLGBJDLW/Nexa/issues/680)) ([99cd97f](https://github.com/MLGBJDLW/Nexa/commit/99cd97fb5d5f96dca4e99ddfce50bb8eb8008ab9))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 16c64009a306f90b6678f9fb40d2e81a299e58df -->

### What's Changed
* chore(catalog): refresh five verified ACP release pins by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/679
* feat(meetings): Add speaker grouping, rolling notes and reliable stop controls by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/680


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.19...nexa-monorepo-v0.22.20
<!-- nexa:merged-prs:end -->

## [0.22.19](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.18...nexa-monorepo-v0.22.19) (2026-12-13)

### Highlights

- Meet Miso and Pico, two built-in desktop pets. Try their animations and switch companions under Settings → Appearance → Desktop Pets. Existing Nexa and Codex packs stay available.
- Click a task bubble to return to its conversation. Follow a single project or all projects, adjust how long results stay visible and keep task details private by default.
- Right-click or long-press your pet to pause motion, switch pets, lock the position or hide the window. The tray and settings panel now stay in sync.
- Pending approvals remain visible during long sessions. The pet reads the latest event for each relevant task, skips hidden animation work and shares pack scans across settings changes.

### Features

* **pets:** add built-in companions, animated previews and task controls ([#677](https://github.com/MLGBJDLW/Nexa/issues/677)) ([c62b2c3](https://github.com/MLGBJDLW/Nexa/commit/c62b2c3a9fd1c88a1cab388c9f3d6b0c8263fc97))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at c62b2c3a9fd1c88a1cab388c9f3d6b0c8263fc97 -->

### What's Changed
* feat(pets): add built-in companions, animated previews and task controls by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/677


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.18...nexa-monorepo-v0.22.19
<!-- nexa:merged-prs:end -->

## [0.22.18](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.17...nexa-monorepo-v0.22.18) (2026-12-13)

### Highlights

- Keep the latest request, corrections and system instructions together during compaction. Search older evidence beyond the first 20 results, and carry the original source selection into a fork.
- Search and edit project memories. Recent turns and exact mixed-language matches now take priority over unrelated older notes.
- Avoid duplicate advisor calls on concurrent retries. Tool screenshots stay distinct from user requests, and queued calls no longer consume budget before starting.
- Switch tabs with smoother transitions, keyboard navigation and reduced-motion support. Long conversations reuse measurements while an answer streams.
- Connect Google Antigravity through native ACP or add GitLab Duo. The catalog includes new local model tags, refreshed agent packages and more live Deepgram transcription models. Retired OpenAI IDs remain identifiable in saved connections.

### Features

* **runtime:** preserve long sessions, improve mobile attachments and refresh model support ([#674](https://github.com/MLGBJDLW/Nexa/issues/674)) ([f719c4f](https://github.com/MLGBJDLW/Nexa/commit/f719c4f2f61f09d3ae7570c8f1860c0d3bd41755))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at f719c4f2f61f09d3ae7570c8f1860c0d3bd41755 -->

### What's Changed
* feat(runtime): preserve long sessions, improve mobile attachments and refresh model support by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/674


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.17...nexa-monorepo-v0.22.18
<!-- nexa:merged-prs:end -->

## [0.22.17](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.16...nexa-monorepo-v0.22.17) (2026-12-12)

### Highlights

- Keep Astra 6.3's original deadline through history compaction. The persistent option is now separate from fixed reasoning levels, and leaving it restores the previous level.
- Smooth startup and navigation transitions, honor reduced motion and prevent repeated slider interactions from accumulating listeners. Interrupted browser actions release their pointer state, and desktop capture releases consumed frame buffers sooner.
- Choose **Optimize storage** in Data & Privacy to losslessly compress eligible event history and reclaim unused database pages while idle. Keep a backup before downgrading because older releases may not replay compressed events.
- Surface upcoming Alibaba Model Studio and Tencent TokenHub retirements without changing saved model selections.

### Features

* **runtime:** harden long sessions, refine reasoning controls and reclaim local storage ([#671](https://github.com/MLGBJDLW/Nexa/issues/671)) ([b6d2eb8](https://github.com/MLGBJDLW/Nexa/commit/b6d2eb835feac2e26046f07e6a5bdd76411764a4))


### Bug Fixes

* **catalog:** record upcoming Alibaba and TokenHub sunsets ([#670](https://github.com/MLGBJDLW/Nexa/issues/670)) ([2f957f2](https://github.com/MLGBJDLW/Nexa/commit/2f957f2fba4c8da720798ae0dc0c289ba6415b0d))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at b6d2eb835feac2e26046f07e6a5bdd76411764a4 -->

### What's Changed
* fix(catalog): record upcoming Alibaba and TokenHub sunsets by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/670
* feat(runtime): harden long sessions, refine reasoning controls and reclaim local storage by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/671


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.16...nexa-monorepo-v0.22.17
<!-- nexa:merged-prs:end -->

## [0.22.16](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.15...nexa-monorepo-v0.22.16) (2026-12-12)

### Highlights

- Select GPT-6.3 Astra in chat and choose Persistent for a single task lasting up to 24 hours. This optional mode can increase token use and cost. It preserves tool approvals and cancellation. [Setup and availability](https://github.com/MLGBJDLW/Nexa/blob/master/docs/guides/PROVIDERS_AND_MODELS.md#gpt-63-astra-and-persistent-mode).
- Nexa now loads completed task output from disk when needed, starts the interface alongside native recovery, and reuses source references in long chats. Existing conversations and task history stay available.
- Long meeting playback releases finished audio sources. Transcript and summary views avoid unnecessary redraws. Live requests keep fixed reasoning levels so a chat deadline cannot repeat for every observation.

### Features

* **models:** support GPT-6.3 Astra Persistent and reduce startup and meeting memory ([#667](https://github.com/MLGBJDLW/Nexa/issues/667)) ([a0d3e29](https://github.com/MLGBJDLW/Nexa/commit/a0d3e29424b66ffb163fae885cd5ed3aeb060f63))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at a0d3e29424b66ffb163fae885cd5ed3aeb060f63 -->

### What's Changed
* feat(models): support GPT-6.3 Astra Persistent and reduce startup and meeting memory by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/667


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.15...nexa-monorepo-v0.22.16
<!-- nexa:merged-prs:end -->

## [0.22.15](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.14...nexa-monorepo-v0.22.15) (2026-12-11)

### Highlights

- Live translation now waits for the last finalized utterance when a meeting ends. If a translation stalls, the original transcript stays available for another attempt.
- Desktop and Android share the streaming speech engine for timed captions, speaker labels and reconnect handling. Desktop and paired meetings keep their existing capture controls.
- Standalone Android meetings can use the phone's own speech and analysis connections. See the [meeting guide](https://github.com/MLGBJDLW/Nexa/blob/master/docs/guides/LIVE.md#standalone-android-meetings) for setup and recording options.

### Features

* **mobile:** run standalone meetings through screen lock and network interruptions ([#664](https://github.com/MLGBJDLW/Nexa/issues/664)) ([9228406](https://github.com/MLGBJDLW/Nexa/commit/922840669344455fb55f3dd2f0372bcd37f537b7))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 922840669344455fb55f3dd2f0372bcd37f537b7 -->

### What's Changed
* feat(mobile): run standalone meetings through screen lock and network interruptions by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/664


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.14...nexa-monorepo-v0.22.15
<!-- nexa:merged-prs:end -->

## [0.22.14](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.13...nexa-monorepo-v0.22.14) (2026-12-11)

### Highlights

- Open **Live** and choose **Meeting assistant** to follow decisions, translate speech, track action items or collect open questions. Choose an output language and generate a report from the corrected record after the meeting.
- Search and bookmark the transcript, correct a line, rename speakers or merge labels with an undo option. Tencent Cloud ASR V2 and Deepgram Nova-3 offer experimental speaker labels. Dedicated OpenAI and Gemini translation sessions show bilingual captions.
- Record locally without a provider, or opt in to an encrypted microphone recording alongside live analysis. Mute to preview a speaker and select a marked caption gap to hear what was recorded on this device.
- Long meetings retain earlier transcript revisions as new speech arrives. Reports use the full archive in batches. Stopping capture gives the recognizer time to return the last words.
- Added Qwen Audio Understanding and the Beijing route for Ling 3.2 Air. Refreshed OpenRouter and Gemini model availability. Existing saved model IDs are preserved.

### Features

* **live:** add editable meeting transcripts, live translation and local recording on desktop and mobile ([#662](https://github.com/MLGBJDLW/Nexa/issues/662)) ([03bca9d](https://github.com/MLGBJDLW/Nexa/commit/03bca9d4cdfda2c5d111ca577c649cf3d95d2fc1))


### Bug Fixes

* **catalog:** refresh OpenRouter and Gemini model routes ([#660](https://github.com/MLGBJDLW/Nexa/issues/660)) ([c530853](https://github.com/MLGBJDLW/Nexa/commit/c530853eb401632b5968b8347f2b82463d02157a))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 03bca9d4cdfda2c5d111ca577c649cf3d95d2fc1 -->

### What's Changed
* fix(catalog): refresh OpenRouter and Gemini model routes by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/660
* feat(live): add editable meeting transcripts, live translation and local recording on desktop and mobile by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/662


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.13...nexa-monorepo-v0.22.14
<!-- nexa:merged-prs:end -->

## [0.22.13](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.12...nexa-monorepo-v0.22.13) (2026-12-08)

### Highlights

- OpenRouter retired Amazon Nova Premier v1 and the free NVIDIA Nemotron 3 embedding route. Both are hidden from new selections. Saved configurations and vector indexes retain their original model IDs.
- Ling 3.0 Flash VL remains available through DeepInfra on OpenRouter. Its model entry now shows the announced retirement date of December 15, 2026.

### Bug Fixes

* **catalog:** mark OpenRouter route retirements ([#657](https://github.com/MLGBJDLW/Nexa/issues/657)) ([d496383](https://github.com/MLGBJDLW/Nexa/commit/d496383a80cf598b2630198f8114e4f24ad1118a))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 5da785c111d5b5ac88731e4028dcedb259ff62d5 -->

### What's Changed
* fix(catalog): mark OpenRouter route retirements by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/657
* test(chat): sample the reasoning thumb after the final drag frame by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/656


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.12...nexa-monorepo-v0.22.13
<!-- nexa:merged-prs:end -->

## [0.22.12](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.11...nexa-monorepo-v0.22.12) (2026-12-08)

### Highlights

- Voice chat now remembers the goal, recent turns, a saved conversation summary and task results when you reopen the same chat. Completed speech is saved during the call. Gemini can resume an eligible call after a brief connection loss between turns.
- Select a voice for OpenAI, Gemini and supported Qwen duplex models on desktop or phone. GPT Live playback absorbs short delivery gaps and recovers when audio falls behind.
- Switch between Sunlit shoal, Forest stream and Moonlit pool during a call. Tap the water, trail a finger or move the pointer to send waves through the scene. Expand the transcript to read more of the conversation.
- Read aloud skips citation markers, footnotes and raw URLs while keeping meaningful link labels and the answer text.
- Dreaming can find an older project decision even behind hundreds of ordinary messages. Edits, rejections and simultaneous reviews are tracked against the original evidence so a single suggestion writes one memory.
- Updated regional chat, transcription, synthesis and video models follow their serving endpoints. OpenRouter speech can refresh model-specific voices. Runway and OpenRouter offer new HappyWan video models.

### Features

* **catalog:** update serving models, video contracts, and speech voices ([9ccaf9f](https://github.com/MLGBJDLW/Nexa/commit/9ccaf9f057e96cb28a1b63886954b34a5baac7a7))
* **dreaming:** consolidate scoped evidence and apply reviews atomically ([0b8b768](https://github.com/MLGBJDLW/Nexa/commit/0b8b7689317123b5283f61028c45b8585b2dc1f4))
* **live:** draw interactive water scenes and expand the transcript ([058e377](https://github.com/MLGBJDLW/Nexa/commit/058e37746d3dcb91e7309b16bdb5719da0614f5b))
* **live:** restore chat history and honor duplex voice choices ([05507d8](https://github.com/MLGBJDLW/Nexa/commit/05507d8a5a601bb18044ed3e88d96274b52434fd))


### Bug Fixes

* **catalog:** retire unavailable OpenRouter routes ([#648](https://github.com/MLGBJDLW/Nexa/issues/648)) ([e09d7da](https://github.com/MLGBJDLW/Nexa/commit/e09d7daf0f9d8913f30ac1492b45d8f6cf87f47c))
* **live:** absorb jitter in duplex audio playback ([6e11861](https://github.com/MLGBJDLW/Nexa/commit/6e11861c273c12cc9cd8f56caab338a7353ddafa))
* **speech:** read answer prose without citations or URLs ([b9faa60](https://github.com/MLGBJDLW/Nexa/commit/b9faa60a1e76f34f348f89814ba6bd9bd724ef29))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 05507d8a5a601bb18044ed3e88d96274b52434fd -->

### What's Changed
* fix(catalog): retire unavailable OpenRouter routes by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/648
* feat(live): improve duplex calls, water scenes, and conversation memory by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/655


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.11...nexa-monorepo-v0.22.12
<!-- nexa:merged-prs:end -->

## [0.22.11](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.10...nexa-monorepo-v0.22.11) (2026-12-05)


### Highlights

- The context meter now updates as reasoning, replies and tool arguments stream in, including when using a model over the network through Strata, Ollama or LM Studio. Hover over the meter to see the token count between percentage changes. Nexa adjusts its estimate when the model server reports usage.

### Bug Fixes

* **chat:** update context usage during streamed generation ([#651](https://github.com/MLGBJDLW/Nexa/issues/651)) ([6f47961](https://github.com/MLGBJDLW/Nexa/commit/6f47961592558fe5cdc83e00ac0e93bb009460b1))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 6f47961592558fe5cdc83e00ac0e93bb009460b1 -->

### What's Changed
* fix(chat): update context usage during streamed generation by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/651


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.10...nexa-monorepo-v0.22.11
<!-- nexa:merged-prs:end -->

## [0.22.10](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.9...nexa-monorepo-v0.22.10) (2026-12-05)


### Highlights

- Nexa reads the active model window over HTTP from local and remote deployments, including Ollama, Strata, LM Studio, llama.cpp, vLLM, SGLang and TGI when the server exposes it. Context & compaction lets you save a window ceiling and a thinking value for each endpoint and model.
- Long conversations reserve reply space and compact or fork within the usable window. If a local primary goes offline, an automatic binding can continue through authorized alternatives using their available capacities.
- OpenAI Realtime accepts the Computer Use tool declaration at call setup. Gemini Live connects through the configured proxy and can continue using tools across a spoken task. Speaker echo is filtered while you talk over a reply.
- Smaller models get simpler tool declarations and specific feedback for malformed file and Computer Use calls. Ollama preserves tool call IDs when streaming.
- Rewind from a tool step to start a branch. Preview the recorded file changes and choose whether to restore them. Expand the chat capsule to follow subagents and orchestration, switch workers and keep each draft.

### Features

* **chat:** honor self-hosted limits, repair live tools and rewind workspace steps ([#647](https://github.com/MLGBJDLW/Nexa/issues/647)) ([53e1018](https://github.com/MLGBJDLW/Nexa/commit/53e101857db924a170f77725c96277dcfd69f38b))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 10d2dd98b0227580fe0bd4f589bbfa0fa1712096 -->

### What's Changed
* feat(chat): honor self-hosted limits, repair live tools and rewind workspace steps by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/647


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.9...nexa-monorepo-v0.22.10
<!-- nexa:merged-prs:end -->

## [0.22.9](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.8...nexa-monorepo-v0.22.9) (2026-12-04)

### Highlights

- Start a duplex call from the waveform in an empty chat. Voice from either side sends ripples through a quiet overhead map of particles. The water follows your theme, including custom themes, and respects reduced motion.
- Find the duplex connection and voice model in the collapsible provider settings. Choose a screen, window or camera from the capture menu. Dictation continues when that menu closes.
- Repeated and partially overlapping Qwen Audio Live packets play once. Muting, interrupting and ending a call keep the microphone and reply audio in sync.
- Open multi-agent orchestration from the chat menu. Inspect Fleet runs and manage the conversation’s Git worktrees in the sidebar.
- Choose thinking levels reported by the selected ACP or local runtime model. Strata v0.2.26 supports Off, Low, High and XHigh for Qwen4 35B. GitHub Copilot CLI refreshes its controls after a model switch. Unknown local models use the server default.
- Recognize providers by their bundled logos and find current model routes, including Qwen4 35B on OpenRouter. OpenRouter speech uses each model’s available voices and audio formats.

### Features

* **chat:** upgrade duplex calls, agent sidebars and provider controls ([#644](https://github.com/MLGBJDLW/Nexa/issues/644)) ([f782c40](https://github.com/MLGBJDLW/Nexa/commit/f782c40c0e681f12ac6b78cbb7bf71deddcc0493))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at f173df4efcc0059199cd2bb774a53ab6daab9ab4 -->

### What's Changed
* feat(chat): upgrade duplex calls, agent sidebars and provider controls by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/644


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.8...nexa-monorepo-v0.22.9
<!-- nexa:merged-prs:end -->

## [0.22.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.7...nexa-monorepo-v0.22.8) (2026-12-03)

### Highlights

- Open the chat composer’s three-dot menu to choose Mixture of Agents, adjust orchestration quality or open the multi-agent workflow editor. MoA is available on API connections.
- Find evidence collections under Knowledge. Existing collection links open the same records there. The expanded file panel can open a local presentation, document or spreadsheet.
- Active chats use a single highlight. Sidebar icons respond to hover, keyboard focus and press, and respect the system’s reduced-motion setting.
- Reopening Tasks clears a selection whose run was deleted. Older runs still open from their links. Live recordings can be closed, deleted or paged through without loading every transcript.
- Choose Gemini 4 Live and use reference images or videos with five more Runway models. Regional model choices, retirement dates and tool-call handling now follow the serving endpoint. ACP model search works in catalogs with over 1,500 entries.

### Features

* **catalog:** expand provider model coverage and large ACP sessions ([#643](https://github.com/MLGBJDLW/Nexa/issues/643)) ([1ca93c7](https://github.com/MLGBJDLW/Nexa/commit/1ca93c7a2bdb1fc2f2e2f3a7730490d1dd496b56))
* **workspace:** restore agent controls and manage recordings across devices ([#641](https://github.com/MLGBJDLW/Nexa/issues/641)) ([58a2d4c](https://github.com/MLGBJDLW/Nexa/commit/58a2d4c502bc1f454e9006df7f28c2f84f26e63d))


### Bug Fixes

* **catalog:** reconcile OpenRouter serving routes ([#639](https://github.com/MLGBJDLW/Nexa/issues/639)) ([9e6c93b](https://github.com/MLGBJDLW/Nexa/commit/9e6c93b1bc4e2effb2bc176af971a8cad72b1850))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 78316a5986435560c745c6b12ffd50d6140a6cf0 -->

### What's Changed
* fix(catalog): reconcile OpenRouter serving routes by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/639
* feat(workspace): restore agent controls and manage recordings across devices by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/641
* feat(catalog): expand provider model coverage and large ACP sessions by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/643


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.7...nexa-monorepo-v0.22.8
<!-- nexa:merged-prs:end -->

## [0.22.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.6...nexa-monorepo-v0.22.7) (2026-12-02)

### Highlights

- Run independent agents in private Git checkouts or ordinary document folders. Compare candidate patches, Office revisions and evidence references in Fleet. Shards inherit earlier changes, and the owner can apply them after their checks pass.
- Restore the original bytes of adopted documents from chat review history. Office candidates are checked for broken packages before adoption, and interrupted saves can resume without overwriting a subsequent edit.
- Use the Milestone review preset to consult advisors after gathering evidence. Signed-in Codex and GitHub Copilot accounts can provide tool-free second opinions.
- Use the voice button or type in the same conversation. Native realtime models can read scoped files, request approval for local actions and delegate longer tasks while the call continues.
- Delegate spoken tasks from GPT-Live in chat or a bound Live workspace. Session delegation and local function calls use their respective provider capabilities.
- Connect a Beijing or Singapore Model Studio workspace to Qwen Audio 3.1 Live, with separate handling for spoken replies, local functions and background delegations.
- Follow the agent's drawn pointer in the built-in browser. On Windows, a visible destination marker identifies foreground clicks, and physical intervention interrupts the action.
- Discover newly available models and current realtime capabilities in the provider picker. Retired routes remain identifiable in existing configurations.
- Select `ZHIPU/GLM-5.4` with an activated Beijing Alibaba Model Studio account. Refresh a workspace connection to discover its available models, declared tool and image support and token limits.
- Use GLM-5.4 on mainland and international Model API connections. Send multiple images and inline documents, stream tool calls and retain reasoning across tool results. Regional Tencent accounts, Volcengine Ark plans, OpenRouter, Vercel AI Gateway, Qiniu, Baseten, Friendli, Verda and ZenMux have their own presets and limits.


### Features

* **agent:** add Fleet workspaces, realtime tools and visible computer control ([#636](https://github.com/MLGBJDLW/Nexa/issues/636)) ([28163e8](https://github.com/MLGBJDLW/Nexa/commit/28163e88c0077d84b5a2f5fadb9d68cd332c3b01))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 28163e88c0077d84b5a2f5fadb9d68cd332c3b01 -->

### What's Changed
* feat(agent): add Fleet workspaces, realtime tools and visible computer control by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/636


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.6...nexa-monorepo-v0.22.7
<!-- nexa:merged-prs:end -->

## [0.22.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.5...nexa-monorepo-v0.22.6) (2026-12-02)


### Bug Fixes

* **voice:** remember duplex settings and make call controls explicit ([#632](https://github.com/MLGBJDLW/Nexa/issues/632)) ([7dd5505](https://github.com/MLGBJDLW/Nexa/commit/7dd55052c4739f467ef7ae04a4763122d5c2630e))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 7dd55052c4739f467ef7ae04a4763122d5c2630e -->

### What's Changed
* fix(voice): remember duplex settings and make call controls explicit by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/632


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.5...nexa-monorepo-v0.22.6
<!-- nexa:merged-prs:end -->

## [0.22.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.4...nexa-monorepo-v0.22.5) (2026-12-01)

### Improvements

- In Collections, attach exact source excerpts to a claim and export a Word report. Reopen the saved report to find the paragraph that needs review after a number, reporting period, or source changes. Open its current position in Word preview and review the old and new evidence side by side.
- Review whether several documents describe the same observation. Inspect suggested report identifiers, record a quoted reason and distinguish original evidence, retellings and unknown origins for each claim.
- From Search, teach amount, date and yes/no fields with positive and negative examples. Preview unseen documents, review conflicts such as a tax exclusion or a different quotation currency, and export values with their source references to Excel.
- Send selected missing workbook fields to a paired phone, then review returns by stable business key. A separate Excel draft preserves the source workbook and asks Excel to recalculate formulas when you open the approved draft.
- Compare two flat-rate offers in a common unit to find the exact break-even point. When the plausible usage range changes the cheaper choice, search current sources for the deciding quantity.
- Rehearse a cited claim alone or against another excerpt in a Collection. Answer three questions, review source quotes, scope and uncertainty, then continue with the citations in chat or voice.
- Try a proposed project memory on up to three stand-alone prior text requests. The same model answers each request with and without the rule. Vote before revealing which response used it, then edit or save the rule.
- Set a read-only workflow to wait for the required files for one store and reporting period. Inspect missing, duplicate or changed inputs and run a complete batch once.
- Build a shareable, local training exercise from completed browser steps. Author ordinary and exception paths, retry mistakes and compare the learner’s final business record with the intended result.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 5b1df635b9d59a185d317c9fea252d24671c84ad -->

### What's Changed
* feat(workspace): add evidence review, field collection and agent practice workflows by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/629


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.4...nexa-monorepo-v0.22.5
<!-- nexa:merged-prs:end -->

## [0.22.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.3...nexa-monorepo-v0.22.4) (2026-12-01)

### Improvements

- Start **Voice conversation** from Chat. Replies play automatically, and you can speak over them or share a camera or screen with a compatible voice model.
- Ask for tools and background work by voice. Nexa sends the request to the agent in the same chat, keeps its workspace and approval settings, and sends the result back to the voice model. The chat retains the voice transcript and task activity.
- Open **Settings → Providers** to find **Duplex voice models** below **Text to Speech** and **Speech to Text**. Each section can be expanded independently.
- Keep voice capture connected when a busy interface briefly delays microphone processing.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at eb994851bb33cbcd065d6cc01b22961ea8106a50 -->

### What's Changed
* feat(chat): bring duplex voice, tools, and background work into conversations by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/626


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.3...nexa-monorepo-v0.22.4
<!-- nexa:merged-prs:end -->

## [0.22.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.2...nexa-monorepo-v0.22.3) (2026-12-01)

### Improvements

- Open **Settings → Providers → Duplex voice models** or the **Live** workspace to choose an OpenAI, Gemini or Qwen voice model. Reuse a saved API key or open the matching provider's setup. Audio starts when you press **Start Live**.
- Search large knowledge libraries with source-scoped ranking. Compact vectors let Nexa skip unnecessary full-precision comparisons. Fresh installs start from a consolidated schema. Existing libraries perform historical repairs once and skip the scans on later launches.
- Share selected knowledge sources with an MCP client through a revocable, read-only grant. MCP tool calls can overlap within a single connection. Configure supported Runway, MiniMax and OpenRouter video models with the appropriate provider account.
- Start typing while the rich editor loads. The transcript keeps its scroll position as the editor appears. Switch chats without holding every unsent image in memory. Draft attachments stay encrypted in local temporary storage when available. Checkpoints now retain their own image references so images can survive deletion of the original message.
- Use the updated provider catalog, including newly available OpenRouter offerings and provider-specific retirement notices. Existing deployments retain their own model availability.
- Open the settings referenced by an enabled capability package. The smaller offline Office validator keeps its document schemas and validates DOCX, XLSX and PPTX files locally. The Linux desktop distribution uses link-time optimization to reduce the native executable size.

### Fixes

- Align the browser's visible pointer with trusted clicks after pinch-zoom and panning, and keep the drag indicator on the actual pointer throughout a canvas gesture.
- Keep long runs alive when the event queue fills during a slow save. Terminal output now arrives in ordered batches and the dock reconciles them with its opening snapshot. Cancelling a tool releases its resources while preserving the finish state of a command already sent to a shell.
- Keep paired phone sessions scoped to their device and conversation, recover after a public endpoint changes, and enforce image dimensions before submitting native Live screenshots.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at a132a19d4957168c9c2c833c29c57215d2f3349b -->

### What's Changed
* fix(catalog): reconcile December 1 provider lifecycle and routes by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/622
* feat(runtime): improve agent performance, duplex voice setup, and backend reliability by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/624


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.2...nexa-monorepo-v0.22.3
<!-- nexa:merged-prs:end -->

## [0.22.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.1...nexa-monorepo-v0.22.2) (2026-11-30)

### Improvements

- Talk with OpenAI Realtime, Gemini Live and Qwen Realtime in the Live workspace. Interrupt a spoken reply and keep talking. If playback falls behind, Nexa records the interruption and keeps the conversation open.
- Connect a local Strata server from provider settings, discover its installed models, and stream responses. Strata instances can use a custom address and a bearer token.
- Inspect a Windows window at native resolution with a detail crop. Use installed local OCR to locate visible text in a custom-drawn interface. Work with native combo lists, date pickers, Ribbon key sequences and modifier-click selections.
- Browser control can edit rich text, navigate the caret, scroll nested panels and recheck a clicked region even when another part of the page animates. Windows reuses fresh frames within an action and releases capture capacity after worker failures.
- Running tasks retain receipts from older screen observations while keeping recent screenshots, user uploads and file evidence. Claude receives each tool screenshot with its original tool call.
- Observe the main display on macOS 14 or later with Screen Recording permission, or the default screen in a local Linux X11 session. Each snapshot requires approval. Windows users can approve a filtered view of window titles when choosing between open documents.
- Use the Kimi Pro Latest route on OpenRouter. The model picker reflects updated GLM and OpenRouter limits and discovers SiliconFlow models for the selected operation.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at d2eff53639578e6173300c2239c1400bfbc64507 -->

### What's Changed
* feat(runtime): support duplex voice, local Strata and richer computer interaction by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/619


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.1...nexa-monorepo-v0.22.2
<!-- nexa:merged-prs:end -->

## [0.22.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.0...nexa-monorepo-v0.22.1) (2026-11-30)


### Bug Fixes

- Restore the 56px icon-only navigation rail at every desktop window width. Icons share a center line, and a rounded background marks the current page.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 02d1a278423e066ce8963c8cefa4dcc9fe0209ac -->

### What's Changed
* fix(desktop): restore the centered icon-only navigation rail by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/617


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.22.0...nexa-monorepo-v0.22.1
<!-- nexa:merged-prs:end -->

## [0.22.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.21.2...nexa-monorepo-v0.22.0) (2026-11-30)

### Improvements

- Save passages from search and the evidence reader to **Collections**. Mark whether each passage supports or conflicts with a claim, reopen its source location, and export a cited report as Markdown, Word with endnotes, or PowerPoint. Adding a folder includes supported document types by default.
- Switch the chat composer between **Everyday** and **Studio** controls. Preview how privacy rules affect a draft, or review the next assembled model request before sending it.
- Grant workspace sharing on both devices when pairing a phone. Send a collection or project to that phone, hand off conversations in either direction, and review incoming skills, themes and redaction rules before accepting them. Each phone’s grant can be revoked in **Connect**.
- The receiving phone can search permitted passages offline. Under its default privacy rules, PDF and Office passages retain their citations. To read a complete original of either type on the phone, explicitly copy it to **Files**. Word previews on a paired device also show the document’s supported embedded images.
- Alibaba Model Studio’s Beijing pay-as-you-go connections offer Xing 4.1 Preview for activated accounts. SiliconFlow China’s DeepSeek V4 Flash uses its supported reasoning levels. OpenRouter’s retired paid Nemotron 3.5 Content Safety route is removed from new selections. Saved configurations retain the model ID.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at a322d68430f213dacdb15f52fda8e00951380c15 -->

### What's Changed
* fix(catalog): retain retired paid Nemotron Safety route by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/613
* feat(workspace): carry verified evidence across desktop and Android by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/615


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.21.2...nexa-monorepo-v0.22.0
<!-- nexa:merged-prs:end -->

## [0.21.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.21.1...nexa-monorepo-v0.21.2) (2026-11-29)

### Improvements

- Computer Use draws its browser pointer at the point that receives the click, including inside zoomed, transformed or scrolled dialogs. A covered target is checked before input. On Windows, the Stop window stays visible and in place while the agent moves, clicks, verifies or waits. Window waits recheck transient changes until the requested deadline.
- Open a paired screen from a phone or browser. A new share clears the previous image and control selection. Actions and Stop apply to the displayed share. Static screens reuse their pixels, and the viewer shows whether input was delivered, verified or could not be confirmed.
- Select a paired Android device and app as a Computer Use target. Nexa uses the existing device permissions and action receipts. Revoking the phone grant ends its active viewers.
- Provider pickers recognize newly supported MiniMax H3 video options, refresh Mistral, xAI and ElevenLabs route information, and use direct DeepSeek V4 limits. SiliconFlow discovery follows the configured region and operation. Retired OpenRouter routes drop out of new selections while saved conversations keep their original IDs.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 21693a6744bc281e1c301d5cafe6a84c7e1cea5d -->

### What's Changed
* fix(catalog): verify three OpenRouter reasoning profiles by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/608
* fix(agent): preserve mobile input and verify computer waits and model routes by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/610
* feat(remote): align Computer Use pointers and keep paired screen control continuous by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/611


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.21.1...nexa-monorepo-v0.21.2
<!-- nexa:merged-prs:end -->

## [0.21.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.21.0...nexa-monorepo-v0.21.1) (2026-11-28)

### Improvements

- Open in Nexa and native app launches provide the window or browser target for the next computer action. A newly presented page requires a fresh observation before an inspection is complete. Browser clicks now scroll nested panels into view and check for covering elements.
- Choose **Improve prompt** in the composer to preview a rewrite. Supported connections use the selected model and privacy settings. Apply the suggestion to edit the draft before sending.
- Large file rollback checkpoints use lossless compression when it saves space. Restore checks the original length and digest. Existing checkpoints, message history and run records remain readable.
- Provider and image model pickers retain route information, recognize retired IDs and support restored OpenRouter Kimi routes and SiliconFlow China's Xing4.1 Preview. Account-specific models are discovered through the configured connection.
- Image discovery accepts active OpenRouter models that omit lifecycle metadata. Data-use and billing notices stay visible when the model list refreshes.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at e0add1e5498ebac1cea3d76a3a6ccde50f7860bd -->

### What's Changed
* fix(catalog): retain route disclosures and refresh scoped model lifecycle by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/604
* feat(chat): improve phone multitasking, storage and computer control by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/605


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.21.0...nexa-monorepo-v0.21.1
<!-- nexa:merged-prs:end -->

## [0.21.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.20.3...nexa-monorepo-v0.21.0) (2026-11-25)

### Breaking changes

- Experimental Code Mode returns the selected script value directly. Each live tool call has its own activity receipt. Enable the feature in Agent behavior to use it.

### Improvements

- GLM Coding Plan users can choose the mainland China or international endpoint and select GLM-5.4 as their default. Switching regions keeps the entered key. Existing model selections are preserved.
- The AI usage calendar adapts its color scale to the last 365 days and the active provider, model and operation filters. Days above 20 million tokens can now have different intensities. Select a day to see its exact usage.
- Storage settings show reusable SQLite pages as a striped portion of the database allocation. The report also accounts for growth still held in the write-ahead log without counting it twice.
- File search now uses one paginated tool for content matches across workspace files. Saved workflows and permissions keep working with the earlier tool name. Long searches can be cancelled, and multilingual working notes use their full character allowance.
- Experimental Code Mode lets the agent call local file and knowledge tools from a script. It can chain dependent reads, batch independent reads and return a short answer to the model. Individual tool calls appear in the activity trace.
- The model catalog includes three additional OpenRouter routes and removes unavailable OpenRouter and Ark entries from new selections. Saved model IDs are preserved.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 9833efe36037f4ec825b9664dc1ba955a6fa8b63 -->

### What's Changed
* feat(agent)!: introduce programmatic tool calls, support GLM-5.4 and refine usage and storage by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/601


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.20.3...nexa-monorepo-v0.21.0
<!-- nexa:merged-prs:end -->

## [0.20.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.20.2...nexa-monorepo-v0.20.3) (2026-11-24)


### Bug Fixes

- Desktop project chats now show the selected route immediately and can stream their first reply without waiting for a full workspace scan. File checks run when a tool, project hook, or restored task needs them.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at d37287815bbd43a02a54d17873cafdd24c2e64bc -->

### What's Changed
* fix(chat): unblock first replies in desktop project conversations by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/599


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.20.2...nexa-monorepo-v0.20.3
<!-- nexa:merged-prs:end -->

## [0.20.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.20.1...nexa-monorepo-v0.20.2) (2026-11-24)

### Desktop and chat

- Nexa opens its window while it restores local services and conversations. A slow workspace can finish opening after the retry prompt appears.
- Loading indicators move from a three-armed vortex through a field of connected particles into the Nexa mark and a helix. The system's reduced-motion setting selects a stationary mark.
- The chat speed display divides total measured output tokens by total measured time. It keeps its value between requests, handles replayed usage and starts a fresh average when you change model or connection.
- Clicking a navigation item dismisses its tooltip. Hovering again or navigating with the keyboard still shows the label.

### Model support

- Restore the Pareto 26.10 Preview route on OpenRouter and refresh published model limits, parameters and retirement dates. Model discovery now flags previously removed models that return.
- Add six speech recognition models on SiliconFlow China and IndexTTS-2 with its Alex voice on SiliconFlow International. Update HeyGen audio input support, Zhipu embedding limits and the retirement dates for Claude Opus 4.5 and Doubao Seed 2.0 Pro.
- Update the cookie dependency to 0.18.3 for the upstream private-cookie security fix.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 157b6d8eb69e6e95fae7527f866491a030a6211e -->

### What's Changed
* feat(desktop): improve startup feedback, average model speed and refresh provider catalogs by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/596


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.20.1...nexa-monorepo-v0.20.2
<!-- nexa:merged-prs:end -->

## [0.20.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.20.0...nexa-monorepo-v0.20.1) (2026-11-23)

### Features

- Type or paste Markdown directly into the chat composer. Formatting appears inline, with a single editable copy and support for selection, undo and IME composition.
- Ask the agent to install skills using an `npx skills add` command. Nexa imports the selected skills into its library and makes approved skills available to the agent.
- After saving a provider API key in setup or settings, choose which compatible features can use the same account. Nexa lists available connections for the selected endpoint, region and model, including speech, embeddings, image generation, web search and structured decisions.
- Loading indicators cycle through a vortex, the Nexa logo and a DNA double helix with an accelerating turn. Reduced motion displays the stationary logo.

### Bug Fixes

- Fork a conversation that contains privacy-protected tool output or notes. The live handoff and the reopened checkpoint agree, and a failed archive verification preserves the working context.
- Keep long Markdown drafts intact and discover models across every returned Codex catalog page.
- Add OpenRouter Perplexity retrieval and Recraft Flash routes, update DashScope regional image and speech models, and record published retirement dates without changing saved model IDs. International SiliconFlow accounts now have separate speech routes, and Qwen Live uses the configured account's workspace.
- Move embedding connection checks off the UI thread, reuse the saved account when retesting in setup, and preserve explicit proxy settings for regional speech providers.
- Update the native URL parser to version 2.5.9.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 0a318d53fef86e119a4915cdef19e1d650a9ff78 -->

### What's Changed
* fix(catalog): reconcile lifecycle notices and scoped routes by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/589
* fix(catalog): record OpenRouter image route sunsets by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/591
* feat(chat): edit Markdown inline and install agent skills from npx commands by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/592
* feat(providers): link API keys to compatible features and refresh loading indicators by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/593
* fix(context): verify forked history against its privacy projection by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/595


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.20.0...nexa-monorepo-v0.20.1
<!-- nexa:merged-prs:end -->

## [0.20.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.18...nexa-monorepo-v0.20.0) (2026-11-20)

### Features

- Search all conversations from the sidebar. Search message text as well as titles, read a matching excerpt and jump to the exact reply or steering message. Archived conversations can be searched separately.
- See formatted Markdown as you compose. Headings, lists, code and links use the same presentation when you send the message. Automatic rendering replaces the `/preview` command.
- Expand storage categories to see their largest files and SQLite tables, locations, sizes and cleanup options. A session permission lets the agent read the last measured report.
- Choose Fast or Ultrafast from the reasoning controls when your model and account support it. The helix and bubbles respond to the selected speed.
- Edit a project's appearance by clicking its icon. The picker offers 30 choices. Loading indicators now slow at the top of their orbit and accelerate on the descent, with support for reduced motion. [Workspace changes](https://github.com/MLGBJDLW/Nexa/pull/587)

### Bug Fixes

- Keep valid DeepSeek tool results when resuming a turn, and recognize Qwen4 Max reasoning and tool replay on Alibaba Token Plan in both regions.
- Deliver observed coordinate input to the built-in browser and show its cursor at dispatch. Stale positions are invalidated across same-document navigation.
- Reuse credentials already configured for the same structured-decision endpoint. Paid speed choices stay bound to the selected account, model and primary route.
- Wrap live run controls when the workspace narrows, and honor longer explicitly configured streaming idle timeouts.
- Return to the latest message after visiting an older search result, even in very long conversations. Formatting a draft no longer shifts the toolbar during a click.
- Update the model catalog, including account-reported Codex tiers, OpenRouter inventory and regional Vertex AI Claude routes. [Provider audit](https://github.com/MLGBJDLW/Nexa/pull/585)

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 9394d45fc0fe5816641ecad5284c7ad3057495b2 -->

### What's Changed
* fix(catalog): reconcile withdrawn deadlines and November 20 routes by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/585
* feat(workspace)!: search conversation history and improve agent controls across devices by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/587


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.18...nexa-monorepo-v0.20.0
<!-- nexa:merged-prs:end -->

## [0.19.18](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.17...nexa-monorepo-v0.19.18) (2026-11-19)

### Features

- Ask the built-in themes skill to apply a GIF, MP4 or WebM as a background, or import the file through Appearance. Existing theme plugins keep their v2 interface. Video pauses when the app is hidden, and reduced motion keeps the background still. [Animated themes](https://github.com/MLGBJDLW/Nexa/commit/a02fc935691d18c0177664710e55eed098a5db55)
- Follow the agent's cursor inside the active Browser Workspace tab. Tab-directed actions leave the system pointer free. [Browser cursor](https://github.com/MLGBJDLW/Nexa/commit/3d9909020be84485eb46a0c093e098074bd2bb71)

### Bug Fixes

- Return to a chat with its selected model, connection and reasoning setting. Native OpenAI keeps GPT-6.2 Astra selected when account defaults or conversation history finish loading. [Chat model selection](https://github.com/MLGBJDLW/Nexa/pull/582)
- Workspace rules and skills accept tool calls that include scheduler hints or unused empty installation fields. This avoids repeated validation errors while preserving checks for conflicting arguments. [Tool argument handling](https://github.com/MLGBJDLW/Nexa/commit/0096140e535cb10225a7dce7d1111ad31953d889)
- In the Windows browser, moving the physical mouse no longer rejects tab-directed actions. The agent pauses if the host window is hidden or the user takes over. Browser waits can continue while the page makes observable progress. [Browser continuity](https://github.com/MLGBJDLW/Nexa/pull/582)
- Refresh provider model aliases, retirements and supported voices, including Mistral, OpenAI and regional BigModel endpoints. Update verified external agent distributions for Gemini CLI, Cursor and Junie. [Model catalog evidence](https://github.com/MLGBJDLW/Nexa/blob/3c69b3c3704bab99ccae54f4b9fa3887ee36cdb6/docs/development/MODEL_CATALOG_EVIDENCE_2026_11_19.md)

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 3c69b3c3704bab99ccae54f4b9fa3887ee36cdb6 -->

### What's Changed
* feat(agent): add animated skins and preserve chat and browser continuity by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/582


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.17...nexa-monorepo-v0.19.18
<!-- nexa:merged-prs:end -->

## [0.19.17](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.16...nexa-monorepo-v0.19.17) (2026-11-19)


### Features

- Choose Gemini 4 Neon through the paid Google Gemini API, an eligible Vertex AI project, or OpenRouter. All three routes support low, medium, high and xhigh thinking. [Gemini and provider catalog changes](https://github.com/MLGBJDLW/Nexa/commit/43c1eb38bd93dc75300bbbe7cfe75bc78e30a642)


### Bug Fixes

* **catalog:** apply account-scoped OpenAI shutdown dates in model pickers ([c38fb54](https://github.com/MLGBJDLW/Nexa/commit/c38fb549e32739f1f7556d00da5bf90dd5b4e888))
* **catalog:** expose model identity matching to mobile choices ([226ec8d](https://github.com/MLGBJDLW/Nexa/commit/226ec8d6c7d27f3c688f63a4cb778313e2698f9b))
* **catalog:** preserve MiniMax subscription model redirects ([20da8f9](https://github.com/MLGBJDLW/Nexa/commit/20da8f92209cecab4f615b2214a9352e4836cb99))
* **models:** resolve regional embedding catalogs and retrieval settings ([ef5e7ba](https://github.com/MLGBJDLW/Nexa/commit/ef5e7ba79eee7cdfd9275030fc9d4369574a5d8c))
* **openai:** replay completed native Responses tool calls and streamed reasoning ([c3d8be8](https://github.com/MLGBJDLW/Nexa/commit/c3d8be8e86b88cd3716c3a8fea935865a4a316c9))
* **openai:** scope empty replay placeholders to the native provider ([76feec8](https://github.com/MLGBJDLW/Nexa/commit/76feec8d5bfc3420d8d61b10a156452fe334dee9))
* **remote:** release the picker action when the device panel closes ([63cc170](https://github.com/MLGBJDLW/Nexa/commit/63cc1705b662c37dfac7154e952764eaf4fcddb3))
* **remote:** share a paired desktop display without choosing an application ([784a0c2](https://github.com/MLGBJDLW/Nexa/commit/784a0c2acacd4527aba0ce0b7aa1f6038fc50d95))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 64d1e0d13f1e8cf07c29eaf031cf56fb063a2917 -->

### What's Changed
* fix(workspace): share paired desktop displays and restore native OpenAI tool turns by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/579


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.16...nexa-monorepo-v0.19.17
<!-- nexa:merged-prs:end -->

## [0.19.16](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.15...nexa-monorepo-v0.19.16) (2026-11-18)


### Features

* **browser:** deliver foreground chords, wheel and zoom through Windows input ([082b8bd](https://github.com/MLGBJDLW/Nexa/commit/082b8bdcdd087b96020423d31ea601a5c469f054))
* **catalog:** surface GPT-6.2 and refresh supported chat models ([95275a7](https://github.com/MLGBJDLW/Nexa/commit/95275a753d19ca23f3bdbcde493f5bbe110429f4))
* **chat:** reveal new streaming prose on desktop and phone ([1304444](https://github.com/MLGBJDLW/Nexa/commit/1304444917af912e46d4460bf2d260189e768689))
* **downloads:** show shared transfer progress across settings navigation ([364bf85](https://github.com/MLGBJDLW/Nexa/commit/364bf85693815e07b79ca171a37e5945acbc464f))
* **workspace:** update provider catalogs, browser input and transfer feedback ([fd24e4c](https://github.com/MLGBJDLW/Nexa/commit/fd24e4cbf044f697d8bb286d10cfcc0d61d50a8e))


### Bug Fixes

* **agents:** honor native model defaults and account policy ([12fd763](https://github.com/MLGBJDLW/Nexa/commit/12fd763a5c9c5794a90b8add024b38d1105c59ff))
* **browser:** preserve the direction of large Windows wheel gestures ([f5f8b8e](https://github.com/MLGBJDLW/Nexa/commit/f5f8b8e8bafedac5528dce2a50794c1874c16c34))
* **catalog:** select current chat defaults for each provider ([8a03d51](https://github.com/MLGBJDLW/Nexa/commit/8a03d516e4520a2c7f728fa0285685b5bdae2cd2))
* **cursor:** explain model-specific payment prompts ([fcbf678](https://github.com/MLGBJDLW/Nexa/commit/fcbf678b65d0c2a0a89f73794829b65d036baf50))
* **cursor:** recognize standalone payment hints across CLI formatting ([572e9fd](https://github.com/MLGBJDLW/Nexa/commit/572e9fd6952c6cf3bd194f6ec7a8d57938b3e0d2))
* **downloads:** keep progressing adapter and update transfers alive ([8f28dbc](https://github.com/MLGBJDLW/Nexa/commit/8f28dbc7928fdd5aecb022abf0b1ab80dd7dd88c))
* **embeddings:** preserve fixed dimensions for Voyage retrieval models ([7903ad2](https://github.com/MLGBJDLW/Nexa/commit/7903ad2555d3007b29f1d7b27b32e849fa9902a2))
* **images:** resolve native defaults and support documented image snapshots ([e435340](https://github.com/MLGBJDLW/Nexa/commit/e435340a5334f4cf0b6f679a234c62fa2bb4f246))
* **models:** align chat selection and runtime defaults with endpoint capabilities ([cc981e4](https://github.com/MLGBJDLW/Nexa/commit/cc981e40d1d8801583ad26f78f0409b41dd6aa56))
* **openai:** route supported Pro models through Responses ([b2208e8](https://github.com/MLGBJDLW/Nexa/commit/b2208e846413b077b94f31041331815982644057))
* **openrouter:** budget for observed provider pool limits ([ce41e20](https://github.com/MLGBJDLW/Nexa/commit/ce41e200dd56618ed3284cfcc3daa9eee100dfb1))
* **settings:** refresh unconfigured legacy image defaults ([2d4ec0e](https://github.com/MLGBJDLW/Nexa/commit/2d4ec0eda42c659a37822981e3f6de5a2d2dfb67))
* **settings:** use current endpoint-specific media model defaults ([1acc1ba](https://github.com/MLGBJDLW/Nexa/commit/1acc1ba723438757bacc5b9ad65dfec279dc1e93))
* **speech:** align transcription and synthesis with model-specific contracts ([bddae76](https://github.com/MLGBJDLW/Nexa/commit/bddae76bdfc5e2b1d2c5a272a884e64d7572d69e))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 02f567f233d178ba6943989b9057aa60fdbd58cd -->

### What's Changed
* feat(workspace): update provider catalogs, browser input and transfer feedback by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/576


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.15...nexa-monorepo-v0.19.16
<!-- nexa:merged-prs:end -->

## [0.19.15](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.14...nexa-monorepo-v0.19.15) (2026-11-18)

### Improvements

- Windows Computer Use follows verified dialogs and can capture all active displays in one screenshot. Window clicks, and ordinary clicks and drags on a foreground Browser Workspace tab, use the user's system cursor. A focus change or user takeover requires a fresh observation.
- Open local citations at a PDF page and its extracted lines, a Word paragraph, worksheet cells or a PowerPoint slide and speaker notes. Large text files open at the cited lines. Previews check the source revision before highlighting a passage.
- Office extraction returns a bounded preview or streams a complete export with source locations. The catalog includes GPT-6.2 Astra and Sol, updated media and embedding options, and 17 refreshed agent distributions. Saved configurations retain their original model IDs.

### Features

* **browser:** deliver foreground gestures through the Windows system pointer ([2cb04b4](https://github.com/MLGBJDLW/Nexa/commit/2cb04b4cd0eec8aa619302f11fde05812d13d407))
* **catalog:** expand Qianfan embeddings and refresh ACP distributions ([dea403e](https://github.com/MLGBJDLW/Nexa/commit/dea403e8fd878e8f4d4d0b74b435edaa0d572252))
* **catalog:** refresh November 18 models and GPT6.2 routing ([5f304a4](https://github.com/MLGBJDLW/Nexa/commit/5f304a494b867ce33a9a1fe63191395010a19325))
* **catalog:** refresh November 18 models and GPT6.2 routing ([de78432](https://github.com/MLGBJDLW/Nexa/commit/de784326a722d4840a2454057ec5930609dfb2fb))
* **citations:** locate document evidence across desktop and phone ([59917cf](https://github.com/MLGBJDLW/Nexa/commit/59917cf5ca1d34d14214b4d773613b9aead0d43b))
* **citations:** open revision-bound Office passage links ([e16cc28](https://github.com/MLGBJDLW/Nexa/commit/e16cc28e2b15d2eee29a8e5ff1625e6f0109153d))
* **citations:** open source passages from indexed and direct file reads ([12c1fb8](https://github.com/MLGBJDLW/Nexa/commit/12c1fb8722bda15ae47952295df50bdc95f198c8))
* **computer-use:** follow verified dialogs and observe the entire desktop ([bc4e003](https://github.com/MLGBJDLW/Nexa/commit/bc4e003d6070fbc1f0705a672135b860fafe9780))
* **computer-use:** use the system cursor and preserve dialog sessions ([66040ae](https://github.com/MLGBJDLW/Nexa/commit/66040ae26e32c8475c580cbec2ac5540486be5b1))
* **index:** preserve PDF text lines and exact workbook cell ranges ([e51c225](https://github.com/MLGBJDLW/Nexa/commit/e51c225e5e7ddd8f3191d40c207bad9c4a091f67))
* **office:** stream document evidence with source coordinates ([de773e5](https://github.com/MLGBJDLW/Nexa/commit/de773e5e57d1541560a1fd316c0af5ec26b9d92e))
* **preview:** open cited slides from bounded document snapshots ([7d7afd9](https://github.com/MLGBJDLW/Nexa/commit/7d7afd97745120e2df3c39b29bb5d2acf0b226fe))


### Bug Fixes

* **browser:** preserve observed focus before pointer dispatch ([93a5c9e](https://github.com/MLGBJDLW/Nexa/commit/93a5c9eb1b779e84cfc91e47f1f90034c92563f4))
* **build:** guard desktop glob matching against nested wildcard repetition ([201d9d2](https://github.com/MLGBJDLW/Nexa/commit/201d9d230b5104cf867d7221a47a22537866b22b))
* **citations:** preserve source locations in direct document reads ([dcc2340](https://github.com/MLGBJDLW/Nexa/commit/dcc234033ef1df61a0f9ce3f605fb82883419947))
* **computer-use:** drive the shared Windows cursor for foreground clicks ([874fef4](https://github.com/MLGBJDLW/Nexa/commit/874fef471fbc35876dbe7dea4251a99360888353))
* **computer-use:** verify the requested window and desktop scope ([89a6ca1](https://github.com/MLGBJDLW/Nexa/commit/89a6ca1a8dcdb4c62b95c8c42ca96ba16aef5ccc))
* **models:** omit retired options from new catalog selections ([fc81022](https://github.com/MLGBJDLW/Nexa/commit/fc810225015893f3f7bfa502c9bc40cb7f04ad87))
* **preview:** fall back to cited PDF pages and bound line highlights ([55c3ea5](https://github.com/MLGBJDLW/Nexa/commit/55c3ea52dc3830c094f9e42b2e1c6f37738d3e42))
* **preview:** preserve source line numbers for partial text selections ([c344055](https://github.com/MLGBJDLW/Nexa/commit/c344055f262774153c8e18a17d8a8f949f4764d2))
* **preview:** stream verified text windows from the cited line ([cc8ce0a](https://github.com/MLGBJDLW/Nexa/commit/cc8ce0a91aea7c0a7d0f4f4341a4fc2b83c7b1c9))
* **recovery:** follow verified modal handoffs in callback replay ([e371644](https://github.com/MLGBJDLW/Nexa/commit/e3716442fc92e7181aa96ffed2568046cc44af70))
* **recovery:** reinstate overview verification on a capable host ([c487129](https://github.com/MLGBJDLW/Nexa/commit/c4871296bd11cec52c229c189a8ba2b841cd4d9a))
* **recovery:** route external continuations from the saved task plan ([60b0d94](https://github.com/MLGBJDLW/Nexa/commit/60b0d94ddd700a775d5dbfd38678f296348b613b))
* **settings:** hide retired services in new API configurations ([3721352](https://github.com/MLGBJDLW/Nexa/commit/3721352f922cd351c753bedeebd4251c5c8de9dd))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 66040ae26e32c8475c580cbec2ac5540486be5b1 -->

### What's Changed
* feat(catalog): refresh November 18 models and GPT6.2 routing by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/571
* feat(citations): locate document evidence across desktop and phone by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/572
* feat(computer-use): use the system cursor and preserve dialog sessions by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/574


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.14...nexa-monorepo-v0.19.15
<!-- nexa:merged-prs:end -->

## [0.19.14](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.13...nexa-monorepo-v0.19.14) (2026-11-17)

### Improvements

- Auto search can answer a quick lookup with the connected model's hosted search, including DeepSeek Flash. Multi-source requests use the research tools. A research pack can now include up to 20 ranked results, with at most three page reads in flight.
- Web citations show the source site's icon when available. Search for a model by name, alias or compact spelling such as `Gemini4`.
- The catalog includes new speech and embedding choices, updated routed model limits, and confirmed retirements on OpenRouter and SiliconFlow China. Saved configurations retain their original model IDs.

### Features

* **agent:** improve web search, citations, model discovery and phone files ([f098798](https://github.com/MLGBJDLW/Nexa/commit/f098798c4a717af21cb8b6adbe493a2e42357c97))
* **catalog:** enable bounded Runway Flash text generation ([f7f2940](https://github.com/MLGBJDLW/Nexa/commit/f7f2940541fa462cd176af6cb896e23d7450c87f))
* **catalog:** reconcile verified embedding, speech and retired chat models ([fc08f4b](https://github.com/MLGBJDLW/Nexa/commit/fc08f4b06a1c9d3be9f02593366ea2b2052d083a))
* **chat:** show site icons alongside web citations ([7c8b8fe](https://github.com/MLGBJDLW/Nexa/commit/7c8b8fe3ffcea071fca17d59522b00ef5dd8f323))
* **mobile:** delete individual files from the phone workspace ([11ca602](https://github.com/MLGBJDLW/Nexa/commit/11ca602fefdf071b4cce9faa1410ad8ed07968fe))
* **models:** match compact names and aliases across model pickers ([d02ae30](https://github.com/MLGBJDLW/Nexa/commit/d02ae3090331fcbe6b577bb7b9ccc1d61bfd4076))
* **search:** let research packs use the requested result count ([dcb1e94](https://github.com/MLGBJDLW/Nexa/commit/dcb1e94b8de2b1cf3ec4572dd8ff41c3d4a31818))
* **search:** route quick web lookups and multi-source research ([3d86bf7](https://github.com/MLGBJDLW/Nexa/commit/3d86bf72dc492fd567e8b160e769e2f8f18a35b3))


### Bug Fixes

* **catalog:** keep a stable GLM Flash fallback across routed providers ([17a7633](https://github.com/MLGBJDLW/Nexa/commit/17a76339a3776d238bb91d600990ec50e7dde262))
* **catalog:** refresh routed limits and verify expired embedding status ([102217f](https://github.com/MLGBJDLW/Nexa/commit/102217f3300cf70548f6a4cb903f9832a558e6c3))
* **search:** honor multi-source requests and resumed evidence requirements ([18fa38c](https://github.com/MLGBJDLW/Nexa/commit/18fa38cae2510f4e3a2e4daaf45a5cc5b630c313))
* **search:** resolve hosted tools against the physical fallback route ([89ad2f4](https://github.com/MLGBJDLW/Nexa/commit/89ad2f4af755e4ccbafa9c20eb789e13b2f9cc34))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at f098798c4a717af21cb8b6adbe493a2e42357c97 -->

### What's Changed
* chore(catalog): refresh verified November 17 model metadata by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/567
* feat(agent): improve web search, citations, model discovery and phone files by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/569


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.13...nexa-monorepo-v0.19.14
<!-- nexa:merged-prs:end -->

## [0.19.13](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.12...nexa-monorepo-v0.19.13) (2026-11-16)

### Improvements

- Show reasoning as OpenRouter sends it, including during hosted web search. Preserve signed reasoning across tool calls and avoid repeating text when a provider sends its final summary.
- Find Gemini 4 Argon, Carbon, Hydrogen and Claude Fable 5.2 even with a model list cached by an older release. Add Qwen4 Max on supported endpoints and hide retired OpenRouter routes from new selections.
- Let long tasks inherit the agent's delegation budget. A new Custom profile no longer sets a six-call limit. To remove a previously saved limit, clear Calls / turn in the Custom profile and Max worker calls / turn in the agent settings.
- Read up to three search results concurrently while preserving citation order and failed-page snippets. Decode supported Bing result links locally and retain distinct pages identified by query parameters.

### Features

* **catalog:** reconcile account discoveries with current provider models ([2d3d92c](https://github.com/MLGBJDLW/Nexa/commit/2d3d92c52f2b9c04f477a497cddb13a8d69bab49))


### Bug Fixes

* **catalog:** honor endpoint retirements when selecting saved models ([3200739](https://github.com/MLGBJDLW/Nexa/commit/3200739d4568aa085990c7996714597855b90771))
* **delegation:** explain how to clear an explicit call limit ([788d6b0](https://github.com/MLGBJDLW/Nexa/commit/788d6b08cbbd44355ffff697170cca21e70fe412))
* **delegation:** inherit automatic budgets across orchestration profiles ([e97f911](https://github.com/MLGBJDLW/Nexa/commit/e97f911c87b9a9625989759368b21280c8027af5))
* **delegation:** retain the reserved-credit diagnostic contract ([043bde3](https://github.com/MLGBJDLW/Nexa/commit/043bde367298dd80b7c04056132752920a1519ad))
* **providers:** stream OpenRouter reasoning and preserve model replay contracts ([8014391](https://github.com/MLGBJDLW/Nexa/commit/80143912a3b73c94b009cdd73ce24c1e6a747b5f))
* **streaming:** surface OpenRouter Responses reasoning during hosted search ([20e0674](https://github.com/MLGBJDLW/Nexa/commit/20e06746c3b1b52f46bb4c6296f446dab79cd6bd))


### Performance Improvements

* **search:** overlap ranked page reads on desktop and mobile ([6961187](https://github.com/MLGBJDLW/Nexa/commit/696118720ee9e71db4d1132ed8268412d96f0c47))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 043bde367298dd80b7c04056132752920a1519ad -->

### What's Changed
* feat(runtime): stream OpenRouter reasoning, refresh model choices and accelerate web research by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/564


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.12...nexa-monorepo-v0.19.13
<!-- nexa:merged-prs:end -->

## [0.19.12](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.11...nexa-monorepo-v0.19.12) (2026-11-14)

### Improvements

- Keep generation speed visible in desktop and phone chat between responses, during tools and while timing is unavailable. Clear the previous measurement when the conversation, connection or model changes.
- Run longer inline scripts and argument lists without the former 8 KiB per-argument and 32 KiB aggregate restrictions. Keep exact arguments, preserve access checks, and explain recovery when the operating system rejects a command's size.
- Add 60 compatible model records, including missing SiliconFlow chat and embedding models, Singapore Qwen4 Token Plan access, and regional Alibaba and Ark routes.
- Refresh OpenRouter Gemini 4 reasoning controls, tool support, modalities and model limits. Preserve endpoint-specific settings and verified retirement records.
- Discover current OpenRouter capabilities with isolated account caches and retain the last successful catalog when a refresh fails.
- Check provider and aggregator inventories daily, report credential gaps explicitly, and avoid treating Google's text listings as image or speech catalogs.


### Features

* **runtime:** refresh model catalogs, retain TPS, and allow long shell arguments ([#562](https://github.com/MLGBJDLW/Nexa/issues/562)) ([16b9f8f](https://github.com/MLGBJDLW/Nexa/commit/16b9f8f78eae82609308ff0d194cd1f7c888d621))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 16b9f8f78eae82609308ff0d194cd1f7c888d621 -->

### What's Changed
* feat(runtime): refresh model catalogs, retain TPS, and allow long shell arguments by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/562


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.11...nexa-monorepo-v0.19.12
<!-- nexa:merged-prs:end -->

## [0.19.11](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.10...nexa-monorepo-v0.19.11) (2026-11-14)


### Improvements

- Ask for a Windows control to expand or collapse explicitly. Nexa reads its expansion state and avoids sending input when the requested state already holds.
- Observe a window and its open native or accessible popup menus together, including items outside the parent frame. Click an observation-scoped menu item after checking its live owner and hit target.
- Verify a menu command against an expected parent window title or inspect the fresh parent capture. Open the parent and menu screenshots separately in desktop chat.

### Features

* **computer-use:** verify Windows expansion and owned popup menu actions ([#560](https://github.com/MLGBJDLW/Nexa/issues/560)) ([45b52c0](https://github.com/MLGBJDLW/Nexa/commit/45b52c06dbc93bcac44e598243c8775d9606373f))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 45b52c06dbc93bcac44e598243c8775d9606373f -->

### What's Changed
* feat(computer-use): verify Windows expansion and owned popup menu actions by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/560


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.10...nexa-monorepo-v0.19.11
<!-- nexa:merged-prs:end -->

## [0.19.10](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.9...nexa-monorepo-v0.19.10) (2026-11-14)


### Improvements

- Read selected or visible text from a Windows editor that exposes accessibility text ranges. Password fields are excluded and incomplete observations are identified.
- Prevent an old screenshot from authorizing input after a newer capture of the same window. Stop guarded input when physical-input monitoring is unavailable.
- Bound accessibility scans in large windows and require a unique target before a semantic action.
- Deliver current control IDs and states to external agents while keeping Windows screen text out of durable chat summaries.

### Features

* **computer-use:** improve cross-platform observation and verified input ([#557](https://github.com/MLGBJDLW/Nexa/issues/557)) ([43ca435](https://github.com/MLGBJDLW/Nexa/commit/43ca4359d5bd242bedd5cd35f86acf012aaf0f3a))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 43ca4359d5bd242bedd5cd35f86acf012aaf0f3a -->

### What's Changed
* feat(computer-use): improve cross-platform observation and verified input by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/557


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.9...nexa-monorepo-v0.19.10
<!-- nexa:merged-prs:end -->

## [0.19.9](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.8...nexa-monorepo-v0.19.9) (2026-11-14)


### Improvements

- Keep HTML, Nexa UI and Mermaid previews interactive when chat activity is folded, including after reopening a conversation.
- Use DeepSeek's hosted search on supported Responses models. Flash can also read URLs and carry signed page results into follow-up questions, even when one page fails.
- Apply Cursor reasoning effort through its model picker. Deliver steering during active external-agent turns and distinguish measured generation speed from whole-turn throughput.
- Bundle the Computer Use skill for Windows desktop actions, report incomplete accessibility scans, and reuse captured frames when waiting for a screen change.
- Refresh model and ACP adapter catalogs, hide retired routes from new selections, and preserve saved configurations.

### Features

* **chat:** improve cross-platform previews, web tools, and agent controls ([#554](https://github.com/MLGBJDLW/Nexa/issues/554)) ([5aa645d](https://github.com/MLGBJDLW/Nexa/commit/5aa645dbddd3de1fc2fad729228af50320c7bd28))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 5aa645dbddd3de1fc2fad729228af50320c7bd28 -->

### What's Changed
* feat(chat): improve cross-platform previews, web tools, and agent controls by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/554


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.8...nexa-monorepo-v0.19.9
<!-- nexa:merged-prs:end -->

## [0.19.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.7...nexa-monorepo-v0.19.8) (2026-11-13)

### Improvements

- Keep long-running agent checkpoints alive during temporary database queue pressure while preserving bounded admission, cancellation and durable completion.
- Reduce native ACP and subscription streaming overhead with a bounded memory FIFO and ordered SQLite overflow.
- Keep previously loaded phone conversation turns stable during live streaming, and preserve refreshed attachment and steering metadata.
- Refresh verified ACP distributions, add Kimi Code, Kiro and OpenCode V2, retire the archived Kimi CLI, and preserve saved Autohand launch compatibility.
- Add verified HeyGen Decisions choices and announced OpenRouter retirement dates without changing saved model selections.
- Update locked Quinn dependencies to address published protocol and UDP security advisories without enabling HTTP/3.


### Performance Improvements

* **agent:** reduce streaming overhead and refresh provider support ([#551](https://github.com/MLGBJDLW/Nexa/issues/551)) ([72128a9](https://github.com/MLGBJDLW/Nexa/commit/72128a9b142267d7368746985c77f113f8385d6d))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 72128a9b142267d7368746985c77f113f8385d6d -->

### What's Changed
* test(catalog): preserve unique opt-in Decider routes by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/549
* perf(agent): reduce streaming overhead and refresh provider support by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/551


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.7...nexa-monorepo-v0.19.8
<!-- nexa:merged-prs:end -->

## [0.19.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.6...nexa-monorepo-v0.19.7) (2026-11-13)

### Improvements

- View and control an explicitly shared Windows window from a paired phone or browser. Select one window locally, grant control separately, and use touch-friendly input, scrolling, keyboard controls and zoom.
- View an authorized Android phone from desktop, with taps, focused text entry, scrolling, Back and Home. Stop, collapse and disconnect cancel the viewer and pending input.
- Keep desktop Live capture running while navigating between pages, with a persistent Return to Live / Stop banner and saved connection, model and capture preferences.
- Reduce repeated web requests and resolve independent search redirects concurrently while preserving source extraction, freshness validation and evidence.
- Persist phone action receipts and interrupted outcomes without automatically replaying uncertain input.
- Keep storage accounting separate from conversation and model loading, and reuse completed usage snapshots on desktop and phone.
- Refresh verified provider/model routes and endpoint-specific reasoning settings while preserving saved model selections and retirement diagnostics.
- Use Nexa's own workspace-menu logo, prevent usage tooltips from intercepting streamed replies, and restore Windows release-build compatibility with the updated Rust toolchain.

### Screen-sharing availability

Native desktop window sharing and control currently require Windows. Desktop can also view an Android phone that explicitly enabled phone control. Other desktop platforms retain supported Live system-screen capture; arbitrary iOS cross-app control is not available.

Paired screen views refresh approximately once per second after each capture completes. They support deliberate interaction rather than high-frame-rate video or continuous dragging. Screen grants and OS capture permissions are not restored after restart.


### Features

* **app:** add cross-device screen assistance and responsive persistent tools ([#547](https://github.com/MLGBJDLW/Nexa/issues/547)) ([ea08132](https://github.com/MLGBJDLW/Nexa/commit/ea08132dd99c28aba6b58d5164abc202bb78a06a))


### Bug Fixes

* **catalog:** add Gemini Decisions and restore release checks ([#546](https://github.com/MLGBJDLW/Nexa/issues/546)) ([c2527c3](https://github.com/MLGBJDLW/Nexa/commit/c2527c33a1863ee239a02000ada7be5fd49ca038))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at ea08132dd99c28aba6b58d5164abc202bb78a06a -->

### What's Changed
* fix(catalog): add Gemini Decisions and restore release checks by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/546
* feat(app): add cross-device screen assistance and responsive persistent tools by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/547


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.6...nexa-monorepo-v0.19.7
<!-- nexa:merged-prs:end -->

## [0.19.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.5...nexa-monorepo-v0.19.6) (2026-11-12)

### Improvements

- Stop repeated follow-up answers after a task is finished while preserving productive long-running agent work.
- Show request-level token throughput in desktop context details, with correct persistence and conversation isolation.
- Consolidate storage categories and storage locations under Data & Privacy.
- Fill mobile browser conversation rows during archive, restore, and delete gestures, respecting reduced motion.
- Refresh verified native and OpenRouter model routes, endpoint-specific reasoning and token budgets, and retirement states.
- Update bundled SQLite and affected runtime dependencies to address disclosed vulnerabilities while preserving database compatibility.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 8d7ab479a90271aaa2212918fde4a7914e1687fe -->

### What's Changed
* feat(app): improve mobile actions, task completion and token metrics by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/542


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.5...nexa-monorepo-v0.19.6
<!-- nexa:merged-prs:end -->

## [0.19.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.4...nexa-monorepo-v0.19.5) (2026-11-07)

### Fixes

- Restore tools across desktop model providers by declaring the video tool package owner. Quarantine undeclared tools while preserving other authorized tools, and report invalid package configuration before model execution.
- Restore touch swipes for active and archived phone conversations, and make Markdown tables fill the available chat width.
- Preserve uploaded images in phone history with lazy attachment loading; add gallery and camera choices to the attachment menu.
- Show verified web and downloaded workspace images inline with reply text on desktop and phone.
- Run inline HTML timelines in standalone phone chat using the shared isolated preview host.
- Replan leaked DeepSeek DSML text through structured tool dispatch instead of treating it as a completed action; retain the existing no-progress guard.
- Fit the desktop terminal to its padded container without clipping columns.
- Scope automatic local image previews to authorized roots and reject network/device paths and symlink escapes before reading.
- Restore native Android camera capture and file sharing from chat previews.
- Add the paid and free OpenRouter LFM3-1.7B chat routes and refresh announced chat and embedding retirement dates without changing saved model selections.
- Add the OpenRouter Parallel Decisions Fast free route, preserving per-question refusals and source citations in structured decision results.



### Features

* **chat:** restore mobile interactions, inline media and desktop tools ([#538](https://github.com/MLGBJDLW/Nexa/issues/538)) ([b64f679](https://github.com/MLGBJDLW/Nexa/commit/b64f679337d04e869bc4721650c03de043c64365))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at b64f679337d04e869bc4721650c03de043c64365 -->

### What's Changed
* feat(chat): restore mobile interactions, inline media and desktop tools by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/538


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.4...nexa-monorepo-v0.19.5
<!-- nexa:merged-prs:end -->

## [0.19.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.3...nexa-monorepo-v0.19.4) (2026-11-06)

### Paired phones and model support

- Paired phones can steer the active desktop run and manage conversation schedules through the existing desktop workflow scheduler. Run identity, approval requirements and saved tool grants are checked by the execution host.
- Add Jina dense embedding models with model-specific task and dimension settings, Gemini Omni chat routes, and Together Tev1 decision routing. Record announced OpenRouter shutdown dates, hide the unserved NVIDIA free route, and remove the closed Yi service from new connection choices.


### Features

* **mobile:** improve phone conversations, scheduled tasks and model support ([#535](https://github.com/MLGBJDLW/Nexa/issues/535)) ([8b488be](https://github.com/MLGBJDLW/Nexa/commit/8b488be46355fd70c0d2d3f3269271671239569a))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 8b488be46355fd70c0d2d3f3269271671239569a -->

### What's Changed
* feat(mobile): improve phone conversations, scheduled tasks and model support by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/535


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.3...nexa-monorepo-v0.19.4
<!-- nexa:merged-prs:end -->

## [0.19.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.2...nexa-monorepo-v0.19.3) (2026-11-06)

### Codex workspace access

- Codex subscription chats can find the available file, shell and desktop actions for the selected workspace even when the MCP resource list is empty. Nexa groups these actions under `nexa` and supplies flat tool names to older app-servers that require them.
- Codex ACP chats can use the workspace tools allowed by Nexa's existing approval and access settings.
- In a live acceptance run, `gpt-6.1-sol` listed a temporary workspace, read and edited a file, verified the saved contents and ran `git --version`.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at f37d9806b12b356758aec68cb711939b726af1dc -->

### What's Changed
* fix(assistant): restore external Codex workspace access and organize conversations by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/532


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.2...nexa-monorepo-v0.19.3
<!-- nexa:merged-prs:end -->

## [0.19.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.1...nexa-monorepo-v0.19.2) (2026-11-06)

### Desktop assistant and provider settings

- External ACP agents can discover and call Nexa tools through a turn-scoped MCP server. Calls retain the existing workspace, approval and duplicate-delivery protections; native Codex and Copilot keep completion checks alive after tool dispatch ends.
- Model storage settings now show measured disk usage, a category breakdown and conversation management. Views reuse a scan that is already in progress.
- Speech recognition and synthesis can reuse a compatible saved provider connection at request time. Rotating or deleting that key takes effect without resaving voice settings; an explicit speech key still takes precedence.
- Cursor's external-agent setup accepts a masked Cursor API key and discovers the models available to that account. Grok API keys continue to use the separate xAI provider.
- Update OpenRouter chat and video choices and hide four unserved MiniMax routes from new selections. Existing saved model IDs are preserved.
- Separate desktop release maintenance from mobile-only changes, including independent release PR labels and tags.
- Hold the left mouse button in the chat input to dictate. Release to finish and review the editable draft; the microphone button remains available.


### Features

* **assistant:** add hold-to-dictate, mobile chat controls and external agent tools ([#529](https://github.com/MLGBJDLW/Nexa/issues/529)) ([0b6a3f4](https://github.com/MLGBJDLW/Nexa/commit/0b6a3f46e2b96504dea2e011f77ce92bb690da81))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 0b6a3f46e2b96504dea2e011f77ce92bb690da81 -->

### What's Changed
* feat(assistant): add hold-to-dictate, mobile chat controls and external agent tools by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/529


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.1...nexa-monorepo-v0.19.2
<!-- nexa:merged-prs:end -->

## [0.19.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.0...nexa-monorepo-v0.19.1) (2026-11-05)

### Desktop and paired-device fixes

- Improve narrow-panel Markdown, structured charts, tables and HTML previews. Mermaid diagrams can be viewed at their original size without expanding the surrounding conversation.
- Keep nested dialogs and shared touch controls usable across compact layouts.
- Recover paired phone control with Home or an explicit app launch when Android temporarily exposes no accessible UI. Targeted clicks, text, scrolling and coordinate input continue to require fresh evidence.
- Refresh accessibility observations and handle transient screen changes without replaying uncertain actions.

### Release notes

Desktop release notes and updater history omit dedicated mobile-only sections, and generated desktop notes exclude mobile-only pull requests. Mobile releases publish only their own current changelog entry.

This is a patch release from Desktop 0.19.0. Source validation includes full hosted CI, Windows/Linux native checks, browser regressions and Android control acceptance; physical Samsung/QQ behavior remains a separate device check.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 43eb18e9988a284c065e070f4b5de0f7b166413b -->

### What's Changed
* fix(mobile): repair Android control, voice and responsive rendering by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/526


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.19.0...nexa-monorepo-v0.19.1
<!-- nexa:merged-prs:end -->

## [0.19.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.18.1...nexa-monorepo-v0.19.0) (2026-11-05)

### Mobile and desktop continuity

An explicitly enabled paired computer can control the phone through the existing authenticated connection. Phone actions retain device and session ownership, validate the current app, screen pixels and geometry, and return fresh observations after actions or stale targets. Unicode input is checked after accessibility writes, with Android 13+ native-editor fallback for supported focused fields. Stop, disconnect and revocation cancel pending work without replaying uncertain input.

Desktop computer control retains observations across longer model pauses and shares cache space fairly between conversations. Native window identity, pixels, geometry, user-input epochs and single-use action receipts remain checked before input.

### Mobile 0.3.0 workflow

- Stream answer and thinking blocks during execution with stable identities and UTF-8 offsets for durable reconnect replay.
- Reuse an untouched blank draft until the first send. Combine Send and Stop with a short transition that respects reduced motion, and add archive, restore and confirmed deletion in the chat drawer.
- Configure shared web search and DeepSeek Search & Fetch on the phone. Saved keys stay masked in forms and are protected by an Android-keystore-wrapped settings key; delayed saves preserve newer edits.
- Choose system or on-device speech recognition, save language preferences, inspect service status, test dictation and open the relevant Android settings. The floating assistant docks to either edge and restores its position.
- Show categorized storage usage and support paginated bulk archiving and confirmed deletion while guarding active work.

### Context and conversation settings

Continuous context is an experimental desktop option and the mobile default. It reuses durable history checkpoints, retains current instructions and recent progress, and keeps older evidence available through history tools without an extra summarization request or routine compaction notifications. Reopening a mobile chat restores the same durable context projection.

Custom system prompts retain their complete policy text instead of fixed-size or fractional truncation. Requests that cannot fit the actual model capacity fail explicitly. Conversation-specific connection, model and reasoning choices survive schedules, other windows and checkpoint branches. A deleted connection leaves an explicit replacement picker available instead of silently switching accounts. Reasoning controls retain intensity selection without the obsolete on/off toggle.

Interactive explanations prefer inline structured UI. Completed replies receive local follow-up choices when usable model-supplied suggestions are absent.

### Provider protocols and lifecycle

- Refresh endpoint-specific model catalogs, reasoning contracts, Decisions requests, image quality options and retirement metadata without silently replacing saved models or free routes with paid ones.
- Add validated Recraft SVG generation, preview and saving for six vector-image models.
- Add Voxtral realtime transcription and WebSocket speech synthesis. Synthesized audio is played after reception completes.
- Add durable OpenRouter video jobs to desktop chat, including approval, status queries, output retrieval and account-bound recovery. Repeated execution retries reuse the same job; separately approved invocations create distinct jobs even when a provider repeats tool-call IDs.
- Expose 27 executable OpenRouter video models. Four specialized editing, upscaling and avatar routes remain unavailable until their dedicated request parameters are verified.
- Preserve historical tool evidence when switching an existing conversation to Grok Multi-Agent, while omitting unsupported executable client-tool envelopes.

### Release and validation

Desktop and mobile retain independent versions and release tags. Mobile frontend checks follow the shared import graph, and mobile-only changes do not independently bump the desktop release.

Verification covers hosted CI, focused provider and durable-session contracts, browser regressions, Windows native compilation, Android ARM64/x86_64 builds, emulator cold start and eight Android instrumentation checks. Physical microphones, OEM background policies, paid-provider inference and account entitlements remain separate acceptance boundaries. Release verification checks public metadata, manifests and signing receipts without downloading installers or release APKs.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 285f1c30f4d5d756ac201ef513eb497f5d0d8830 -->

### What's Changed
* fix(catalog): complete OpenAI retirement metadata by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/524
* feat(agent): strengthen mobile and desktop continuity by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/523


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.18.1...nexa-monorepo-v0.19.0
<!-- nexa:merged-prs:end -->

## [0.18.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.18.0...nexa-monorepo-v0.18.1) (2026-11-04)

### Android assistant and Mobile 0.2.0

First launch now offers local setup, computer pairing or setup deferral. Scan the desktop pairing QR code with the native camera, or paste the link. Phone settings explain restricted settings, disconnected accessibility services and vendor battery restrictions with relevant system links.

Phone chat gains Android dictation and read-aloud, web search and URL fetching, image input, searchable BYOK provider/model choices, saved thinking with on-demand paging, and follow-up suggestions. Ask/Allow all is available beside the composer. Plan remains read-only, including after interruption and restart; continuation restores the original model connection and execution policy.

Android 11+ screenshot observations support verified coordinate taps. An optional draggable assistant bubble opens chat and exposes Stop. Notification approval preserves the intended target while still rejecting changed content, foreground identity, geometry or lock state. Routine task notifications are silent; approval requests and completed background replies remain visible. Launcher icons now use a consistent safe area.

### Desktop interaction

A compact radial menu opens on blank workspace areas and follows the active theme. It reuses existing commands for sources, browser, new chat, terminal and the command palette, respects native editing menus, fits viewport edges and supports keyboard navigation.

### Provider contracts and maintenance

- Add Bailian Beijing Kimi K3.1 Pro and Highspeed with endpoint-specific reasoning replay, tool schema and parameter handling.
- Refresh Mistral Large 4 and GLM 5.3 reasoning controls, including migration of the former Large 4 disabled setting, and add the documented hosted DeepSeek V4.1 Flash 1017 route.
- Preserve saved Voyage embedding aliases and index identities after the OpenRouter namespace change; refresh documented Decisions choices and endpoint-specific retirement metadata without silently moving free or retired selections to paid alternatives.
- Reuse cloud model discovery across hosts, invalidate stale picker caches after connection changes and keep readable answer text separate from thinking and suggestion metadata.
- Reserve Android APK packaging for independently versioned mobile releases. Ordinary PRs use lightweight mobile source checks; verified Release Please metadata updates skip redundant frontend builds.

Validation includes hosted CI, browser regressions, focused provider wire contracts and Android 16 emulator checks using a deterministic local provider. Native checks cover camera QR decoding, speech lifecycle, screenshot/action/outcome verification, notification approvals, overlay cancellation and Plan recovery. Physical-phone/OEM battery behavior, real speech recognition quality and paid-provider entitlement remain separate acceptance boundaries. Release verification checks public metadata, manifests and signing receipts without downloading installers.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 2382e30e5ac147baa964a41062dafd711355ad1b -->

### What's Changed
* feat(mobile): upgrade Android assistant capabilities and desktop interaction by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/521


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.18.0...nexa-monorepo-v0.18.1
<!-- nexa:merged-prs:end -->

## [0.18.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.14...nexa-monorepo-v0.18.0) (2026-11-03)

### Image editing in chat

Paint over the part of an image you want to change, adjust the selection with a brush or eraser, undo strokes, compare against the original, and send an edit request in the same conversation. Failed submissions keep the selection for retry. The original remains unchanged; supported providers receive a validated mask or reference guide through the existing image tool.

### Schedules stay with their conversations

Scheduled conversations now show a clock beside their sidebar title and a summary in the existing task capsule, including the next run, timezone and pause/resume controls. Startup promptly checks overdue tasks and reuses the originating conversation. Legacy task recovery retains its delivery target, and busy or deleted conversations are handled explicitly.

### Nexa Mobile starts at 0.1.0

The first native Android application has its own version and signed ARM64 release. It supports phone-local tasks and files, optional approved accessibility actions, and remote access to paired Nexa computers. It uses the shared agent runtime, durable task recovery and existing chat protocol. Credentials remain encrypted using Android Keystore.

The phone interface reuses Nexa's logo and adds a quiet chat canvas, history drawer, bottom sheets, swipe dismissal, Android Back handling, reduced-motion support and keyboard-aware layout. Desktop and mobile composers no longer draw an outer focus glow.

Paired native phones and computers can synchronize portable model connections and API keys in both directions. Each device retains its selected connection and local execution policy. Simultaneous edits are preserved as separate connections, retries retain stable identities, and local deletion is not silently undone by synchronization. Credentials stay in the native encrypted stores; the phone interface receives only connection metadata.

Model sharing requires Desktop 0.18 or later and a fresh native pairing grant. Existing pairings retain their previous permissions until paired again. Revoking access stops future synchronization; it does not erase credentials already copied to another device.

Android is the first native platform. iOS, native HarmonyOS, local voice capture and offline model inference are not included in Mobile 0.1.0. Phone tasks require a configured model connection.

### Reliability and maintenance

- Preserve cancellation status, checkpoint recovery and bounded message reads across native hosts.
- Enable or disable individual built-in skills in Settings. Choices survive restart and app updates, and the same state governs automatic selection, pinned skills, explicit activation and resource helpers.
- Persist rotated computer endpoints and handle remote revocation consistently.
- Refresh reviewed provider/model availability and lifecycle metadata; remove a retired image-model preset without silently rerouting saved selections.
- Include mobile development outputs in the existing safe cache-cleanup quota while retaining release bundles and signing material.

Validation includes hosted CI, focused browser regressions and native Android emulator checks using a deterministic local provider. Physical-device and paid-provider acceptance remain separate. Release verification checks public metadata, manifests and signatures without downloading installers.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 85ac6e0a86ec8f4daf6bf477ba58c6d02fc96131 -->

### What's Changed
* feat(mobile)!: add native Android tasks and shared connections for Nexa 0.18.0 by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/519


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.14...nexa-monorepo-v0.18.0
<!-- nexa:merged-prs:end -->

## [0.17.14](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.13...nexa-monorepo-v0.17.14) (2026-11-02)

### Highlights

- Notifications use a compact single-row layout with bundled structural styles, keeping the icon, text and close button aligned even when runtime styles are unavailable.
- Recover missing workspace folders from project and external-agent settings with explicit Create folder and Choose folder actions. External-agent profiles can return to automatic workspace selection, and launch errors point to the relevant controls.
- DOCX Spec and Markdown creation share consistent fonts and sizes across Western, East Asian and complex scripts, including titles, lists, tables, captions and headers/footers. Markdown keeps all six heading levels. Existing templates retain their typography and page geometry unless explicitly restyled, including templates that omit optional Word styles; font-only overrides preserve sizes, colors and spacing.

### Reliability

- Abandoned folder-selection and creation results cannot overwrite a later project or provider draft.
- First-send launch errors remain visible with recovery controls while preserving the unsent draft, and stale failures cannot cross chat navigation.
- Expanded existing regression coverage without adding dependencies or CI jobs. Workspace validation continues to preserve the selected directory and requires an explicit action before creating a missing folder.

### Model catalog

- Retired Mistral-hosted GLM-5.2 and OpenRouter Solar Pro 3 routes while preserving their historical identities and replacement information.
- Updated Kimi K2.6 and K2.7 Code access restrictions for newly registered accounts without prematurely removing routes still available to eligible accounts.
- The existing catalog audit now lists unavailable inventory candidates separately from confirmed retirements. Static validation covers 88 endpoint projections and 1,158 model projections; four public inventories were checked. Account-specific inference and entitlement are not implied by public discovery.

### Validation

All required source CI gates passed, including 443 browser regressions and 2,987 core unit tests, plus integration, native Windows/Linux, Office artifact and task-evaluator checks. Both Spec and Markdown DOCX specimens passed Open XML SDK validation with zero errors. Final code review reported no unresolved findings. Account-specific model availability and paid inference were not tested. Release verification uses metadata and updater manifests without downloading installers.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at bb44a90d5057ac0fc3fca362b642a5941d753a70 -->

### What's Changed
* feat(workspace): recover agent folders and polish document typography by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/517


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.13...nexa-monorepo-v0.17.14
<!-- nexa:merged-prs:end -->

## [0.17.13](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.12...nexa-monorepo-v0.17.13) (2026-10-30)

### Highlights

- **Compact thinking:** Thinking now fully collapses into a single header with a short activity summary beside the mood. Expand the trace to read the full content; the summary then hides.
- **Image generation:** A theme-aware neural connection animation shows activity while an image is being generated. Loaded images fade into view, remain visible outside collapsed thinking, and appear once during the live-to-history handoff. Reduced motion and cancelled or failed requests are handled explicitly.
- **Consistent menus:** Desktop dropdowns share themed surfaces, animated chevrons, keyboard navigation, native default selection behavior, and focus restoration.
- **Simpler privacy settings:** Removed the redundant trace analytics section and its unused queries and translations. The dedicated AI Usage view and runtime diagnostic trace storage remain available.

### Provider updates

- Added AntDigital Ling 3.1 Flash for the Alibaba Beijing API, with documented thinking, history replay, and tool-streaming behavior. Workspace activation is required.
- Added Riverflow V2.6 Pro image generation and editing to the OpenRouter fallback catalog, including model-specific sizes and raster formats.
- Marked the direct Gemini 3.1 Flash Image route deprecated with its replacement, while retaining access until an official shutdown.

### Fixes and maintenance

- Preserve image aspect ratios with resolution suffixes and decimal ratios.
- Retain existing provider defaults when adding new models.
- Keep rolling counters readable as complete values by assistive technology.
- Update Vite to 6.4.5 to address GHSA-8g5g-mxqh-grgj.
- Reuse existing rendering, provider, test, and CI infrastructure without adding dependencies or CI jobs.

### Validation

Final source CI passed, including 442 browser regressions and 2,985 core unit tests. The catalog audit covered 88 endpoint projections and 1,158 model projections, with zero static errors and four public discovery probes passing. Account-specific availability and paid inference were not tested. Release verification does not download installers.

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 91b722254a279e36ae7663c3496e6c0445ab9dcc -->

### What's Changed
* feat(ui): refine thinking summaries, image generation, and themed menus by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/515


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.12...nexa-monorepo-v0.17.13
<!-- nexa:merged-prs:end -->

## [0.17.12](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.11...nexa-monorepo-v0.17.12) (2026-10-29)

本次更新修复子代理长任务中断、GLM Coding Plan 配置和 Windows 桌面观察，并改进任务状态与文件变更显示。

- **子代理执行与验证**：普通委派不再向模型暴露随意填写的调用轮数和任务时限，沿用用户设置，默认自动／无固定上限。缺少共享桌面或浏览器工具时，将相应验证明确交回父任务；独立网页截图能力、实际操作目标和不确定效果仍保留验证要求。
- **GLM Coding Plan**：提供专用密钥输入，在发送任务前检查凭据是否存在，并更新 GLM ACP 适配器。明确区分当前适配器使用的 Coding Plan API key 与 ZCode 的账号登录，避免连接或模型发现成功被误认为套餐可用。
- **设置与子代理身份**：可选执行限制收纳到高级设置，支持恢复自动设置。子代理卡片和工作区标题显示实际供应商与模型，运行时回执优先，避免混合不同执行路线的身份字段。
- **Windows 截图恢复**：为 WGC 启动、帧取得和清理设置有界等待；失败时可对同一已验证窗口使用备用捕获。保持物理坐标一致，尊重窗口捕获排除，并保留具体失败诊断。缺少观察凭据时先取得窗口选择回执，再按原审批流程截图。
- **后台交互**：按精确窗口记录输入，避免哈希碰撞和无关窗口操作造成误中断。前台提交继续拦截同目标真实输入，监控不可用与用户接管分别报告；停止、旧凭据失效和操作后核验规则保留。
- **文件变更胶囊**：统一文字与计数基线，数字变化时短暂跳动后落到准确数值；支持减少动态效果，隐藏或屏幕外不播放动画。
- **模型目录**：新增 Particle 1，移除已经不可用的 Mammoth 1 和 Elephant 1 免费路线；不自动迁移到付费路线。

验证范围：Windows 独立测试窗口覆盖两种 DPI 模式、WGC 启动失败及超时后的备用截图和捕获排除；这些结果不代表所有业务软件均已验收。模型目录完成 88 个端点、1,156 个模型投影的静态检查和 4 个公开目录探测；未进行付费推理或所有账户的套餐权限验证。发布验证不下载安装包。

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 39ded7ccc815010f5162adfdccf5e5593eb6d4ad -->

### What's Changed
* fix(agents): restore durable delegation, GLM setup, and native control recovery by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/513


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.11...nexa-monorepo-v0.17.12
<!-- nexa:merged-prs:end -->

## [0.17.11](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.10...nexa-monorepo-v0.17.11) (2026-10-28)

本次更新聚焦长任务连续性、桌面操作可靠性与更新体验。

- **上下文与委派**：Fork 后清理过期控制信息和工具产生的临时内容，保留真实任务、用户修正与可追溯历史。子代理继承当前有效上下文，避免旧历史被重复装回；模型输入预算与任务执行预算分别处理。
- **子代理交接**：显式工具预算耗尽时保留阶段成果、供应商和模型身份，清楚标明未完成工作，便于继续处理。自动执行设置与显式预算保持各自语义，异常循环保护继续生效。
- **统一控制入口**：Agent 通过 `computer_use` 观察和操作浏览器或原生窗口，内部保留 DOM、UI Automation 和坐标操作的专业适配器，复用原有权限、资源锁和控制状态。旧名称保留兼容，观察权限不会因入口合并而变成输入权限。
- **浏览器与桌面恢复**：修复连续观察时误报控制权变化，以及悬停反馈导致鼠标移动后未送出点击的问题。恢复时保留具体窗口和标签页，区分新观察、目标已消失和仍未知的操作效果；真实人工接管和不确定操作继续受保护。
- **更新体验**：侧栏和更新设置增加检查、下载、安装及待重启状态动效，显示真实进度；未知下载总量不虚构百分比，并支持系统减少动态效果设置。
- **模型与接口**：新增 GPT‑6.1 Terra 及相关 OpenRouter 路由、Ternary Bonsai 2、GLM 新路由、Titan Text Embeddings V1/V2、Liquid d1.1 和 Runway Kling 4.0；同步已确认下线的模型记录，按具体端点保留推理与能力限制。
- **Gemini 请求日志**：官方 Developer API 的文本、流式及图片请求显式发送 `store:false`，避免依赖新项目的默认日志设置；该字段不发送给 Vertex 或自定义接口。
- **依赖维护**：更新 HTTP 压缩解码链中的 zstd 依赖，保留压缩支持并覆盖本次审计报告的修复版本。

验证范围：更新动效已做真实页面渲染检查，下载传输采用模拟；Windows 原生点击已通过独立窗口的悬停反馈回归。模型目录完成 88 个端点、1,153 个模型投影的静态检查，并探测 4 个公开目录；这不代表所有账户权限或付费推理均已验证。

当前未开放 Titan 多模态嵌入的通用文档索引、Qwen 双向实时音频转写，以及 Kling 4.0 中间帧和参考视频输入。原生点击回归也不代表所有业务软件、麦克风或自启动场景均已验收。

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 191e6f17583b5751a64bf2c7087ead73f65b803b -->

### What's Changed
* feat(agent): unify computer control and preserve long-task continuity by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/510


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.10...nexa-monorepo-v0.17.11
<!-- nexa:merged-prs:end -->

## [0.17.10](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.9...nexa-monorepo-v0.17.10) (2026-10-26)


### Features

* **agent:** improve subagent handoffs, cache diagnostics and live thinking ([#508](https://github.com/MLGBJDLW/Nexa/issues/508)) ([2631a1d](https://github.com/MLGBJDLW/Nexa/commit/2631a1d2382cdfd8aa1a72fbb153d121ac381ddb))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 2631a1d2382cdfd8aa1a72fbb153d121ac381ddb -->

### What's Changed
* feat(agent): improve subagent handoffs, cache diagnostics and live thinking by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/508


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.9...nexa-monorepo-v0.17.10
<!-- nexa:merged-prs:end -->

## [0.17.9](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.8...nexa-monorepo-v0.17.9) (2026-10-24)


### Bug Fixes

* **chat:** keep task and workflow tools behind composer options ([#506](https://github.com/MLGBJDLW/Nexa/issues/506)) ([3ac9789](https://github.com/MLGBJDLW/Nexa/commit/3ac9789bccdde1e10c77e1c97449661f85bb6aae))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 3ac9789bccdde1e10c77e1c97449661f85bb6aae -->

### What's Changed
* fix(chat): keep task and workflow tools behind composer options by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/506


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.8...nexa-monorepo-v0.17.9
<!-- nexa:merged-prs:end -->

## [0.17.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.7...nexa-monorepo-v0.17.8) (2026-10-24)


### Features

* **workflows:** improve task reliability, workflow authoring and current model support ([#504](https://github.com/MLGBJDLW/Nexa/issues/504)) ([0483c14](https://github.com/MLGBJDLW/Nexa/commit/0483c1448868d7cfa6e746c500c0cced978df2a3))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 0483c1448868d7cfa6e746c500c0cced978df2a3 -->

### What's Changed
* feat(workflows): improve task reliability, workflow authoring and current model support by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/504


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.7...nexa-monorepo-v0.17.8
<!-- nexa:merged-prs:end -->

## [0.17.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.6...nexa-monorepo-v0.17.7) (2026-10-23)


### Performance Improvements

* **runtime:** reduce snapshot and desktop rendering overhead ([#502](https://github.com/MLGBJDLW/Nexa/issues/502)) ([2b577d7](https://github.com/MLGBJDLW/Nexa/commit/2b577d7e17cdaf02dbde873c8e604ba31080c423))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 2b577d7e17cdaf02dbde873c8e604ba31080c423 -->

### What's Changed
* perf(runtime): reduce snapshot and desktop rendering overhead by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/502


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.6...nexa-monorepo-v0.17.7
<!-- nexa:merged-prs:end -->

## [0.17.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.5...nexa-monorepo-v0.17.6) (2026-10-23)


### Features

* **copilot:** add account-scoped direct API connections ([#501](https://github.com/MLGBJDLW/Nexa/issues/501)) ([1b85ed8](https://github.com/MLGBJDLW/Nexa/commit/1b85ed8004939d4b27b49efc3abedf437e49f7d5))
* **desktop:** refine usage analytics and speed up Copilot streaming ([#499](https://github.com/MLGBJDLW/Nexa/issues/499)) ([8a46179](https://github.com/MLGBJDLW/Nexa/commit/8a46179bed9c048808d612bf58c2fc0f6abe7799))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 1b85ed8004939d4b27b49efc3abedf437e49f7d5 -->

### What's Changed
* feat(desktop): refine usage analytics and speed up Copilot streaming by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/499
* feat(copilot): add account-scoped direct API connections by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/501


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.5...nexa-monorepo-v0.17.6
<!-- nexa:merged-prs:end -->

## [0.17.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.4...nexa-monorepo-v0.17.5) (2026-10-22)


### Features

* **agent:** stabilize context and unify interaction settings ([#497](https://github.com/MLGBJDLW/Nexa/issues/497)) ([6157b70](https://github.com/MLGBJDLW/Nexa/commit/6157b7083d1dcbe17556868968c6631430953144))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 6157b7083d1dcbe17556868968c6631430953144 -->

### What's Changed
* feat(agent): stabilize context and unify interaction settings by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/497


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.4...nexa-monorepo-v0.17.5
<!-- nexa:merged-prs:end -->

## [0.17.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.3...nexa-monorepo-v0.17.4) (2026-10-22)


### Features

* **browser:** add native pointer controls and repair Copilot tool loading ([#496](https://github.com/MLGBJDLW/Nexa/issues/496)) ([b363825](https://github.com/MLGBJDLW/Nexa/commit/b36382563715984f7ecdf73541963dcf8d6db31a))
* **runtime:** stabilize streaming and speech, add safe context Fork ([#494](https://github.com/MLGBJDLW/Nexa/issues/494)) ([d3fd2ef](https://github.com/MLGBJDLW/Nexa/commit/d3fd2efe26247eb5fa3a61fa76b604fb7129deca))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at b36382563715984f7ecdf73541963dcf8d6db31a -->

### What's Changed
* feat(runtime): stabilize streaming and speech, add safe context Fork by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/494
* feat(browser): add native pointer controls and repair Copilot tool loading by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/496


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.3...nexa-monorepo-v0.17.4
<!-- nexa:merged-prs:end -->

## [0.17.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.2...nexa-monorepo-v0.17.3) (2026-10-20)


### Bug Fixes

* restore browser scrollbars, edit cards, and Copilot Gemini ([#492](https://github.com/MLGBJDLW/Nexa/issues/492)) ([3999585](https://github.com/MLGBJDLW/Nexa/commit/3999585a59f0f6cde444c126066205d8328157ab))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 3999585a59f0f6cde444c126066205d8328157ab -->

### What's Changed
* fix: restore browser scrollbars, edit cards, and Copilot Gemini by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/492


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.2...nexa-monorepo-v0.17.3
<!-- nexa:merged-prs:end -->

## [0.17.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.0...nexa-monorepo-v0.17.2) (2026-10-19)

This release includes the cloud providers, fresh context handoffs, streaming and citation fixes, and file-edit UI prepared in the unpublished 0.17.1 candidate. It also stabilizes the two existing browser regression fixtures that blocked that candidate.

### Features

* add cloud providers and fresh context handoffs ([#488](https://github.com/MLGBJDLW/Nexa/issues/488)) ([d0f9053](https://github.com/MLGBJDLW/Nexa/commit/d0f9053e8252bc5429349fe0e1cee42834691976))

### Bug Fixes

* **ci:** synchronize browser regression fixtures ([#490](https://github.com/MLGBJDLW/Nexa/issues/490)) ([a7657b4](https://github.com/MLGBJDLW/Nexa/commit/a7657b42eea2857fd076123a51386c810dca42e9))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at a7657b42eea2857fd076123a51386c810dca42e9 -->

### What's Changed
* feat: add cloud providers and fresh context handoffs by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/488
* fix(ci): synchronize browser regression fixtures by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/490


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.17.0...nexa-monorepo-v0.17.2
<!-- nexa:merged-prs:end -->

## [0.17.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.8...nexa-monorepo-v0.17.0) (2026-10-18)


### ⚠ BREAKING CHANGES

* **chat:** add predictive followups and clarify active model routes

### Features

* **chat:** add predictive followups and clarify active model routes ([1c9523c](https://github.com/MLGBJDLW/Nexa/commit/1c9523c2c2fa351679002f2e3507742250805d24))
* **images:** support scoped reference editing with Krea K3 ([27ce16b](https://github.com/MLGBJDLW/Nexa/commit/27ce16be11957f0ec32227635f037e2443c96297))
* **providers:** support DeepSeek search and refresh current model routes ([3015d0c](https://github.com/MLGBJDLW/Nexa/commit/3015d0c4cb90ce83d9d7b240f7005cc1e6b0bb8c))


### Bug Fixes

* **agents:** expose native judging and isolate remote child transcripts ([7a8268a](https://github.com/MLGBJDLW/Nexa/commit/7a8268a22f933e3044311f667d2e8a291ff07de2))
* **agents:** inherit native worker routes and repair pending interaction evidence ([45ac76f](https://github.com/MLGBJDLW/Nexa/commit/45ac76fbeaf0dae2cd4492cf8094e0f32021630d))
* **agents:** keep delegated records out of user memory and bulk cleanup ([caf8d65](https://github.com/MLGBJDLW/Nexa/commit/caf8d65905892ef5a351e657a29c8c11860f2070))
* **agents:** keep shared collection imports in production builds ([dbf3a6c](https://github.com/MLGBJDLW/Nexa/commit/dbf3a6c25dfaa7dfabee794e1bb06e3e54eeb5dc))
* **agents:** preserve native judge JSON output contracts ([b388276](https://github.com/MLGBJDLW/Nexa/commit/b3882766596a78ad9f399c1f03d23b3919c7677c))
* **agents:** preserve worker ownership and enforce native capability boundaries ([e7e954d](https://github.com/MLGBJDLW/Nexa/commit/e7e954d30c311de7860e28f707a7c260a9135256))
* **agents:** retain native usage and enforce scoped worker handoffs ([411c6a9](https://github.com/MLGBJDLW/Nexa/commit/411c6a9ecd19fe661795a83936f88ef9b71a2478))
* **build:** track vendored Copilot build source modules ([8861d43](https://github.com/MLGBJDLW/Nexa/commit/8861d4331c7051ae82787e7cd610528cbdfc8912))
* **deps:** adopt patched ZIP extraction across native dependencies ([87fd636](https://github.com/MLGBJDLW/Nexa/commit/87fd636fc51ab32ef8dd14cf7f7c5bd2efc6bd5b))
* **search:** retry transient DeepSeek transport failures ([3c03180](https://github.com/MLGBJDLW/Nexa/commit/3c031803dd079e993f3968ea76ed86eef9a27cc3))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 8e320a9b6fa9a02f665890e3034b9c39ae28a90d -->

### What's Changed
* feat(chat)!: predictive followups and reliable native delegation by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/486


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.8...nexa-monorepo-v0.17.0
<!-- nexa:merged-prs:end -->

## [0.16.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.7...nexa-monorepo-v0.16.8) (2026-10-16)


### Features

* unify observed interaction receipts and control feedback ([#484](https://github.com/MLGBJDLW/Nexa/issues/484)) ([d153877](https://github.com/MLGBJDLW/Nexa/commit/d153877783ae5b860ab1ae0075915c5ed7d67deb))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at d153877783ae5b860ab1ae0075915c5ed7d67deb -->

### What's Changed
* feat: unify observed interaction receipts and control feedback by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/484


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.7...nexa-monorepo-v0.16.8
<!-- nexa:merged-prs:end -->

## [0.16.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.6...nexa-monorepo-v0.16.7) (2026-10-16)


### Bug Fixes

* repair shell environments and remove hidden MCP deadlines ([#482](https://github.com/MLGBJDLW/Nexa/issues/482)) ([47caa8a](https://github.com/MLGBJDLW/Nexa/commit/47caa8a2490274fe3118e2a6f30785ace78eab35))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 47caa8a2490274fe3118e2a6f30785ace78eab35 -->

### What's Changed
* fix: repair shell environments and remove hidden MCP deadlines by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/482


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.6...nexa-monorepo-v0.16.7
<!-- nexa:merged-prs:end -->

## [0.16.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.5...nexa-monorepo-v0.16.6) (2026-10-16)


### Bug Fixes

* stabilize external agents and native Computer Use feedback ([#480](https://github.com/MLGBJDLW/Nexa/issues/480)) ([76e4f9e](https://github.com/MLGBJDLW/Nexa/commit/76e4f9ebc75dd322ceb3bf93aa46bcdd234931df))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 76e4f9ebc75dd322ceb3bf93aa46bcdd234931df -->

### What's Changed
* fix: stabilize external agents and native Computer Use feedback by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/480


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.5...nexa-monorepo-v0.16.6
<!-- nexa:merged-prs:end -->

## [0.16.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.4...nexa-monorepo-v0.16.5) (2026-10-15)


### Features

* **models:** adapt current audio video and embedding protocols ([5b1829b](https://github.com/MLGBJDLW/Nexa/commit/5b1829b8620958adb405e2269a3427019fb7a76c))


### Bug Fixes

* **acp:** retain selected versions and preserve explicit authentication ([80f7870](https://github.com/MLGBJDLW/Nexa/commit/80f7870eea8f10ed6145be2f17c8f3ef0aecba61))
* **acp:** use portable adapter cache directory identities ([c230ae6](https://github.com/MLGBJDLW/Nexa/commit/c230ae6c991497eba825aa0846e5f5fcab114f3d))
* **chat:** discard legacy transient screen context on replay ([26de534](https://github.com/MLGBJDLW/Nexa/commit/26de5346452ea4419285201e0a7e62e8f0215467))
* **chat:** retain chronological text segments across tools ([d32ed83](https://github.com/MLGBJDLW/Nexa/commit/d32ed83308d21d1eab55a3fe72b8b9ae3547e39e))
* honor replay progress and optional video prompt contracts ([055ae4a](https://github.com/MLGBJDLW/Nexa/commit/055ae4ab527b53e5bbe71c2e8afe8eb9da5664d3))
* preserve chat streams and recordings with refreshable ACP adapters ([6fab881](https://github.com/MLGBJDLW/Nexa/commit/6fab88190addc7e59ade71df679b8b19a97681ff))
* **release:** synchronize desktop lockfile metadata ([4a237bd](https://github.com/MLGBJDLW/Nexa/commit/4a237bd9811900571b725ba3b6c5960fddc6f662))
* restore chat and dictation, refresh ACP, and streamline CI ([d752ebf](https://github.com/MLGBJDLW/Nexa/commit/d752ebf7f11e843e6b4b28c1ab0a69b7a7e57f30))
* **stt:** bound stalled storage and preserve authoritative final transcripts ([c695928](https://github.com/MLGBJDLW/Nexa/commit/c69592838bfe64dfefa1b9ac708bf50460298d07))
* **voice:** bound stalled capture and drain accepted audio ([28df8e4](https://github.com/MLGBJDLW/Nexa/commit/28df8e4ced0285f697a8b4ef47f2ad3c3ca8915e))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at d752ebf7f11e843e6b4b28c1ab0a69b7a7e57f30 -->

### What's Changed
* fix: restore chat and dictation, refresh ACP, and streamline CI by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/478


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.4...nexa-monorepo-v0.16.5
<!-- nexa:merged-prs:end -->

## [0.16.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.3...nexa-monorepo-v0.16.4) (2026-10-14)

### Included in this public release

Version 0.16.3 remained an unpublished draft after the release audit detected newly published rustls advisories. This release includes all changes from that draft plus rustls 0.23.46.

- External Codex, Copilot, and supported ACP runtimes now contribute reported token usage to AI Usage with deduplication and model attribution.
- Long-running model requests use five transient retries by default, preserve provider timeout settings, and retain resumable checkpoints and completed responses across recoverable transport failures.
- Explicitly discovered file and shell tools remain available when the tool-schema optimization budget is full.
- User-question tools show active, waiting, and answered states, with keyboard and reduced-motion support.
- Model aliases and supported embedding routes are refreshed. The audit covers 77 endpoints and 1,034 model projections; account-specific availability still depends on provider discovery and permissions.
- rustls 0.23.46 addresses RUSTSEC-2026-0346, RUSTSEC-2026-0347, RUSTSEC-2026-0348, and RUSTSEC-2026-0349.

Feature and recovery work: https://github.com/MLGBJDLW/Nexa/pull/474. Dependency fix: https://github.com/MLGBJDLW/Nexa/pull/476.


### Bug Fixes

* **deps:** upgrade rustls for October security advisories ([5354a30](https://github.com/MLGBJDLW/Nexa/commit/5354a302535b9486a9f426f70c6d66946ab30ebf))
* **deps:** upgrade rustls for October security advisories ([240292b](https://github.com/MLGBJDLW/Nexa/commit/240292b931581e0af5063dec8f0e581a168baa9d))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 5354a302535b9486a9f426f70c6d66946ab30ebf -->

### What's Changed
* fix(deps): upgrade rustls for October security advisories by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/476


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.3...nexa-monorepo-v0.16.4
<!-- nexa:merged-prs:end -->

## [0.16.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.2...nexa-monorepo-v0.16.3) (2026-10-14)


### Features

* **runtime:** unify external usage and recover long-running agents ([3ef96be](https://github.com/MLGBJDLW/Nexa/commit/3ef96be1d2cb02deb294f3b337dccad1d56dbe7d))
* **usage:** include external runtime tokens in unified analytics ([fc28787](https://github.com/MLGBJDLW/Nexa/commit/fc287874a19d3d79b68b2d32ff4cc7dd89a48a7c))


### Bug Fixes

* **agent:** checkpoint interrupted native result delivery ([dd8b6cf](https://github.com/MLGBJDLW/Nexa/commit/dd8b6cfa0bd178b858f39d3cecb652a960a9c78a))
* **agent:** fence delegated recovery in external sessions ([23a0529](https://github.com/MLGBJDLW/Nexa/commit/23a052964d10e8a08942cf48d268a03407b2cae3))
* **agent:** preserve durable resumes across session adapters ([112eb79](https://github.com/MLGBJDLW/Nexa/commit/112eb798bc6d8f6d0a6e90b448d5e59f8ce2da9b))
* **agent:** preserve resumable work across provider connection failures ([ba9faf6](https://github.com/MLGBJDLW/Nexa/commit/ba9faf68b06ac270ac47897094ecc0761a32da46))
* **agent:** propagate delegated action recovery to parent runs ([0187e48](https://github.com/MLGBJDLW/Nexa/commit/0187e48b1283583e177bd738aaec215e4e84b4c6))
* **agent:** recheck delegated recovery at action commit boundaries ([462f3bb](https://github.com/MLGBJDLW/Nexa/commit/462f3bb1cd1545c4ecd672f25751f835944bf05a))
* **agent:** refresh durable transcript order on resume ([1d1f5e0](https://github.com/MLGBJDLW/Nexa/commit/1d1f5e0df119572b1321112dc6467ea4d42035a0))
* **agent:** restore reconciliation fences across connection pauses ([b259fd6](https://github.com/MLGBJDLW/Nexa/commit/b259fd6df868b48760b53239c84ec2924a1e29ce))
* **agent:** retain artifacts when recovery pauses a desktop run ([c0f4643](https://github.com/MLGBJDLW/Nexa/commit/c0f464373b943501723e38c588fbc222df754f9d))
* **agent:** retain checkpoints across external stream loss ([a86250f](https://github.com/MLGBJDLW/Nexa/commit/a86250fc9d622208b30a4ce6397a20b8ae9f02bf))
* **agent:** retain opaque action reconciliation fences ([0799094](https://github.com/MLGBJDLW/Nexa/commit/0799094390bead22df6aa5e1cff85acb565cd228))
* **chat:** show question tool activity and waiting states ([927c1fa](https://github.com/MLGBJDLW/Nexa/commit/927c1faefe74692c2c8f07820473e5dca687bf8c))
* **gemini:** preserve completion across partial transport tails ([813318f](https://github.com/MLGBJDLW/Nexa/commit/813318fc4b31f7829e5eb4770d232884c4f2cc8c))
* **gemini:** retain complete usage tails across completed hops ([c61f4aa](https://github.com/MLGBJDLW/Nexa/commit/c61f4aadb56fc66712a948e0433601d7d197303d))
* **llm:** preserve provider-owned request timeout policies ([bb9ebeb](https://github.com/MLGBJDLW/Nexa/commit/bb9ebeb20d8aee3e3122e881a1d004c98bdb9fa8))
* **llm:** preserve recoverable native completion transport errors ([250d990](https://github.com/MLGBJDLW/Nexa/commit/250d9907307208f55fda9ee98ea6f33bc5e777d2))
* **llm:** resolve implicit deadlines from request models ([5667cd8](https://github.com/MLGBJDLW/Nexa/commit/5667cd85e2ce77238d663bb5b76d525c5baba74c))
* **llm:** retain complete usage events at clean stream EOF ([06063a6](https://github.com/MLGBJDLW/Nexa/commit/06063a6176520fe66399dbfecf23994e7de6952c))
* **models:** refresh routed aliases and available embedding models ([1e8fd3d](https://github.com/MLGBJDLW/Nexa/commit/1e8fd3de459b925363add22a5b38dab41f7b4293))
* **streaming:** discard incomplete transport tails after completion ([8932a7f](https://github.com/MLGBJDLW/Nexa/commit/8932a7f2af798e7a84253c8a798c18bf1e376a05))
* **tools:** rotate deferred schemas without capability ceilings ([77ee291](https://github.com/MLGBJDLW/Nexa/commit/77ee29194afd7e704e37af6b6f2a4c41354b12a0))
* **usage:** recover missing Hermes snapshots without losing consumption ([271af1a](https://github.com/MLGBJDLW/Nexa/commit/271af1a5641ef756902bf704a8541181c090b70d))
* **usage:** settle native consumption with the actual turn outcome ([133d456](https://github.com/MLGBJDLW/Nexa/commit/133d456e4af24da38fb13b143a55d02b2535941e))
* **usage:** settle native snapshots on privacy cancellation ([831113b](https://github.com/MLGBJDLW/Nexa/commit/831113b85521df641327ae7a28343045c0a18d1e))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 3ef96be1d2cb02deb294f3b337dccad1d56dbe7d -->

### What's Changed
* feat(runtime): unify external usage and recover long-running agents by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/474


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.2...nexa-monorepo-v0.16.3
<!-- nexa:merged-prs:end -->

## [0.16.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.1...nexa-monorepo-v0.16.2) (2026-10-14)


### Features

* **embeddings:** add verified Jina Omni and router routes ([91c6aef](https://github.com/MLGBJDLW/Nexa/commit/91c6aef1403e54940d5e2e7610a244c22a086e77))
* improve runtime continuity, model context and Computer Use ([20f01fb](https://github.com/MLGBJDLW/Nexa/commit/20f01fbfed43c828ce2877133b039ba7b5e042c7))
* **providers:** refresh model lifecycles and continue native Gemini hops ([8478dd8](https://github.com/MLGBJDLW/Nexa/commit/8478dd84225f6798894b63e6383dec74dacd6717))
* **subscriptions:** align native context, compaction and account usage ([32f46cb](https://github.com/MLGBJDLW/Nexa/commit/32f46cb2e5e3aa78dcba541eecf979fc36e3908d))


### Bug Fixes

* **computer-use:** fence stopped workers and close approval races ([4ee2490](https://github.com/MLGBJDLW/Nexa/commit/4ee249072c8295a6634079d266ea591521ce9fc2))
* **computer-use:** scope stop to desktop control and animate the Nexa logo ([785b41c](https://github.com/MLGBJDLW/Nexa/commit/785b41cdb7d1b0208e6ad5ceb2c701e72cd02a76))
* **runtime:** publish native model reroutes through completion ([11b2fae](https://github.com/MLGBJDLW/Nexa/commit/11b2faea91f788dc359472f57856f977c75a54dd))
* **runtime:** settle retry status when native work resumes ([be16b2d](https://github.com/MLGBJDLW/Nexa/commit/be16b2d290952956d2c6792927f1c6a14b6d04a1))
* **streaming:** preserve active turns across event journal outages ([98ea491](https://github.com/MLGBJDLW/Nexa/commit/98ea491a070bd9fe8f05ad90f7be99cdffb22c9a))
* **subscriptions:** invalidate account reads across login cancellation ([fd2ddac](https://github.com/MLGBJDLW/Nexa/commit/fd2ddac4f557c6fcbf170c68c91bdfc36d6993da))
* **subscriptions:** keep login polling alive after transient read errors ([2740129](https://github.com/MLGBJDLW/Nexa/commit/2740129333b212d3e7cf7b0634f524a1444d1f65))
* **subscriptions:** scope usage to active runs and accept native notices ([8d2a771](https://github.com/MLGBJDLW/Nexa/commit/8d2a771e617622a22a6186efe5cbdb136f53e49e))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 20f01fbfed43c828ce2877133b039ba7b5e042c7 -->

### What's Changed
* feat: improve runtime continuity, model context and Computer Use by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/472


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.1...nexa-monorepo-v0.16.2
<!-- nexa:merged-prs:end -->

## [0.16.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.0...nexa-monorepo-v0.16.1) (2026-10-13)


### Features

* **agents:** preserve named workers and accountable Nexus continuation ([dfaffca](https://github.com/MLGBJDLW/Nexa/commit/dfaffcaccdfc861736ca9db853c40d7ef60bcc6a))
* **models:** refresh October catalogs and retire unavailable endpoints ([a1c58a0](https://github.com/MLGBJDLW/Nexa/commit/a1c58a0d30ff972ae5142e9bd5ca91c95445c4a6))
* **plugins:** simplify theme authoring and expose package-owned metadata ([0aa42d7](https://github.com/MLGBJDLW/Nexa/commit/0aa42d7832c10672377cdcbfe11b11ca28409357))
* simplify plugins and settings, strengthen agent interoperability and recovery ([f5c7cb6](https://github.com/MLGBJDLW/Nexa/commit/f5c7cb69c835c4e9565f434435347d599cbf26b9))
* **ui:** streamline settings and animate readable recovery status ([bca68df](https://github.com/MLGBJDLW/Nexa/commit/bca68dfd09db641db35d4edbd935f97ee102dbb0))


### Bug Fixes

* **acp:** guard unsaved authentication choices ([b8bbdad](https://github.com/MLGBJDLW/Nexa/commit/b8bbdad9f5618065e8c4315c7e0499e81d68da5c))
* **acp:** normalize legacy package versions after registry upgrades ([bb18867](https://github.com/MLGBJDLW/Nexa/commit/bb1886700c07d7c7208bbd9fbb58afccd219c2dd))
* **acp:** preserve native launch fallbacks and probe liveness ([f9efd80](https://github.com/MLGBJDLW/Nexa/commit/f9efd8094b3e103fb808cd62a6b78e24f5c6dace))
* **acp:** recover failed saved authentication without replaying choices ([cb7c998](https://github.com/MLGBJDLW/Nexa/commit/cb7c99834ffbc0472caf4de67a000756f29cd46d))
* **acp:** resolve registry adapters and support explicit native sign-in ([333a2df](https://github.com/MLGBJDLW/Nexa/commit/333a2df59f56d0fb9a2e7ad6d8d2d3afb83408b0))
* **acp:** restore explicitly selected authentication on fresh connections ([a62bc8d](https://github.com/MLGBJDLW/Nexa/commit/a62bc8d21030f03aee79c6346bfeaf1f4f98ae99))
* **acp:** verify managed archives and preserve adapter arguments ([187c532](https://github.com/MLGBJDLW/Nexa/commit/187c5328c6ff94f21369ce122a455ad0219a4266))
* **agents:** bind verification receipts to source file modes ([7af4639](https://github.com/MLGBJDLW/Nexa/commit/7af463927289ca827070b94add440d9d2dc8e769))
* **agents:** observe permissions of clean tracked sources ([3310d13](https://github.com/MLGBJDLW/Nexa/commit/3310d135b180498cd8115f94cb1ff34116c67f3b))
* **agents:** offload source checks and preserve evidence freshness ([4ac05f8](https://github.com/MLGBJDLW/Nexa/commit/4ac05f8db6edf6ee4555200779bafbd59702b42b))
* **agents:** persist direct dispatch admission before execution ([e36ea9f](https://github.com/MLGBJDLW/Nexa/commit/e36ea9fde2bbca9788a87a4700bf02800b24ec1d))
* **agents:** preserve knowledge prefetch on resumed turns ([4879086](https://github.com/MLGBJDLW/Nexa/commit/487908624b7d2e4e58221109145f3c9321c019b2))
* **agents:** reconcile legacy interrupted tool-round accounting ([cdefc57](https://github.com/MLGBJDLW/Nexa/commit/cdefc57d86d650d64e86c4623487a96b5a1324f3))
* **agents:** retain native setup across adapter failures ([f428343](https://github.com/MLGBJDLW/Nexa/commit/f428343025d409d125b30b06e5e8099e8aa23c9d))
* **agents:** verify and repair complete adapter caches ([f4a485a](https://github.com/MLGBJDLW/Nexa/commit/f4a485a53bef88f8cfa74f0bd07177d37f1a848b))
* **agents:** verify worktree files hidden by index hints ([6b0a789](https://github.com/MLGBJDLW/Nexa/commit/6b0a78935face78107324e55d755b5bfc43d6c74))
* **chat:** announce complete connection failure guidance ([f8a4464](https://github.com/MLGBJDLW/Nexa/commit/f8a44645346e9685abaf8c0a285c205c290f6b27))
* **ci:** update QUIC security patch and satisfy strict lint ([2fea010](https://github.com/MLGBJDLW/Nexa/commit/2fea010492f3b516ee5a4a2016fd8853f4981b8f))
* **models:** serialize local embedding deletion and invalidate stale probes ([c39fbd9](https://github.com/MLGBJDLW/Nexa/commit/c39fbd9494eb61ea32ced9162eaebd8325310042))
* **nexus:** invalidate legacy checks and reconcile admitted reconnaissance ([a2ffb32](https://github.com/MLGBJDLW/Nexa/commit/a2ffb32f143e41da763f861b538e5795e5fa70e3))
* **nexus:** inventory dirty gitlinks and scope verification paths ([355384c](https://github.com/MLGBJDLW/Nexa/commit/355384c926cd6e26037783dc09ce67966e45047b))
* **nexus:** revalidate source inventory after hashing ([6f75b05](https://github.com/MLGBJDLW/Nexa/commit/6f75b053feecdcbf38617e0ebf8ec62c638f9d57))
* **nexus:** validate reconnaissance source receipts before adoption ([e8ee1b5](https://github.com/MLGBJDLW/Nexa/commit/e8ee1b5cea932f6401436c1177dfc8c3f01ffbd7))
* **openrouter:** explain inference and management key authentication ([c9ea8f8](https://github.com/MLGBJDLW/Nexa/commit/c9ea8f8381b562add7a1e207ce1280b251d1e327))
* **runtime:** preserve native paths and environment bytes ([2f632e6](https://github.com/MLGBJDLW/Nexa/commit/2f632e64236ee761f4ed7ba27d6a9177855f0279))
* **themes:** reject lossy source filenames before import ([eeab240](https://github.com/MLGBJDLW/Nexa/commit/eeab240223c2731d0368cfe5c035bd639ad7d645))
* **themes:** remove malformed declarations by recorded ownership ([3cce359](https://github.com/MLGBJDLW/Nexa/commit/3cce359ca453989ed8a3ba84c2afe19740f2e416))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at f5c7cb69c835c4e9565f434435347d599cbf26b9 -->

### What's Changed
* feat: simplify plugins and settings, strengthen agent interoperability and recovery by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/470


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.16.0...nexa-monorepo-v0.16.1
<!-- nexa:merged-prs:end -->

## [0.16.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.15.2...nexa-monorepo-v0.16.0) (2026-10-12)


### ⚠ BREAKING CHANGES

* **chat:** remote inline HTML now requires explicit script activation and uses self-contained resources. CDN-backed previews must be bundled or opened through the existing local-file Browser Workspace route.

### Features

* **automation:** expose durable scheduled tasks to chat agents ([5f5b1ee](https://github.com/MLGBJDLW/Nexa/commit/5f5b1ee16737f2b8e67e2e76a150349a49d755f1))
* **chat:** add validated generative views and isolated live HTML ([37d59a1](https://github.com/MLGBJDLW/Nexa/commit/37d59a1ba1272c401605073eba25b91ed01e4fd4))


### Bug Fixes

* **agent:** keep capability guidance within the prompt budget ([c7d472d](https://github.com/MLGBJDLW/Nexa/commit/c7d472d9136e27f0e3f81f2cb7ea211a49f7bc02))
* **automation:** converge concurrent create retries ([e16e7c7](https://github.com/MLGBJDLW/Nexa/commit/e16e7c78d85615324a5d872e3ce7032a1021d3eb))
* **automation:** persist explicit source scope provenance ([08976be](https://github.com/MLGBJDLW/Nexa/commit/08976bec3ae6cf51fb1fb3f13ba0b5b8cef1d513))
* **automation:** preserve scoped schedule and execution snapshots ([162b302](https://github.com/MLGBJDLW/Nexa/commit/162b302eca3ccadb42535b1a5ff2c7a673e597ab))
* **automation:** reject ambiguous empty project scope ([e5031cf](https://github.com/MLGBJDLW/Nexa/commit/e5031cfd55d688ed2c6d826ca2a0820a6ce0d737))
* **automation:** reset orchestration when leaving isolated patches ([3684c28](https://github.com/MLGBJDLW/Nexa/commit/3684c28caada12b408330977b6c136ef3733eaa1))
* **chat:** always enforce static HTML preview policy ([5fe1e83](https://github.com/MLGBJDLW/Nexa/commit/5fe1e834a6ece0be3ec394793d05ae224ff9fb99))
* **chat:** compact the reasoning intensity control ([12971ae](https://github.com/MLGBJDLW/Nexa/commit/12971ae44193aa4eb672e728ae35808ca3e3c34f))
* **chat:** keep native IPC credentials out of generated frames ([9982cc8](https://github.com/MLGBJDLW/Nexa/commit/9982cc843fbc2168f3cc37b9d1de84f8c4cc99b9))
* **chat:** preserve code with CommonMark source positions ([9f1b0ed](https://github.com/MLGBJDLW/Nexa/commit/9f1b0edefdebbb8b3d04051428905760d5d6af36))
* **chat:** preserve generated source across streaming and replay ([f17558f](https://github.com/MLGBJDLW/Nexa/commit/f17558f735aa9812a175e2a686f3844c98c3e66d))
* **skills:** discover interactive visuals in Chinese requests ([29e37ea](https://github.com/MLGBJDLW/Nexa/commit/29e37ea8282a63104e64b2d10a8e105f912d9321))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 93a1122d9cb53bf9e958db1d3352a5988b0a1580 -->

### What's Changed
* feat(chat)!: add generative views and agent-managed schedules by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/468


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.15.2...nexa-monorepo-v0.16.0
<!-- nexa:merged-prs:end -->

## [0.15.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.15.1...nexa-monorepo-v0.15.2) (2026-10-12)


### Features

* **chat:** animate reasoning selection with a smooth DNA intensity bar ([15ad3cd](https://github.com/MLGBJDLW/Nexa/commit/15ad3cd17edbb6b916b73f6c9dbb3895ee87e738))
* **desktop:** polish reasoning motion, scheduled tasks, and theme controls ([6216a81](https://github.com/MLGBJDLW/Nexa/commit/6216a81f71b49163c7238be5dabec7539bb9e8de))
* **themes:** add a simple built-in skill over the shared appearance registry ([a53b342](https://github.com/MLGBJDLW/Nexa/commit/a53b34286d2c834916aebcc8f7bee7cbcc2ddfb3))
* **workflows:** expose scheduled tasks through a dedicated navigation entry ([ecbe52a](https://github.com/MLGBJDLW/Nexa/commit/ecbe52a38c7215504db11172704955aaf3e6f00b))


### Bug Fixes

* **chat:** serialize reasoning saves without losing focus or committed state ([ffaed71](https://github.com/MLGBJDLW/Nexa/commit/ffaed71fcf71e6e9559edfb666768f14c62cfa8b))
* **navigation:** keep scheduled tasks and footer reachable in short windows ([53d377f](https://github.com/MLGBJDLW/Nexa/commit/53d377fcccd16ba7cb6e90b50c1022cb0449c4b8))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 6216a81f71b49163c7238be5dabec7539bb9e8de -->

### What's Changed
* feat(desktop): polish reasoning motion, scheduled tasks, and theme controls by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/466


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.15.1...nexa-monorepo-v0.15.2
<!-- nexa:merged-prs:end -->

## [0.15.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.15.0...nexa-monorepo-v0.15.1) (2026-10-11)


### Features

* **agents:** add account quotas and refresh external-agent controls ([7e69867](https://github.com/MLGBJDLW/Nexa/commit/7e69867aa083e1f30ec791c56b9a92972aa4de82))
* **agents:** expose account quotas beside model controls ([11da18b](https://github.com/MLGBJDLW/Nexa/commit/11da18bb63dee2c0f0f79542708d883c1a80d320))
* **chat:** replace reasoning bars with a braided slider ([8da85cb](https://github.com/MLGBJDLW/Nexa/commit/8da85cbf10ff8c201da5e8fe9841797b0b97a95f))


### Bug Fixes

* **agents:** bind quota reads to chat workspaces and retry failures ([c15f16c](https://github.com/MLGBJDLW/Nexa/commit/c15f16c53d0bc477f55a776915b56ef199c567f2))
* **agents:** preserve runtime identity with bundled SVG icons ([217c99e](https://github.com/MLGBJDLW/Nexa/commit/217c99e31557057f4538fb7316f5341fc1420141))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 7e69867aa083e1f30ec791c56b9a92972aa4de82 -->

### What's Changed
* feat(agents): add account quotas and refresh external-agent controls by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/464


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.15.0...nexa-monorepo-v0.15.1
<!-- nexa:merged-prs:end -->

## [0.15.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.29...nexa-monorepo-v0.15.0) (2026-10-10)


### ⚠ BREAKING CHANGES

* **runtime:** model-definition identities are now endpoint scoped and ingestion caches use versioned configuration fingerprints; existing stores migrate automatically.

### Features

* **runtime:** accelerate indexing and expand agent interoperability ([72eca6c](https://github.com/MLGBJDLW/Nexa/commit/72eca6c4830028b5bf75e3f2e3f7e59a5c7843a9))


### Bug Fixes

* **acp:** reset native defaults when reasoning selection changes ([d64c4dd](https://github.com/MLGBJDLW/Nexa/commit/d64c4dd28e018b9b8b0f0256eb7c89fef1817ea3))
* **acp:** retire hidden legacy reasoning preferences ([bccab67](https://github.com/MLGBJDLW/Nexa/commit/bccab67b3b0f4147c5fd918367851d773d3dd56a))
* **ingest:** honor unreadable input backoff before content reads ([08a8bd5](https://github.com/MLGBJDLW/Nexa/commit/08a8bd5103778424f8c0cb725e1820719071dc02))
* **ingest:** include inline PDF images in page OCR ([ff027ef](https://github.com/MLGBJDLW/Nexa/commit/ff027efbaeaf9eb78f74d4aa56b9b862e8932a33))
* **ingest:** OCR complete PDF pages including vector text ([bc012d3](https://github.com/MLGBJDLW/Nexa/commit/bc012d3a143b34b3e92449cf517db60f24a1f763))
* **ingest:** revalidate external parser upgrades during rescans ([04334e0](https://github.com/MLGBJDLW/Nexa/commit/04334e029c7776fd76ed73364bfcd29898cccfea))
* **runtime:** preserve native controls and retry incomplete extraction ([c6a888a](https://github.com/MLGBJDLW/Nexa/commit/c6a888a557125501c15d2052b7c4f5b1134322a8))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 49d6920bec84083fed508869c9572856747f2d1c -->

### What's Changed
* feat(runtime)!: accelerate indexing and expand agent interoperability by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/462


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.29...nexa-monorepo-v0.15.0
<!-- nexa:merged-prs:end -->

## [0.14.29](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.28...nexa-monorepo-v0.14.29) (2026-10-10)


### Features

* **chat:** group computer actions into an inspectable workflow ([ef24cfe](https://github.com/MLGBJDLW/Nexa/commit/ef24cfebaee34e0f4e57d190b41f2d7e23719b39))
* **computer-use:** align physical input and show scoped control feedback ([999e6f9](https://github.com/MLGBJDLW/Nexa/commit/999e6f93d65799d043ab1c8db1656a139b52fe88))
* **computer-use:** animate theme-aware pointer and click feedback ([d9d3247](https://github.com/MLGBJDLW/Nexa/commit/d9d3247f13565eb41a13384e81a2a94666af7cb1))
* improve computer use reliability and native image inspection ([40880f7](https://github.com/MLGBJDLW/Nexa/commit/40880f7607fc401e5ba8be21d2be82d58ed79a2d))
* **vision:** read local image pixels through policy-bound visual routes ([1ee7226](https://github.com/MLGBJDLW/Nexa/commit/1ee7226fee56cc4aedf8f76a56ce79c87b3d9b7c))


### Bug Fixes

* **agent:** keep native tools within the resident schema budget ([675b797](https://github.com/MLGBJDLW/Nexa/commit/675b7978b2dd7d2ac56a9c20312720d942c8e947))
* **agent:** keep visual guidance within the system prompt budget ([ce6da7b](https://github.com/MLGBJDLW/Nexa/commit/ce6da7b620233f2ed63ee39d62595845406798c8))
* **computer-use:** revalidate targets after animated approach ([f046d42](https://github.com/MLGBJDLW/Nexa/commit/f046d42a0e6f8f5a830316408ee1cd327a940fda))
* **theme:** refresh native feedback after hidden-window invalidations ([afa873f](https://github.com/MLGBJDLW/Nexa/commit/afa873f7b14ebdc64a6c5b17e1588151ef87c4b9))
* **vision:** preserve image disclosure consent across path aliases ([fa730dd](https://github.com/MLGBJDLW/Nexa/commit/fa730dd7310fdd00a0e2e4903e55aa3c7976b982))
* **vision:** preserve small image dimensions during normalization ([ed4bc53](https://github.com/MLGBJDLW/Nexa/commit/ed4bc534431aa4984e373fab4643dbc15113e7c0))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 40880f7607fc401e5ba8be21d2be82d58ed79a2d -->

### What's Changed
* feat: improve computer use reliability and native image inspection by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/460


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.28...nexa-monorepo-v0.14.29
<!-- nexa:merged-prs:end -->

## [0.14.28](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.27...nexa-monorepo-v0.14.28) (2026-10-09)


### Features

* **acp:** resolve working directories from the chat workspace ([13e0430](https://github.com/MLGBJDLW/Nexa/commit/13e0430106727ee6d05df7cd47a188d88d103aa2))
* **documents:** prefer verified native file input with extraction fallback ([824627e](https://github.com/MLGBJDLW/Nexa/commit/824627ec37e5e8dc9386364fe0fc94ce7845df6e))
* improve document input and agent workspace continuity ([d5a5d1a](https://github.com/MLGBJDLW/Nexa/commit/d5a5d1a6328bb9916de4e11343e4a69238a04fe3))
* **settings:** centralize model storage and expose online embeddings ([a084a8a](https://github.com/MLGBJDLW/Nexa/commit/a084a8af27f8b9e69f63b94c6403855754a7ebba))
* **subagents:** add a durable and controllable child workspace ([9da3164](https://github.com/MLGBJDLW/Nexa/commit/9da31642f56df1421e2c17c527be2619a559b964))


### Bug Fixes

* align context accounting and repair source/model storage workflows ([ea7fb17](https://github.com/MLGBJDLW/Nexa/commit/ea7fb1748bf91d5267c8c36d6887e4a156fb7e47))
* **browser:** preserve agent control and continuous HTML preview targets ([13ecf49](https://github.com/MLGBJDLW/Nexa/commit/13ecf49b808140681951ea64e76d87f6cb39980d))
* **browser:** preserve profiles and preview recovery handles ([ff75763](https://github.com/MLGBJDLW/Nexa/commit/ff75763e266b875a5bc3fae265430aee54589e09))
* **chat:** align context warnings and enforce scripted overflow capacity ([9e0fa46](https://github.com/MLGBJDLW/Nexa/commit/9e0fa46cae8fd9c479b668ffa6b4ca6aaaa4e22d))
* **chat:** calibrate context occupancy and expose the runtime input budget ([c9714ff](https://github.com/MLGBJDLW/Nexa/commit/c9714ff7c447f21864a77b7d853fbeb26e872e73))
* **chat:** normalize cached context occupancy and runtime routes ([ebde7d6](https://github.com/MLGBJDLW/Nexa/commit/ebde7d682116208176b333d1ddba42619b1a150f))
* **chat:** publish context estimates before initial history compaction ([1d5e645](https://github.com/MLGBJDLW/Nexa/commit/1d5e645dfc7933206d08645188cb0d8ea832b203))
* **copilot:** preserve and reconcile streamed reasoning ([8d509b9](https://github.com/MLGBJDLW/Nexa/commit/8d509b925afe47b4c94621a2d3e9265d42961bdf))
* **copilot:** restore readable Grok reasoning and continuous streaming ([809a50d](https://github.com/MLGBJDLW/Nexa/commit/809a50d15d881bec18d06c0dadac73ed7fa11376))
* **copilot:** scope reasoning cleanup to rejected attempts ([41fe80d](https://github.com/MLGBJDLW/Nexa/commit/41fe80dcec3fda0921b4b81994e1abe044ff9570))
* **documents:** plan route budgets before context enforcement ([d17c314](https://github.com/MLGBJDLW/Nexa/commit/d17c3144576258b664b1cd21737cead5f9164002))
* **knowledge:** make source scans idempotent across path aliases and watchers ([f363690](https://github.com/MLGBJDLW/Nexa/commit/f363690a2230da557edfcfdc9f349dd291b756d0))
* **knowledge:** preserve case-sensitive document identities ([8114650](https://github.com/MLGBJDLW/Nexa/commit/81146505bd672fcc348bb9ad1a13210d49b21aad))
* **knowledge:** reconcile raced inserts against the current file revision ([bed7b5b](https://github.com/MLGBJDLW/Nexa/commit/bed7b5b8a5f3723555ba0a156c3ccfd06ade96be))
* **moa:** forward native document capability to the aggregator ([7f5b57e](https://github.com/MLGBJDLW/Nexa/commit/7f5b57e0e4869ebbade7590d57bb366767cbc5d8))
* **storage:** keep unfinished model copies inactive and fence settings ([1393f13](https://github.com/MLGBJDLW/Nexa/commit/1393f13386a8d0447a4421ce4908ba4b9fc7e4c2))
* **subagents:** resolve worker identity and terminal history ([532f174](https://github.com/MLGBJDLW/Nexa/commit/532f1743df402f7592b3765eb6f52fbf499bd013))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at d5a5d1a6328bb9916de4e11343e4a69238a04fe3 -->

### What's Changed
* fix: align context accounting and repair source/model storage workflows by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/456
* fix(copilot): restore readable Grok reasoning and continuous streaming by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/458
* feat: improve document input and agent workspace continuity by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/459


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.27...nexa-monorepo-v0.14.28
<!-- nexa:merged-prs:end -->

## [0.14.27](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.26...nexa-monorepo-v0.14.27) (2026-10-08)


### Features

* **agent:** add opt-in Jev structured decisions with scoped providers ([04d743c](https://github.com/MLGBJDLW/Nexa/commit/04d743cdeeb78210dd8234fe82971c2467fca776))
* **agent:** recover compacted tool results through scoped history ([3247b76](https://github.com/MLGBJDLW/Nexa/commit/3247b7672cb566c8ac1d25de9fdb3741eedf826c))
* **agent:** sustain task progress and recover full tool evidence ([132a23b](https://github.com/MLGBJDLW/Nexa/commit/132a23b99efa1ba5c19a8f6514c00b723b233ce6))
* **media:** adapt new image and dialogue speech models to native transports ([4c8d47a](https://github.com/MLGBJDLW/Nexa/commit/4c8d47a9be61d7e56279bc0e1129a69155b875c2))
* **providers:** refresh models and add Jev structured decisions ([8b31e6a](https://github.com/MLGBJDLW/Nexa/commit/8b31e6a75f5a20cbe7575950c583f299557e711b))
* **providers:** refresh verified models and preserve endpoint reasoning contracts ([25f12d6](https://github.com/MLGBJDLW/Nexa/commit/25f12d6df81dee346746f5aa6ba5d35a1964ef71))
* **skills:** install complete selected collections and public sources ([012d5d0](https://github.com/MLGBJDLW/Nexa/commit/012d5d055bb439239d33facf141da73021b3ed6f))
* **skills:** install selected complete bundles from files and public sources ([2543fb6](https://github.com/MLGBJDLW/Nexa/commit/2543fb6a8d1ad4b92be6998c5e7b7b25711827ea))
* **workflows:** add configuration, replay inputs, and run history ([4354935](https://github.com/MLGBJDLW/Nexa/commit/43549359d1c769a4351be8b949c5ca607c42108a))
* **workflows:** add durable authoring and dependent stage execution ([3344bc9](https://github.com/MLGBJDLW/Nexa/commit/3344bc983f2eea1143bde41f340eee442bf01abc))
* **workflows:** persist authored runs and execute dependent stages ([29e6bde](https://github.com/MLGBJDLW/Nexa/commit/29e6bde3ac1321fe726dc4dc1b006ecde30d9e45))


### Bug Fixes

* **agent:** avoid substring-triggered visual completion gates ([86101ff](https://github.com/MLGBJDLW/Nexa/commit/86101ffdd8d94cf889d1d27b5ad1c861938ec9dc))
* **agent:** bind repair progress to material mutation receipts ([136b4c2](https://github.com/MLGBJDLW/Nexa/commit/136b4c25edbaec4e1c48e1bb37b2c1b354c868b3))
* **agent:** bound exact readback pages by serialized context size ([37127b6](https://github.com/MLGBJDLW/Nexa/commit/37127b664578b48ed811c284d7b0bbe56ad3622e))
* **agent:** keep hook evidence below controller authority ([c57e47e](https://github.com/MLGBJDLW/Nexa/commit/c57e47e58c12d2ed881f0cf9320c3ad7ae8f0488))
* **agent:** preserve exact model output and stable readback identity ([bcc57c0](https://github.com/MLGBJDLW/Nexa/commit/bcc57c08ef9e51e9eadae7ef3cc5e1f7551600d5))
* **agent:** recognize live delegated batch waits ([3bd10ea](https://github.com/MLGBJDLW/Nexa/commit/3bd10ead77e1626a5123e34fdabdb1612a87281a))
* **agent:** renew completion repairs after verified progress ([731e9d2](https://github.com/MLGBJDLW/Nexa/commit/731e9d2b4e4d6dee8c7615c3e6ad989d7ad382d0))
* **deps:** update source-map-js to patched 1.2.2 ([ebca90e](https://github.com/MLGBJDLW/Nexa/commit/ebca90eb3965e74cbee6474088368985be4f0d05))
* **privacy:** reproject legacy data when upgrading trace identity ([058737b](https://github.com/MLGBJDLW/Nexa/commit/058737bf82574112d049e59e65788b94d63cc4aa))
* **privacy:** scope readback identity preservation to host traces ([5a6608f](https://github.com/MLGBJDLW/Nexa/commit/5a6608f5712ad7f6acf4caf5aa87b7617b90a0f2))
* **providers:** retain tool replay on newly supported reasoning routes ([357657a](https://github.com/MLGBJDLW/Nexa/commit/357657a0dc3afb98a412f9e6e75c9852e8ac15c1))
* **skills:** preserve concurrent user state during replacement ([fef89ff](https://github.com/MLGBJDLW/Nexa/commit/fef89ff3c2e8b2ebd1f1d3ed994712a707879e4a))
* **subagents:** count only actual blocking batch waits ([7b71d55](https://github.com/MLGBJDLW/Nexa/commit/7b71d5539aa4d4fb3ea12b3a60fa77e711344119))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 3344bc983f2eea1143bde41f340eee442bf01abc -->

### What's Changed
* feat(agent): sustain task progress and recover full tool evidence by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/451
* feat(providers): refresh models and add Jev structured decisions by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/453
* feat(skills): install complete selected collections and public sources by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/454
* feat(workflows): add durable authoring and dependent stage execution by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/455


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.26...nexa-monorepo-v0.14.27
<!-- nexa:merged-prs:end -->

## [0.14.26](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.25...nexa-monorepo-v0.14.26) (2026-10-05)


### Bug Fixes

* **agent:** keep progressing hosted actions alive without a lifetime cap ([6b45374](https://github.com/MLGBJDLW/Nexa/commit/6b45374ecfbd0f7baba7450be54fe055e7f6f478))
* **agent:** remove implicit provider request ceilings ([a435073](https://github.com/MLGBJDLW/Nexa/commit/a43507334845b713d31a3c6d89573d90be91361d))
* **agent:** treat thinking after hosted actions as active progress ([61a9505](https://github.com/MLGBJDLW/Nexa/commit/61a95050091920016bada9179fffea333fa5bfc6))
* **dev:** prune idle build caches before native development ([80171fd](https://github.com/MLGBJDLW/Nexa/commit/80171fd6375830c415c6e851e4186ef83185a021))
* **knowledge:** preserve graph contrast under packaged CSP ([c4b10c7](https://github.com/MLGBJDLW/Nexa/commit/c4b10c7133f4af3459b8003128f92809756eaeee))
* **mcp:** preserve progress across response waits and bound every write ([1aff31a](https://github.com/MLGBJDLW/Nexa/commit/1aff31a36cbcc9dc4280bd16932345266e599b7c))
* **mcp:** start progress reception for ordinary HTTP peers ([011eb20](https://github.com/MLGBJDLW/Nexa/commit/011eb2061c240f5fa966c51be699aadbf287ac81))
* **moa:** fuse completed streams before final usage accounting ([09a4d27](https://github.com/MLGBJDLW/Nexa/commit/09a4d27c9975af01fff9bd4c562cbb8d545574f0))
* **moa:** keep advisor work inside the cancellable provider stream ([ed330ee](https://github.com/MLGBJDLW/Nexa/commit/ed330ee4c49cde20048b6cd868cd284af4752d50))
* **moa:** leave advisor call and output budgets unlimited by default ([6c2ee0c](https://github.com/MLGBJDLW/Nexa/commit/6c2ee0c706b5fd7749387f6987a9b9b645b81250))
* restore knowledge graph readability and unlimited agent turns ([e1420f4](https://github.com/MLGBJDLW/Nexa/commit/e1420f4d251b03afd6ba445b91e9bdaf810558d3))
* **tools:** replace implicit execution caps with MCP progress liveness ([1c14cea](https://github.com/MLGBJDLW/Nexa/commit/1c14cead076dd09c728e320b396e89f8682d7737))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at e1420f4d251b03afd6ba445b91e9bdaf810558d3 -->

### What's Changed
* fix: restore knowledge graph readability and unlimited agent turns by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/449


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.25...nexa-monorepo-v0.14.26
<!-- nexa:merged-prs:end -->

## [0.14.25](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.24...nexa-monorepo-v0.14.25) (2026-10-04)


### Bug Fixes

* **agent:** cancel revoked privacy contexts before replay and delivery ([94e07b1](https://github.com/MLGBJDLW/Nexa/commit/94e07b107e548315ace78140f7f0a9da8ad162bd))
* **agent:** preserve cancellation contracts across privacy revocation ([047ebf4](https://github.com/MLGBJDLW/Nexa/commit/047ebf426059818c3c1807a26f68a5841314b307))
* **chat:** clear revoked streams across settings navigation ([3fea764](https://github.com/MLGBJDLW/Nexa/commit/3fea764b232b545784f4f881f63324c7adabb13a))
* **chat:** invalidate cached views after privacy revocation ([581a8d6](https://github.com/MLGBJDLW/Nexa/commit/581a8d6b3542fb5b3a0cc5d27d307f71db5165d0))
* **chat:** reject task snapshots from revoked runs ([03eae57](https://github.com/MLGBJDLW/Nexa/commit/03eae572bd4e3e290d5a65eaca1af239a8c34b5c))
* **privacy:** project default policies and newly bound evidence ([e1329ed](https://github.com/MLGBJDLW/Nexa/commit/e1329edc3e7bbd09cfbb1df0ad41560256b16514))
* **privacy:** redact arbitrary MCP data keys and values ([f337763](https://github.com/MLGBJDLW/Nexa/commit/f337763d12691da98afa7cb1920297baa7ee029f))
* **privacy:** revoke derived conversation history on policy changes ([fd4c35d](https://github.com/MLGBJDLW/Nexa/commit/fd4c35dcefc24bd5cc607cde3701418712e58204))
* **privacy:** revoke persisted chat evidence and active replay ([e9d2c50](https://github.com/MLGBJDLW/Nexa/commit/e9d2c50ccdb7d8d8946ab8340c6e1ace53d61d18))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at e9d2c50ccdb7d8d8946ab8340c6e1ace53d61d18 -->

### What's Changed
* fix(privacy): revoke persisted chat evidence and active replay by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/447


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.24...nexa-monorepo-v0.14.25
<!-- nexa:merged-prs:end -->

## [0.14.24](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.23...nexa-monorepo-v0.14.24) (2026-10-03)


### Features

* **desktop:** add recoverable evidence and research comparisons ([a5c206f](https://github.com/MLGBJDLW/Nexa/commit/a5c206fb8cd52a734464ad524c44c10c7a268ee3))


### Bug Fixes

* **evidence:** avoid false locations for multi-page extraction ([5c29f3f](https://github.com/MLGBJDLW/Nexa/commit/5c29f3f432bd5c7c8a89862475d0bcf8a4ce6d30))
* **evidence:** exclude summaries from source context ([897c090](https://github.com/MLGBJDLW/Nexa/commit/897c090adf8145cf2f639f1008b47ae44e8bc21d))
* **evidence:** preserve native anchors through copied context ([d2fffde](https://github.com/MLGBJDLW/Nexa/commit/d2fffde31d76d48455b4b183fb0ccb37a6b22546))
* **graph:** retain relation evidence within selected scopes ([3e42c7e](https://github.com/MLGBJDLW/Nexa/commit/3e42c7e114e6580b6825545091da10031971e61d))
* **index:** report outdated native parser profiles ([1ff7e45](https://github.com/MLGBJDLW/Nexa/commit/1ff7e4555080f573f86ac890a16e5af362e330b9))
* **index:** resolve source aliases throughout watcher removal ([ea68dc5](https://github.com/MLGBJDLW/Nexa/commit/ea68dc52fb8fea9c5f7e87523513e2d99ce5bdc8))
* **ingest:** preserve document identity across path aliases ([555be52](https://github.com/MLGBJDLW/Nexa/commit/555be52a76fe703c2a0d7b086614012b0382873c))
* **knowledge:** enforce archive and reindex source ownership ([e07f1fd](https://github.com/MLGBJDLW/Nexa/commit/e07f1fd473f8932f5fd82d574e7c45024bfe0f04))
* **knowledge:** persist completion and route retries to their owner ([d1beabc](https://github.com/MLGBJDLW/Nexa/commit/d1beabc1551284848726c44ee281f5aa41e7c5c9))
* **knowledge:** preserve evidence versions across search and research ([ed4e545](https://github.com/MLGBJDLW/Nexa/commit/ed4e545892fd3ffa14b0f9996153094c8b819e15))
* **knowledge:** preserve independent manual relations ([3c16b3f](https://github.com/MLGBJDLW/Nexa/commit/3c16b3fd8936f3f25d2f50ce940a8f4c2d0f8c68))
* **knowledge:** preserve structured evidence and source revisions ([437556d](https://github.com/MLGBJDLW/Nexa/commit/437556dbd5add47cc582268e8b57c57dcf93cc0f))
* **knowledge:** preserve successful compilation failover ([157d1a4](https://github.com/MLGBJDLW/Nexa/commit/157d1a4ddf6f3516bf9061b47ce855e255366c28))
* **knowledge:** reject invalid relation confidence ([57f7584](https://github.com/MLGBJDLW/Nexa/commit/57f7584510e27abe8d881db0bd12bea152b96929))
* **knowledge:** retain manual graph nodes without documents ([225e470](https://github.com/MLGBJDLW/Nexa/commit/225e47092640be98684acdbdfd8289e163acc501))
* **knowledge:** revoke excluded evidence across path aliases ([57351cc](https://github.com/MLGBJDLW/Nexa/commit/57351ccc0972ae71576b176f0a52d40bdb6a6b5a))
* **knowledge:** version resumable compiler caches ([a81502b](https://github.com/MLGBJDLW/Nexa/commit/a81502b40dcbc261b813b048b0431a98a2cd34cc))
* **preview:** map text selections to original source offsets ([8803032](https://github.com/MLGBJDLW/Nexa/commit/88030329f0c2434d13facbf9b3f55e82ab13ae9f))
* **privacy:** redact retained source metadata and graph labels ([c9ebfe1](https://github.com/MLGBJDLW/Nexa/commit/c9ebfe155a214257d403d1f8cd2d05bcaf9fc4f6))
* **privacy:** revoke indexed evidence when redaction changes ([6dc94e3](https://github.com/MLGBJDLW/Nexa/commit/6dc94e38f6fdf41737974dd34b69625dd07b6a42))
* **research:** surface unavailable pending documents ([e6fe8e7](https://github.com/MLGBJDLW/Nexa/commit/e6fe8e704b15fb00162248acc39ff53c491e4f79))
* **retrieval:** label keyword expansion without model claims ([cdb6366](https://github.com/MLGBJDLW/Nexa/commit/cdb636645ff64825d2eae2f696d54de3a0bbb34f))
* **search:** expose embedding fallback to pagination ([564d935](https://github.com/MLGBJDLW/Nexa/commit/564d935dc6ccbcc508ae2af392cb5c8a79abc59e))
* **search:** paginate stable scoped rankings ([f0f8d39](https://github.com/MLGBJDLW/Nexa/commit/f0f8d3945a8fc70fee2e708e1092f7742b927d9b))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at ed4e545892fd3ffa14b0f9996153094c8b819e15 -->

### What's Changed
* fix(knowledge): preserve evidence versions across search and research by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/445


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.23...nexa-monorepo-v0.14.24
<!-- nexa:merged-prs:end -->

## [0.14.23](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.22...nexa-monorepo-v0.14.23) (2026-10-03)


### Features

* complete project rules, MCP auth, worktrees and review workflows ([0db823f](https://github.com/MLGBJDLW/Nexa/commit/0db823f5d8fb5fbb49ba85fe8e92854b06d432fd))
* **mcp:** add browser OAuth with system credential storage ([ba0042e](https://github.com/MLGBJDLW/Nexa/commit/ba0042e3c29906b68b792ef13da8c145425ab219))
* **mcp:** browse resources and prompt templates with scoped reads ([7177fd3](https://github.com/MLGBJDLW/Nexa/commit/7177fd3a4248388dc7c86de266a95382d992c8d0))
* **review:** add version-bound findings and GitHub PR observations ([335d7eb](https://github.com/MLGBJDLW/Nexa/commit/335d7eb898047ec155cfd47d26991f5e8896f79d))
* **workspace:** add chat worktrees with recoverable archive snapshots ([594c63b](https://github.com/MLGBJDLW/Nexa/commit/594c63be7efd135542612c2b52ccfbc694d6c0d6))
* **workspace:** add explicit lifecycle checks and completion gates ([c865814](https://github.com/MLGBJDLW/Nexa/commit/c86581447a3e2386eb3814b23ebf96993cf7200a))
* **workspace:** load scoped project file rules with visible provenance ([fb766cf](https://github.com/MLGBJDLW/Nexa/commit/fb766cf76a63daaf2180e36bec7d2b573d60f477))


### Bug Fixes

* **agent:** invalidate checks when later hooks change files ([dfec942](https://github.com/MLGBJDLW/Nexa/commit/dfec9422b14989c16490dcfc0c3f7f373a3da410))
* **agent:** prevent completion events when project checks fail ([bd777b2](https://github.com/MLGBJDLW/Nexa/commit/bd777b2dfdd4482d38c0b4925c0863e7d4f5b181))
* **mcp:** bind resource reads to advertised catalogs ([41293a9](https://github.com/MLGBJDLW/Nexa/commit/41293a9e2028fed6e31c7ba405db762626452d11))
* **mcp:** persist OAuth reauthorization requirements ([6598a19](https://github.com/MLGBJDLW/Nexa/commit/6598a191af873b87e74cf3097eb0ab6d1b6a6895))
* **mcp:** recover missing and corrupt OAuth credentials ([c421a42](https://github.com/MLGBJDLW/Nexa/commit/c421a4207cc5eaf303baa9293bde938d621cb77a))
* **mcp:** reject unexpected scopes during initial OAuth sign-in ([a25f9e4](https://github.com/MLGBJDLW/Nexa/commit/a25f9e442f5eec9c247246a60ee87872035df597))
* **ui:** center sidebar command palette entry ([0ab470d](https://github.com/MLGBJDLW/Nexa/commit/0ab470dd80efe52b708741cf2c1da06ae958a065))
* **workspace:** persist failed ownership checks and validate Git pointers ([f530e92](https://github.com/MLGBJDLW/Nexa/commit/f530e92007741e92010b4f47438ee94c8131aafa))
* **workspace:** preserve rule access in workers and chat inspectors ([ff9dce2](https://github.com/MLGBJDLW/Nexa/commit/ff9dce206791882cbd4687938493abd6f3ffcd87))
* **workspace:** retain activity leases across Git observations ([6eab11a](https://github.com/MLGBJDLW/Nexa/commit/6eab11a83e160b2d5e42eda02ac23d4308bba825))
* **workspace:** retain chat ownership through managed process settlement ([2837b33](https://github.com/MLGBJDLW/Nexa/commit/2837b337298122577d46f5b306629f9dbd3793bc))
* **workspace:** retain rule prerequisite before late workspace binding ([68a7873](https://github.com/MLGBJDLW/Nexa/commit/68a78733e69b2ebaf108f224606962bd126eca7e))
* **workspace:** scope rule prerequisites to execution allowlists ([2753b28](https://github.com/MLGBJDLW/Nexa/commit/2753b28249fbeef319c1ed158712ae695614e6b2))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 0db823f5d8fb5fbb49ba85fe8e92854b06d432fd -->

### What's Changed
* feat: complete project rules, MCP auth, worktrees and review workflows by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/443


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.22...nexa-monorepo-v0.14.23
<!-- nexa:merged-prs:end -->

## [0.14.22](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.21...nexa-monorepo-v0.14.22) (2026-10-02)


### Features

* **chat:** surface background approvals in a global attention inbox ([d800f2f](https://github.com/MLGBJDLW/Nexa/commit/d800f2f567b1edf6ba06c3bed93c8483d5feac6c))
* **mcp:** render typed media and structured tool results ([e6619ba](https://github.com/MLGBJDLW/Nexa/commit/e6619baa648788cd26b9a41beba4eaa033bc116f))


### Bug Fixes

* **agent:** carry endpoint model limits into context budgeting ([dba1562](https://github.com/MLGBJDLW/Nexa/commit/dba156251330f35bc7fba7b04fa27b22e8a9c6f3))
* **agent:** preserve active requests across long-turn compaction ([c613208](https://github.com/MLGBJDLW/Nexa/commit/c6132086d01eaa79676a51cb2d29842c1530bec3))
* **agent:** preserve context, isolate MCP calls and page chat history ([4a117c3](https://github.com/MLGBJDLW/Nexa/commit/4a117c36aac15186494530a5f50181fcc3272f99))
* **agent:** scope cached output limits to the selected model ([8bda276](https://github.com/MLGBJDLW/Nexa/commit/8bda276e0023d962171487d1c5f1f8d897fc2a54))
* **agent:** target real context reduction during overflow recovery ([98c2242](https://github.com/MLGBJDLW/Nexa/commit/98c22420a94750db24898dc17e043e00f54bcfca))
* **chat:** follow padding and border growth without overriding user scroll ([8289e05](https://github.com/MLGBJDLW/Nexa/commit/8289e058bcc75103259cf7539e136765f5130dc0))
* **chat:** preserve newer detail reads when history pages race ([76e9452](https://github.com/MLGBJDLW/Nexa/commit/76e9452bdda769d6a5fbebd614c00e2fa1e8b116))
* **desktop:** preserve shared messages through event projection ([6e6ebac](https://github.com/MLGBJDLW/Nexa/commit/6e6ebac5cf80c738b39f0dcd282c94d5acd907cc))
* **eval:** account for cancellation and pin measurement provenance ([0da977f](https://github.com/MLGBJDLW/Nexa/commit/0da977ff22dbcce619a878bd0357e8c9483f0dca))
* **history:** retain reasoning guards across summary and detail reads ([1550c0a](https://github.com/MLGBJDLW/Nexa/commit/1550c0a5e5b46499756fc23bf475bf6cb00afdcc))
* **llm:** preserve Alibaba Kimi reasoning across tool calls ([96cd266](https://github.com/MLGBJDLW/Nexa/commit/96cd266f9bca593169105b6eb168cd51028e23da))
* **llm:** project Kimi tool schemas for the Moonshot dialect ([ecfc55c](https://github.com/MLGBJDLW/Nexa/commit/ecfc55c8bfd4a07648ea5c8e777d666d32e124fe))
* **mcp:** bind typed tool execution to isolated connector catalogs ([78af77a](https://github.com/MLGBJDLW/Nexa/commit/78af77a0110aa83bac5902bc2a5d86ba6226fc8a))
* **mcp:** keep idle notifications from blocking catalog refresh ([743eb7b](https://github.com/MLGBJDLW/Nexa/commit/743eb7b1838a251a69d5cd9e3b1a8f421f1cc7fd))
* **mcp:** open resource links through the browser workspace ([c785a7f](https://github.com/MLGBJDLW/Nexa/commit/c785a7f3ec60360097918bc8fff9c2bccf5b0edc))
* **mcp:** preserve package ownership across connector renames ([808c890](https://github.com/MLGBJDLW/Nexa/commit/808c890978cc8efd5192cc51823975a265738049))


### Performance Improvements

* **agent:** reuse revisioned context metrics across model steps ([49a3c43](https://github.com/MLGBJDLW/Nexa/commit/49a3c430e560fa3f4c5f9b9ca6dbd7b37879c38e))
* **chat:** keep historical rich messages stable during tool progress ([3ed7d1b](https://github.com/MLGBJDLW/Nexa/commit/3ed7d1b10f29f017fe356dcf140dbd76f6ab8e2b))
* **chat:** keep one tool entity per invocation and narrow live subscriptions ([67c22a3](https://github.com/MLGBJDLW/Nexa/commit/67c22a30386b3787815ce6cc6bb8546037db0f95))
* **chat:** page durable history and load turn details on demand ([53b47c9](https://github.com/MLGBJDLW/Nexa/commit/53b47c9eb45445765d2f70243910d96a4e668a8a))
* **history:** avoid reclassifying unchanged trace payloads ([7c1e299](https://github.com/MLGBJDLW/Nexa/commit/7c1e2999449cacd365800ef90876ca82b08edfa4))
* **history:** bound early page queries and defer legacy trace decoding ([67591f0](https://github.com/MLGBJDLW/Nexa/commit/67591f0bc2ab6e54267d49c3b2023a52beee33f9))
* **i18n:** keep translation context stable during background updates ([f1f418e](https://github.com/MLGBJDLW/Nexa/commit/f1f418e450ea9ca2425c5751a0213b52dfc5cc71))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 4a117c36aac15186494530a5f50181fcc3272f99 -->

### What's Changed
* fix(agent): preserve context, isolate MCP calls and page chat history by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/441
* fix(llm): adapt Kimi tool schemas and reasoning replay by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/440


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.21...nexa-monorepo-v0.14.22
<!-- nexa:merged-prs:end -->

## [0.14.21](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.20...nexa-monorepo-v0.14.21) (2026-10-01)


### Features

* **chat:** add slash controls and harden tool execution and steering history ([51dce9f](https://github.com/MLGBJDLW/Nexa/commit/51dce9f9baf0ff2088892565958cbe392ecb397b))
* **chat:** expose composer controls through slash commands ([47cb0a6](https://github.com/MLGBJDLW/Nexa/commit/47cb0a668e88424e5aeae126c671fc451101a79d))


### Bug Fixes

* **chat:** preserve steering markers in history display ([82b13be](https://github.com/MLGBJDLW/Nexa/commit/82b13bebd397f42bfe8b7f7b6181dd68d4c5d007))
* **llm:** preserve tool identity across streamed call fragments ([cc78632](https://github.com/MLGBJDLW/Nexa/commit/cc78632e35786f1a9c653e3d2bcc5d85f2eb44c6))
* **tools:** reject mixed arguments before tool execution ([c6b977a](https://github.com/MLGBJDLW/Nexa/commit/c6b977af83fe3052989c4e1a7c6101f8867d2333))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 51dce9f9baf0ff2088892565958cbe392ecb397b -->

### What's Changed
* feat(chat): add slash controls and harden tool execution and steering history by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/438


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.20...nexa-monorepo-v0.14.21
<!-- nexa:merged-prs:end -->

## [0.14.20](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.19...nexa-monorepo-v0.14.20) (2026-09-30)


### Features

* **agents:** upgrade external runtimes and expand ACP integrations ([c7fa516](https://github.com/MLGBJDLW/Nexa/commit/c7fa5161a368d074c369fe29005b1274a99740d8))
* **external-agents:** expand ACP integrations and native client services ([e5e5dfb](https://github.com/MLGBJDLW/Nexa/commit/e5e5dfbf5f2bae54769aae601ea5e86e254ac3a3))


### Bug Fixes

* **codex:** describe host tool permissions without weakening native isolation ([58e5ea6](https://github.com/MLGBJDLW/Nexa/commit/58e5ea6b7cf95a9cd6203bb6a1f8570888d2b4b0))
* **external-agents:** close model, MCP and interaction compatibility gaps ([c946616](https://github.com/MLGBJDLW/Nexa/commit/c946616df5ee28d7cf97b5093fd73081ecec5b0e))
* **runtime:** preserve native context and sustain long tool sessions ([1954f35](https://github.com/MLGBJDLW/Nexa/commit/1954f358eb60cd60284a4dcf959a346cfbfc7a6f))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at c7fa5161a368d074c369fe29005b1274a99740d8 -->

### What's Changed
* feat(agents): upgrade external runtimes and expand ACP integrations by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/436


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.19...nexa-monorepo-v0.14.20
<!-- nexa:merged-prs:end -->

## [0.14.19](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.18...nexa-monorepo-v0.14.19) (2026-09-30)


### Features

* **chat:** add compact composer and searchable app commands ([f73fac4](https://github.com/MLGBJDLW/Nexa/commit/f73fac497867bd51ecd3712c9a5b18cd591fbcf9))
* **models:** refresh provider catalogs and model protocol support ([2279aa7](https://github.com/MLGBJDLW/Nexa/commit/2279aa7bd0deb04f2233bd012f436e607dac221a))
* simplify chat controls and refresh provider model support ([9a6a3f6](https://github.com/MLGBJDLW/Nexa/commit/9a6a3f6bac35a3aa99445aa57bbc7129d5024bab))


### Bug Fixes

* **chat:** preserve literal slash text and preview keyboard focus ([eec2a25](https://github.com/MLGBJDLW/Nexa/commit/eec2a2502d31efc2b3bdd15d52b374b3e9febc49))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at 9a6a3f6bac35a3aa99445aa57bbc7129d5024bab -->

### What's Changed
* test(agents): wait for the incoming subagent trace by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/433
* feat: simplify chat controls and refresh provider model support by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/434


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.18...nexa-monorepo-v0.14.19
<!-- nexa:merged-prs:end -->

## [0.14.18](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.17...nexa-monorepo-v0.14.18) (2026-09-29)


### Features

* **agents:** modernize runtime, speech and Claude Sonnet 5.5 support ([eb7bd07](https://github.com/MLGBJDLW/Nexa/commit/eb7bd07c07662c6de16bac4502f27fd549ec03b3))
* **models:** adapt Claude Sonnet 5.5 native and OpenRouter contracts ([ed4318b](https://github.com/MLGBJDLW/Nexa/commit/ed4318b64b7fc6b6d624013c8275c067542edecb))
* **speech:** verify provider catalogs and enforce supported request contracts ([2505121](https://github.com/MLGBJDLW/Nexa/commit/2505121b07a028599148c98ccc93f965bfbfbcb9))


### Bug Fixes

* **models:** initialize subscription reasoning mode metadata ([2b4ad56](https://github.com/MLGBJDLW/Nexa/commit/2b4ad569c160e71ff8fd3c4b99061c5501aad43d))
* **projects:** portal dialogs above themed sidebar surfaces ([aabe227](https://github.com/MLGBJDLW/Nexa/commit/aabe2271a3c40c0cc86a522aa4ecaf8a4a290f70))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at eb7bd07c07662c6de16bac4502f27fd549ec03b3 -->

### What's Changed
* feat(agents): modernize runtime, speech and Claude Sonnet 5.5 support by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/431


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.17...nexa-monorepo-v0.14.18
<!-- nexa:merged-prs:end -->

## [0.14.17](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.16...nexa-monorepo-v0.14.17) (2026-09-28)


### Features

* **agents:** add ACP runtimes and split API connections ([bb4b9ae](https://github.com/MLGBJDLW/Nexa/commit/bb4b9aec62d622df9cf20eaf79321cf57366c8cf))
* refine chat workspaces, agent runtimes, and releases ([a73e901](https://github.com/MLGBJDLW/Nexa/commit/a73e9010599b17c2dbc952eecbecd111706b1af7))
* **runtime:** bind workspaces and recover interrupted agents ([12d8287](https://github.com/MLGBJDLW/Nexa/commit/12d828770a8bb6c78761c72f9fed9c5ffeaa4e60))
* **ui:** refine project setup and add checkpoint resume ([8b43b30](https://github.com/MLGBJDLW/Nexa/commit/8b43b30432133d2ab8bb48978c259760ee2f3504))


### Bug Fixes

* **agents:** preserve inherited defaults and isolate delegation failures ([f307353](https://github.com/MLGBJDLW/Nexa/commit/f307353eb5e0946f22af311202de5f4c2ff4aa2d))
* **chat:** commit draft ownership before accepting input ([7be621e](https://github.com/MLGBJDLW/Nexa/commit/7be621eebbdd3539dbec675502648d5f5961040c))
* **chat:** start project conversations in their own draft ([e954019](https://github.com/MLGBJDLW/Nexa/commit/e9540191314e21a498b6ffbd3370723a5f31a225))
* **preview:** retain the requesting workspace on reload ([80ff26d](https://github.com/MLGBJDLW/Nexa/commit/80ff26da9aa8c6c10269a274b10cfa0594b9ead8))
* **release:** accumulate PR notes and bundle cross-version history ([380dba0](https://github.com/MLGBJDLW/Nexa/commit/380dba075035c49f58c86ac63262547a5e52e090))
* **release:** avoid duplicate version headings in update notes ([93ef648](https://github.com/MLGBJDLW/Nexa/commit/93ef6483339cc9b9df24a4a296b1fc39dd6ba0f7))
* **release:** keep note tooling compatible with older draft candidates ([40822c4](https://github.com/MLGBJDLW/Nexa/commit/40822c4136b31f9d9be9078cb73e3a164480040d))

<!-- nexa:merged-prs:start -->
<!-- Release notes generated using configuration in .github/release.yml at a73e9010599b17c2dbc952eecbecd111706b1af7 -->

### What's Changed
* feat: refine chat workspaces, agent runtimes, and releases by @MLGBJDLW in https://github.com/MLGBJDLW/Nexa/pull/429


**Full Changelog**: https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.16...nexa-monorepo-v0.14.17
<!-- nexa:merged-prs:end -->

## [0.14.16](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.15...nexa-monorepo-v0.14.16) (2026-09-26)


### Features

* **agent:** Improve Git status, full access and vector retrieval ([eacc2bb](https://github.com/MLGBJDLW/Nexa/commit/eacc2bb911954b591a2a75cb4f273dd3b94dc39b))
* **agent:** Unify workspace status, full access and embedding providers ([8880c85](https://github.com/MLGBJDLW/Nexa/commit/8880c85113017788a533ca8ce556af4f5d5498a6))
* **search:** Add optional cloud vector mirrors and scoped fusion ([d2be639](https://github.com/MLGBJDLW/Nexa/commit/d2be63988df1852e36343755a4348df84a161a9c))


### Bug Fixes

* **agent:** Preserve index recovery and live workspace consistency ([a2a5bbf](https://github.com/MLGBJDLW/Nexa/commit/a2a5bbfeac6619a202d41a6693fd517df5043a9e))
* **search:** Persist cloud write intent and fence every request ([571f534](https://github.com/MLGBJDLW/Nexa/commit/571f53461636cee9e30c5369eb573eb409242921))
* **search:** Preserve Gemini REST compatibility and pass Clippy ([cdec34a](https://github.com/MLGBJDLW/Nexa/commit/cdec34a823a710842a6907fc788f39d56043400f))

## [0.14.15](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.14...nexa-monorepo-v0.14.15) (2026-09-24)


### Features

* **models:** adapt September Qwen PAYG models and reasoning ([8b397a1](https://github.com/MLGBJDLW/Nexa/commit/8b397a15d562b68f372e7ad6e6f63d5a22400697))
* **tools:** make browser startup observable and sessions recoverable ([89a40df](https://github.com/MLGBJDLW/Nexa/commit/89a40df8b335a96ad1245c1e551fa4b86ff2b3de))


### Bug Fixes

* **ci:** execute native terminal regressions on Windows ([15256d9](https://github.com/MLGBJDLW/Nexa/commit/15256d9cbad7fcef842f6041f2dca5e25eedcbdd))
* **context:** separate planning reserves from output capacity ([d1bf28c](https://github.com/MLGBJDLW/Nexa/commit/d1bf28c0a1812185feb30dc15511923010cc51e0))
* **models:** resolve runtime capabilities through catalog aliases ([f5d2eb3](https://github.com/MLGBJDLW/Nexa/commit/f5d2eb3206bdc6d53c28f660409b503e9c39eaa6))
* **runtime:** update Qwen, context budgets and interactive tools ([e0a74e8](https://github.com/MLGBJDLW/Nexa/commit/e0a74e804222f9b14e9cade88bd027ca4b5293ec))
* **shell:** preserve productive waits and allow absolute executables ([616fd34](https://github.com/MLGBJDLW/Nexa/commit/616fd34e4a0b929646f084fc24b3c604ef9a0102))
* **terminal:** repair PowerShell input, paste and one-click close ([07185b7](https://github.com/MLGBJDLW/Nexa/commit/07185b75d031fc1b2986f1d8ea30505e1900d0f8))

## [0.14.14](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.13...nexa-monorepo-v0.14.14) (2026-09-24)


### Features

* **browser:** expose presentation controls and verified action feedback ([ba51272](https://github.com/MLGBJDLW/Nexa/commit/ba5127202479772169027b783d9d1a96083038c9))
* **chat:** show scoped Git status and diffs in the task capsule ([05e0e2f](https://github.com/MLGBJDLW/Nexa/commit/05e0e2faf9d8ed9e26d695261fffb54cf4aceee6))
* **updater:** add compact mirror source selection ([df55969](https://github.com/MLGBJDLW/Nexa/commit/df559695b22a72c2edaf52922e25b07ce9c53834))
* **workspace:** improve browser visibility, live usage, mirrors and Git ([d1703b7](https://github.com/MLGBJDLW/Nexa/commit/d1703b7a130f8b757c5dc153799ff6afb56edd51))


### Bug Fixes

* **chat:** refresh confirmed cache usage during active turns ([d0f418e](https://github.com/MLGBJDLW/Nexa/commit/d0f418ed1aeea1bd69937fbfa686b90704d0b5a9))
* **chat:** refresh Git scope after source selection is saved ([46f1afe](https://github.com/MLGBJDLW/Nexa/commit/46f1afe2edd9015881843a16f5cefdad7049dada))
* **git:** keep repository failures visible and retryable ([56b0845](https://github.com/MLGBJDLW/Nexa/commit/56b0845af8977fa7a645ca0e0bc37ddea86c8ef7))


### Performance Improvements

* **chat:** refresh active-run usage against a fixed conversation baseline ([a7b50b5](https://github.com/MLGBJDLW/Nexa/commit/a7b50b597d37ad4163b04b34caf7c6228433c5f9))

## [0.14.13](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.12...nexa-monorepo-v0.14.13) (2026-09-23)


### Features

* **agent:** guide subagent delegation in ordinary tasks ([aed45c1](https://github.com/MLGBJDLW/Nexa/commit/aed45c11d4d6607d45c00131c932118db46333dc))
* **chat:** configure model context budgets and compaction visually ([7f02942](https://github.com/MLGBJDLW/Nexa/commit/7f02942dbd716c0be9ee3d56af531bc72ff9405f))
* **images:** route generation through API or Codex subscription ([ea5db6b](https://github.com/MLGBJDLW/Nexa/commit/ea5db6b0900a4d04e1d50bbeabdfa76ef107637b))
* **media:** discover OpenRouter image models and refresh Gemini Live ([2e38d86](https://github.com/MLGBJDLW/Nexa/commit/2e38d86969f1a7b04ae21a2918fc5cf2a905b3dc))
* **models:** refresh provider adapters and publisher branding ([e396837](https://github.com/MLGBJDLW/Nexa/commit/e39683748f5192f68e25bddce5bb74dcdf482087))
* **models:** update text, speech and image adapters with context and composer UX ([6500289](https://github.com/MLGBJDLW/Nexa/commit/650028958875a681cb8386f8528756f2409cf1bd))
* **speech:** adapt Qwen Audio 3.1 and DashScope task protocols ([36cc70c](https://github.com/MLGBJDLW/Nexa/commit/36cc70c8288b599668af0d0bfa33f6259c357a12))


### Bug Fixes

* **agent:** keep delegation guidance within prompt budgets ([92ffb73](https://github.com/MLGBJDLW/Nexa/commit/92ffb73014a7f17d9a86925dd10f5b67735aa4ee))
* **agent:** keep disposable helper scripts under workspace .nexa ([e4029d6](https://github.com/MLGBJDLW/Nexa/commit/e4029d6e41b7f2707dbadde1ac56a6da1c499a3e))
* **chat:** accept file drops without crossing draft boundaries ([8240186](https://github.com/MLGBJDLW/Nexa/commit/824018699bd0210d544bd35e41fb6ad910b92762))
* **chat:** fit image preview frames to displayed dimensions ([3bf54c3](https://github.com/MLGBJDLW/Nexa/commit/3bf54c34b24a9c66484f57dea03aaba4f43ec79e))
* **codex:** keep the tool host available for current models ([7563845](https://github.com/MLGBJDLW/Nexa/commit/7563845175066f69cd4dc651b9aa42f79f809c27))
* **copilot:** surface structured upstream content filtering ([a600ed1](https://github.com/MLGBJDLW/Nexa/commit/a600ed1ef24e889ea92d239d82cc35d07a7170b1))
* **images:** expose model-specific OpenRouter output formats ([a898e33](https://github.com/MLGBJDLW/Nexa/commit/a898e33810e802f1d7ddeabfc500ad9cf464150b))
* **images:** preserve aggregator routing for publisher model slugs ([b0bcb7f](https://github.com/MLGBJDLW/Nexa/commit/b0bcb7f064f88e85c0befa7ff0f253204933a3b0))
* **images:** replace the built-in tool before subscription routing ([3317ffe](https://github.com/MLGBJDLW/Nexa/commit/3317ffea2043ac952866ab6a3495462e5e8aac53))
* **speech:** share voice-free TTS readiness across chat and settings ([2e8483b](https://github.com/MLGBJDLW/Nexa/commit/2e8483b19fa30e4912a92c9000bfdb29d2e11f72))
* **ui:** constrain menus and popovers to available viewport space ([aa212a3](https://github.com/MLGBJDLW/Nexa/commit/aa212a31af293a1f37fd5ab55b557959f5db5432))
* **ui:** distinguish image source selection from API readiness ([0e7c075](https://github.com/MLGBJDLW/Nexa/commit/0e7c07575a9a4e82c1770967bd438e44b1dd667c))

## [0.14.12](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.11...nexa-monorepo-v0.14.12) (2026-09-22)


### Bug Fixes

* **agent:** drain queued activity before tool completion ([cc70b19](https://github.com/MLGBJDLW/Nexa/commit/cc70b19dd97776af83d8bef76f715f2cd0b44aa7))
* **agent:** keep completion delivery outside the tool deadline ([ca947d3](https://github.com/MLGBJDLW/Nexa/commit/ca947d3a7a4b1ff3fc298d1e6f60f8770570bea0))
* **agent:** preserve process progress when completion wins polling ([557442f](https://github.com/MLGBJDLW/Nexa/commit/557442fea5f4bbf69b6516c8541484dd0a126882))

## [0.14.11](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.10...nexa-monorepo-v0.14.11) (2026-09-22)


### Bug Fixes

* **browser:** support web components and respect preview overlays ([d6883aa](https://github.com/MLGBJDLW/Nexa/commit/d6883aaa93ec99df8346d310861120cd001eed6e))
* **chat:** show image previews and live process feedback ([e56bad3](https://github.com/MLGBJDLW/Nexa/commit/e56bad3d79900d36417b655c9546d08532e61d31))
* **preview:** make file and image previews accessible below titlebar ([95040b1](https://github.com/MLGBJDLW/Nexa/commit/95040b13960c14217be1f1b2a07f885afdc2ceaf))
* restore preview, capture and browser interaction workflows ([a602172](https://github.com/MLGBJDLW/Nexa/commit/a60217263fd51a4d714ea793fd18783a2a084dba))
* **runtime:** bind process progress to its exact tool dispatch ([3108e46](https://github.com/MLGBJDLW/Nexa/commit/3108e4669df8849c220ede262210342b1f40c94c))

## [0.14.10](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.9...nexa-monorepo-v0.14.10) (2026-09-21)


### Bug Fixes

* **agent:** complete native interaction recovery and bound app resources ([ff7d7d7](https://github.com/MLGBJDLW/Nexa/commit/ff7d7d785298996fac5c81bf582c8826d2eb6421))
* **agent:** retain exact desktop evidence across stop and resume ([0fe7900](https://github.com/MLGBJDLW/Nexa/commit/0fe79002c97d57066a9a05c51e3b6c2e12c59067))
* **browser:** preserve actionable observations through model and input paths ([c9f4473](https://github.com/MLGBJDLW/Nexa/commit/c9f4473ef441043d782bb07f05e7d9b5fe20aedb))
* **computer:** expose native state and bind installed app launches ([2b29f95](https://github.com/MLGBJDLW/Nexa/commit/2b29f95d00e9edce9207e6aec15aaa3969841aa7))
* **computer:** verify background effects and modal owner handoffs ([d1289a1](https://github.com/MLGBJDLW/Nexa/commit/d1289a129240bb002e168d1810e2d271b2f7cceb))
* **mcp:** bound transport lifetimes and preserve tool failures ([f06b884](https://github.com/MLGBJDLW/Nexa/commit/f06b8849acb8acfd20fc142c06ce03943cbb84ed))
* **mcp:** isolate connector discovery failures ([ed9d252](https://github.com/MLGBJDLW/Nexa/commit/ed9d25230b46f2834299b9c89f9aedb923370d48))
* **plugins:** enforce declared connector ownership and host gates ([8fd6339](https://github.com/MLGBJDLW/Nexa/commit/8fd63399e2941c3999e92b4c7232bae31457e92d))
* **release:** gate draft publication on full candidate validation ([277b3a2](https://github.com/MLGBJDLW/Nexa/commit/277b3a213afd0ef02c46e3d1a1324bbae4fe6514))
* **terminal:** keep asynchronous operations scoped to their conversation ([9b6fb1e](https://github.com/MLGBJDLW/Nexa/commit/9b6fb1e5d9428ae5eb54233cd73f94f4bed43482))


### Performance Improvements

* **app:** bound appearance reads and task history payloads ([46c0040](https://github.com/MLGBJDLW/Nexa/commit/46c004026e9f9b1af80cb51179d5b30b8aa6a010))

## [0.14.9](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.8...nexa-monorepo-v0.14.9) (2026-09-20)


### Bug Fixes

* **chat:** preserve steering order through terminal handoff ([6ec1720](https://github.com/MLGBJDLW/Nexa/commit/6ec17202b6fb12bfe4973f7e9fe4ec392b488d06))
* **desktop:** stabilize terminal width, steering order, settings and Unicode tools ([16c8fd3](https://github.com/MLGBJDLW/Nexa/commit/16c8fd30a3de00c05a28d523663e68e5b07ae9e6))
* **office:** preserve Unicode across Python process boundaries ([559ddcc](https://github.com/MLGBJDLW/Nexa/commit/559ddcc85f0051c04164658ca8643256da6b9f14))
* **settings:** finish compact layouts across settings panels ([0cce428](https://github.com/MLGBJDLW/Nexa/commit/0cce4287820cc6a5624201b3cc1343e3e0f674be))
* **terminal:** constrain chat grid width when fitting terminal ([f4d5d17](https://github.com/MLGBJDLW/Nexa/commit/f4d5d17749e519c3773628d46888b07fb040eeed))

## [0.14.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.7...nexa-monorepo-v0.14.8) (2026-09-17)


### Features

* **desktop:** improve command environments, settings, and visual interactions ([1cdd90d](https://github.com/MLGBJDLW/Nexa/commit/1cdd90d1f68f4249021064ee65869cafbf90a46f))
* **shell:** select detected native and WSL command environments ([5aa6324](https://github.com/MLGBJDLW/Nexa/commit/5aa6324c31b4f83ea58588c443d7bde6865a9243))


### Bug Fixes

* **browser:** own session transport and consume observed input targets ([9da3e84](https://github.com/MLGBJDLW/Nexa/commit/9da3e8421229f589350d91398aa605a719c8f4cf))
* **browser:** separate operation handles from the process owner ([d13aa26](https://github.com/MLGBJDLW/Nexa/commit/d13aa2640fda322b1f68690e6148cf87a9177735))
* **markdown:** decode Mermaid SVG label entities safely ([88728cb](https://github.com/MLGBJDLW/Nexa/commit/88728cbc66625e69c1b80973d0df1e6416dc6bcd))
* **shell:** retain service intent across environment wrappers ([7e3130c](https://github.com/MLGBJDLW/Nexa/commit/7e3130c6011a7b3c79e1e9696f007fffbae74b82))
* **shell:** supervise WSL terminals through close and host shutdown ([132c51e](https://github.com/MLGBJDLW/Nexa/commit/132c51e7f5acf9a0383c35c512e3d2f0c663813d))
* **vision:** derive image support from the direct worker route ([51f2954](https://github.com/MLGBJDLW/Nexa/commit/51f2954916968ca6f1568be0ab6557ad5e78d284))
* **vision:** preserve confirmed support for unchanged private routes ([39bec09](https://github.com/MLGBJDLW/Nexa/commit/39bec0940825ce2e2c502f5d5ac1fd47f7108bd2))
* **vision:** preserve native images across pinned model routes ([33ac9f8](https://github.com/MLGBJDLW/Nexa/commit/33ac9f8c53c9226c509f0c61c6579b0fff85f310))

## [0.14.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.6...nexa-monorepo-v0.14.7) (2026-09-16)


### Bug Fixes

* **agent:** align development guidance with persistent tool lifecycles ([0bae19e](https://github.com/MLGBJDLW/Nexa/commit/0bae19ef05935f9aa0543262353ed5704251e938))
* **browser:** return pending evidence when condition waits expire ([28eb046](https://github.com/MLGBJDLW/Nexa/commit/28eb04616c66036577ba1d71bde46842696bcbe8))
* **chat:** keep reconciled cancellation out of the failure banner ([6e51a7b](https://github.com/MLGBJDLW/Nexa/commit/6e51a7b1b01f03e39841f72e678b16a0e369f12e))
* **chat:** reconcile interrupted runs and retire consumed interactions ([9178465](https://github.com/MLGBJDLW/Nexa/commit/917846590f82368f35988da5a131034a87d647f1))
* **chat:** recover only the latest eligible interaction response ([adff3fc](https://github.com/MLGBJDLW/Nexa/commit/adff3fc3a735f0c48d186fc4dd1382589e10f551))
* **desktop:** keep blocking IPC and terminal work off the window thread ([fb24a17](https://github.com/MLGBJDLW/Nexa/commit/fb24a179fa9a68a5477c193e2b6e8cde5336688d))
* **desktop:** preserve synchronous command order per resource ([f8c8ee3](https://github.com/MLGBJDLW/Nexa/commit/f8c8ee3a568ed3546e82e725c3b29b67e4fd1e2b))
* keep desktop responsive through tools, cancellation, and long builds ([e6c5f25](https://github.com/MLGBJDLW/Nexa/commit/e6c5f25ee6b54058f2bcc10ac9800a8950a4d369))
* **providers:** isolate pooled connections from retired worker runtimes ([8eff59b](https://github.com/MLGBJDLW/Nexa/commit/8eff59b0ad60782861177339343ae42302016b0f))
* **runtime:** reserve database admission for stop and run checkpoints ([2c24051](https://github.com/MLGBJDLW/Nexa/commit/2c2405141d44da10321f56c390f64b406ea46e28))
* **subagents:** distinguish steering receipts from worker status ([c0d2eca](https://github.com/MLGBJDLW/Nexa/commit/c0d2eca629f516bf7dc75942a09acc5bd466e23e))
* **subagents:** synchronize capsule lifecycle and compact task labels ([00207fe](https://github.com/MLGBJDLW/Nexa/commit/00207fe4898d3ba64d57c8ab1864b49949a13efb))
* **tools:** preserve delegated build ownership and support sustained waits ([ad01786](https://github.com/MLGBJDLW/Nexa/commit/ad01786699ee8b4e2377831e2999a213a85efde4))
* **tools:** stream owned process output during completion waits ([cd9728c](https://github.com/MLGBJDLW/Nexa/commit/cd9728c893d9eb7ba61912162783972b36183415))
* **tools:** wait for persistent service readiness instead of exit ([69192bd](https://github.com/MLGBJDLW/Nexa/commit/69192bdbebb242d4462c4306c589534b5954d17a))


### Performance Improvements

* **companion:** bound task projection reads and coalesce refreshes ([2d75de4](https://github.com/MLGBJDLW/Nexa/commit/2d75de4a07d05a79425ea3d35109fd7a154fa880))

## [0.14.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.5...nexa-monorepo-v0.14.6) (2026-09-15)


### Features

* **browser:** observe form state and set checked controls reliably ([5411d92](https://github.com/MLGBJDLW/Nexa/commit/5411d92ce14e5448b6ce8560c7dfa13300204659))
* **browser:** support scoped dialogs and native file transfers ([cebe4fb](https://github.com/MLGBJDLW/Nexa/commit/cebe4fb6ffdc0c9ce4865e7fc99df542c4efcdcb))
* **desktop:** add native sharing and bounded computer-use status lifecycle ([e501b5b](https://github.com/MLGBJDLW/Nexa/commit/e501b5b87272a27c60f1213ad115078e5a35790a))
* **desktop:** wait for launched windows and verify toggle effects ([a90a657](https://github.com/MLGBJDLW/Nexa/commit/a90a65704d46a21827ddbe91167342eef722e14b))
* **ui:** connect control feedback with Nexa bond effects ([f39ddf3](https://github.com/MLGBJDLW/Nexa/commit/f39ddf371b3861ddd69627a5030ea55fa0019c91))


### Bug Fixes

* **browser:** reject stale dialog recovery actions ([845f36c](https://github.com/MLGBJDLW/Nexa/commit/845f36c81cf344c8f9c2a36629821dea911be1fb))
* **browser:** release workspace locks during file operations ([a1e314c](https://github.com/MLGBJDLW/Nexa/commit/a1e314c39df8547b24cfc0f1be12d7c24b2db293))
* **browser:** report blocked downloads to users and agents ([eaa4af2](https://github.com/MLGBJDLW/Nexa/commit/eaa4af2f228d27d9e877bafa160705fcd2afb106))
* **browser:** stabilize navigation observations and retain failure causes ([06b6315](https://github.com/MLGBJDLW/Nexa/commit/06b631590b104186399d52e7dbb1e842165a1d6f))
* **browser:** validate selections and observe real page readiness ([9445b24](https://github.com/MLGBJDLW/Nexa/commit/9445b2413fda8b7935fa9e751b5d936475f6a73c))
* **chat:** move drafts when screen sharing creates a conversation ([ef5725b](https://github.com/MLGBJDLW/Nexa/commit/ef5725beffa768b0f615dc830466a83faea2781a))
* **chat:** preserve moved drafts during concurrent sends ([c69fdee](https://github.com/MLGBJDLW/Nexa/commit/c69fdeedafdc7dd7721131282a17a195fca8bc56))
* **chat:** start native screen sharing before the first message ([cf5d560](https://github.com/MLGBJDLW/Nexa/commit/cf5d5603829ba5fcbc7a47ba4f9ee180c398ffbe))
* **deps:** update rustls for handshake validation advisory ([5b1f8c8](https://github.com/MLGBJDLW/Nexa/commit/5b1f8c844443e9410a9bb2cdeb5e84f908b59353))
* **desktop:** bind launch approval to literal arguments ([9c35463](https://github.com/MLGBJDLW/Nexa/commit/9c354638581e4dc07a51ebc8df053d4f850bba84))
* **desktop:** distinguish stalled inventories from empty window lists ([7edaebb](https://github.com/MLGBJDLW/Nexa/commit/7edaebbc7207d044e58a5eb74fe8f4c89b826ec9))
* **desktop:** preserve launched apps and avoid activating native controls ([4d5420d](https://github.com/MLGBJDLW/Nexa/commit/4d5420d8b2e6021eb604912d652d12c3a05a17fc))
* **runtime:** preserve delegated process ownership and background monitoring ([f54b80d](https://github.com/MLGBJDLW/Nexa/commit/f54b80d35f1eb816ceb572f4a14cb572a1c4c4bf))
* stabilize delegation, computer control and screen sharing ([0a16396](https://github.com/MLGBJDLW/Nexa/commit/0a163969e91ae4f9b6caaf46f37150ec3d3f692c))
* **subagents:** inherit authorized tools and release completed runtime state ([b5c3656](https://github.com/MLGBJDLW/Nexa/commit/b5c36565e13d95ccf8aa33fc86c11d8cce5eb802))

## [0.14.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.4...nexa-monorepo-v0.14.5) (2026-09-14)


### Features

* **desktop:** share complete monitors in chat and Live ([bb5e36b](https://github.com/MLGBJDLW/Nexa/commit/bb5e36b31d18929d33def7cf1e88bf6d4ab24185))
* **live:** copy summaries and transcript entries directly ([a280676](https://github.com/MLGBJDLW/Nexa/commit/a28067645a85f566e768f2b91f35f31dd6209914))


### Bug Fixes

* **chat:** hide unsupported steering message edits ([898cac7](https://github.com/MLGBJDLW/Nexa/commit/898cac7488b29451125ed265dfd5d94e71db1c9e))
* **chat:** retain steering messages at their insertion positions ([7fdf49a](https://github.com/MLGBJDLW/Nexa/commit/7fdf49acd2e3c4307452c267940c4919c9054858))
* **desktop:** bind screen capture to monitor device identity ([2d0eb25](https://github.com/MLGBJDLW/Nexa/commit/2d0eb255b59605bacc2d2d7ea57b424c7afebeb2))
* **desktop:** disable sharing when no capture source is available ([088f257](https://github.com/MLGBJDLW/Nexa/commit/088f257eeb58fa67bab1ccd4ab547bc7bedae610))
* **desktop:** improve screen sharing, Live records, updates, and chat rendering ([ab95bdc](https://github.com/MLGBJDLW/Nexa/commit/ab95bdc45e5bc37e3bc25d398de5b99e31a9343a))
* **mermaid:** preserve diagram styles under production CSP ([d6da1b4](https://github.com/MLGBJDLW/Nexa/commit/d6da1b4d9289c3bc2e177e6d33c462eb170e1743))

## [0.14.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.3...nexa-monorepo-v0.14.4) (2026-09-14)


### Features

* **computer:** share live screen context and improve native input delivery ([bfe9217](https://github.com/MLGBJDLW/Nexa/commit/bfe921713d4efa1f3436d3f01a21c133ef3a8325))
* **live:** separate transcripts observations and expandable summaries ([c9cb814](https://github.com/MLGBJDLW/Nexa/commit/c9cb814eed3896e2318bea7f7093a6c0bcf355b7))


### Bug Fixes

* **chat:** allow custom question answers and center confirmation dialogs ([2a57b3d](https://github.com/MLGBJDLW/Nexa/commit/2a57b3d830c3483ef76790c66b0ff967ed2ac20c))
* **chat:** preserve streaming scroll follow and simplify turn navigation ([2d53148](https://github.com/MLGBJDLW/Nexa/commit/2d53148be61984c6f086bbe9e0e8bab5d9649e04))
* **chat:** refine draggable timeline and thinking scrollbars ([041e48d](https://github.com/MLGBJDLW/Nexa/commit/041e48dfaff6f2d60afe1a6df39b8f9e87bbab1b))
* **computer:** avoid duplicate shared frames in subscription tool results ([90b23a0](https://github.com/MLGBJDLW/Nexa/commit/90b23a0c494b5563e07ed0dd0469ba0a53bf031d))
* **computer:** bound shared screen frames without ending capture ([03a70b0](https://github.com/MLGBJDLW/Nexa/commit/03a70b030f74e11fd2b29c8ecdc79b2d22189d1f))
* **computer:** discard superseded screen context on provider retries ([ce237b0](https://github.com/MLGBJDLW/Nexa/commit/ce237b044b36e64311d78b116f86ebba0359075c))
* **computer:** expose shared screen reads on every host platform ([6903d94](https://github.com/MLGBJDLW/Nexa/commit/6903d945b81bf8dcbb250702dea0d9cedc4fcb24))
* stabilize chat streaming, text tools, and desktop interaction ([b8b1649](https://github.com/MLGBJDLW/Nexa/commit/b8b1649c30707e3a68290c77be2b51894ca3b18a))
* **tools:** preserve file encoding and literal shell input across platforms ([05cddd2](https://github.com/MLGBJDLW/Nexa/commit/05cddd21d2028a2e17f068a2cfa682fa656ecbcd))

## [0.14.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.2...nexa-monorepo-v0.14.3) (2026-09-12)


### Features

* add context handoff and improve phone, theme, and model reliability ([6147c3f](https://github.com/MLGBJDLW/Nexa/commit/6147c3fc24c628ec49d1ce41572d1f080caee38b))
* **context:** add verified local history handoff as an optional mode ([573ec05](https://github.com/MLGBJDLW/Nexa/commit/573ec050c15aa6fdbe7f3a0d272873f26970e34d))


### Bug Fixes

* **knowledge:** derive graph colors from custom theme palettes ([6d71530](https://github.com/MLGBJDLW/Nexa/commit/6d7153083bdb9970508e2887b1830ca7b98768b9))
* **models:** enforce endpoint retirements and update Kimi availability ([955f300](https://github.com/MLGBJDLW/Nexa/commit/955f3000ca4d8ac7e3453a990c2ccd5b7196bec7))
* **remote:** recover phone runs and dictation across interrupted routes ([c9c4a31](https://github.com/MLGBJDLW/Nexa/commit/c9c4a318c6407426fbd07f18fc9b85fe1e0f9df0))

## [0.14.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.1...nexa-monorepo-v0.14.2) (2026-09-11)


### Bug Fixes

* **tools:** align file and source help with runtime behavior ([a949650](https://github.com/MLGBJDLW/Nexa/commit/a949650e5b079396fec6d2236dc27327325a104c))
* **tools:** scope PPTX renderer guidance to compatibility work ([6819108](https://github.com/MLGBJDLW/Nexa/commit/681910882baadc778ffcbf6b600d7ef1e0407f3a))

## [0.14.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.14.0...nexa-monorepo-v0.14.1) (2026-09-11)


### Features

* **models:** support DeepSeek V4.1 Flash across native and router endpoints ([2ebd94b](https://github.com/MLGBJDLW/Nexa/commit/2ebd94b37c75db65bae548d1c2aced6702003cb2))
* **remote:** adapt public access and desktop parity; support DeepSeek V4.1 Flash ([e9d83df](https://github.com/MLGBJDLW/Nexa/commit/e9d83df9282046f5c11345d0c75e128ed824ac4c))
* **remote:** add adaptive public routes and desktop service access ([a456c1e](https://github.com/MLGBJDLW/Nexa/commit/a456c1e2f88833e267f93b682ca480bc9deccc49))
* **remote:** share desktop models, appearance, dictation, and previews ([9bf5bad](https://github.com/MLGBJDLW/Nexa/commit/9bf5badfdfca79814173774327acc28d69ce1faa))


### Bug Fixes

* **cache:** keep policy prefixes stable when loaded skills change ([249a89d](https://github.com/MLGBJDLW/Nexa/commit/249a89de4e8ba44beed55b94834cfe2021bb17a2))
* **live:** pipeline remote audio acknowledgements ([3c66c58](https://github.com/MLGBJDLW/Nexa/commit/3c66c5885ccc381119c68ac5f7ba39a25f0cdb34))
* **remote:** expire pending interactions on the database write lane ([2abc610](https://github.com/MLGBJDLW/Nexa/commit/2abc610c7b7f53b615c29503977749506ad9ffb5))
* **remote:** keep markdown controls below the phone composer ([106f2a2](https://github.com/MLGBJDLW/Nexa/commit/106f2a2352d4a5edb1f012a9d29cb2f99449feb3))

## [0.14.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.13...nexa-monorepo-v0.14.0) (2026-09-10)


### ⚠ BREAKING CHANGES

* **remote:** add QR-paired phone chat and resilient Live connections
* **live:** add native multimodal observation and model-coordinated summaries

### Features

* **knowledge:** preserve directed facts and add evidence reading view ([5d8685b](https://github.com/MLGBJDLW/Nexa/commit/5d8685b2a79969a8a1b79f65e1b0ebc9ded3b31e))
* **live:** add native multimodal observation and model-coordinated summaries ([dc823ed](https://github.com/MLGBJDLW/Nexa/commit/dc823ed4243941c8cedf8ba8a37a1fac9ca3cddf))
* **preview:** open agent files in Nexa and interactive HTML in Browser Workspace ([cd2a3ca](https://github.com/MLGBJDLW/Nexa/commit/cd2a3ca21b54a0988a401a5e3f52307abd812cd2))
* **remote:** add QR-paired phone chat and resilient Live connections ([89ccd96](https://github.com/MLGBJDLW/Nexa/commit/89ccd966f21ed0ae9702e0429fd62fc9a8abccd4))
* upgrade knowledge, Live analysis, and QR-paired remote access ([35017f8](https://github.com/MLGBJDLW/Nexa/commit/35017f8f5c88e7f171225aa520efc1475affad74))


### Bug Fixes

* **cache:** preserve endpoint-scoped prefixes across turns ([435558e](https://github.com/MLGBJDLW/Nexa/commit/435558e59d3561d84c151a04ab5f40b6a618de60))
* **live:** attach transcription listeners before actor startup ([0af7261](https://github.com/MLGBJDLW/Nexa/commit/0af7261b845e48eaaa7e29a518b8db4db8b4e27e))
* **live:** forward terminal events before stopping delivery ([395153e](https://github.com/MLGBJDLW/Nexa/commit/395153e9bde78aebe7edaa10d8111779f5dcc425))
* **live:** release the startup latch on terminal events ([d3f80fb](https://github.com/MLGBJDLW/Nexa/commit/d3f80fbd3a620aaa89abacbf8106c72599752f7a))
* **live:** retain session ownership when stopping fails ([5ef22c3](https://github.com/MLGBJDLW/Nexa/commit/5ef22c31096df9d9d16ae5f5d906087207e1b32c))
* **live:** summarize terminal snapshots before archive persistence completes ([681c247](https://github.com/MLGBJDLW/Nexa/commit/681c2473bb47b87ba71fd39e56f951fe8dd8a693))
* **preview:** authorize each local HTML resource explicitly ([18311aa](https://github.com/MLGBJDLW/Nexa/commit/18311aa0b159c6406202c12e20f663ebaffc158b))
* **preview:** release HTML servers after their last tab closes ([8244106](https://github.com/MLGBJDLW/Nexa/commit/8244106c6e66311d15b73fd1e5e99674581ed999))
* **remote:** bound body reads before request admission ([11171bd](https://github.com/MLGBJDLW/Nexa/commit/11171bddd9438e1a27fb9285674f967a8580f6a8))
* **remote:** canonicalize configured connection origins ([4a89422](https://github.com/MLGBJDLW/Nexa/commit/4a89422471236087c2bfec857421381096e1eb79))
* **remote:** recover interrupted LAN identity creation atomically ([a3f6532](https://github.com/MLGBJDLW/Nexa/commit/a3f65320f30c834bc3327cc6c9cc4d4ecdec458a))
* **remote:** retain multi-choice options when editing custom answers ([f377296](https://github.com/MLGBJDLW/Nexa/commit/f3772966a0c5b8e9df466368bb0277569504cbfe))
* **remote:** scope delayed chat responses to their conversation ([6efd2ba](https://github.com/MLGBJDLW/Nexa/commit/6efd2ba160fcd24640254945f8208e9740a3160a))
* **remote:** tolerate public latency without delaying LAN connections ([01a4127](https://github.com/MLGBJDLW/Nexa/commit/01a412704d1b20e1d5bec35caddbf385250ad0c3))
* **startup:** gate workspace readiness and recover native subscriptions ([8a1f906](https://github.com/MLGBJDLW/Nexa/commit/8a1f906e4bd3711779f4d66e199e4b873171fc17))
* **voice:** preserve provider errors when finalizing dictation ([9044ea2](https://github.com/MLGBJDLW/Nexa/commit/9044ea250b0423445835438eff781e51f327d089))


### Performance Improvements

* **video:** select scene changes and periodic frames in one decode ([d5e871b](https://github.com/MLGBJDLW/Nexa/commit/d5e871bc3cedbfd7db7fab71ecc10f9aee2b0f82))

## [0.13.13](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.12...nexa-monorepo-v0.13.13) (2026-09-09)


### Features

* **chat:** render TeX formulas and center animated file changes ([d530f21](https://github.com/MLGBJDLW/Nexa/commit/d530f2141f227fbc754d27ee657949239ac9f6cd))
* **desktop:** polish chat rendering and support new image models ([17152d8](https://github.com/MLGBJDLW/Nexa/commit/17152d84d6cf5fd310fdc2f9db0aded5b579b4c1))
* **images:** support GPT Image 2.5 and Grok Imagine Image 2 ([bdaddf9](https://github.com/MLGBJDLW/Nexa/commit/bdaddf900c7a7b811aff23c2dcf12d8ff37d99a6))


### Bug Fixes

* **images:** isolate OpenAI and xAI configuration matching ([4934c44](https://github.com/MLGBJDLW/Nexa/commit/4934c44285042eb1ce2c9c3de3b0f9ff2ed99a3b))
* **images:** scope image dimensions to the selected model ([e5cb808](https://github.com/MLGBJDLW/Nexa/commit/e5cb808fa6019d5825130543bcd89120403b540e))
* **images:** scope inherited quality to the configured model ([0752659](https://github.com/MLGBJDLW/Nexa/commit/0752659feab8045ad5b86d5731296d570f9e17da))
* **terminal:** inherit native appearance and preserve Unicode output ([df41661](https://github.com/MLGBJDLW/Nexa/commit/df416613f40d96b830c18c27f1a85f5d87e382f8))

## [0.13.12](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.11...nexa-monorepo-v0.13.12) (2026-09-08)


### Features

* **appearance:** add offline fonts and adjustable streaming presentation ([024073f](https://github.com/MLGBJDLW/Nexa/commit/024073fa72e5f1461e360e2453b8f02d35d943d1))
* **chat:** persist and review net file changes for each turn ([54af3d9](https://github.com/MLGBJDLW/Nexa/commit/54af3d9622bc463f7845aa52b8c98b34e138f077))
* **workspace:** upgrade agent runtime, browser workflows and chat controls ([1ca4b14](https://github.com/MLGBJDLW/Nexa/commit/1ca4b145f4dd4344438ef3ef37b949702beb7ce8))


### Bug Fixes

* **appearance:** preserve font changes made during removal ([baac217](https://github.com/MLGBJDLW/Nexa/commit/baac217e7bf82b0313fb545af4f7b13b569aa96d))
* **browser:** bind trusted input to observed target context ([6439b1b](https://github.com/MLGBJDLW/Nexa/commit/6439b1bfd2500cb74147606c35b5b612ff3a6147))
* **browser:** stabilize navigation input concurrency and teardown ([0738026](https://github.com/MLGBJDLW/Nexa/commit/0738026e3eeaff363ffbe6341ed845298de9e4b8))
* **chat:** preserve file mutation ownership through cancellation and restore ([5f49503](https://github.com/MLGBJDLW/Nexa/commit/5f4950350700b2f51dd38636ae8835f29cb8618f))
* **chat:** retire file change history with deleted turns ([8fff245](https://github.com/MLGBJDLW/Nexa/commit/8fff24566f2a01b7c847012e263e2f5faecf06ce))
* **desktop:** use the host logger for file-change startup recovery ([21c74ba](https://github.com/MLGBJDLW/Nexa/commit/21c74baf9304a5cc87bd3450f13ab8eea4e113c9))
* **files:** bound native snapshot caches and batch persisted changes ([bf14454](https://github.com/MLGBJDLW/Nexa/commit/bf14454b81cc20e61e1fd5347e50cb5109635c0a))
* **fonts:** use fixed-size chunks for font tables ([f08c549](https://github.com/MLGBJDLW/Nexa/commit/f08c549ceabba3315c3d06899fc227fb3f4a1138))
* **models:** filter picker results by model identity ([069e6a5](https://github.com/MLGBJDLW/Nexa/commit/069e6a5efa36991646b2d5a8ba85bf141a5a60dc))
* **preview:** align agent access and restore trusted manual saves ([7fe42b3](https://github.com/MLGBJDLW/Nexa/commit/7fe42b3f20cc534a122ea680230dc92e1780dd44))
* **preview:** open and edit local files outside indexed sources ([ab2c19e](https://github.com/MLGBJDLW/Nexa/commit/ab2c19e18073892547cb7003d654b942c2fd3e9e))
* **streaming:** consume late recovery results after watchdog backoff ([c94edc0](https://github.com/MLGBJDLW/Nexa/commit/c94edc04be8b5d06d8dcfe998a143ce9102fd771))
* **streaming:** reconcile progressing runs and flush occluded frames ([f7ec4b5](https://github.com/MLGBJDLW/Nexa/commit/f7ec4b5c2f80f756f8422032424d685e937e1999))
* **tools:** preserve canonical names across tool presentations ([3c5a3a4](https://github.com/MLGBJDLW/Nexa/commit/3c5a3a4f52c5f65b6a38130bb35c68f03e0d9fb4))

## [0.13.11](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.10...nexa-monorepo-v0.13.11) (2026-09-07)


### Features

* **models:** add current frontier models and retire unavailable catalog entries ([fc36ba5](https://github.com/MLGBJDLW/Nexa/commit/fc36ba5e270c35d352f8bebb0b91f7b55927b091))


### Bug Fixes

* **agent:** preserve explicit budgets across quality profiles and desktop routing ([95be42b](https://github.com/MLGBJDLW/Nexa/commit/95be42bb43f47e5d6b0da5e13a429540e5951564))
* **agent:** remove implicit delegation limits and preserve model output headroom ([a969ede](https://github.com/MLGBJDLW/Nexa/commit/a969ede0d60a9ad629e1fdebc2057a6d63890536))
* **agent:** retire inherited output caps and use model capacity ([8a69610](https://github.com/MLGBJDLW/Nexa/commit/8a696102f45ade8e215f93a4b862079608b63f05))
* **chat:** retain enrollment errors and simplify model loading feedback ([11dbb64](https://github.com/MLGBJDLW/Nexa/commit/11dbb64fb26f93fa056c7b86331dab96397d4c4a))
* **chat:** share subscription catalogs and expose loading and retry states ([ae1f95a](https://github.com/MLGBJDLW/Nexa/commit/ae1f95a54def132c60f7ae18b2b0fd9801785044))
* **llm:** preserve native continuation state and current reasoning contracts ([3d9ecc0](https://github.com/MLGBJDLW/Nexa/commit/3d9ecc08827c6534db337fbf0b14675360e529b0))
* **llm:** remove fixed output caps from auxiliary requests ([508997b](https://github.com/MLGBJDLW/Nexa/commit/508997b0331b7727d7fbcdf67ad016b72ddc351a))
* **llm:** validate explicit Anthropic thinking and output budgets ([196488f](https://github.com/MLGBJDLW/Nexa/commit/196488f14e84b4e25406702f9e7589580de6e4c6))
* model catalogs, output budgets, continuation and speech streaming ([dffbf8e](https://github.com/MLGBJDLW/Nexa/commit/dffbf8e1b6355db2dbd9eba79daa6819b4465e6e))
* **voice:** reconcile live drafts and recover interrupted audio replay ([542d0c9](https://github.com/MLGBJDLW/Nexa/commit/542d0c921d19d9e85a98f8cfd1ed4a8d7f9b49b4))

## [0.13.10](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.9...nexa-monorepo-v0.13.10) (2026-09-06)


### Features

* **agents:** upgrade delegated model routing and chat controls ([98ea72d](https://github.com/MLGBJDLW/Nexa/commit/98ea72da8160b9f7ae097f32c399eaa469bc4dd9))
* **subagents:** select configured worker routes and honor execution budgets ([b0f411e](https://github.com/MLGBJDLW/Nexa/commit/b0f411e6b99e70f0ffc839c5b7fd45943dd7a17e))


### Bug Fixes

* **agent:** advance from tool discovery and preserve recovery guidance ([31cecb2](https://github.com/MLGBJDLW/Nexa/commit/31cecb2a53c703fdbdf4645b794f38b445d89a45))
* **chat:** animate dictation and keep draft controls usable while streaming ([a3a2f80](https://github.com/MLGBJDLW/Nexa/commit/a3a2f8034eb09467479d261394f06ed8ed712f2c))
* **providers:** unify subscription model selection in chat ([dbe4ac6](https://github.com/MLGBJDLW/Nexa/commit/dbe4ac6bfd49780a778d0046dc330932bd81d1d4))
* **settings:** preserve account edits when subscription models retire ([98302ec](https://github.com/MLGBJDLW/Nexa/commit/98302ec4c5d41699bc1e11919d051455c7a238d0))
* **subagents:** scope model capabilities to configured endpoints ([50c6eb1](https://github.com/MLGBJDLW/Nexa/commit/50c6eb1082bbf72a0e76d6d1012c0e514c4ce799))

## [0.13.9](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.8...nexa-monorepo-v0.13.9) (2026-09-05)


### Features

* **providers:** run Copilot and Codex subscriptions through Nexa tools ([269e253](https://github.com/MLGBJDLW/Nexa/commit/269e2535a3928660c11a5369bc03f04d4a471bc0))


### Bug Fixes

* **activity:** isolate corrupt journals while preserving durable execution ([55c7428](https://github.com/MLGBJDLW/Nexa/commit/55c74280e624f605c4a24437754af5f2c02893cf))
* **agent:** recognize changing browser observations as loop progress ([0d0c662](https://github.com/MLGBJDLW/Nexa/commit/0d0c6628e5e62ef77f02c416ed587e0bfe28aa2f))
* **agent:** share a finite model request budget across recovery paths ([8c93e23](https://github.com/MLGBJDLW/Nexa/commit/8c93e230bd7ba873dc90a3d1f4f5b0660c7a3a5a))
* assemble complete Copilot response chunks before finalization ([8feb399](https://github.com/MLGBJDLW/Nexa/commit/8feb399458ab8b94820989456fee31241b7b6728))
* atomically close native turns with their final answer identity ([06f6585](https://github.com/MLGBJDLW/Nexa/commit/06f6585ecb4d9a89e6a45e8509df7d68bcd22347))
* **browser:** avoid cross-thread getter waits under runtime locks ([2fbedc4](https://github.com/MLGBJDLW/Nexa/commit/2fbedc4be051ef5bc2c3c6189692a1418c06fb3e))
* **browser:** keep expanded controls inside the app workspace ([b63d458](https://github.com/MLGBJDLW/Nexa/commit/b63d458e48df705ca83ab052b7b405e5f620ab4f))
* **chat:** avoid repeated recovery notices while preserving silent turns ([3aee933](https://github.com/MLGBJDLW/Nexa/commit/3aee93382b83262e25c11a2e9375af72fc64814c))
* **chat:** block unsupported subscription context compaction ([01ee9f6](https://github.com/MLGBJDLW/Nexa/commit/01ee9f60d24bfdf9a4ab12eede99fb6173b5b32d))
* **chat:** cancel in-flight restoration at user lifecycle boundaries ([72db092](https://github.com/MLGBJDLW/Nexa/commit/72db09260368f3a63d115be73af1992e674e866a))
* **chat:** preserve newer run facts and pending tools during hydration ([e68ca8b](https://github.com/MLGBJDLW/Nexa/commit/e68ca8b3f938f27d2c8a0ace7ea67ecca71c91d2))
* **chat:** reconcile missed run events without heartbeat starvation ([5e05bba](https://github.com/MLGBJDLW/Nexa/commit/5e05bbae08c205d72289470741efd08bd0e35488))
* **chat:** retain native answer deltas when a subscription run fails ([2dfe485](https://github.com/MLGBJDLW/Nexa/commit/2dfe485c1ba4c01e9c89f94660b4d37a3b3c919f))
* discard abandoned Copilot retry drafts across live and durable state ([cd384d9](https://github.com/MLGBJDLW/Nexa/commit/cd384d951c1630458f42cf54d13ffba47b5690e5))
* keep both Qwen transcription transports selectable ([e5a64fe](https://github.com/MLGBJDLW/Nexa/commit/e5a64fedbf083b3c5c937ddffbbe5a2b6185be8c))
* keep route loading failures recoverable ([3cf51cb](https://github.com/MLGBJDLW/Nexa/commit/3cf51cbe8d06a3773506e3d6f6febbac95d12137))
* migrate Qwen dictation defaults only once ([c046b7b](https://github.com/MLGBJDLW/Nexa/commit/c046b7b0bd563ee05c139cffad748caf401e06e6))
* **providers:** align subscription execution with official account authentication ([1e83a02](https://github.com/MLGBJDLW/Nexa/commit/1e83a02016d8c8d5824268a26603e7087b21ca1e))
* **providers:** persist completed replies before queued steering ([686883e](https://github.com/MLGBJDLW/Nexa/commit/686883e811ba134a9e6c760b2ac598edeb66101a))
* **providers:** persist steering without blocking native protocol readers ([6a1130e](https://github.com/MLGBJDLW/Nexa/commit/6a1130e1f87a402b6391d89248a290c8765170aa))
* **providers:** preserve input privacy and package tool ownership ([178ae6c](https://github.com/MLGBJDLW/Nexa/commit/178ae6ca69f55ce5a8b102e4c196a72f4f1380b0))
* refresh Windows proxy clients and preserve provider failure causes ([9f3e1d8](https://github.com/MLGBJDLW/Nexa/commit/9f3e1d82168282d9c9d2f1b93867d9d66fdd6805))
* reject Copilot messages missing required text content ([ae09107](https://github.com/MLGBJDLW/Nexa/commit/ae0910738f9e05ef83b887088b8411654fd07d86))
* remove routine agent lifecycle notices from chat ([606a5ca](https://github.com/MLGBJDLW/Nexa/commit/606a5ca54845b8c262e9a5995624534b69265d55))
* **streaming:** flush output bursts before the provider queue can starve delivery ([b9ede99](https://github.com/MLGBJDLW/Nexa/commit/b9ede99aa6668200e4c47d099eee5040da5ee56a))
* **streaming:** reconcile authoritative output block snapshots ([31abbbf](https://github.com/MLGBJDLW/Nexa/commit/31abbbf3ac4925ed7970f8dcd510e687a5db96c7))
* **tools:** provide actionable errors without unsafe retry advice ([cee16a9](https://github.com/MLGBJDLW/Nexa/commit/cee16a9e68f4a526320a74bab89c8e55f2743732))
* **voice:** retain custom routes and check inherited microphone readiness ([ac08745](https://github.com/MLGBJDLW/Nexa/commit/ac08745d4d68a0a8df6de94d3f3c489809ca7854))
* **voice:** use Qwen live dictation with ordered utterance finalization ([110bb8a](https://github.com/MLGBJDLW/Nexa/commit/110bb8a546ca8725a48af992a207fd314d2457a0))


### Performance Improvements

* bound live code rendering and preserve stable chat history ([1a7ed34](https://github.com/MLGBJDLW/Nexa/commit/1a7ed3475b948e36adf913a4ee7da5c833ff2d6b))
* **browser:** coalesce workspace refreshes and project only the active session ([8939ce8](https://github.com/MLGBJDLW/Nexa/commit/8939ce8fc324a946f1e72058f0fd4d627f0c3ab2))
* **chat:** load history through database readers without reparsing traces ([068ca9d](https://github.com/MLGBJDLW/Nexa/commit/068ca9d486c65e2ca505bc3cb75943a97d767bbd))
* **chat:** paginate and cooperatively rebuild bounded conversation previews ([700a00e](https://github.com/MLGBJDLW/Nexa/commit/700a00ea9c5c532c57bad8c9845db4b9973303a5))
* publish first response blocks without batching delay ([1f4999e](https://github.com/MLGBJDLW/Nexa/commit/1f4999e2f07ca88f0cf4fdab9f46a2a2d61e5bdc))
* reuse tool scheduling preparation and defer error schemas ([e14e978](https://github.com/MLGBJDLW/Nexa/commit/e14e97826f8129ceb7e720c35017533bd3cdac44))
* scope shell change tracking and wake on process exit ([5fae628](https://github.com/MLGBJDLW/Nexa/commit/5fae62805edf301abbbea79c359ce7387413d8a8))
* skip embedding work when learned memory is empty ([54279af](https://github.com/MLGBJDLW/Nexa/commit/54279af7c56ab3ab5c4daf196b8b57dab48cc08c))
* streamline route startup and reveal the window before React loads ([4d20e56](https://github.com/MLGBJDLW/Nexa/commit/4d20e565a9be30c2eb21fb3039de971f1a4d6482))

## [0.13.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.7...nexa-monorepo-v0.13.8) (2026-09-03)


### Features

* **stt:** add typed live capabilities and Qwen realtime ([6cc25bd](https://github.com/MLGBJDLW/Nexa/commit/6cc25bd6feb1c55c8ee5e7abb8fa2b8f286f16f1))
* **voice:** project live dictation into the composer ([441025f](https://github.com/MLGBJDLW/Nexa/commit/441025feb179058b5a9c40589c39440ca97db7e9))


### Bug Fixes

* **agent:** account the projected final request once ([9a80024](https://github.com/MLGBJDLW/Nexa/commit/9a80024a6656618b9292ba0e766de31e7b9ef1e4))
* **agent:** extend conclusion hygiene across steering ([76592c2](https://github.com/MLGBJDLW/Nexa/commit/76592c2ce101b1995011286ad7971e08920d71e2))
* **agent:** gate assembled recovery answers ([4c25b7d](https://github.com/MLGBJDLW/Nexa/commit/4c25b7d50e7a7aa711873d41f33c5e6d0363ba6e))
* **agent:** match internal headings case-insensitively ([bd812f6](https://github.com/MLGBJDLW/Nexa/commit/bd812f6d7ed8cbb0b16f927e495d157e976b183e))
* **agent:** match legacy compaction artifacts by shape ([9cf6429](https://github.com/MLGBJDLW/Nexa/commit/9cf6429d33a5784b039a8e658c4f8f410106bceb))
* **agent:** normalize visible marker wrappers ([0e18198](https://github.com/MLGBJDLW/Nexa/commit/0e1819872855a796cdad43fc624b3e17caaf8d0b))
* **agent:** preserve explicitly requested internal headings ([f85bb93](https://github.com/MLGBJDLW/Nexa/commit/f85bb93fa891c13a7a1772dd82d259e26e30a861))
* **agent:** preserve output hygiene across recovery paths ([9e3351a](https://github.com/MLGBJDLW/Nexa/commit/9e3351a89ab1a8935b9f5a3afda6d18b929a3169))
* **agent:** preserve scoped control and compaction history ([873d4e2](https://github.com/MLGBJDLW/Nexa/commit/873d4e2a914cefcac27e8b059ac35cfcc29ff460))
* **agent:** quarantine polluted tool samples before dispatch ([d04120a](https://github.com/MLGBJDLW/Nexa/commit/d04120aad932299ed67aab5c41984f07d03da52c))
* **agent:** quarantine runtime metadata from conclusions ([629b305](https://github.com/MLGBJDLW/Nexa/commit/629b305bfe41dc12f828922d483611e3da89f266))
* **agent:** recognize linked reserved headings ([ed88ce2](https://github.com/MLGBJDLW/Nexa/commit/ed88ce2431e7dc853fb77c40de7c264524e36df1))
* **agent:** recognize punctuated reserved headings ([0de2730](https://github.com/MLGBJDLW/Nexa/commit/0de2730ee8abbdf27e841eeada10fad7cc16a1f5))
* **agent:** require reserved heading boundaries ([6cab7dc](https://github.com/MLGBJDLW/Nexa/commit/6cab7dca71b119d4355fdcc2acbf8ed487a932d1))
* keep conclusions clean and stream verified STT partials ([1b97890](https://github.com/MLGBJDLW/Nexa/commit/1b9789094518486b1dad336bddbbab4dbfc316d2))
* **voice:** cancel stale startup generations ([c3ff88f](https://github.com/MLGBJDLW/Nexa/commit/c3ff88f321a17eb8c4947bb708168a1673a7e4cc))
* **voice:** clear stale interim before batch fallback ([856de60](https://github.com/MLGBJDLW/Nexa/commit/856de60c9541fa8271a2bbd17f84b036eefc2e3c))
* **voice:** close sent dictation without duplicate tails ([7490f8a](https://github.com/MLGBJDLW/Nexa/commit/7490f8acb191b485e808f577721192743dc889f1))
* **voice:** detach realtime session before batch fallback ([cbbe1f0](https://github.com/MLGBJDLW/Nexa/commit/cbbe1f05417939a4f801e07ab6fd4d946e31e499))
* **voice:** pin dictation to its originating draft ([28e7ba5](https://github.com/MLGBJDLW/Nexa/commit/28e7ba5e4f2f37aa2541637447aac28ca6cb2eb9))
* **voice:** preserve snapshot suffix separators ([e108061](https://github.com/MLGBJDLW/Nexa/commit/e108061b054fb5e41d9dacb9dc32fa1e9cec95dd))
* **voice:** preserve unspaced transcript extensions ([e55aa59](https://github.com/MLGBJDLW/Nexa/commit/e55aa59ad3b10856002074fba5dd22ed87120497))
* **voice:** retire terminal realtime hypotheses ([9913155](https://github.com/MLGBJDLW/Nexa/commit/99131554af99602cb2f7a3bfec48b1b0198a1a18))

## [0.13.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.6...nexa-monorepo-v0.13.7) (2026-09-03)


### Features

* **models:** support Gemini 3.8 and Muse Spark 1.3 ([f4d3314](https://github.com/MLGBJDLW/Nexa/commit/f4d33148d19683f111781012d769086de4a3be0a))
* **settings:** connect subscription account runtimes ([130faf4](https://github.com/MLGBJDLW/Nexa/commit/130faf4062a41d37e8c8090cd8cfc76da7cf36a7))


### Bug Fixes

* **agent:** keep recovery narration in thinking ([6843579](https://github.com/MLGBJDLW/Nexa/commit/6843579017ba9c84fa5ed3d885aa9f762888a1cb))
* **agent:** preserve parallel tool result adjacency ([65c67f9](https://github.com/MLGBJDLW/Nexa/commit/65c67f98a462e32cb82f3c4527c9929d74c7f89b))
* **browser:** publish only verified inferred endpoints ([22167b1](https://github.com/MLGBJDLW/Nexa/commit/22167b17a300f7bc7b4467182351d9e6489ca67c))
* **browser:** recognize managed services structurally ([b6a3b88](https://github.com/MLGBJDLW/Nexa/commit/b6a3b882733c43b33e3114f3430696cf833040bf))
* **browser:** single-flight synthetic DNS probes ([3643623](https://github.com/MLGBJDLW/Nexa/commit/36436236c611466334116bee1c3509da9d26ea1e))
* **browser:** tolerate synthetic DNS safely ([925aa07](https://github.com/MLGBJDLW/Nexa/commit/925aa077c2caaa56cba6f908b2b2bc10e8f61505))
* **chat:** constrain live thinking layout ([6f560a8](https://github.com/MLGBJDLW/Nexa/commit/6f560a8b1fc521aebeec7181f0a2530e1f24fef2))
* **chat:** harden Mermaid SVG presentation ([84fb642](https://github.com/MLGBJDLW/Nexa/commit/84fb642a17a8bb2d6b40cfd98579b545bf2e0054))
* **chat:** preserve Mermaid theme connector metrics ([35cbbd2](https://github.com/MLGBJDLW/Nexa/commit/35cbbd296777ebc3a347683514834cd4d0316409))
* **chat:** preserve opaque Mermaid theme edges ([4100791](https://github.com/MLGBJDLW/Nexa/commit/41007917f1f1dd9532b9658bd567ec9c36574feb))
* **chat:** restore sidebar quick actions ([ee9583b](https://github.com/MLGBJDLW/Nexa/commit/ee9583b599ee5c046d59e1de48e5bb86c5f0c320))
* **chat:** retain terminal stream speech candidate ([4da9fd2](https://github.com/MLGBJDLW/Nexa/commit/4da9fd23b24a46320da13ed521516aff60a5a15c))
* **chat:** scope cache hit rate to conversation ([3c84952](https://github.com/MLGBJDLW/Nexa/commit/3c84952623d4bb822f1e89b25e942281801e1502))
* harden agent browser and long-chat runtime ([09026fb](https://github.com/MLGBJDLW/Nexa/commit/09026fbaa8801237e5c89a8754dd55a5e0f1d3a5))
* **settings:** discard stale account refreshes ([3da4a31](https://github.com/MLGBJDLW/Nexa/commit/3da4a311f22461691a5f9c799f715d5eb0c8bfb1))
* **skills:** bound portable path canonicalization ([c7a8110](https://github.com/MLGBJDLW/Nexa/commit/c7a8110c888ed803580900afbef58b1943a7e4c8))
* **skills:** canonicalize portable skill storage ([d51e17c](https://github.com/MLGBJDLW/Nexa/commit/d51e17c13f03b9a1eab0fe777c92d0facd25dc33))
* **skills:** enforce portable path identities ([6181545](https://github.com/MLGBJDLW/Nexa/commit/618154576d2f66c8941cb9aafdb15c0a9a2caf22))
* **skills:** make legacy name checks explicit ([b62e292](https://github.com/MLGBJDLW/Nexa/commit/b62e292ceabb1fcb6ba3fbbc41a8443a718edc24))
* **skills:** preflight package identity conflicts ([cfeafe7](https://github.com/MLGBJDLW/Nexa/commit/cfeafe755d8e7708939959754b1773cb5be7fb8e))
* **skills:** preserve extended legacy frontmatter ([f8e10dd](https://github.com/MLGBJDLW/Nexa/commit/f8e10dd912adda53adb4a43baae598fe939cd90b))
* **skills:** preserve portable identities during migration ([b95c7b6](https://github.com/MLGBJDLW/Nexa/commit/b95c7b659220b7c6e7a65f778488909b66cd066b))
* **skills:** reserve database identities from slugs ([7850f2e](https://github.com/MLGBJDLW/Nexa/commit/7850f2eb9032ee845e29eeb0df671aecf09d34d2))
* **tools:** infer managed loopback readiness ([4e335bc](https://github.com/MLGBJDLW/Nexa/commit/4e335bc751b4dfd85e031953952288b7b53d8d2e))


### Performance Improvements

* **chat:** bound long transcript presentation ([f8654a2](https://github.com/MLGBJDLW/Nexa/commit/f8654a25bef56019a602c54dbe029ea89b42dfa8))
* **chat:** compact durable transcript projections ([5e1c248](https://github.com/MLGBJDLW/Nexa/commit/5e1c248cb5e03e654b766188d4bcc24396a01ca5))

## [0.13.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.5...nexa-monorepo-v0.13.6) (2026-09-02)


### Features

* **extensions:** add user-owned .nexa home ([3d4654c](https://github.com/MLGBJDLW/Nexa/commit/3d4654c8695a062877c34658d369094ccd32c590))
* **preview:** add sandboxed live HTML split view ([1c55abc](https://github.com/MLGBJDLW/Nexa/commit/1c55abc8681366abf53c4e083eb5768da898d604))
* **search:** add xAI and OpenRouter hosted routing ([9d79070](https://github.com/MLGBJDLW/Nexa/commit/9d79070b6e5328022b6528434ec40d6bd3311a53))
* **settings:** expose the .nexa extension home ([b9e9b9c](https://github.com/MLGBJDLW/Nexa/commit/b9e9b9cfad6e4230e1d7191d0cf0dbc036894242))


### Bug Fixes

* **chat:** keep keyboard focus without click halo ([72d4073](https://github.com/MLGBJDLW/Nexa/commit/72d4073b850602cbbed163e59566079b2aad6796))
* **chat:** preserve Mermaid styles under production CSP ([2ebc7e9](https://github.com/MLGBJDLW/Nexa/commit/2ebc7e90f6f2bf1027b6a81609c6ba39a53783d0))
* **chat:** remove composer pointer focus halo ([344f47a](https://github.com/MLGBJDLW/Nexa/commit/344f47a249ab3ec76f67a2198d9f9b3543816b61))
* harden desktop rendering and provider-hosted search ([eac0ab9](https://github.com/MLGBJDLW/Nexa/commit/eac0ab9b3e01a891f0e1717e655e46c9eda02219))
* **preview:** harden HTML sandbox policy injection ([b13d326](https://github.com/MLGBJDLW/Nexa/commit/b13d32679358e99ea5c43f2bb07fc71fe5ba36c6))
* **skills:** preserve rejected .nexa source edits ([1329f2e](https://github.com/MLGBJDLW/Nexa/commit/1329f2e561a9caa9bc180a92e1988278695a5066))
* **skills:** preserve unknown .nexa source files ([1003327](https://github.com/MLGBJDLW/Nexa/commit/100332783192503419a70407f395666f27d124bd))
* **skills:** remove only obsolete modeled resources ([1cfe19c](https://github.com/MLGBJDLW/Nexa/commit/1cfe19cb1695a15156efa8f53fb8a33d093d1b10))
* **theme:** honor deleted .nexa theme files ([b43918e](https://github.com/MLGBJDLW/Nexa/commit/b43918efb2662b02f1dde39d18bde376519cdb67))
* **theme:** preserve .nexa edits during hydration ([cb817bc](https://github.com/MLGBJDLW/Nexa/commit/cb817bc2b9ea27dd17b8b30413db302cfc016c28))
* **theme:** project agent changes into .nexa ([010db55](https://github.com/MLGBJDLW/Nexa/commit/010db55fbdc2bfe50e397e2d7f024b4b9454c4e7))

## [0.13.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.4...nexa-monorepo-v0.13.5) (2026-08-31)


### Bug Fixes

* **chat:** Hide transient model recovery diagnostics ([d428fc9](https://github.com/MLGBJDLW/Nexa/commit/d428fc9f604dba2be8cdf02a07a0e55a3c2fa5a9))
* **chat:** Settle destructive actions exactly once ([18cc6d7](https://github.com/MLGBJDLW/Nexa/commit/18cc6d7cc7f1a3337a851942da59f6175a01485a))
* **core:** Harden DeepSeek streaming and archive deletion ([11b4ebd](https://github.com/MLGBJDLW/Nexa/commit/11b4ebd1bcca00765bddd80c874be453d64d67ab))
* **core:** Harden provider streaming and tool recovery ([96efe11](https://github.com/MLGBJDLW/Nexa/commit/96efe11d499ef598d421d67fd85fbe7a36cbd532))
* **core:** Make conversation deletion non-blocking ([1eb071e](https://github.com/MLGBJDLW/Nexa/commit/1eb071ed234778742b603583972aef948d64593f))

## [0.13.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.3...nexa-monorepo-v0.13.4) (2026-08-30)


### Bug Fixes

* **agent:** close interaction evidence gaps ([a8098c8](https://github.com/MLGBJDLW/Nexa/commit/a8098c8d17cc0a0ceddcd4db2f176300cf7098e4))
* **agent:** enforce observable interaction contracts ([83eb3b5](https://github.com/MLGBJDLW/Nexa/commit/83eb3b52901509b6ed97f5f1d85689de44b6243a))
* **agent:** make browser and computer use observable ([82aefeb](https://github.com/MLGBJDLW/Nexa/commit/82aefebe15747af0dfed6cce6fb5b57108ff1de5))
* **agent:** verify terminal browser closure ([4e074c5](https://github.com/MLGBJDLW/Nexa/commit/4e074c5d6a492494932ed5f16cd9cbb19eb166ea))
* **browser:** make native session evidence reliable ([904e421](https://github.com/MLGBJDLW/Nexa/commit/904e421e11dabe30fe111dbabc894e76aa2c8196))
* **browser:** secure visible browser workspaces ([1afd133](https://github.com/MLGBJDLW/Nexa/commit/1afd1337b4de7f48a0e51fde187c8c253327410a))
* **browser:** verify actions from prepared state ([a206b85](https://github.com/MLGBJDLW/Nexa/commit/a206b858f10279d5d3e55be9f3c95a1707e99775))
* **ci:** satisfy cross-platform core lints ([083abc1](https://github.com/MLGBJDLW/Nexa/commit/083abc18cd3e812e8572c30b9fe735812caaa0dc))
* **computer:** keep screenshot coordinates stable ([567bf02](https://github.com/MLGBJDLW/Nexa/commit/567bf02e5f1827206b18a33254736f49280141a6))

## [0.13.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.2...nexa-monorepo-v0.13.3) (2026-08-29)


### Bug Fixes

* **agent:** align suppressed tool accounting ([61d19a7](https://github.com/MLGBJDLW/Nexa/commit/61d19a71c21dc26169be0a597f87ff6272e8941d))
* **agent:** charge failed direct dispatch rounds ([864fe61](https://github.com/MLGBJDLW/Nexa/commit/864fe613124daafcd94a4f7bfec2849f9cbd890d))
* **agent:** commit only novel recovery progress ([35c5ffc](https://github.com/MLGBJDLW/Nexa/commit/35c5ffcc3f31723ec29a719d73d1a36c4befe366))
* **agent:** commit pending text before tools ([95ea0fc](https://github.com/MLGBJDLW/Nexa/commit/95ea0fcc858ff76fd9df19f3d6fd406e922caa6a))
* **agent:** detect stalled continuation fragments ([2fcacb4](https://github.com/MLGBJDLW/Nexa/commit/2fcacb4b0f1f586239956ce1409d1f25a8723729))
* **agent:** enforce budgets before controller tools ([853f23a](https://github.com/MLGBJDLW/Nexa/commit/853f23a850a5b2163f757ce99c2f31d609fa14fc))
* **agent:** make output recovery progress-aware ([6e739f5](https://github.com/MLGBJDLW/Nexa/commit/6e739f5717724e9f7d184b53f33c461875e61f0b))
* **agent:** preserve answer-only replacement authority ([973dc3f](https://github.com/MLGBJDLW/Nexa/commit/973dc3fc04e2c2b6f64c2b8e3e82d12db02758be))
* **agent:** preserve canonical interrupted recovery drafts ([e35ec5c](https://github.com/MLGBJDLW/Nexa/commit/e35ec5c09b7201b8e005e598bc439b06edd4fafc))
* **agent:** preserve committed recovery state ([bb4c686](https://github.com/MLGBJDLW/Nexa/commit/bb4c6860cbea0152e244d1959d37b3b77fbbb76c))
* **agent:** preserve continuation separators ([4391ec3](https://github.com/MLGBJDLW/Nexa/commit/4391ec349643a87af015f10bcdd03fc06a2b6c82))
* **agent:** preserve endpoint catalog authority ([2aed665](https://github.com/MLGBJDLW/Nexa/commit/2aed6657d6f81f5cbfd982c390f8271f187ce2fe))
* **agent:** preserve intentional repeated continuations ([bdbd5cc](https://github.com/MLGBJDLW/Nexa/commit/bdbd5cc423d6ef3f19f2dfb24a607d7e83ce49e5))
* **agent:** preserve pending continuation order ([20208d9](https://github.com/MLGBJDLW/Nexa/commit/20208d9e5b6bb19b59131d937a3f35a7e3b321d8))
* **agent:** preserve recovery progress across tool branches ([eb95a66](https://github.com/MLGBJDLW/Nexa/commit/eb95a66f86726f56720acc54fd5d361d70c7755e))
* **agent:** preserve recovery state authority ([bfe7be8](https://github.com/MLGBJDLW/Nexa/commit/bfe7be8ca317d247e85cbbde4452fe510c8ddb5a))
* **agent:** retain accepted text on draft rejection ([8128156](https://github.com/MLGBJDLW/Nexa/commit/81281569593f050d9f84cdfebf17a1b50307f9fc))
* **agent:** separate provider recovery from tool rounds ([f9589df](https://github.com/MLGBJDLW/Nexa/commit/f9589dfa0e0fbe53985c3577eab9f54a7c740d8f))
* **agent:** stage recovery text until tool validation ([dc94577](https://github.com/MLGBJDLW/Nexa/commit/dc9457723eeb39494c54ad1107ffbbe0a4d98ff9))
* **anthropic:** preserve non-streaming pause recovery ([753f6b5](https://github.com/MLGBJDLW/Nexa/commit/753f6b53729a8d2d4853be22378e99b47cdf3e6e))
* **anthropic:** preserve pause state across draft rejection ([3cc6dd5](https://github.com/MLGBJDLW/Nexa/commit/3cc6dd578addec9e38bd6791e6585d0939737af6))
* **ci:** validate release metadata diffs ([749f2a8](https://github.com/MLGBJDLW/Nexa/commit/749f2a8ecd89d41bf80b6b82b1536a73ab574103))
* **openai:** classify Responses safety terminals ([2704021](https://github.com/MLGBJDLW/Nexa/commit/27040217db278dda8e2d2747764b7ac817b2f1c3))
* **release:** preserve Cargo lock block separators ([127d5e3](https://github.com/MLGBJDLW/Nexa/commit/127d5e3dd0d219e5fa8b54f41e5e46f95a2698f5))
* **settings:** preserve explicit agent budget authority ([7c656ea](https://github.com/MLGBJDLW/Nexa/commit/7c656eaead36e0db64e3a17102877e50874b8b8d))

## [0.13.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.1...nexa-monorepo-v0.13.2) (2026-08-28)


### Bug Fixes

* **agent:** harden coding and streaming reliability ([011d812](https://github.com/MLGBJDLW/Nexa/commit/011d8123efa9dbee26204890831ff34937d20034))
* **agent:** honor routed output reserves ([f3a1fbb](https://github.com/MLGBJDLW/Nexa/commit/f3a1fbb473c54ba1e56704d89afc147201e2c5d8))
* **agent:** preserve object argument snapshots ([6af6566](https://github.com/MLGBJDLW/Nexa/commit/6af65663f63a8f075fe40620fb80a100429cdc86))
* **agent:** restore coding harness capacity ([b670e0b](https://github.com/MLGBJDLW/Nexa/commit/b670e0b3d8052f86a25591ec7ebfae16fd3980fa))
* **chat:** keep streaming surfaces interactive ([8b42c8c](https://github.com/MLGBJDLW/Nexa/commit/8b42c8ceca2de4eff95445930e7226d3a783b0aa))
* **runtime:** bound streamed tool preview recovery ([4bf1d82](https://github.com/MLGBJDLW/Nexa/commit/4bf1d826f236d923e6ee4e8394ed282ecafd4935))
* **runtime:** harden preview recovery boundaries ([270f045](https://github.com/MLGBJDLW/Nexa/commit/270f045406611312c738db967b89ba0bd77bbdba))
* **runtime:** keep tool lifecycle updates durable ([c7c16f3](https://github.com/MLGBJDLW/Nexa/commit/c7c16f3deffaa98a07544c7d18068d18430d0114))
* **runtime:** preserve ephemeral preview recovery ([bedcefe](https://github.com/MLGBJDLW/Nexa/commit/bedcefedc8b5911911f950ba10b975866019b2b6))

## [0.13.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.13.0...nexa-monorepo-v0.13.1) (2026-08-28)


### Features

* **chat:** add slow-model recovery actions ([3653e51](https://github.com/MLGBJDLW/Nexa/commit/3653e51642bcd4d5a19b8df12507f732f6befb88))
* **providers:** configure streaming resilience ([9ef988b](https://github.com/MLGBJDLW/Nexa/commit/9ef988b41e25d791abc57faa8ba6aa414a825f5b))


### Bug Fixes

* **registry:** preserve streaming policy ([dc7b65a](https://github.com/MLGBJDLW/Nexa/commit/dc7b65a72fe458957c06bc9c1bad74e64a2f7a23))
* **streaming:** account for controlled retries ([f882dbd](https://github.com/MLGBJDLW/Nexa/commit/f882dbd011257a480dad54bf751c194836b3c18f))
* **streaming:** make provider recovery fail safe ([e6ed805](https://github.com/MLGBJDLW/Nexa/commit/e6ed80530bdd12f49cff79306339c0b1c45cd5ac))
* **streaming:** preserve active model streams ([00f9bab](https://github.com/MLGBJDLW/Nexa/commit/00f9bab9f7ddaadcc1e7df604aa708ccc19487e6))
* **streaming:** project responses tool previews ([84b6416](https://github.com/MLGBJDLW/Nexa/commit/84b6416de0a29b4425c1911b4165aa74d14c51f5))

## [0.13.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.27...nexa-monorepo-v0.13.0) (2026-08-28)


### Features

* add scheduled agents and current provider routes ([7c30c13](https://github.com/MLGBJDLW/Nexa/commit/7c30c1333d8a5a2c494d3302b345e4a101a0785d))
* **agent:** expose subagent runtime authority ([7404aa4](https://github.com/MLGBJDLW/Nexa/commit/7404aa4db45f78d8c62b4fc4395a8c0e7fc87f40))
* **automation:** add durable timezone-aware scheduled agents ([d6ae644](https://github.com/MLGBJDLW/Nexa/commit/d6ae644a3fda0cbdf89b6fad222c1925987588d5))
* **models:** add current Qwen 3.8 and Gemini routes ([587524f](https://github.com/MLGBJDLW/Nexa/commit/587524f34d5979db1a8c5b775f8d127e92e0f78c))
* **models:** add verified GLM 5.3 provider routes ([9ee9db5](https://github.com/MLGBJDLW/Nexa/commit/9ee9db527690c1ce964b84d2f9b838d3205283e7))


### Bug Fixes

* **agent:** bound loops and replay resettable drafts ([e6057a1](https://github.com/MLGBJDLW/Nexa/commit/e6057a1a2dca5843470b3d3e756b7d770825bcdb))
* **agent:** preserve provider-owned context authority ([a8b4df0](https://github.com/MLGBJDLW/Nexa/commit/a8b4df017875126bc820176d0d0b9c16b8d2a69c))
* **automation:** preserve folder trigger launches ([2937135](https://github.com/MLGBJDLW/Nexa/commit/29371356ab3410b35fe2b1c5d860336c507bcb9c))
* **automation:** preserve scheduled occurrence authority ([887efc0](https://github.com/MLGBJDLW/Nexa/commit/887efc0275bd78796e6c0f2c0c95cecaafb7341d))
* **gemini:** secure direct auth and diagnostics ([0de2a06](https://github.com/MLGBJDLW/Nexa/commit/0de2a06f76b64c50c8ffd94760dffef42cdde685))

## [0.12.27](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.26...nexa-monorepo-v0.12.27) (2026-08-23)


### Features

* **core:** Harden agent liveness and computer use ([69d5d38](https://github.com/MLGBJDLW/Nexa/commit/69d5d38280e2df6445c588bc1f603171e2c79d22))
* **core:** Harden agent liveness and computer use ([36fcb0f](https://github.com/MLGBJDLW/Nexa/commit/36fcb0f73526043e7880253347f0ec1d9e360bdf))


### Bug Fixes

* **core:** Gate Windows computer use helpers ([f471f84](https://github.com/MLGBJDLW/Nexa/commit/f471f848467cf37c67b38e65d07eff4813aa3f76))
* **core:** Resolve strict Clippy regressions ([6089430](https://github.com/MLGBJDLW/Nexa/commit/6089430a52d788f83dcfc7e79ab4fb8c9eca6aef))

## [0.12.26](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.25...nexa-monorepo-v0.12.26) (2026-08-22)


### Bug Fixes

* **ci:** bind release checks to repository context ([cce394f](https://github.com/MLGBJDLW/Nexa/commit/cce394fd10db2f566d5a7edc5c61a30690a2e5c2))
* **ci:** Bind release checks to repository context ([1025b60](https://github.com/MLGBJDLW/Nexa/commit/1025b608aeb83527566c2232012616f4d65b61a6))
* **ci:** dispatch release PR checks without checkout ([e65f324](https://github.com/MLGBJDLW/Nexa/commit/e65f32420df83d920113cec7b79543d5d5d03bdd))
* **ci:** Dispatch release PR checks without checkout ([edc519e](https://github.com/MLGBJDLW/Nexa/commit/edc519ef0fe8ed3c66a902c22fffbf9b5f7688aa))
* **ci:** make release acceptance recoverable ([ab0afd6](https://github.com/MLGBJDLW/Nexa/commit/ab0afd6ab91fb515302a6976ada370c9052cd2f1))
* **ci:** match release pull request branch ([1ec84c0](https://github.com/MLGBJDLW/Nexa/commit/1ec84c08927f89c2125482fe35e12714b96e3dc2))
* **ci:** Match release pull request branch ([0255f7a](https://github.com/MLGBJDLW/Nexa/commit/0255f7ae4233e51eb9a4478cdc0c51aac45a45d9))
* **ci:** Unblock release artifact publishing ([f694a67](https://github.com/MLGBJDLW/Nexa/commit/f694a67d1bea5740f8e9511dcc360b159eb39ba3))

## [0.12.25](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.24...nexa-monorepo-v0.12.25) (2026-08-22)


### Features

* **models:** add glm 5.3 and deepseek v4 ([10cb236](https://github.com/MLGBJDLW/Nexa/commit/10cb236acf6701422d16ef4df783ea4e8fc7e051))


### Bug Fixes

* **agent:** harden runtime and provider compatibility ([fa27714](https://github.com/MLGBJDLW/Nexa/commit/fa27714ecd444583c0b64ac68fb2ca694392a831))
* **agent:** recover incomplete streamed tool calls ([3c4e61a](https://github.com/MLGBJDLW/Nexa/commit/3c4e61a33835e423e817d5c331f9c91967e5ac45))
* **browser:** use the native browser workspace ([263a265](https://github.com/MLGBJDLW/Nexa/commit/263a265553f1661ea98f34f3da57fad73b64e659))
* **chat:** reconcile durable runs in the client ([d888821](https://github.com/MLGBJDLW/Nexa/commit/d8888212df2e2ac4670a6559eeaf5f0ee5513149))
* **runtime:** checkpoint stopped executions safely ([f4a8f9c](https://github.com/MLGBJDLW/Nexa/commit/f4a8f9cbd15986e6af267b1a3f33b65194ba9a29))
* **runtime:** persist retry and task boundaries ([3a97b62](https://github.com/MLGBJDLW/Nexa/commit/3a97b62331c14a02c33f37b6722369a7bd633a0a))
* **tools:** normalize schemas before approval and execution ([4b92408](https://github.com/MLGBJDLW/Nexa/commit/4b924087f0f46b29fd30cbcef94af2c4b73be1fb))
* **ui:** stabilize timers mermaid and pause controls ([efe8e01](https://github.com/MLGBJDLW/Nexa/commit/efe8e0196c38368571bb98bac618574053afd011))

## [0.12.24](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.23...nexa-monorepo-v0.12.24) (2026-08-21)


### Features

* **docx:** add native comment thread lifecycle ([0c2c0ef](https://github.com/MLGBJDLW/Nexa/commit/0c2c0ef25d348364d295dcf1f4148f245edaff14))
* **office:** add authenticated live host editing ([b84902b](https://github.com/MLGBJDLW/Nexa/commit/b84902b45dbc03921d5a6bcf32c1c76231bdd699))
* **office:** add transactional artifact engine ([07e2e03](https://github.com/MLGBJDLW/Nexa/commit/07e2e03c87cebbe77ddd28428c23542f3739716c))
* **office:** add trusted add-in deployment kit ([371ce98](https://github.com/MLGBJDLW/Nexa/commit/371ce9835e93e30aac38338739f0086a346b47d3))
* **office:** bundle validated author runtimes ([58a68c6](https://github.com/MLGBJDLW/Nexa/commit/58a68c69adab20701c8eb354c4bdeb28dc6c96d5))
* **office:** complete transactional artifact contracts ([4594bb0](https://github.com/MLGBJDLW/Nexa/commit/4594bb0aca0fe8856f1ab77cffa061d2b12bc3da))
* **office:** deepen artifact engine and live adapters ([6778530](https://github.com/MLGBJDLW/Nexa/commit/6778530f723c988db22d68f01f50c322885768bc))
* **office:** deepen format-specific artifact adapters ([4fa7278](https://github.com/MLGBJDLW/Nexa/commit/4fa7278f4b3e0730c224dc9407221aa230334534))
* **office:** deepen native object editors ([4e25fa2](https://github.com/MLGBJDLW/Nexa/commit/4e25fa24e762cc67c061d5e3ce81edc3183f94b3))
* **office:** enforce evidence contracts and native boundaries ([d6ec6a4](https://github.com/MLGBJDLW/Nexa/commit/d6ec6a4197bf59d15104f1761d4e199aba426395))
* **office:** expand authenticated live editing ([7655f76](https://github.com/MLGBJDLW/Nexa/commit/7655f766d6ddd9cef3d030b56191e8c4ba2195af))
* **pptx:** make embedded chart edits atomic ([32ef52e](https://github.com/MLGBJDLW/Nexa/commit/32ef52ea18b5ef00dc4bf222cc89dd09e9b1ddba))
* **ui:** expose Office proof evidence ([36a7638](https://github.com/MLGBJDLW/Nexa/commit/36a7638bbf69b5d82fda411d96928cf2082dc1a2))
* **xlsx:** make chart data edits atomic ([ddc21de](https://github.com/MLGBJDLW/Nexa/commit/ddc21dea72142d7fe51ce69e1002a4da08125cf0))


### Bug Fixes

* **ci:** scope native acceptance runner paths ([c005e92](https://github.com/MLGBJDLW/Nexa/commit/c005e928c0081aca08505ea48e7c959a8eef926e))
* **office:** close advanced object lifecycle gaps ([3131b27](https://github.com/MLGBJDLW/Nexa/commit/3131b27d7a04d1ddf466dadb572900bbfad4951a))
* **office:** close artifact verification gaps ([a6fab83](https://github.com/MLGBJDLW/Nexa/commit/a6fab8354eb0d0c597ebde6443120cc98bcd80d8))
* **office:** close final review gaps ([d4d9555](https://github.com/MLGBJDLW/Nexa/commit/d4d9555c0ea1ba34598b665925eaa154cecc575f))
* **office:** enforce safe transactional artifact edits ([a9a7ccc](https://github.com/MLGBJDLW/Nexa/commit/a9a7ccc18bad3f44b2f26a62d72ed31b26224f45))
* **office:** harden artifact integrity and native isolation ([b22d46f](https://github.com/MLGBJDLW/Nexa/commit/b22d46f0279ae8bad4611a72869a998b6c12d3d8))
* **office:** harden native acceptance evidence ([f7cc528](https://github.com/MLGBJDLW/Nexa/commit/f7cc528dadc395afea6af890e234cc91af012f30))
* **office:** preserve pptx helper call contracts ([7bf2b35](https://github.com/MLGBJDLW/Nexa/commit/7bf2b353118c6bf3e9ce6f8ff2a34a4de1bc70d1))
* **office:** secure bundled and live runtimes ([d043245](https://github.com/MLGBJDLW/Nexa/commit/d04324583939337384cadc70e238b2aefcc9e238))
* **pptx:** validate macro templates without python-pptx ([aa0ab9b](https://github.com/MLGBJDLW/Nexa/commit/aa0ab9bd8bfeffef0e9b0607b234683bb622e6ee))
* **skills:** route mixed Office attachments ([b2557aa](https://github.com/MLGBJDLW/Nexa/commit/b2557aa58583b4c509225514ef13aa15bf87fcbf))

## [0.12.23](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.22...nexa-monorepo-v0.12.23) (2026-08-21)


### Features

* **mcp:** add user-owned connector configuration ([5e8011c](https://github.com/MLGBJDLW/Nexa/commit/5e8011c28710a8c133b979792977ed1ad28a5fa9))


### Bug Fixes

* **agent:** accept completed stop tool rounds ([9fa1627](https://github.com/MLGBJDLW/Nexa/commit/9fa162764d933f8306fe208c5d3cd6e295d3359b))
* **agent:** import tool terminal reason ([0962bdb](https://github.com/MLGBJDLW/Nexa/commit/0962bdb8403f11721d554ee9cee9130a42a417cb))
* **agent:** preserve sparse tool call identity ([d91101f](https://github.com/MLGBJDLW/Nexa/commit/d91101f04176f2fa08c1cc87ea872ea727f3d4fc))
* **agent:** quarantine incomplete tool calls ([c9bf10f](https://github.com/MLGBJDLW/Nexa/commit/c9bf10f6dae7e27bf4178b9cf08a068035708e7e))
* **agent:** scope tool call ids to replay rounds ([91f7bc4](https://github.com/MLGBJDLW/Nexa/commit/91f7bc4759ccbfe06d15e520bcd7d26b0f85fe21))
* **chat:** keep feedback and drafts out of layout ([ecb70e4](https://github.com/MLGBJDLW/Nexa/commit/ecb70e45a62e26ffb8a068c971f290f092d748ab))
* **chat:** preserve deferred drafts during send ([3f2d0c8](https://github.com/MLGBJDLW/Nexa/commit/3f2d0c82ea09f8eb6180f0dbe40c02a5ff58e0f2))
* **chat:** preserve navigation during draft launch ([41ca94d](https://github.com/MLGBJDLW/Nexa/commit/41ca94d0828c1776a4987c9afdb03dcc4766a800))
* **chat:** reset persona for new drafts ([eb0bc91](https://github.com/MLGBJDLW/Nexa/commit/eb0bc91d754927bf0cfed99a7613f8b34d993fb4))
* **chat:** retain drafts when turn launch fails ([5ed6849](https://github.com/MLGBJDLW/Nexa/commit/5ed68493582d1e576396a3904f655f08203356ce))
* **deepseek:** preserve hosted search reasoning replay ([ef0645b](https://github.com/MLGBJDLW/Nexa/commit/ef0645be2d6b9aaab34377ee05a537f07a4d4c9a))
* **desktop:** format history repair diagnostics ([76712ec](https://github.com/MLGBJDLW/Nexa/commit/76712ecc8434f6cde2ff87c3d0cb6470771b59f4))
* **desktop:** log history repair fields safely ([b64f1bc](https://github.com/MLGBJDLW/Nexa/commit/b64f1bc0b3445bf7c9c4e83b43d76179b5e1abb7))
* **mcp:** compare connector config semantically ([4f7683d](https://github.com/MLGBJDLW/Nexa/commit/4f7683df7e243328275e38b60d4f8e6f8be12ff0))
* **mcp:** disconnect disabled test clients ([34e42f8](https://github.com/MLGBJDLW/Nexa/commit/34e42f87cbd89bd5b543e0fe97d98fdb89589500))
* **mcp:** serialize connector reload state ([50f6d0a](https://github.com/MLGBJDLW/Nexa/commit/50f6d0a36411bfe604b5c91dd61cac5f9cf31d18))
* refine chat lifecycle and open MCP configuration ([44e2e13](https://github.com/MLGBJDLW/Nexa/commit/44e2e131f70da7ef9f06a20ebdab0a3469f8a1b4))

## [0.12.22](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.21...nexa-monorepo-v0.12.22) (2026-08-20)


### Features

* **chat:** streamline new conversations and chat canvas ([e504fb0](https://github.com/MLGBJDLW/Nexa/commit/e504fb06ed8739ade76ea19fa735308dc958daca))
* **desktop:** streamline chat, image prompts, and themes ([ca9ee9b](https://github.com/MLGBJDLW/Nexa/commit/ca9ee9b1a714a88455a26809932ffd282d5cd640))
* **image:** add auditable generation prompt policies ([b24d785](https://github.com/MLGBJDLW/Nexa/commit/b24d7856d0c09c91eb4315c4305b3bb06e05aabe))
* **theme:** unify reading canvases and chat text colors ([5daebb2](https://github.com/MLGBJDLW/Nexa/commit/5daebb2b4a97e36b0389d4403b6b38ee86e90e2a))


### Bug Fixes

* **chat:** avoid composer terminal overlap ([6550792](https://github.com/MLGBJDLW/Nexa/commit/65507923ae8ecf7cf3b331c8e0dcfced13700888))
* **image:** honor legacy prompt enhancement ([889d6ab](https://github.com/MLGBJDLW/Nexa/commit/889d6ab7466909602a06408c13ff70e5f11d8f64))
* **image:** preserve legacy prompt-only calls ([3e33f5b](https://github.com/MLGBJDLW/Nexa/commit/3e33f5b6ef4ad456635032709b0b8ab228048f99))
* **image:** report provider enhancement state ([d1fcc9c](https://github.com/MLGBJDLW/Nexa/commit/d1fcc9c08968f078217ed74f61caf7dec1de1c4a))

## [0.12.21](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.20...nexa-monorepo-v0.12.21) (2026-08-20)


### Bug Fixes

* **theme:** unify chat surface composition ([6cbc27f](https://github.com/MLGBJDLW/Nexa/commit/6cbc27f96794df625cc018a14dc8d9bae96fea28))
* **theme:** unify chat surface composition ([b5ab785](https://github.com/MLGBJDLW/Nexa/commit/b5ab7857d9508ba42d2b7018f8b37adabe31e2b0))

## [0.12.20](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.19...nexa-monorepo-v0.12.20) (2026-08-19)


### Bug Fixes

* **ci:** bypass stalled runner apt mirror ([801b0bb](https://github.com/MLGBJDLW/Nexa/commit/801b0bbb151590c09aeffcf52f1ddefbd6d5436b))

## [0.12.19](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.18...nexa-monorepo-v0.12.19) (2026-08-19)


### Bug Fixes

* adapt wallpaper glass surfaces across settings ([7756e3d](https://github.com/MLGBJDLW/Nexa/commit/7756e3d8383d89c117a1b62365edbb23d6a7b7bc))
* **ci:** bound Linux dependency installation ([572f6be](https://github.com/MLGBJDLW/Nexa/commit/572f6bed235020fbdf28d209e61a19228c992d94))
* **theme:** balance wallpaper glass surfaces ([50b95b0](https://github.com/MLGBJDLW/Nexa/commit/50b95b018342b825a40169a2a4aee48645361aff))
* **theme:** keep dialogs opaque over wallpapers ([3e2474f](https://github.com/MLGBJDLW/Nexa/commit/3e2474fa4a2681b7073685e0ce880339c2b08fd4))
* **theme:** keep search overlays opaque ([fbd5e41](https://github.com/MLGBJDLW/Nexa/commit/fbd5e4131c7a7106ad7e102c51225720f7bc1d85))
* **theme:** protect unadapted routes and hover states ([b765a1b](https://github.com/MLGBJDLW/Nexa/commit/b765a1b59a566c8d2f3be815196f523a0ba45163))

## [0.12.18](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.17...nexa-monorepo-v0.12.18) (2026-08-19)


### Bug Fixes

* compose wallpaper themes across app surfaces ([366192e](https://github.com/MLGBJDLW/Nexa/commit/366192e6a6ca57bbd668fb93553f0001cbe33c6c))
* **theme:** compose wallpapers across app surfaces ([2b8c257](https://github.com/MLGBJDLW/Nexa/commit/2b8c257d04e9678a18c142445c45ed403b14007a))
* **theme:** isolate dark preview palette ([acce9e0](https://github.com/MLGBJDLW/Nexa/commit/acce9e05d49f34d72c793e48be72ab87708df5ed))
* **theme:** preserve Dream backdrop composition ([75d35b2](https://github.com/MLGBJDLW/Nexa/commit/75d35b2c9d1e3c4c4690a1b625b3e5d40a8a0f9e))

## [0.12.17](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.16...nexa-monorepo-v0.12.17) (2026-08-19)


### Features

* **browser:** add visible two-phase agent interactions ([1d28476](https://github.com/MLGBJDLW/Nexa/commit/1d284761a77db13f61e74df14b0e6ec76d3272af))
* deepen appearance and browser interactions ([102615a](https://github.com/MLGBJDLW/Nexa/commit/102615a805be5cd300f000dc97364d7d9932e8ad))
* **shell:** make startup and navigation theme adaptive ([b49b33a](https://github.com/MLGBJDLW/Nexa/commit/b49b33adcea325530da1022555ed764d69908802))
* **theme:** add durable agent-managed appearance profiles ([5085731](https://github.com/MLGBJDLW/Nexa/commit/50857319c101ff10b8e481b463345079c5fb6f00))


### Bug Fixes

* **browser:** gate pointer actions and preserve button state ([e29a43b](https://github.com/MLGBJDLW/Nexa/commit/e29a43bd1e88f4d314ac43d0f6d8a57b79940629))
* **browser:** honor native hover and drop targets ([4a37a43](https://github.com/MLGBJDLW/Nexa/commit/4a37a4320e7b5033b8f45e00aad90d273cfb22c3))
* **browser:** validate native pointer targets ([defb5f5](https://github.com/MLGBJDLW/Nexa/commit/defb5f51de11ab6682867cabbb644f37e16e2d52))
* **security:** update h2 for RUSTSEC-2026-0258 ([3d8b901](https://github.com/MLGBJDLW/Nexa/commit/3d8b9014e90903cfb82cc709657678f1c54c1500))
* **theme:** apply density scale to host layouts ([a9b3d7d](https://github.com/MLGBJDLW/Nexa/commit/a9b3d7df9240f429dc9eb7ebd9ab2811b324a10c))
* **theme:** preserve rollback and scale rem typography ([ce8f985](https://github.com/MLGBJDLW/Nexa/commit/ce8f9855c6899e49836192507e84d65221083d2f))
* **theme:** recover optimistic appearance mutations ([f08fbb4](https://github.com/MLGBJDLW/Nexa/commit/f08fbb4ba5f5f8c377c3a9f65c85f8621bc7765a))
* **theme:** synchronize appearance contracts and styling ([aa74c97](https://github.com/MLGBJDLW/Nexa/commit/aa74c9773b74685026e9aec1bbfeebdeb4b8f449))

## [0.12.16](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.15...nexa-monorepo-v0.12.16) (2026-08-17)


### Features

* **models:** add Grok 4.6 support ([41e7747](https://github.com/MLGBJDLW/Nexa/commit/41e77471da2ff873cb2f74f5a1142f5b5e1dbf47))
* **models:** add Grok 4.6 support ([144eaa4](https://github.com/MLGBJDLW/Nexa/commit/144eaa4da1966e2295f8808592b30c60da24390e))


### Bug Fixes

* **models:** map xAI catalog provider ([51c85cf](https://github.com/MLGBJDLW/Nexa/commit/51c85cfc680db83a2beb18e1d0883e72b5d7b204))

## [0.12.15](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.14...nexa-monorepo-v0.12.15) (2026-08-15)


### Bug Fixes

* **companion:** fix running animation ([ddfa851](https://github.com/MLGBJDLW/Nexa/commit/ddfa8515d8f03a0e5a27a41efbd301b60c8765d7))
* **companion:** fix running animation ([da0167a](https://github.com/MLGBJDLW/Nexa/commit/da0167a3eb60cc16bf2678d7d8c5c50b66f31aa2))

## [0.12.14](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.13...nexa-monorepo-v0.12.14) (2026-08-15)


### Features

* add GLM 5.3 readiness and refine startup pet UX ([889bc09](https://github.com/MLGBJDLW/Nexa/commit/889bc099e9f179e98f808dc721a496627b5514a7))
* **desktop:** reveal branded startup after first paint ([27396d9](https://github.com/MLGBJDLW/Nexa/commit/27396d9ea80d7be67b8863b82c91d34cf737c663))
* **models:** add GLM 5.3 release metadata ([8055618](https://github.com/MLGBJDLW/Nexa/commit/8055618634d13cd2cbef4f9536e690253ff92d86))


### Bug Fixes

* **companion:** paint movement before native dragging ([531d88a](https://github.com/MLGBJDLW/Nexa/commit/531d88a22466357ed6e00b690e179af0ab80382a))
* **desktop:** authorize startup window reveal ([57c7ed3](https://github.com/MLGBJDLW/Nexa/commit/57c7ed3086c0fb3b0a3342af63d3d02e029d3b9c))
* **desktop:** preserve hidden startup state ([192b693](https://github.com/MLGBJDLW/Nexa/commit/192b693f91711e92f673e18f81cbeeef32776412))
* **theme:** sync native control color scheme ([1ee4733](https://github.com/MLGBJDLW/Nexa/commit/1ee473398200657acaebda37439c66a6ac9df1af))

## [0.12.13](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.12...nexa-monorepo-v0.12.13) (2026-08-14)


### Features

* add Gemini 3.7, cache metrics, and theme plugins ([a0f31ca](https://github.com/MLGBJDLW/Nexa/commit/a0f31ca36541f22ec73fce1a223ed32e0ddc46c3))
* **models:** add Gemini 3.7 Flash ([cb17253](https://github.com/MLGBJDLW/Nexa/commit/cb17253178bdf093d71d2f7bb9ddb5401a78737f))
* **themes:** add declarative theme resource plugins ([39ccae6](https://github.com/MLGBJDLW/Nexa/commit/39ccae6bfdbe0842604feb156cb664625ad5ad77))


### Bug Fixes

* **themes:** align Unicode description limits ([3706a5b](https://github.com/MLGBJDLW/Nexa/commit/3706a5b469948be41bf9340682b1b3ffb265d792))
* **themes:** preserve normalized draft descriptions ([6906987](https://github.com/MLGBJDLW/Nexa/commit/6906987aa923cbe4da27a2564a9abd75f52b28fc))
* **usage:** restore Responses cache hit accounting ([4448734](https://github.com/MLGBJDLW/Nexa/commit/4448734b83bfa2fd1773d43c61c929971cd734f4))

## [0.12.12](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.11...nexa-monorepo-v0.12.12) (2026-08-12)


### Bug Fixes

* **agent:** classify navigation handoff targets ([f2ec83b](https://github.com/MLGBJDLW/Nexa/commit/f2ec83bcde5752e2722170d86e80b91ba639140a))
* **agent:** isolate browser tool routing ([086ff4b](https://github.com/MLGBJDLW/Nexa/commit/086ff4b76b6be5979993cbdcd865914b9593cc51))
* **agent:** route URL opens to browser sessions ([29b7286](https://github.com/MLGBJDLW/Nexa/commit/29b72865b46bdb5697fbe947f6ccfca077ed8f6c))
* **agent:** satisfy handoff policy lint ([557e87f](https://github.com/MLGBJDLW/Nexa/commit/557e87f97149642bd5024a04402284573e0e9a62))
* **browser:** hide unavailable artifact actions ([ee701c7](https://github.com/MLGBJDLW/Nexa/commit/ee701c76d6c017baa101acce55893ddf73260b07))
* **browser:** preserve routed content visibility ([7d41c5a](https://github.com/MLGBJDLW/Nexa/commit/7d41c5adcc28e63b67c3b5e38039b34245c2d51c))
* **browser:** respect archived chat boundaries ([470e9db](https://github.com/MLGBJDLW/Nexa/commit/470e9db91dedec74006cc970614638c6de28b47d))
* **browser:** route web links through Nexa Browser ([d4caeda](https://github.com/MLGBJDLW/Nexa/commit/d4caeda407cca787596e5670abefed789ec7ac27))
* **chat:** restore visible average cache hit ([101c932](https://github.com/MLGBJDLW/Nexa/commit/101c932515103de98b0715beeb7e393f80dec938))
* **companion:** animate pets while dragging ([2c06da3](https://github.com/MLGBJDLW/Nexa/commit/2c06da3a8cd857ee965d1679bb9d6a26d17a710a))
* **desktop:** localize native tray menu ([e8024a2](https://github.com/MLGBJDLW/Nexa/commit/e8024a2ad715ffc4e2fa4fcfc89ed34a7417a29d))
* **desktop:** preserve native locale authority ([293fb9e](https://github.com/MLGBJDLW/Nexa/commit/293fb9ef661f58281e2296cc71ef5be2aba6ea5d))
* unify browser routing, tray locale, and pet drag motion ([8008c68](https://github.com/MLGBJDLW/Nexa/commit/8008c6855b0b82507759ce320c0a8f32c162dadd))

## [0.12.11](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.10...nexa-monorepo-v0.12.11) (2026-08-11)


### Bug Fixes

* **companion:** choose stable animation fallback ([880400c](https://github.com/MLGBJDLW/Nexa/commit/880400c0ceabbad1a6b3ad2cb7b3afe3e4df1628))
* **companion:** harden v2 directional tracking ([f589d47](https://github.com/MLGBJDLW/Nexa/commit/f589d470d16d464924ee4529bfd967e849a4a2a4))
* **companion:** keep v2 look fallbacks valid ([e7eb3af](https://github.com/MLGBJDLW/Nexa/commit/e7eb3af6da07319b2ed31738cdec2239bb46e236))
* **companion:** normalize v2 motion runtime ([53428ce](https://github.com/MLGBJDLW/Nexa/commit/53428ce0a3ca2ee8b11fec370ad09911548145b5))
* **companion:** preserve audited v2 compatibility ([c71cf33](https://github.com/MLGBJDLW/Nexa/commit/c71cf33ed4b76a890fb9cfc580fc6732d11dc3ca))
* **companion:** preserve configured anchors ([e2107c8](https://github.com/MLGBJDLW/Nexa/commit/e2107c8ed16ea6758044eb0a426737d8f9161804))
* **companion:** preserve live roaming position ([710d2c9](https://github.com/MLGBJDLW/Nexa/commit/710d2c9f9a3f1c67bc5350c2f153bc57fe6cebac))
* **desktop:** honor direct application exit ([4c80e5a](https://github.com/MLGBJDLW/Nexa/commit/4c80e5a2ce58ac5855b781a0c62fe9f30687c61a))
* reconnect tray exit and Codex v2 companion motion ([35eab45](https://github.com/MLGBJDLW/Nexa/commit/35eab45dee3a23416aa49131dfb533180776e81b))

## [0.12.10](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.9...nexa-monorepo-v0.12.10) (2026-08-11)


### Features

* **desktop:** resume paused agent runs in place ([e9c71a9](https://github.com/MLGBJDLW/Nexa/commit/e9c71a97e548c19cfa1e90aeb3e385aedcaa9453))

## [0.12.9](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.8...nexa-monorepo-v0.12.9) (2026-08-10)


### Bug Fixes

* **llm:** gate responses tools on completion ([714b14b](https://github.com/MLGBJDLW/Nexa/commit/714b14bddab0df1b7d5100a6a851e2b9739fef4c))
* **runtime:** govern background embedding work ([2d3ea90](https://github.com/MLGBJDLW/Nexa/commit/2d3ea90f93f0b970f00f218ceb9efbd4d5519d81))
* **runtime:** harden provider streaming stability ([bed7c6d](https://github.com/MLGBJDLW/Nexa/commit/bed7c6d602191f9d03d06366a76ccbc351f0dc69))
* **runtime:** preserve recreated watcher paths ([492e75f](https://github.com/MLGBJDLW/Nexa/commit/492e75fe0720a8e01c70af25098fd210886e29b3))
* **runtime:** resume cancelled embedding generations ([5a729dd](https://github.com/MLGBJDLW/Nexa/commit/5a729dd9a2c1292417e84f7e0b9e665fc7fe6582))


### Performance Improvements

* **streaming:** batch journal and coalesce rendering ([cd3e402](https://github.com/MLGBJDLW/Nexa/commit/cd3e40227005b300aac10011f97ba89d572c58b4))

## [0.12.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.7...nexa-monorepo-v0.12.8) (2026-08-10)


### Bug Fixes

* **streaming:** address Responses lifecycle review feedback ([02f7fb1](https://github.com/MLGBJDLW/Nexa/commit/02f7fb1ae2d0e2fd3d8ecd51399905d83aa5fce9))
* **streaming:** repair DeepSeek Responses event lifecycle ([ca18340](https://github.com/MLGBJDLW/Nexa/commit/ca18340a174f97d47160a49fee51836988ff88d8))
* **streaming:** unify Responses tool and terminal lifecycles ([9491199](https://github.com/MLGBJDLW/Nexa/commit/9491199cf4d8dfe1079aaa31007aaeab656d150d))

## [0.12.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.6...nexa-monorepo-v0.12.7) (2026-08-09)


### Bug Fixes

* **streaming:** forward Responses deltas live ([01f5d16](https://github.com/MLGBJDLW/Nexa/commit/01f5d166ace561c959074b86413b75748b81a4a1))
* **streaming:** show live Responses thinking and replies ([f5e5466](https://github.com/MLGBJDLW/Nexa/commit/f5e5466cf22f3625b0c1ebddadfaccebc375b92f))

## [0.12.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.5...nexa-monorepo-v0.12.6) (2026-08-09)


### Bug Fixes

* **storage:** make retired event migration executable ([8234f24](https://github.com/MLGBJDLW/Nexa/commit/8234f246017be60c629e80a58abf1054c9aef195))
* **storage:** prevent startup event-ledger rewrite ([749510a](https://github.com/MLGBJDLW/Nexa/commit/749510acb9bc0442e5a3a8b9d7cd8f9ce9a8a3f9))
* **storage:** retire startup event renumbering ([6115702](https://github.com/MLGBJDLW/Nexa/commit/61157022377a5422b091612201e205091fe2f3f8))
* **streaming:** coalesce replaceable tool previews ([ace8328](https://github.com/MLGBJDLW/Nexa/commit/ace832886c3de0698aaf7eaf8f3b237f3392fa82))

## [0.12.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.4...nexa-monorepo-v0.12.5) (2026-08-09)


### Bug Fixes

* **interactions:** keep sibling requests suspended ([ccd8f4e](https://github.com/MLGBJDLW/Nexa/commit/ccd8f4e7c4cea653b1e5a8bb8f1193b76c66037f))
* **interactions:** validate resume ownership first ([2ae2213](https://github.com/MLGBJDLW/Nexa/commit/2ae221398185dd83d25fa4f07f65bdb838ff637b))
* **streaming:** bind launch identity after stop ([4cb53f4](https://github.com/MLGBJDLW/Nexa/commit/4cb53f4f3c888bcd1b8a915a42cfcdacd2b1a5bd))
* **streaming:** bind ordering to run identity ([ffae068](https://github.com/MLGBJDLW/Nexa/commit/ffae06884708d65c7b1676bd867ff74845f4e16e))
* **streaming:** cancel turns when outbox fails closed ([563bc98](https://github.com/MLGBJDLW/Nexa/commit/563bc9830a360f892bf1943347f4edf710acf94b))
* **streaming:** clone outbox handle for desktop forwarder ([e9aa256](https://github.com/MLGBJDLW/Nexa/commit/e9aa2564dda28034415db762e7f5153177cd5457))
* **streaming:** consume settled event sequences ([766ff8e](https://github.com/MLGBJDLW/Nexa/commit/766ff8eee68444586d882c5c471f2f45534de613))
* **streaming:** enforce ordered canonical projection ([2c21e9a](https://github.com/MLGBJDLW/Nexa/commit/2c21e9a4f9e7f6ef162a6c710f0dfbd16661e538))
* **streaming:** hand off durable preview atomically ([dc3aecb](https://github.com/MLGBJDLW/Nexa/commit/dc3aecbe4305be463743fd5d0709baf70159e781))
* **streaming:** normalize legacy event ledgers ([e480c95](https://github.com/MLGBJDLW/Nexa/commit/e480c959d4b0acc8236cdfc4d1e30f1d8ab7f544))
* **streaming:** preserve complete long replies ([cff72ab](https://github.com/MLGBJDLW/Nexa/commit/cff72ab6e2cfcd80dad334c3260c2f87100d4f19))
* **streaming:** recover unbound event gaps ([1604c0d](https://github.com/MLGBJDLW/Nexa/commit/1604c0d93768ea0dad14cfb77abba034ea8cdcdd))
* **streaming:** reject retired run events ([e0131af](https://github.com/MLGBJDLW/Nexa/commit/e0131af9004d0e4717bbd19d534c00303ac2d958))
* **streaming:** restore ordered run event delivery ([6e64d8b](https://github.com/MLGBJDLW/Nexa/commit/6e64d8b7859823dc7f6cb71d45392f7d7bf12001))
* **streaming:** retain bound run identity ([25adc97](https://github.com/MLGBJDLW/Nexa/commit/25adc97ff1cf6ac3db44ceb93a1fcf0e4414c8e3))
* **streaming:** retain suspended run outboxes ([00aefde](https://github.com/MLGBJDLW/Nexa/commit/00aefdeb9f544b6859e4f2bf9dec10f5b61004ad))
* **streaming:** retain terminal truncation metadata ([65acbd7](https://github.com/MLGBJDLW/Nexa/commit/65acbd785b8c40025a6e5402fa4fe83fb0e5b59e))
* **streaming:** retry unbound gap recovery ([43d9a89](https://github.com/MLGBJDLW/Nexa/commit/43d9a89b2e755ab7474ae4246de445a1eb215277))
* **streaming:** reuse outbox across interaction resume ([902bf5d](https://github.com/MLGBJDLW/Nexa/commit/902bf5d9ddff00ead586af789811b898ea237eea))
* **streaming:** serialize native run event delivery ([2e59856](https://github.com/MLGBJDLW/Nexa/commit/2e59856eacb15a6645b52305bd8e418421e2cce8))
* **tasks:** preserve authoritative terminal projection ([0a126ac](https://github.com/MLGBJDLW/Nexa/commit/0a126ac117b73f2e36d26aebc93211736c1e86b7))


### Performance Improvements

* **streaming:** rank legacy ledgers in one pass ([8734a41](https://github.com/MLGBJDLW/Nexa/commit/8734a412c6cf65abbd35c070dcd3e3321bb06a05))

## [0.12.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.3...nexa-monorepo-v0.12.4) (2026-08-09)


### Features

* **agent:** add non-blocking subagent lifecycle ([59a0ff5](https://github.com/MLGBJDLW/Nexa/commit/59a0ff5953bba0f90120f55e9d959edd30a64e48))
* **companion:** rebuild renderer and behavior runtime ([c65dc3b](https://github.com/MLGBJDLW/Nexa/commit/c65dc3b5d874d4b13dd1ca8ee2b4e639055ef25f))
* **runtime:** upgrade reasoning, subagents, and Companion ([9a1c23e](https://github.com/MLGBJDLW/Nexa/commit/9a1c23ea738501ed52c46eff721964e7c620e063))


### Bug Fixes

* **agent:** preserve lifecycle controls across turns ([8d4a800](https://github.com/MLGBJDLW/Nexa/commit/8d4a8008aba2e22659a4488f3d2b353b6bed005e))
* **agent:** preserve reasoning across replay trust boundaries ([12af72b](https://github.com/MLGBJDLW/Nexa/commit/12af72b9dfc2031294cc611fcf2dc0b90587a2d7))
* **agent:** release parent stream after subagent spawn ([31c5d69](https://github.com/MLGBJDLW/Nexa/commit/31c5d69346191f7897b89c9880c89c8026c375dc))
* **agent:** scope replay guard to reasoning-bearing tools ([284b0f4](https://github.com/MLGBJDLW/Nexa/commit/284b0f485a05579395905edbad4f6c01afda3237))
* **chat:** recover stalled streams from durable state ([19c19ec](https://github.com/MLGBJDLW/Nexa/commit/19c19ec2ffe54e8fdf41f9a2efd8144f9af39c19))
* **companion:** gate startup on decoded localized runtime ([fee8900](https://github.com/MLGBJDLW/Nexa/commit/fee8900b5b84b3b4b91e81afe75edc28f4417c9e))

## [0.12.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.2...nexa-monorepo-v0.12.3) (2026-08-09)


### Bug Fixes

* **agent:** enforce Responses tool history integrity ([e5f82b1](https://github.com/MLGBJDLW/Nexa/commit/e5f82b1a0271314983d6b52422a15302fee57823))
* **agent:** finalize failed tool result turns ([f6bf2ec](https://github.com/MLGBJDLW/Nexa/commit/f6bf2ec6b8cd49f69d1b50090df62bd0fb9b9b0f))
* **agent:** harden Responses history and architecture docs ([1f0a4db](https://github.com/MLGBJDLW/Nexa/commit/1f0a4dbae0cd8a7b00276f1bda58b3f3e61c7270))
* **companion:** remove the chat status mirror ([bc5f0af](https://github.com/MLGBJDLW/Nexa/commit/bc5f0af69f43aa3be9827ec7d800a0e362f4507e))

## [0.12.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.1...nexa-monorepo-v0.12.2) (2026-08-08)


### Features

* **reasoning:** add provider-native turn envelopes ([df897c4](https://github.com/MLGBJDLW/Nexa/commit/df897c4924dec27ebd11beb4710f4d829818ea97))
* **reasoning:** persist provider-native turn envelopes ([a92a805](https://github.com/MLGBJDLW/Nexa/commit/a92a80502e1e11e183f116c4fa64053ea55cd4b1))


### Bug Fixes

* **agent:** gate tool effects on replay-safe persistence ([6e744ac](https://github.com/MLGBJDLW/Nexa/commit/6e744ac69f69e74eeeffc3f48af5279633105acb))
* **desktop:** keep provider envelopes backend-only ([ae7330d](https://github.com/MLGBJDLW/Nexa/commit/ae7330d89898ed21f3e7e32c69f5609ffec330b2))
* **gemini:** assemble streamed signed content parts ([f02edd8](https://github.com/MLGBJDLW/Nexa/commit/f02edd861e105820e2126bca085d4880fe5c4409))
* **reasoning:** close provider replay review gaps ([0a9dbf3](https://github.com/MLGBJDLW/Nexa/commit/0a9dbf3bc7595dbbbefdfb7154e735fbea1afb7b))
* **reasoning:** harden replay route boundaries ([36c7322](https://github.com/MLGBJDLW/Nexa/commit/36c7322a1ea7d7e3a5bed0ea6c592afa6f648c70))
* **reasoning:** require native completion boundaries ([3c3cf24](https://github.com/MLGBJDLW/Nexa/commit/3c3cf241dd7110a5c30686712f5d647cb5cab5cc))

## [0.12.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.12.0...nexa-monorepo-v0.12.1) (2026-08-08)


### Features

* **companion:** add independent desktop pet runtime ([609293a](https://github.com/MLGBJDLW/Nexa/commit/609293a4a36ef3cdc92f5df903c920865c9fe54d))
* upgrade desktop companion and reasoning runtime ([cd3af59](https://github.com/MLGBJDLW/Nexa/commit/cd3af5932bd14e80eb4889fa311811b5ded1d4f5))


### Bug Fixes

* **ci:** satisfy companion clippy checks ([224a31b](https://github.com/MLGBJDLW/Nexa/commit/224a31b93e5868f02c07f75b2fe278b8f7dc0e6b))
* **companion:** honor main window visibility setting ([028f4fa](https://github.com/MLGBJDLW/Nexa/commit/028f4fa84cfc339f444ce87f6c0ec34d2256bc66))
* **companion:** scope terminal state to pinned project ([6832fa1](https://github.com/MLGBJDLW/Nexa/commit/6832fa1aa23b511a553b7a2a0595c4d1bc0c6432))
* **desktop:** align macos private api feature ([f6f9372](https://github.com/MLGBJDLW/Nexa/commit/f6f93720251ab7743d17464a10dfd23c2afdbd54))
* **graph:** mask themed node frost effects ([b11fe14](https://github.com/MLGBJDLW/Nexa/commit/b11fe1474a5ec9da9ef07bdb52c877ca9da891fa))
* **reasoning:** bind replay checks to selected route ([ab08e17](https://github.com/MLGBJDLW/Nexa/commit/ab08e173a9696c17b7be0cba3c04ee4d387eefd4))
* **reasoning:** fail closed on incomplete replay ([9beb471](https://github.com/MLGBJDLW/Nexa/commit/9beb471bb2f8206c5f43c6ea09a400231a5db39b))
* **reasoning:** preserve replay contracts across fallbacks ([dbcd26b](https://github.com/MLGBJDLW/Nexa/commit/dbcd26b6c2126ff232bda8be2f39baa39328bf8e))

## [0.12.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.16...nexa-monorepo-v0.12.0) (2026-08-08)


### ⚠ BREAKING CHANGES

* **pets:** introduces Companion Pack schema v1 and a durable Companion state contract.

### Features

* **pets:** add durable Companion state projection ([8005221](https://github.com/MLGBJDLW/Nexa/commit/8005221f92b82ad72b247b2075d6c3a693c18c80))
* **project:** add workspace narrative runtime ([fe0256b](https://github.com/MLGBJDLW/Nexa/commit/fe0256b5df5adb49db6d53cee17345e8f5d94523))
* **search:** add provider-native search dialects ([bab75cc](https://github.com/MLGBJDLW/Nexa/commit/bab75ccb699b55f7dbb62369170d0ca36cb89552))
* **settings:** streamline AI provider management ([fb87256](https://github.com/MLGBJDLW/Nexa/commit/fb8725638b0b51467c45296a37433ed974db7c88))


### Bug Fixes

* **chat:** isolate new conversation prompts ([8985729](https://github.com/MLGBJDLW/Nexa/commit/8985729592c25ad25122f1e0c083803fdbe9cf08))
* **context:** make compaction append-safe ([6c22bbe](https://github.com/MLGBJDLW/Nexa/commit/6c22bbe66e242363f24f17ef704ef4f55d90dca0))
* **deps:** clear frontend audit gate ([0b9e6a2](https://github.com/MLGBJDLW/Nexa/commit/0b9e6a24f584d8a7bddd7d720350f15e86be8bdf))
* **desktop:** restore Windows compilation ([fae6829](https://github.com/MLGBJDLW/Nexa/commit/fae682973b67491649ddc948d58566fc8da6336e))
* **i18n:** localize upgraded workspace surfaces ([26563d9](https://github.com/MLGBJDLW/Nexa/commit/26563d99e7b2ac4152696a24447f260958f008ab))
* **pets:** normalize missing Companion projections ([706e328](https://github.com/MLGBJDLW/Nexa/commit/706e3288cfc20e841cdc273c33f40f902f09c8a0))
* **project:** bind turns to launch workspace ([6f54b59](https://github.com/MLGBJDLW/Nexa/commit/6f54b59e71126ea7708378b7b9108ab5b411581c))
* **project:** persist structured workspace state ([db64cc0](https://github.com/MLGBJDLW/Nexa/commit/db64cc09d9e2b1638c97ba66903f6cd011c12579))
* **project:** reconcile durable workspace state ([dab6588](https://github.com/MLGBJDLW/Nexa/commit/dab65881e71377b154f1e09c3477efca5590135f))
* **project:** recover partial launch migrations ([bfb809c](https://github.com/MLGBJDLW/Nexa/commit/bfb809c72c8b933ffa38930fd73994f0bad37b6b))
* **project:** trust authoritative turn state ([ada4ac0](https://github.com/MLGBJDLW/Nexa/commit/ada4ac0481fa04dc93958dbf6d55cacfe4887ed5))
* **runtime:** keep capability registry revisions atomic ([09d1bb5](https://github.com/MLGBJDLW/Nexa/commit/09d1bb514c37fb11f65165714c8d360945b3901d))
* **search:** align native response boundaries ([fcdb1f9](https://github.com/MLGBJDLW/Nexa/commit/fcdb1f95904cbaba8518b1cc967fd1612a5e0ef7))
* **search:** complete Responses search adapters ([6b46032](https://github.com/MLGBJDLW/Nexa/commit/6b4603222e2f716d244524eec747ae1676910ec9))
* **search:** enforce native search boundaries ([affa6dd](https://github.com/MLGBJDLW/Nexa/commit/affa6ddb8581e4f20e9b2a6de2e961e634fbc41b))
* **search:** preserve Responses tool state ([efb4acc](https://github.com/MLGBJDLW/Nexa/commit/efb4acced69c597cc76607c7965b23cbb53d7280))
* **storage:** preserve raw connection boundary ([9adcf22](https://github.com/MLGBJDLW/Nexa/commit/9adcf22f8c92bad24c31d7c5008a3c210e30fe5f))

## [0.11.16](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.15...nexa-monorepo-v0.11.16) (2026-08-07)


### Features

* **desktop:** expose durable media generation jobs ([901a051](https://github.com/MLGBJDLW/Nexa/commit/901a05112da013e92f2c30ca280498ab0aeb563d))
* **desktop:** expose video generation capabilities ([abe03c3](https://github.com/MLGBJDLW/Nexa/commit/abe03c3427dfec2edf6f25659526d0f6cca7023f))
* **media:** add durable generation runtime and lineage ([4e9bba7](https://github.com/MLGBJDLW/Nexa/commit/4e9bba726c4eb4962f70ad9f21cc83cf613a3e43))
* **media:** add durable generation runtime and lineage ([71feba7](https://github.com/MLGBJDLW/Nexa/commit/71feba7628085bda5403c29bc3aa02e16a97348d))
* **media:** add strict video provider adapters ([5a7f60c](https://github.com/MLGBJDLW/Nexa/commit/5a7f60c1f4bde7ef6f91ad96c6d99e402bae7ece))
* **media:** add strict video provider adapters ([e65a628](https://github.com/MLGBJDLW/Nexa/commit/e65a628cf9d39d3e44f44e0f8a47a20a6275c784))
* **voice:** add bounded AudioWorklet recording dock ([b1a9c7b](https://github.com/MLGBJDLW/Nexa/commit/b1a9c7be35810a25562f7850003f035d86db92e9))


### Bug Fixes

* **media:** close video adapter review gaps ([6a6445b](https://github.com/MLGBJDLW/Nexa/commit/6a6445b34a6c9aab967a4a3c758db1c7d010812b))
* **media:** harden video provider contracts ([c96e774](https://github.com/MLGBJDLW/Nexa/commit/c96e774ac6f0ca7d679a8345c281d438a4e6044b))

## [0.11.15](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.14...nexa-monorepo-v0.11.15) (2026-08-07)


### Features

* **agent:** harden runtime recovery and delegation boundaries ([79c4cdb](https://github.com/MLGBJDLW/Nexa/commit/79c4cdbb703c382cf31143ed0fc41fe4273ca2fd))
* **chat:** present safe tool and connection state ([bb6d6ea](https://github.com/MLGBJDLW/Nexa/commit/bb6d6ea23b6ecb03646d1956d52eac6711c3d244))
* **runtime:** establish platform reliability foundations ([1b8fe67](https://github.com/MLGBJDLW/Nexa/commit/1b8fe678023dbafc1c5d29484219ae9c3013c4d2))
* **voice:** bound binary transcription transport ([a633aed](https://github.com/MLGBJDLW/Nexa/commit/a633aed595428c141454d866de6beed8bac2dbbd))


### Bug Fixes

* **agent:** close recovered connection states ([67d0187](https://github.com/MLGBJDLW/Nexa/commit/67d018743fa473ba2036aa8ffb8f3fb83415dc4b))
* **chat:** clarify recoverable runtime state ([dc85fef](https://github.com/MLGBJDLW/Nexa/commit/dc85fef9be334f7f99dce412ecb92ef6fb09fd9c))
* **voice:** stop safely under realtime backpressure ([7e2d747](https://github.com/MLGBJDLW/Nexa/commit/7e2d7479307d59b81301bbcd8e99b638ccd29c69))

## [0.11.14](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.13...nexa-monorepo-v0.11.14) (2026-08-05)


### Bug Fixes

* **desktop:** hydrate image catalog model descriptors ([0c05597](https://github.com/MLGBJDLW/Nexa/commit/0c055979b77a5587d1eb2f9ed638d5d245beb901))
* **desktop:** hydrate image catalog model descriptors ([7d8d797](https://github.com/MLGBJDLW/Nexa/commit/7d8d7971f6956d8df28ef1d483dcfd1acca6df9c))

## [0.11.13](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.12...nexa-monorepo-v0.11.13) (2026-08-05)


### Features

* **chat:** recover compaction progress across reloads ([bdf04c1](https://github.com/MLGBJDLW/Nexa/commit/bdf04c1bed8ecbb1d65b00f9f7eaeeefdb775daa))
* **core:** add durable context maintenance runtime ([aa52f00](https://github.com/MLGBJDLW/Nexa/commit/aa52f005fdb5a8e148390d48d71641667262e5a2))
* **desktop:** expose cancellable compaction operations ([3d3c934](https://github.com/MLGBJDLW/Nexa/commit/3d3c93496f9c0e23d5009fd25f6eda5a5a9e2037))
* upgrade context compaction runtime ([54b69e6](https://github.com/MLGBJDLW/Nexa/commit/54b69e6a0f476ac73bf66b97e81f031e1fe0ce49))


### Bug Fixes

* **context:** harden compaction persistence and routing ([2bf0286](https://github.com/MLGBJDLW/Nexa/commit/2bf028632a24a030d10369c402190d6177b95e31))

## [0.11.12](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.11...nexa-monorepo-v0.11.12) (2026-08-04)


### Bug Fixes

* **agent:** continue across provider output limits ([9d2cb27](https://github.com/MLGBJDLW/Nexa/commit/9d2cb27d9995ed648a821adfe9d5854430bd1076))
* **agent:** continue output-limited turns safely ([c8afd45](https://github.com/MLGBJDLW/Nexa/commit/c8afd4533939d57d7dfc403d1db3aa559304a7ab))
* **providers:** default output limits to automatic ([16bfca8](https://github.com/MLGBJDLW/Nexa/commit/16bfca88f95df834029bf06e1838ab1143c3bb1c))

## [0.11.11](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.10...nexa-monorepo-v0.11.11) (2026-08-04)


### Bug Fixes

* **agent:** keep reasoning-only output out of replies ([21d8ee7](https://github.com/MLGBJDLW/Nexa/commit/21d8ee761ddfc6f11a71335793b703caf7e35d65))
* **agent:** recover reasoning-only terminal responses ([937851f](https://github.com/MLGBJDLW/Nexa/commit/937851fd0ef299c281bc8890010cf2d26e9db625))
* **chat:** quarantine legacy reasoning-only replies ([25dea32](https://github.com/MLGBJDLW/Nexa/commit/25dea324c597e5aafc3d8aed88e6f5c1e4c937cf))
* **gemini:** reserve output budget for final answers ([6c02cf1](https://github.com/MLGBJDLW/Nexa/commit/6c02cf1b82e09e458af427dafe3f31d6246c3f9d))

## [0.11.10](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.9...nexa-monorepo-v0.11.10) (2026-08-04)


### Features

* **cache:** resolve provider-aware prompt profiles ([a559a8a](https://github.com/MLGBJDLW/Nexa/commit/a559a8afe58ee1cdde0b99c8cc747eeae219b3c7))
* **chat:** surface turn latency and elapsed time ([32c5358](https://github.com/MLGBJDLW/Nexa/commit/32c5358b9698a7bdd8e2c2421b39fb205309652a))
* **files:** add brand-aware badge visuals ([177bb9c](https://github.com/MLGBJDLW/Nexa/commit/177bb9c4593286ba0013785d62b4b573140b4ff9))
* **motion:** unify command and diff transitions ([5bc4c5b](https://github.com/MLGBJDLW/Nexa/commit/5bc4c5b1cdfada3d7eb55acd9d9c82f5919ffe3d))
* **reasoning:** scope model controls by provider endpoint ([734b58c](https://github.com/MLGBJDLW/Nexa/commit/734b58cf40207eb06698146acc03975a20972171))
* **tasks:** paginate summaries and lazy-load details ([b4b624a](https://github.com/MLGBJDLW/Nexa/commit/b4b624a8c1934d60f9724826926f8bb699ecd138))
* upgrade runtime observability, provider reasoning, and compaction ([4b6d9b2](https://github.com/MLGBJDLW/Nexa/commit/4b6d9b299f08f15f0d7373a7a2ecc0bc662ba80c))


### Bug Fixes

* **cache:** cap anthropic request breakpoints ([6daa328](https://github.com/MLGBJDLW/Nexa/commit/6daa328f8279c4cfc436fb8e05a10b8d32ecb323))
* **cache:** preserve prompt and routing metadata ([96bbbba](https://github.com/MLGBJDLW/Nexa/commit/96bbbba1efd842425ef5f0fefc9f50feb1204e9b))
* **chat:** clean rejected compaction checkpoints ([c4a8503](https://github.com/MLGBJDLW/Nexa/commit/c4a850364ecef2cf3598b6eed08ecd5e47bd8750))
* **chat:** hide runtime diagnostics outside developer mode ([d512f0f](https://github.com/MLGBJDLW/Nexa/commit/d512f0ff41155bf0f726d4e5dbe4b9aa925b09cf))
* **chat:** prevent compaction data loss during active runs ([066f6a1](https://github.com/MLGBJDLW/Nexa/commit/066f6a1692d5dd558154edf599b0cc443b17feb5))
* **chat:** scope and accelerate conversation compaction ([01b331d](https://github.com/MLGBJDLW/Nexa/commit/01b331dfbf0dd9779e9f230845edd873eb383a60))
* **ci:** satisfy strict clippy gates ([590e04f](https://github.com/MLGBJDLW/Nexa/commit/590e04ff48ee751c1ffef33438ad196f5afeeadb))
* **deps:** update postcss security patch ([d911292](https://github.com/MLGBJDLW/Nexa/commit/d91129236bc57895e3bd40a3eec013d965bf4528))
* **desktop:** complete usage telemetry records ([83b96b1](https://github.com/MLGBJDLW/Nexa/commit/83b96b1728296533740c113c824f9ffd7c85c19f))
* **process:** suppress background console windows ([f0340b5](https://github.com/MLGBJDLW/Nexa/commit/f0340b5b1394645d61537b16b42d993c7058ec5a))
* **providers:** enforce endpoint capability boundaries ([61fd2db](https://github.com/MLGBJDLW/Nexa/commit/61fd2dbda4c6be0410eb41dbd157fec42e232bb7))
* **reasoning:** preserve curated endpoint controls ([3e0bdaf](https://github.com/MLGBJDLW/Nexa/commit/3e0bdaff61ed6fc46fb9703decbb01d2d773fc68))
* **reasoning:** preserve exclusive nexus controls ([ee338b9](https://github.com/MLGBJDLW/Nexa/commit/ee338b9f1c1e896a3192e93059915bab62e27570))
* **tasks:** isolate developer timeline state ([983dad5](https://github.com/MLGBJDLW/Nexa/commit/983dad567442ca22f4bb970742d1db1e2076bcf1))
* **ui:** harden timing and interaction details ([e42effd](https://github.com/MLGBJDLW/Nexa/commit/e42effd50ab06b3dad36a466e2f55b0548a15711))

## [0.11.9](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.8...nexa-monorepo-v0.11.9) (2026-08-03)


### Features

* **office:** add transactional artifact runtime ([d35053c](https://github.com/MLGBJDLW/Nexa/commit/d35053c0715a46e6786913a1505805823b0d91d6))
* upgrade Office artifact runtime and validation ([0e5ab29](https://github.com/MLGBJDLW/Nexa/commit/0e5ab2957424eadbe9096572a8f063c59e0b8277))


### Bug Fixes

* **skills:** embed complete built-in resource bundles ([1980d30](https://github.com/MLGBJDLW/Nexa/commit/1980d305304f4fe3cba382c356a3d1e213a721ff))

## [0.11.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.7...nexa-monorepo-v0.11.8) (2026-08-03)


### Features

* **media:** add policy-aware analysis runtime ([e0ac69a](https://github.com/MLGBJDLW/Nexa/commit/e0ac69a2245ea2139be8305878c6d19d85866705))
* **settings:** integrate media capability status ([94472ef](https://github.com/MLGBJDLW/Nexa/commit/94472eff5add98f350e117c9e81335f7f78c77bc))
* **settings:** unify catalog model pickers ([9caa4c4](https://github.com/MLGBJDLW/Nexa/commit/9caa4c4a533d05d7968a1bc48bb9cf959b860472))
* upgrade media analysis runtime and settings ([22067f1](https://github.com/MLGBJDLW/Nexa/commit/22067f170ca0fa06a3a522bca2985ba545cb7dc4))


### Bug Fixes

* **chat:** preserve conversation sidebar preference ([bccbaa2](https://github.com/MLGBJDLW/Nexa/commit/bccbaa232ebe4f687b90d6f77f388b04082f6e92))
* **core:** gate media-only ingest symbols ([2d7291e](https://github.com/MLGBJDLW/Nexa/commit/2d7291e9c5f6a5ccfaf91587fe5a086c9542cace))


### Performance Improvements

* **ingest:** skip unchanged media analysis ([1ccd7c5](https://github.com/MLGBJDLW/Nexa/commit/1ccd7c59e47708065b81bacb051ea603a56d3fb7))

## [0.11.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.6...nexa-monorepo-v0.11.7) (2026-08-02)


### Features

* **delegation:** Add bounded multi-lane scheduling ([ca9acbc](https://github.com/MLGBJDLW/Nexa/commit/ca9acbcc2288a3779281f30a8519493c59e40c2b))
* **frontend:** Bound long sessions and unify overlays ([0d021d3](https://github.com/MLGBJDLW/Nexa/commit/0d021d36be0f849155e3ac254b27242e889632e2))
* **runtime:** upgrade delegation and long-session UI ([ead7b96](https://github.com/MLGBJDLW/Nexa/commit/ead7b9617929fc84ceedcb77701ef19ae89d9c34))


### Bug Fixes

* **core:** Retain warm provider transports ([bfb7305](https://github.com/MLGBJDLW/Nexa/commit/bfb7305c76154868550951b9e9e2be396153f63f))
* **delegation:** Close final scheduler review gaps ([cc8a04d](https://github.com/MLGBJDLW/Nexa/commit/cc8a04de9629b406f24fc735f083cd6d0cdc9748))
* **delegation:** Preserve residual workers and lane admission ([5a1e445](https://github.com/MLGBJDLW/Nexa/commit/5a1e4455884698bfb43a1ac988af8dce70d756e8))
* **delegation:** Roll back failed judge startup ([a00399a](https://github.com/MLGBJDLW/Nexa/commit/a00399aa258384f78375e01941cae673bfc65533))
* **frontend:** Bound completed stream state ([f23f3d4](https://github.com/MLGBJDLW/Nexa/commit/f23f3d4932f67cfadd64f60dc356a1f85bc74f03))
* **frontend:** Isolate paint telemetry dependency ([5f1b9ab](https://github.com/MLGBJDLW/Nexa/commit/5f1b9ab3bf4efc3b1d9886bd009a2a55c1af3b33))
* **frontend:** Port composer menus to shared overlays ([00a4b9a](https://github.com/MLGBJDLW/Nexa/commit/00a4b9a545e129619183ff0531415ee332af73ef))
* **frontend:** scroll multi-select menus ([0f6fa76](https://github.com/MLGBJDLW/Nexa/commit/0f6fa76ebff53d76f6ba3b1e6dcded7b59e13290))
* **mcp:** Recover failed live connections ([79d6c1a](https://github.com/MLGBJDLW/Nexa/commit/79d6c1a654be079e47e93c24ce06966248d94a00))
* **runtime:** Complete launch telemetry and refresh MCP snapshots ([999613a](https://github.com/MLGBJDLW/Nexa/commit/999613a0104cae7e20fe839eb4747c141146d8e2))
* **runtime:** preserve turn orchestration limits ([cd66e17](https://github.com/MLGBJDLW/Nexa/commit/cd66e17444444635bd460c5cdf7544f5f9950b43))
* **runtime:** Resolve final P1 review findings ([d1d9927](https://github.com/MLGBJDLW/Nexa/commit/d1d99277aec2a24b42873308b7270c69de304c43))
* **runtime:** resolve final review findings ([8c296e6](https://github.com/MLGBJDLW/Nexa/commit/8c296e67ee9afa3d6eefee752ac5de55857d0605))


### Performance Improvements

* **core:** Reuse adaptive provider transports ([50d58c7](https://github.com/MLGBJDLW/Nexa/commit/50d58c7980251f176b9e294bfb27379d660a57e3))
* **delegation:** Separate connection and token deadlines ([22ab931](https://github.com/MLGBJDLW/Nexa/commit/22ab931b504bc8260939ab2592ba6be1af4c0f8c))
* **runtime:** Acknowledge turns before heavy initialization ([99f4bc8](https://github.com/MLGBJDLW/Nexa/commit/99f4bc82eab45d8966ad30fcb931a81ed4ea9f1c))

## [0.11.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.5...nexa-monorepo-v0.11.6) (2026-08-01)


### Features

* **models:** Add canonical catalog contracts ([9f47b57](https://github.com/MLGBJDLW/Nexa/commit/9f47b57beadfb66ad8473c4d2c9887e8e9b9b681))
* **models:** Add canonical model catalog contracts ([7ba9840](https://github.com/MLGBJDLW/Nexa/commit/7ba984020f7786f9e67ae43734e7537d993eb997))
* **models:** Unify catalog projections and settings ([e89a4a0](https://github.com/MLGBJDLW/Nexa/commit/e89a4a0e9d1bbdecd1092d22302a97cb9f97398f))
* **settings:** Persist model endpoint identities ([50d6c33](https://github.com/MLGBJDLW/Nexa/commit/50d6c339aa78fd61bbc55913ffac7fdf3cd46d16))


### Bug Fixes

* **ci:** Preserve catalog drift diagnostics ([fc95568](https://github.com/MLGBJDLW/Nexa/commit/fc95568bcaf927d4e4aff54252ca94ff444c3be4))
* **ci:** Preserve unverified drift issues ([e5f1876](https://github.com/MLGBJDLW/Nexa/commit/e5f187689a45d1ff3beeee554a213a53e32ea83b))
* **ci:** Satisfy stable clippy lint ([a06beac](https://github.com/MLGBJDLW/Nexa/commit/a06beaca4065674646bec6fef7089a7da5debb2d))
* **models:** Avoid endpoint miss panics ([b0757da](https://github.com/MLGBJDLW/Nexa/commit/b0757da03ccf67e009c94d4a980f1f1cdeb1e9c8))
* **models:** Enforce endpoint identity isolation ([3f3bf0a](https://github.com/MLGBJDLW/Nexa/commit/3f3bf0a11e4c9d8620be5015046ebaae80987b6a))
* **models:** Enforce verified selection boundaries ([d328cfb](https://github.com/MLGBJDLW/Nexa/commit/d328cfbfdd7b92816cb63676c9c05abe11a84f56))
* **models:** Harden probes migrations and drift checks ([dd6ca1b](https://github.com/MLGBJDLW/Nexa/commit/dd6ca1bdd643b1ead4520f8dd9d2c54e5bfae11d))
* **models:** Isolate custom endpoint identities ([1d99152](https://github.com/MLGBJDLW/Nexa/commit/1d99152964f6a5c5c6b2c11140c53d11454026fa))
* **models:** Preserve endpoint and alias identities ([9136400](https://github.com/MLGBJDLW/Nexa/commit/9136400b0ccdebbe13327952456038e2cd9275d3))
* **models:** Preserve successful model probes ([8c2e13c](https://github.com/MLGBJDLW/Nexa/commit/8c2e13c90426f3c17a039464b434a90f627c573f))
* **models:** Require explicit readiness and resolve aliases ([21e746a](https://github.com/MLGBJDLW/Nexa/commit/21e746af0d211a05033b9209c0b888716f35eb9c))
* **settings:** Keep custom image models editable ([7f6e77d](https://github.com/MLGBJDLW/Nexa/commit/7f6e77d0e1efc15a4085e9c8b7e4e9bc1b06fbdc))
* **settings:** Preserve external endpoint identities ([162fb83](https://github.com/MLGBJDLW/Nexa/commit/162fb83166f9fcb657f636d28f425b31a2a48d8c))

## [0.11.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.4...nexa-monorepo-v0.11.5) (2026-08-01)


### Features

* **chat:** submit completed choice cards immediately ([9dcfdf1](https://github.com/MLGBJDLW/Nexa/commit/9dcfdf1466aeebdc1025555666283e72598aed8b))
* contribution activity and reliable interactive turns ([1943816](https://github.com/MLGBJDLW/Nexa/commit/19438163147c7c38e1a641e329b096788a5bed3d))
* **models:** add Qwen Image 3.0 preview preset ([c4a9858](https://github.com/MLGBJDLW/Nexa/commit/c4a9858a3467f65d93eb62f5cce8acffddefec74))
* **usage:** add contribution heatmap component ([f53677a](https://github.com/MLGBJDLW/Nexa/commit/f53677a1e5f5b9a332e265d8c65a6fd685f8dab1))
* **usage:** lead with yearly contribution activity ([374b73c](https://github.com/MLGBJDLW/Nexa/commit/374b73c4b4ef67b88c5cd2c8baad9b63562966ef))
* **video:** add typed structured analysis API ([7bbe356](https://github.com/MLGBJDLW/Nexa/commit/7bbe35650ad38706b5526f714a93f2587691c7c6))
* **video:** expose timestamped transcript and frame OCR results ([462aba7](https://github.com/MLGBJDLW/Nexa/commit/462aba760f159682e7dcfbd824d15b609f630580))
* **video:** type structured analysis timeline results ([1fb58ca](https://github.com/MLGBJDLW/Nexa/commit/1fb58cab167eda93cc1e634141979af8127cff44))


### Bug Fixes

* **chat:** hide structured question continuations from bubbles ([f0e99e7](https://github.com/MLGBJDLW/Nexa/commit/f0e99e7ea18d3d56a2285f26c15f52b6ffdf54a9))
* **chat:** keep custom choice answers submittable ([7616a00](https://github.com/MLGBJDLW/Nexa/commit/7616a00181253fd27b8118e56cb7938a9f4d863e))
* **chat:** never fold answer replies into thinking ([3bb07df](https://github.com/MLGBJDLW/Nexa/commit/3bb07dfeda6a7af42c2700bf8cc73e439b4d9db9))
* **chat:** remove redundant submit control from auto-submit cards ([2f5e539](https://github.com/MLGBJDLW/Nexa/commit/2f5e5395edcaeff4966346592422115cdbe3efb6))
* **ci:** unblock frontend contract checks ([6559135](https://github.com/MLGBJDLW/Nexa/commit/6559135a80d641e7395da825cf552c1ec35663a8))
* **usage:** keep month labels type-safe ([30aee06](https://github.com/MLGBJDLW/Nexa/commit/30aee0647116d867b462c5b059ad37a8809f9e02))
* **usage:** show a rolling 365-day contribution window ([355ac05](https://github.com/MLGBJDLW/Nexa/commit/355ac0503367160c76d3a9886af90422bc856280))
* **video:** normalize native segment timestamps at the API boundary ([56b7307](https://github.com/MLGBJDLW/Nexa/commit/56b73075e8f76dc3148b1c4fa76093f07a765467))
* **video:** separate analysis metadata from stored file metadata ([3fea2d1](https://github.com/MLGBJDLW/Nexa/commit/3fea2d1ff2c9c88dd67724f8abb84babff7b066a))

## [0.11.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.3...nexa-monorepo-v0.11.4) (2026-07-31)


### Features

* **agent:** wire orchestration controls and model routing ([26f1ca9](https://github.com/MLGBJDLW/Nexa/commit/26f1ca9ea109c8fe98736367c63c866602f5d2f4))
* **chat:** expose MoA and quality profiles ([975fbff](https://github.com/MLGBJDLW/Nexa/commit/975fbffedfedad7ec6523b73cd90baa76be016c6))
* **orchestration:** add verified MoA workflow runtime ([6711c6b](https://github.com/MLGBJDLW/Nexa/commit/6711c6bffee499583be78081789eaebdacabb314))
* **providers:** add live model catalog cache ([203193f](https://github.com/MLGBJDLW/Nexa/commit/203193f2bc5ca8ba33fc1f007c209b4a822ddd4d))
* **settings:** move theme studio to dedicated tab ([48ea026](https://github.com/MLGBJDLW/Nexa/commit/48ea0261e22dab472fba71194a4b8aabec054a82))
* **speech:** discover and preview provider voices ([105a0b0](https://github.com/MLGBJDLW/Nexa/commit/105a0b09e7a542396e96255c353e76afd4d28deb))
* upgrade provider catalogs, speech, and orchestration ([4f43967](https://github.com/MLGBJDLW/Nexa/commit/4f4396760f90c49d50fd9fcccd082b4e6db2e936))


### Bug Fixes

* **agent:** keep plan mode read only ([8bf6bb1](https://github.com/MLGBJDLW/Nexa/commit/8bf6bb1a290cd6c10135bb83986738724b9dd636))
* **orchestration:** block unscoped tools in isolation ([3306f0f](https://github.com/MLGBJDLW/Nexa/commit/3306f0f9adb7289f5bb5cbc0d2e81a3c8fe66c98))
* **orchestration:** detect applicable verification gates ([397f9d7](https://github.com/MLGBJDLW/Nexa/commit/397f9d7752704b08b4f2e167ad3cf9267dbf3f96))
* **orchestration:** enforce profile bounds and write isolation ([d1ba11c](https://github.com/MLGBJDLW/Nexa/commit/d1ba11c37c526b135ddcd616e8fff7abdce7bb95))
* **orchestration:** harden isolation and retries ([05809d6](https://github.com/MLGBJDLW/Nexa/commit/05809d620c7cf0299f309a9e4596c7b428b98fa2))
* **orchestration:** sandbox verification processes ([b888e70](https://github.com/MLGBJDLW/Nexa/commit/b888e70aca03c01e6c40ea6c8d3cebbd9a4267c2))
* **providers:** restore reasoning capability type ([96d35dd](https://github.com/MLGBJDLW/Nexa/commit/96d35ddb28fb40460330264efaa4900b5e2df22e))
* **providers:** scope model catalogs to credentials ([7ab00b9](https://github.com/MLGBJDLW/Nexa/commit/7ab00b9a1edc44df2e41ff6fb1e988af5950ebf6))
* **speech:** invalidate stale voice previews ([629d3a0](https://github.com/MLGBJDLW/Nexa/commit/629d3a0000eca048b7f4fca6d37a329c8fca93a0))
* **speech:** scope voice catalogs to credentials ([1cc77b3](https://github.com/MLGBJDLW/Nexa/commit/1cc77b39ba57e5c56ef8071da4dbd2b0ea985100))

## [0.11.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.2...nexa-monorepo-v0.11.3) (2026-07-30)


### Features

* **browser:** Add shared Browser Workspace ([eb9afb7](https://github.com/MLGBJDLW/Nexa/commit/eb9afb705b1f2b0e6b4fd17a05750290a31d4fc5))
* **core:** define shared browser runtime ([989b953](https://github.com/MLGBJDLW/Nexa/commit/989b9539c07c376bc0a2834bc37de10ee66aa7e0))
* **desktop:** host shared native browser sessions ([494f4ee](https://github.com/MLGBJDLW/Nexa/commit/494f4ee1baebad4734ad91cdd7513f3a80992f69))
* **ui:** add Browser Workspace to chat ([60c9ef7](https://github.com/MLGBJDLW/Nexa/commit/60c9ef7721d3859ca3115d02db73111ade02f45e))


### Bug Fixes

* **browser:** close observation and action races ([44c3197](https://github.com/MLGBJDLW/Nexa/commit/44c3197404f0d14ab6f93092649c05a3d6f5e920))
* **browser:** confirm destructive workspace actions ([759f6bf](https://github.com/MLGBJDLW/Nexa/commit/759f6bf40765478422fe03ec896a002457d73140))
* **browser:** enforce remote navigation boundaries ([92e76da](https://github.com/MLGBJDLW/Nexa/commit/92e76daabe318ca46cc0e0399168d1f91991fdc1))
* **browser:** enforce request-level control boundaries ([95ebd01](https://github.com/MLGBJDLW/Nexa/commit/95ebd01ad0148df851aec510a242d22476d3241c))
* **browser:** harden control and observation policy ([d640c20](https://github.com/MLGBJDLW/Nexa/commit/d640c205c398f8d20e3de7fd269946a2cd300730))
* **browser:** isolate profiles and session startup ([bbf35f2](https://github.com/MLGBJDLW/Nexa/commit/bbf35f2d68d62229068d442a69142964d190030d))
* **browser:** make lease-bound operations atomic ([bf4f87b](https://github.com/MLGBJDLW/Nexa/commit/bf4f87b3451037cf0ea5c6af3b764e364d44c3e7))
* **browser:** preserve search and preview intent ([c264ec1](https://github.com/MLGBJDLW/Nexa/commit/c264ec1214d8273348b61a0142e99fd2ad632d40))
* **browser:** secure takeover and session boundaries ([cbeb1d7](https://github.com/MLGBJDLW/Nexa/commit/cbeb1d73fd17dc5c4cca57b23b714a45e1bdbf0a))
* **browser:** stabilize session reuse and frame picking ([2b97fdb](https://github.com/MLGBJDLW/Nexa/commit/2b97fdbe2c5f3ba4d50cdc83a2891c4f4efbcb9a))

## [0.11.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.1...nexa-monorepo-v0.11.2) (2026-07-30)


### Bug Fixes

* **gemini:** harden protocol adaptation ([cad7ec1](https://github.com/MLGBJDLW/Nexa/commit/cad7ec15483bc7369c899d3ed5c67f5136eb780b))
* **gemini:** preserve zero thinking budgets ([e3e67ad](https://github.com/MLGBJDLW/Nexa/commit/e3e67ad56d38e1963a8599cc66a6dd207a25aa37))
* **preview:** add resilient external page fallback ([72e56e6](https://github.com/MLGBJDLW/Nexa/commit/72e56e6bed0673c92b0dc5e27fd0a7bacf920d03))
* **runtime:** close reviewed reliability gaps ([a220081](https://github.com/MLGBJDLW/Nexa/commit/a2200813dd11ae2d4f9383f0adfa444c8c973b48))
* **runtime:** close second-round P1 gaps ([a144dcd](https://github.com/MLGBJDLW/Nexa/commit/a144dcdb4149f35752817a5a53fe85dc24da0cb9))
* **runtime:** eliminate reviewed boundary races ([132a4cf](https://github.com/MLGBJDLW/Nexa/commit/132a4cfe86ea941be040682788d811a71a0e4357))
* **runtime:** harden product boundary reliability ([8643da4](https://github.com/MLGBJDLW/Nexa/commit/8643da4f14a8399435b500d8a0a2fd366970498f))
* **startup:** avoid repeated blocking initialization ([d6fd47f](https://github.com/MLGBJDLW/Nexa/commit/d6fd47f99dee9b62b546a5d7d0b2d06f634405d7))
* **startup:** serialize watcher state changes ([808fcca](https://github.com/MLGBJDLW/Nexa/commit/808fcca5d6a699a55d1bcff1eb257a0397974901))
* **ui:** enforce localized presentation boundaries ([bceacb1](https://github.com/MLGBJDLW/Nexa/commit/bceacb1889eb992913a408323fc9181537c3f5de))

## [0.11.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.11.0...nexa-monorepo-v0.11.1) (2026-07-29)


### Features

* **runtime:** unify long-lived activity execution ([c85382a](https://github.com/MLGBJDLW/Nexa/commit/c85382ab566b021a3ff9d38587493c814b7acb29))
* **runtime:** unify long-lived activity execution ([f7ce599](https://github.com/MLGBJDLW/Nexa/commit/f7ce599dabbe622a763cd481c60edae63f866f05))


### Bug Fixes

* **core:** gate desktop signature thresholds ([f96542b](https://github.com/MLGBJDLW/Nexa/commit/f96542bf285aedc720f5846a2e6c20059991dff2))
* **runtime:** address activity lifecycle review ([6a48f6a](https://github.com/MLGBJDLW/Nexa/commit/6a48f6afdcd7cd003279ed08313bb41cabf9a83e))
* **runtime:** close activity isolation gaps ([4a07d52](https://github.com/MLGBJDLW/Nexa/commit/4a07d521d0fd0c56cabc0e292756541ab2227b1c))
* **runtime:** isolate provider lifecycle ids ([996a197](https://github.com/MLGBJDLW/Nexa/commit/996a1979ae68ced5dac10c0aad31ac33459960fc))
* **runtime:** serialize durable observations ([d36cef5](https://github.com/MLGBJDLW/Nexa/commit/d36cef563d93c7702be779da9e48a2554bd40e44))
* **runtime:** stabilize monitored interactions ([1763607](https://github.com/MLGBJDLW/Nexa/commit/176360704a54bebf77b24a5afbee685192ae4848))
* **terminal:** make marker support explicit ([33eb123](https://github.com/MLGBJDLW/Nexa/commit/33eb123bd57025d31906eba45f1703e1e6ba10d2))

## [0.11.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.25...nexa-monorepo-v0.11.0) (2026-07-29)


### ⚠ BREAKING CHANGES

* **theme:** Theme selection now supports versioned custom profiles and managed background assets in addition to built-in theme IDs.
* **usage:** Global AI usage now comes from the invocation ledger instead of cumulative run-event totals.

### Features

* **theme:** add customizable Theme Studio ([ad80f20](https://github.com/MLGBJDLW/Nexa/commit/ad80f202bd0bac8006f04dc123c4b9940387c10a))
* **usage:** add canonical AI usage accounting ([faeb8b6](https://github.com/MLGBJDLW/Nexa/commit/faeb8b6bb7568d9c8a43fa1b3a82da256b5f729d))
* **voice:** unify managed speech playback ([b6c0a9b](https://github.com/MLGBJDLW/Nexa/commit/b6c0a9b48826b6c6474791186820b6aef79c2e3b))


### Bug Fixes

* **usage:** run legacy backfill only once ([66bd102](https://github.com/MLGBJDLW/Nexa/commit/66bd1021bdd26e532f56be1cc8db605a9985df8f))

## [0.10.25](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.24...nexa-monorepo-v0.10.25) (2026-07-29)


### Features

* Add OpenAI Live transcription and Qwen3.7 Flash ([1a46afb](https://github.com/MLGBJDLW/Nexa/commit/1a46afbb9555440239ef71812f01ea45966963e1))
* **models:** add QwenCloud Qwen3.7 Flash ([0bbb695](https://github.com/MLGBJDLW/Nexa/commit/0bbb695ea15b5f2757db05866d91c42b14e9dcbf))
* **voice:** stream OpenAI Live transcription ([3c5feef](https://github.com/MLGBJDLW/Nexa/commit/3c5feefacfa46d55adfdca0f9ba6f6a011ea0e53))

## [0.10.24](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.23...nexa-monorepo-v0.10.24) (2026-07-29)


### Features

* **runtime:** Add transactional turn launch handshake ([c70064d](https://github.com/MLGBJDLW/Nexa/commit/c70064df561401a26bdee0f12a15e960ebe517c6))
* **runtime:** Establish authoritative agent lifecycle ([b62621e](https://github.com/MLGBJDLW/Nexa/commit/b62621ef091943dfe6b529093896f5a52cb41876))
* **runtime:** Establish authoritative run lifecycle ([e285af1](https://github.com/MLGBJDLW/Nexa/commit/e285af1d4b593a7f138154e167d3346a0f917a70))

## [0.10.23](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.22...nexa-monorepo-v0.10.23) (2026-07-28)


### Features

* **settings:** unify speech provider configuration ([cf856e6](https://github.com/MLGBJDLW/Nexa/commit/cf856e63ae33d1e40fcccf58a6e392b7594fca10))
* **settings:** unify speech provider configuration and visualize microphone input ([4512a34](https://github.com/MLGBJDLW/Nexa/commit/4512a3473309d4b5be3377b24c30fdd23b1cd095))
* **tools:** poll long-running commands instead of waiting out timeouts ([d5e9984](https://github.com/MLGBJDLW/Nexa/commit/d5e99841ea442653740fcf8bb776d6047ad5f624))
* **tools:** poll long-running work instead of waiting out timeouts ([86eeda9](https://github.com/MLGBJDLW/Nexa/commit/86eeda9a0cede8e706da5bfa9ef28d40153a1c38))
* **voice:** visualize live microphone input ([fbc44ac](https://github.com/MLGBJDLW/Nexa/commit/fbc44ac9404cf659a49ac12071a12c881dfad045))


### Bug Fixes

* **chat:** collapse the turn trace only once the turn ends ([8198288](https://github.com/MLGBJDLW/Nexa/commit/8198288f67bfd1b236718f9bc9864912d37b8a87))

## [0.10.22](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.21...nexa-monorepo-v0.10.22) (2026-07-28)


### Features

* **models:** refresh local embedding and OCR options ([28b3d6e](https://github.com/MLGBJDLW/Nexa/commit/28b3d6e4612092543ab345b51996ec284172e767))
* **settings:** share provider credentials across capabilities ([98a24a3](https://github.com/MLGBJDLW/Nexa/commit/98a24a3d1e8ec859dfeb6dc5656030d68d2813cb))
* share provider credentials and refresh local retrieval models ([0fb7489](https://github.com/MLGBJDLW/Nexa/commit/0fb7489b1f20ced5c25afe43cb499133975b70be))


### Bug Fixes

* **ingest:** skip unsupported binary artifacts ([7c0419d](https://github.com/MLGBJDLW/Nexa/commit/7c0419d3bc7174fa4245001d4677472b1eb0d51a))
* **models:** harden OCR and embedding downloads ([ddbbc49](https://github.com/MLGBJDLW/Nexa/commit/ddbbc4993e4a3f3bd7edd417a60064fc8ea0d521))
* **settings:** scope shared credentials to configured endpoints ([9346352](https://github.com/MLGBJDLW/Nexa/commit/934635291f87541a18226d01daba59e3a3273a2d))

## [0.10.21](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.20...nexa-monorepo-v0.10.21) (2026-07-28)


### Features

* **providers:** add Alibaba and SiliconFlow routers ([9320f44](https://github.com/MLGBJDLW/Nexa/commit/9320f444f47fd05a8fdaf33e6a8c8a3ff1f63bed))
* **settings:** improve local models and provider routing ([0c49667](https://github.com/MLGBJDLW/Nexa/commit/0c49667d614040053d817a5dacabd64d4e6fb1a7))
* **settings:** manage local models and speech providers ([de2b450](https://github.com/MLGBJDLW/Nexa/commit/de2b450b0443f991586b70b2788d3c3511647cff))


### Bug Fixes

* **providers:** preserve Alibaba Qwen prompt caching ([8111562](https://github.com/MLGBJDLW/Nexa/commit/81115620ddbc9a36a8fa96cc4917e62497cdb97b))
* **settings:** address connector review feedback ([aa65b79](https://github.com/MLGBJDLW/Nexa/commit/aa65b798cd7146ef6778abe1b4f8900bae4d2cb3))
* **settings:** persist close-to-tray selection immediately ([6ee466f](https://github.com/MLGBJDLW/Nexa/commit/6ee466f8448f8911db2f9ea722f380e6af12b97a))
* **settings:** persist managed Whisper selection ([73d95aa](https://github.com/MLGBJDLW/Nexa/commit/73d95aa7574f0426132bca4c9282184e8147d14e))

## [0.10.20](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.19...nexa-monorepo-v0.10.20) (2026-07-28)


### Features

* **agent:** Add native Windows computer use ([fed92be](https://github.com/MLGBJDLW/Nexa/commit/fed92be0b5d03e280921f607a9391ea47e82d445))
* **chat:** Refine thinking and tool activity visuals ([394bcaf](https://github.com/MLGBJDLW/Nexa/commit/394bcafcfe3907fcaff512efff14279e337c7ba1))
* **desktop:** Add configurable tray close behavior ([7e19482](https://github.com/MLGBJDLW/Nexa/commit/7e194828549672bd9089b8bffc4d09e5cbd284ba))
* upgrade desktop controls and activity UI ([6297113](https://github.com/MLGBJDLW/Nexa/commit/62971132e04e773b0b4ab235bba89601a56afb84))


### Bug Fixes

* **ci:** Allow platform-specific computer use fields ([43f01b0](https://github.com/MLGBJDLW/Nexa/commit/43f01b0ba1d67920a8f0b5f856729f8ab5a69b07))
* **desktop:** Stabilize compact interaction views ([148f90c](https://github.com/MLGBJDLW/Nexa/commit/148f90c0e3bdfbef2094b173919472aa61202360))

## [0.10.19](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.18...nexa-monorepo-v0.10.19) (2026-07-27)


### Features

* **agent:** orchestrate Nexus subagents proactively ([59c044a](https://github.com/MLGBJDLW/Nexa/commit/59c044aff2bf8c3957807c8dd9c3054c2a4f0a96))
* **agent:** upgrade Nexus and tool reliability ([b813412](https://github.com/MLGBJDLW/Nexa/commit/b813412c760058350c9e4aea4703e179e7629369))
* **chat:** add dedicated file badge icons ([a08d3d3](https://github.com/MLGBJDLW/Nexa/commit/a08d3d352828a9b795b6b23bcd2e918370b6451e))
* **chat:** refine Nexus mode activation ([1c15cee](https://github.com/MLGBJDLW/Nexa/commit/1c15cee5533d1f4d7bab00c167eaa15e2c44cb3e))
* **tools:** add autonomous browser diagnostics ([4481276](https://github.com/MLGBJDLW/Nexa/commit/448127618bf9885fac4396f8791fa846a3e3835e))
* **tools:** standardize execution contracts ([f2b62b1](https://github.com/MLGBJDLW/Nexa/commit/f2b62b1253d822626aaf435f9d9cad739b3fb44c))


### Bug Fixes

* **llm:** normalize Gemini function call turns ([1ad018c](https://github.com/MLGBJDLW/Nexa/commit/1ad018c216ed63d58a88e52d47145becdeec54fa))
* **skills:** scan proposed resource bundles ([8be9b85](https://github.com/MLGBJDLW/Nexa/commit/8be9b85c084f3101e2a85f8d4ea66bfbb8b060b5))
* **skills:** support complete large proposals ([e28eba4](https://github.com/MLGBJDLW/Nexa/commit/e28eba431139e216ab617e81ee0b6d6e306f49f5))
* **tools:** align managed-service scheduling ([93f3217](https://github.com/MLGBJDLW/Nexa/commit/93f32179162613c8241a9d3ffc4c8f6ccc89472c))
* **tools:** improve shell and edit recovery ([3778651](https://github.com/MLGBJDLW/Nexa/commit/3778651b167e83b0c6d6562108973060354e3810))
* **tools:** manage long-running local services ([4d3c558](https://github.com/MLGBJDLW/Nexa/commit/4d3c558d5e1b113c3bc838081e2df1201ed6952e))
* **tools:** narrow server auto-promotion ([775f4f4](https://github.com/MLGBJDLW/Nexa/commit/775f4f45a61a62e46258c1a235c741996a10e997))
* **tools:** preserve CRLF in recovered edits ([a8182a2](https://github.com/MLGBJDLW/Nexa/commit/a8182a2bdfb38f318af79cbe2af71064a60bfa92))

## [0.10.18](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.17...nexa-monorepo-v0.10.18) (2026-07-26)


### Features

* **agent:** strengthen compaction and execution contract ([bfa6ed7](https://github.com/MLGBJDLW/Nexa/commit/bfa6ed7050e2e4226043b2d837e1275593847edc))
* **chat:** preserve drafts and fold completed turn traces ([f79bc1a](https://github.com/MLGBJDLW/Nexa/commit/f79bc1a4455ea2c07cc6ef6ffac3b6da29a67610))
* upgrade context, streaming, and speech workflows ([2196ce9](https://github.com/MLGBJDLW/Nexa/commit/2196ce9dfdb086ee8bd8eb5d2183d9979e51002c))
* **voice:** add fast transcription and automatic playback ([d31e469](https://github.com/MLGBJDLW/Nexa/commit/d31e469370bf45b7722ca824c3129b12ffe8cc47))


### Bug Fixes

* **chat:** keep final replies outside completed traces ([0958e6a](https://github.com/MLGBJDLW/Nexa/commit/0958e6aba6bc8a0fc56502a7c87865b686d8d0ca))
* **ci:** satisfy strict clippy checks ([166989a](https://github.com/MLGBJDLW/Nexa/commit/166989abdf943e0d90a6eb229e65fc597864887e))
* **deps:** move to patched React Router stack ([6691de6](https://github.com/MLGBJDLW/Nexa/commit/6691de653679c7f532b2f0855fc591ddcbb8495d))

## [0.10.17](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.16...nexa-monorepo-v0.10.17) (2026-07-24)


### Features

* **agent:** add verified Nexus execution mode ([bf57343](https://github.com/MLGBJDLW/Nexa/commit/bf573432a4013751a02fa6bf8aa8b26867708057))
* **chat:** refine turn navigation as thread minimap ([3f41f74](https://github.com/MLGBJDLW/Nexa/commit/3f41f74f820e1ad3d27519c01fa307526929a934))
* refine chat navigation and add TTS plus Nexus mode ([606db1f](https://github.com/MLGBJDLW/Nexa/commit/606db1f2e44aec90b681d23240d264d4ead323e1))
* **tts:** expand cloud and local speech providers ([a1ddf1b](https://github.com/MLGBJDLW/Nexa/commit/a1ddf1b8046bd0851b23c88a8ed2fdf512af0f4a))


### Bug Fixes

* **agent:** preserve standard mode during compaction ([6b56ebd](https://github.com/MLGBJDLW/Nexa/commit/6b56ebdcec6c2f32bf81b94fd2cf6c686c96a1da))

## [0.10.16](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.15...nexa-monorepo-v0.10.16) (2026-07-23)


### Features

* **chat:** improve skills and interaction controls ([977bbc9](https://github.com/MLGBJDLW/Nexa/commit/977bbc9b913b1f81bd11c470d4c95f09b755ede6))
* **chat:** Improve skills and interaction controls ([b412e02](https://github.com/MLGBJDLW/Nexa/commit/b412e02964e05028eab1e05edc27fd1213a01ae2))


### Bug Fixes

* **agent:** declare question tool in core manifest ([97cb8b1](https://github.com/MLGBJDLW/Nexa/commit/97cb8b1b31e9826296af7d895478f4c0a22676f7))

## [0.10.15](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.14...nexa-monorepo-v0.10.15) (2026-07-22)


### Features

* **agent:** add durable conversation goals ([1acc62f](https://github.com/MLGBJDLW/Nexa/commit/1acc62ffd37ca998b4bbb78f93918f710c6ed6ea))
* **chat:** support concurrent runs and goal capsule ([cac9822](https://github.com/MLGBJDLW/Nexa/commit/cac982206436d25168c1ca5e0677aca1c63facc0))
* support concurrent chats and durable goals ([9a40977](https://github.com/MLGBJDLW/Nexa/commit/9a40977bf7e650d8a266485346cc95164e80c6bc))


### Bug Fixes

* **chat:** require explicit subagent provenance ([ff4e18a](https://github.com/MLGBJDLW/Nexa/commit/ff4e18a5cafe7a13262eef19181c9040ee43b16e))

## [0.10.14](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.13...nexa-monorepo-v0.10.14) (2026-07-22)


### Features

* **chat:** make archived conversations browsable ([65557af](https://github.com/MLGBJDLW/Nexa/commit/65557af946600bf36442b560f4bdd0af7114a0b2))
* **chat:** move turn timeline to edge waveform ([32fa410](https://github.com/MLGBJDLW/Nexa/commit/32fa41075e044344e3600ec11270b81b50f72c6b))
* **chat:** split model and reasoning controls ([a42931c](https://github.com/MLGBJDLW/Nexa/commit/a42931cb3c7617f06ab61b76b163e73d985350cc))
* **models:** add Qwen 3.8 Token Plan preset ([3c5b7e4](https://github.com/MLGBJDLW/Nexa/commit/3c5b7e4b83ae1ab87786f4ee82c797968d5f6b6f))
* **models:** support latest Gemini releases ([dadf990](https://github.com/MLGBJDLW/Nexa/commit/dadf99012d7731d58afd53bbf27089a15a959751))
* refresh chat models archives and terminal integration ([390ad66](https://github.com/MLGBJDLW/Nexa/commit/390ad6648690eedc992f3471f89ced10e01c8207))
* **terminal:** connect sessions to active agents ([69f0ad2](https://github.com/MLGBJDLW/Nexa/commit/69f0ad2c2e8b7b18397cc9c4b5ad284fe70bcf7e))


### Bug Fixes

* **chat:** tolerate empty archive responses ([b505165](https://github.com/MLGBJDLW/Nexa/commit/b505165eedebf4817a30d9bf02aea6a7343c8bb2))
* **terminal:** wire workflow chat launches ([d5cfad6](https://github.com/MLGBJDLW/Nexa/commit/d5cfad6b386a6e302969c5c4119e3650e6559008))

## [0.10.13](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.12...nexa-monorepo-v0.10.13) (2026-07-21)


### Features

* **chat:** add conversation archiving ([30fcd33](https://github.com/MLGBJDLW/Nexa/commit/30fcd338c647164793cb62b4e32f0d238a973bd1))
* **chat:** add conversation archiving and fix window frame ([41015a7](https://github.com/MLGBJDLW/Nexa/commit/41015a74ed3273a39f4da516ab1e4a110d23dbac))


### Bug Fixes

* **desktop:** prevent native window frame restore ([0e13c77](https://github.com/MLGBJDLW/Nexa/commit/0e13c77e80ebcde36d2caabcb7982743d800533c))

## [0.10.12](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.11...nexa-monorepo-v0.10.12) (2026-07-21)


### Features

* **agent:** manage local service lifecycle ([1357c83](https://github.com/MLGBJDLW/Nexa/commit/1357c834229d7a9a7e223e9674b346fcb055c5f4))
* **chat:** integrate turn timeline with chat panel ([17844ea](https://github.com/MLGBJDLW/Nexa/commit/17844ea8c0810c4e5f5da6d65564a3d792ae582f))
* **chat:** show subagent progress in plan ([f6a7ee1](https://github.com/MLGBJDLW/Nexa/commit/f6a7ee131e2f55eb8ab5b347c3495bec7e218192))
* **desktop:** add themed custom window frame ([d9a8893](https://github.com/MLGBJDLW/Nexa/commit/d9a8893e49344708ce61c07a5a8e447636a7f96c))
* **desktop:** polish chat UX and harden agent runtime ([a0724a5](https://github.com/MLGBJDLW/Nexa/commit/a0724a549946f47383b2cb840f220e9f5155d5a0))


### Bug Fixes

* **agent:** harden subagent delegation lifecycle ([6eb4313](https://github.com/MLGBJDLW/Nexa/commit/6eb4313612bb3904b529f4e3e25f16cdce8b5a4e))
* **chat:** render formula-heavy Mermaid flowcharts ([efaa92b](https://github.com/MLGBJDLW/Nexa/commit/efaa92b68191c599ecad22ea135212290e2de53f))
* **chat:** show live edit diff stats ([8976cce](https://github.com/MLGBJDLW/Nexa/commit/8976cce182fb96da5d934d0ebf8e0e091e1c37d4))

## [0.10.11](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.10...nexa-monorepo-v0.10.11) (2026-07-20)


### Features

* **chat:** add per-turn timeline navigation ([4aa1b27](https://github.com/MLGBJDLW/Nexa/commit/4aa1b27d7dbabb9870eaf364c848d920932647b1))
* **chat:** add turn navigation and repair Mermaid rendering ([871fffa](https://github.com/MLGBJDLW/Nexa/commit/871fffa4ee04d8520ebdda32bf7bcd8f9026b3aa))
* **chat:** make plan capsule draggable ([22ee4d0](https://github.com/MLGBJDLW/Nexa/commit/22ee4d0354d59d08b47beb083ae1a0744ef8ef1c))


### Bug Fixes

* **chat:** harden Mermaid rendering across themes ([7ffc603](https://github.com/MLGBJDLW/Nexa/commit/7ffc603b02a7008ba8011c50785e9ec667d64145))
* **chat:** keep context indicator anchored ([d4c0a1e](https://github.com/MLGBJDLW/Nexa/commit/d4c0a1e1f03010b36dc6a3da7dfc3bf02957b977))
* **chat:** preserve Mermaid foreign-object labels ([6c56b61](https://github.com/MLGBJDLW/Nexa/commit/6c56b61ddd79354dd11311c618b2c89c61e50a83))
* **chat:** render Mermaid labels as pure SVG ([0c1e11e](https://github.com/MLGBJDLW/Nexa/commit/0c1e11e85854ba8f9067bbb0f38fd91e949aafef))
* **chat:** reserve the turn navigator gutter ([0295c56](https://github.com/MLGBJDLW/Nexa/commit/0295c5666734b681508c9369eef5530b2e2bc2fa))

## [0.10.10](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.9...nexa-monorepo-v0.10.10) (2026-07-20)


### Bug Fixes

* **release:** align Tauri JavaScript packages ([9ae5c49](https://github.com/MLGBJDLW/Nexa/commit/9ae5c49cdd990ca949406aaf035a37437dbe7fc9))
* **release:** align Tauri JavaScript packages ([a18a410](https://github.com/MLGBJDLW/Nexa/commit/a18a410fa672b14a0a0c0258920a58b31412fe07))

## [0.10.9](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.8...nexa-monorepo-v0.10.9) (2026-07-20)


### Features

* **app:** expand AI capabilities and add Dream theme ([da598b4](https://github.com/MLGBJDLW/Nexa/commit/da598b4ad9cdb14f3316219f8c3468ce1beb6c66))


### Bug Fixes

* **ci:** align Tauri framework versions ([fd2c322](https://github.com/MLGBJDLW/Nexa/commit/fd2c3228a6724a9b42e5ab4cdb08ba94d56e1484))
* **ci:** build frontend before desktop check ([39a8317](https://github.com/MLGBJDLW/Nexa/commit/39a83174b645658d534d539a04a6ba1240e552ce))
* **ci:** install Tauri D-Bus headers ([5ea256f](https://github.com/MLGBJDLW/Nexa/commit/5ea256f78d885a4c7202af175fc77c1e07c057f2))
* **security:** harden dependencies and architecture ([cd7c197](https://github.com/MLGBJDLW/Nexa/commit/cd7c197969a75d257947f37fc2e49b0bea349ac1))

## [0.10.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.7...nexa-monorepo-v0.10.8) (2026-07-17)


### Bug Fixes

* **chat:** hide completed steering controls ([f8e8b83](https://github.com/MLGBJDLW/Nexa/commit/f8e8b832490ce456e3b4e082d017e61dbc63c38f))
* **chat:** restore automatic title updates ([eba6e4c](https://github.com/MLGBJDLW/Nexa/commit/eba6e4c27abb4dbf3e4d4fd634dc1a16f42c9521))
* **chat:** stabilize steering, plan animation, and auto titles ([e1badfd](https://github.com/MLGBJDLW/Nexa/commit/e1badfd1b278d1e5d01d0cf36bd2637bbf2b951b))


### Performance Improvements

* **chat:** smooth plan capsule transitions ([e64e376](https://github.com/MLGBJDLW/Nexa/commit/e64e376ad07bb9358867b8865a8d6a7ca37442a9))

## [0.10.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.6...nexa-monorepo-v0.10.7) (2026-07-14)


### Features

* **chat:** add draggable goal-aware context HUD ([27fda83](https://github.com/MLGBJDLW/Nexa/commit/27fda8304c53c03c333a99174d1a26baedad9057))
* **desktop:** improve chat goals and interface responsiveness ([0f90945](https://github.com/MLGBJDLW/Nexa/commit/0f90945d877a854a4ee10c670bf45d13b1d6a497))


### Bug Fixes

* **chat:** keep Mermaid timelines readable ([0af747e](https://github.com/MLGBJDLW/Nexa/commit/0af747e4a2c6f35988d4d152b59f8be53edfe079))
* **knowledge:** align topic graph icons ([a9defff](https://github.com/MLGBJDLW/Nexa/commit/a9defff9dd42d3fd5cc28c6d7cb7dabceb9a9250))
* **settings:** show the MiniMax provider logo ([8f065af](https://github.com/MLGBJDLW/Nexa/commit/8f065afd9427c7ed1b7b4f02e4dd2264591b1069))


### Performance Improvements

* **settings:** move model probes off UI thread ([a37fc1a](https://github.com/MLGBJDLW/Nexa/commit/a37fc1a683e1f62618b6707c10ed605bd6f3541f))

## [0.10.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.5...nexa-monorepo-v0.10.6) (2026-07-14)


### Features

* **chat:** refine plan and attachment previews ([0e60589](https://github.com/MLGBJDLW/Nexa/commit/0e60589a1ca92b3839d9493c1f9ef013ef0ce047))
* **providers:** refresh shared model catalog ([5f5feda](https://github.com/MLGBJDLW/Nexa/commit/5f5feda7dd6813d0516bfc2156b0c10e0a70a718))
* refresh providers and improve chat UI ([079e34c](https://github.com/MLGBJDLW/Nexa/commit/079e34c3f5d4f44efc879db75de115e5291b10d7))


### Bug Fixes

* **chat:** hide internal trace status noise ([1a707e1](https://github.com/MLGBJDLW/Nexa/commit/1a707e1f0d3190bf6c6059a80991bf3f3db6f29b))
* **chat:** show cache hit rates to one decimal ([23c2e84](https://github.com/MLGBJDLW/Nexa/commit/23c2e84857a28c1bf36b1e5783d577605038a21d))

## [0.10.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.4...nexa-monorepo-v0.10.5) (2026-07-10)


### Features

* **chat:** improve telemetry and prompt cache stability ([6ef5685](https://github.com/MLGBJDLW/Nexa/commit/6ef5685f42bdaa0123cbc35db19c36d0a9a0692d))
* **chat:** redesign context usage HUD ([190f1af](https://github.com/MLGBJDLW/Nexa/commit/190f1afc6aa80ae2c73b39f0f50c7cb0a5d72d0b))


### Bug Fixes

* **chat:** compact tool card running state ([b84b8b1](https://github.com/MLGBJDLW/Nexa/commit/b84b8b11b5469ae043b53c4718a79ccdacbf1d91))
* **ci:** satisfy Rust 1.97 clippy ([664bf7a](https://github.com/MLGBJDLW/Nexa/commit/664bf7ac1d34e8bfd3a90a6bef1887cce7c8222c))


### Performance Improvements

* **core:** stabilize bounded prompt cache prefixes ([8bf464d](https://github.com/MLGBJDLW/Nexa/commit/8bf464daf0fd04619f41714d5cbfa91cb25c313f))

## [0.10.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.3...nexa-monorepo-v0.10.4) (2026-07-07)


### Bug Fixes

* **chat:** add edge glow for running tool cards ([2af6c65](https://github.com/MLGBJDLW/Nexa/commit/2af6c653873b08d13e11049293e73ea0a49d341f))
* **chat:** align provider cache usage and runtime UX ([d8d2e24](https://github.com/MLGBJDLW/Nexa/commit/d8d2e2453f12e1e143fe5dd92d7587ab658d211d))
* **chat:** prefer provider cache tokens in HUD ([aacba3f](https://github.com/MLGBJDLW/Nexa/commit/aacba3f55398efbcab845db856cc1ef83da01338))
* **chat:** require absolute file badge paths ([babfc8e](https://github.com/MLGBJDLW/Nexa/commit/babfc8e03ad336878683cb068737cda76e496860))
* **core:** infer provider cache miss tokens ([1891eb3](https://github.com/MLGBJDLW/Nexa/commit/1891eb319dc892e46bb8b8f9f01941946589117a))

## [0.10.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.2...nexa-monorepo-v0.10.3) (2026-07-02)


### Bug Fixes

* **desktop:** stabilize chat runtime UX ([26c6e7d](https://github.com/MLGBJDLW/Nexa/commit/26c6e7dae99b9b5a23e8bcb83c2941910c73e5aa))
* **desktop:** stabilize chat runtime UX ([a23ed37](https://github.com/MLGBJDLW/Nexa/commit/a23ed37552e0ea99c99edede35ceb620728587e2))

## [0.10.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.1...nexa-monorepo-v0.10.2) (2026-07-01)


### Bug Fixes

* apply cargo fmt to streaming.rs ([9dac5fa](https://github.com/MLGBJDLW/Nexa/commit/9dac5fa3493ea33ef883cdc5587795ea9576d054))
* rustfmt formatting in streaming.rs ([5542f41](https://github.com/MLGBJDLW/Nexa/commit/5542f41854cbbd514b60c0a01ef953079bba8706))

## [0.10.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.10.0...nexa-monorepo-v0.10.1) (2026-07-01)


### Bug Fixes

* Replace custom model glyph with ProviderIcon and harden SSE prompt token deserialization ([d9ebeac](https://github.com/MLGBJDLW/Nexa/commit/d9ebeacd0c932750eff81ebc32580e425441950b))

## [0.10.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.17...nexa-monorepo-v0.10.0) (2026-06-30)


### ⚠ BREAKING CHANGES

* **desktop:** Add embedded terminal dock

### Features

* **desktop:** Add embedded terminal dock ([233c35a](https://github.com/MLGBJDLW/Nexa/commit/233c35a261af2c67c136c9e42387e3d6706d6326))


### Bug Fixes

* **desktop:** polish embedded chat controls ([6983b4c](https://github.com/MLGBJDLW/Nexa/commit/6983b4c4a50de644c61464c9cb9a27389830b290))
* **desktop:** polish embedded chat controls ([761613c](https://github.com/MLGBJDLW/Nexa/commit/761613cf259547fa46682bd314f892ea08eda472))
* **desktop:** Stabilize tool card titles and chat HUD ([ee61268](https://github.com/MLGBJDLW/Nexa/commit/ee61268079566325b6f279b1a75ceffccfcdc811))
* **desktop:** Stabilize tool card titles and chat HUD ([d0a8213](https://github.com/MLGBJDLW/Nexa/commit/d0a8213b372172a199779cc3490df76f0592cb06))

## [0.9.17](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.16...nexa-monorepo-v0.9.17) (2026-06-30)


### Bug Fixes

* **release:** enforce conventional commit subjects ([14ddc29](https://github.com/MLGBJDLW/Nexa/commit/14ddc291d3db5707b44fac88629e4fbf08eb84ae))

## [0.9.16](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.15...nexa-monorepo-v0.9.16) (2026-06-26)


### Bug Fixes

* animate tool card diff stats ([4f3c6fd](https://github.com/MLGBJDLW/Nexa/commit/4f3c6fd085aa6822186ba069de487e19e985ebeb))
* polish tool cards and plan mode ([10b55a0](https://github.com/MLGBJDLW/Nexa/commit/10b55a04dff8148c3de287dbdf3d7bd133db72fb))
* remove gitee release sync and stabilize agent UI ([d5d2933](https://github.com/MLGBJDLW/Nexa/commit/d5d293336a6171f90d6f46e30ce99e3ef6001394))
* remove Gitee release sync and stabilize agent UI ([7cb6360](https://github.com/MLGBJDLW/Nexa/commit/7cb63606a4e8cae41cad2fa1963071417676a6c9))
* show live file change stats in tool cards ([476dd2c](https://github.com/MLGBJDLW/Nexa/commit/476dd2ce2d1ee32b59d97daf3492fc867f22a00f))
* shrink short user message bubbles ([a163b83](https://github.com/MLGBJDLW/Nexa/commit/a163b83099efd2388287a1d495c00726531674af))
* **tools:** Clarify grep search match modes ([8d9f202](https://github.com/MLGBJDLW/Nexa/commit/8d9f20236ed38ce95848e3c7eb0d4ad504fc5ccc))
* **tools:** Clarify grep search match modes ([f39f4bd](https://github.com/MLGBJDLW/Nexa/commit/f39f4bd9d82bea3644b0a2c23d68576104ff28bb))

## [0.9.15](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.14...nexa-monorepo-v0.9.15) (2026-06-26)


### Bug Fixes

* show diff stats on tool cards ([9be5d93](https://github.com/MLGBJDLW/Nexa/commit/9be5d93accb523ea2ec79562b93984c24fa5070f))
* show live file diffs in tool cards ([50f4f6e](https://github.com/MLGBJDLW/Nexa/commit/50f4f6eee2422bf22f1e58542ee768d6099fc697))

## [0.9.14](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.13...nexa-monorepo-v0.9.14) (2026-06-24)


### Bug Fixes

* add actions: write to publish job permissions to allow workflow dispatch ([716fb6f](https://github.com/MLGBJDLW/Nexa/commit/716fb6f9b529e7bc50aab7d1c2175eb742adca92))

## [0.9.13](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.12...nexa-monorepo-v0.9.13) (2026-06-24)


### Bug Fixes

* allow release workflow to dispatch actions ([48a8b2a](https://github.com/MLGBJDLW/Nexa/commit/48a8b2a39b6000479c8c44c4f4dd50d79052b99b))

## [0.9.12](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.11...nexa-monorepo-v0.9.12) (2026-06-24)


### Features

* **agent:** stream semantic previews from partial tool JSON ([831c76a](https://github.com/MLGBJDLW/Nexa/commit/831c76a67ab0e547c018277b459e2f8bbdb547fc))
* **files:** add resumable append mode with byte preconditions ([645e852](https://github.com/MLGBJDLW/Nexa/commit/645e8528366f125f097f277bb6bb8ac68499b312))


### Bug Fixes

* apply rustfmt formatting to fix CI check ([7760f11](https://github.com/MLGBJDLW/Nexa/commit/7760f1104fe29ccc6b3352460d2c9f76a7f2c64d))
* **streaming:** preserve canonical preparing tool runs ([37b32be](https://github.com/MLGBJDLW/Nexa/commit/37b32be9f008ff0e7db5704b4941ac937e372b00))

## [0.9.11](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.10...nexa-monorepo-v0.9.11) (2026-06-22)


### Features

* **desktop:** Add selectable update sources ([d03262c](https://github.com/MLGBJDLW/Nexa/commit/d03262c9f8bb2b0e065c2f1bcb71a9d882624ca3))
* **desktop:** Add selectable update sources ([a68a240](https://github.com/MLGBJDLW/Nexa/commit/a68a2408270a1e7c4a807d4507f95519d82eec2f))
* **workflows:** Add recorded workflow replay ([e3559cf](https://github.com/MLGBJDLW/Nexa/commit/e3559cff0401b12d29b3b2efddc98e22b5f9742a))
* **workflows:** Add recorded workflow replay ([dabefde](https://github.com/MLGBJDLW/Nexa/commit/dabefde1abb487f0c8c11b4e34cd09b019b5f180))


### Bug Fixes

* **agent:** Prefer grep search for codebase browsing ([8b0e63f](https://github.com/MLGBJDLW/Nexa/commit/8b0e63fb9cc48180d109f9974c274b71572c284c))
* **agent:** Prefer grep search for codebase browsing ([98959fb](https://github.com/MLGBJDLW/Nexa/commit/98959fbf3a027dfdf71401750c29ee72efefbeb4))

## [0.9.10](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.9...nexa-monorepo-v0.9.10) (2026-06-17)


### Features

* **chat:** Add programmer persona and goal status ([54b5cf5](https://github.com/MLGBJDLW/Nexa/commit/54b5cf5cd1635fd55f471d8c806c94b380062b65))
* **chat:** Add programmer persona and goal status ([157d5fb](https://github.com/MLGBJDLW/Nexa/commit/157d5fbfdef10dd487c8f34e7b69c0f09eccbaf0))
* **knowledge:** upgrade graph forging ([02ebeb8](https://github.com/MLGBJDLW/Nexa/commit/02ebeb87de7c95cf1e9552afd9fbb02567e7e845))
* **knowledge:** upgrade graph forging ([f4d900e](https://github.com/MLGBJDLW/Nexa/commit/f4d900e6cdd955199bc37fdc6b341bd6cd185b00))

## [0.9.9](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.8...nexa-monorepo-v0.9.9) (2026-06-17)


### Bug Fixes

* **ci:** align default config test with unlimited iterations ([ad819cd](https://github.com/MLGBJDLW/Nexa/commit/ad819cd85c5dfc9004cf169d5d0eb97c315fd57d))
* **ci:** pass rustfmt check in desktop agent session ([3bd3329](https://github.com/MLGBJDLW/Nexa/commit/3bd3329f2fe4882bdfdfd67b40adb839465f50e8))
* **ci:** pass rustfmt check in desktop agent session ([7d4caa7](https://github.com/MLGBJDLW/Nexa/commit/7d4caa75222faee1028c4529d00caf2746a7b223))
* **ci:** restore default max_iterations cap ([e4ed399](https://github.com/MLGBJDLW/Nexa/commit/e4ed3994060a003c920a969d7505393a7d42c622))

## [0.9.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.7...nexa-monorepo-v0.9.8) (2026-06-12)


### Bug Fixes

* apply rustfmt to restore CI ([e5cc421](https://github.com/MLGBJDLW/Nexa/commit/e5cc421f81f6356758885d26ad633757ff0f9ece))
* apply rustfmt to restore CI ([b4d5477](https://github.com/MLGBJDLW/Nexa/commit/b4d5477bf588384c1eaf42224b5b0ce5f76bb335))
* **chat:** Gemini streaming UTF-8 handling and steering timeline placement ([ab7746e](https://github.com/MLGBJDLW/Nexa/commit/ab7746e17fb5e6e74176e5833385407e1149bfab))

## [0.9.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.6...nexa-monorepo-v0.9.7) (2026-06-11)


### Features

* **providers:** Update model catalog ([7f0543a](https://github.com/MLGBJDLW/Nexa/commit/7f0543affd1dea2724232c84804543b43054b435))
* **providers:** Update model catalog ([7e275b3](https://github.com/MLGBJDLW/Nexa/commit/7e275b3fea4d559a51c2597f9ca71e19a27db9c7))


### Bug Fixes

* harden OCR fallback, image paste, and CI badge ([dd2b8a9](https://github.com/MLGBJDLW/Nexa/commit/dd2b8a9cde04a01f25953f002fcc8f3f258a8d15))
* Harden OCR fallback, image paste, and CI badge ([3ecf702](https://github.com/MLGBJDLW/Nexa/commit/3ecf70281b3ce8354b0b4ad22ef7c120cffd4ee8))

## [0.9.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.5...nexa-monorepo-v0.9.6) (2026-06-11)


### Bug Fixes

* **chat:** add steering trace event type ([27e3bcb](https://github.com/MLGBJDLW/Nexa/commit/27e3bcb3307e31718a5231e9b6b7e9f8052f0a09))
* **chat:** keep live steering messages at current turn position ([fa98a45](https://github.com/MLGBJDLW/Nexa/commit/fa98a453142f8910e08244308ae1dcb3417ef74a))
* **chat:** keep stream protocol unchanged ([680c985](https://github.com/MLGBJDLW/Nexa/commit/680c985a7f1e7ecc2f24589b3faed214d1f3bdfb))
* **chat:** project live steering messages separately ([5f9a9ce](https://github.com/MLGBJDLW/Nexa/commit/5f9a9ce97536f3f56505738fff6c0732b83d4198))
* **chat:** project live steering messages separately ([72674eb](https://github.com/MLGBJDLW/Nexa/commit/72674ebc37b01fe9e17fd913baf5b824fb30ea7f))
* **chat:** render live steering after current trace ([48230fc](https://github.com/MLGBJDLW/Nexa/commit/48230fc0caf7cdc9f8e0df10fb75fe781a6aaea0))
* **chat:** render optimistic steering after live trace ([02286b7](https://github.com/MLGBJDLW/Nexa/commit/02286b71f20646ff6167faf85a4cbe386c667455))

## [0.9.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.4...nexa-monorepo-v0.9.5) (2026-06-11)


### Bug Fixes

* **chat:** keep prior replies visible during live thinking ([222a6f8](https://github.com/MLGBJDLW/Nexa/commit/222a6f81a098ea93bc123c10801108af25181caf))
* **chat:** preserve visible trace during streaming ([30dd1d8](https://github.com/MLGBJDLW/Nexa/commit/30dd1d84d3c431ac0ca74eb6f54252f871ebf2d4))
* **chat:** preserve visible trace while rounds exist ([ed0512b](https://github.com/MLGBJDLW/Nexa/commit/ed0512bfba1e5f0535cb6749dc8d2c20ad2452c8))
* **chat:** route messages through stable streaming projection ([78449ed](https://github.com/MLGBJDLW/Nexa/commit/78449ed56f6e83a2a9fb27df7a3dd2aae1dbbe8b))

## [0.9.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.3...nexa-monorepo-v0.9.4) (2026-06-11)


### Bug Fixes

* **chat:** Preserve pre-reset transcript and improve timeline streaming/merge behaviour ([bf7f575](https://github.com/MLGBJDLW/Nexa/commit/bf7f575c74973cf026fd99ef028e08703de744f8))

## [0.9.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.2...nexa-monorepo-v0.9.3) (2026-06-11)


### Bug Fixes

* **chat:** Preserve live trace on stream reset and merge adjacent thinking sections ([8d76e68](https://github.com/MLGBJDLW/Nexa/commit/8d76e68494933f83b72175d2e6c1a4eff485b3a8))

## [0.9.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.1...nexa-monorepo-v0.9.2) (2026-06-10)


### Bug Fixes

* **release,ocr:** publish reduced artifacts and validate OCR models ([5a5130a](https://github.com/MLGBJDLW/Nexa/commit/5a5130adb78fdfb4aeb2947c8e872f017e748c4c))
* require only Windows and Linux updater bundles while treating macOS updater output as optional, switch OCR downloads to maintained ONNX/dictionary sources, reject invalid cached downloads, and avoid failing on a bad optional cls model. ([5a5130a](https://github.com/MLGBJDLW/Nexa/commit/5a5130adb78fdfb4aeb2947c8e872f017e748c4c))

## [0.9.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.9.0...nexa-monorepo-v0.9.1) (2026-06-09)


### Features

* **skills:** strengthen fiction writing quality gate ([6b63fae](https://github.com/MLGBJDLW/Nexa/commit/6b63fae94a540fd44b2ba516270b1c46590d9e3f))


### Bug Fixes

* **app:** improve mermaid privacy docs and bundles ([238e4be](https://github.com/MLGBJDLW/Nexa/commit/238e4bec56a9f8184eedd5e6a60043df3600f59b))
* **app:** improve mermaid privacy docs and bundles ([43b78dd](https://github.com/MLGBJDLW/Nexa/commit/43b78ddcd2e6b4fea646ebcadba01ab5bdef311e))
* **chat:** stabilize running state and retry actions ([9ce87d0](https://github.com/MLGBJDLW/Nexa/commit/9ce87d06224b449d8cb9ad8e5fde0cf3a82d51ef))
* **ui:** add chat input history and package host i18n ([d1563dd](https://github.com/MLGBJDLW/Nexa/commit/d1563dd5fdda5d926a4779bef37d5907699c8f53))

## [0.9.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.8.8...nexa-monorepo-v0.9.0) (2026-06-08)


### ⚠ BREAKING CHANGES

* upgrade dreaming system

### Features

* upgrade dreaming system ([638d6bb](https://github.com/MLGBJDLW/Nexa/commit/638d6bb004ea37d75a199221bc0bf469a19ddf44))
* **web-search:** render JavaScript-heavy fetches ([6206198](https://github.com/MLGBJDLW/Nexa/commit/62061980469d603e7d0e0e3e2e3ac842378d4aa6))

## [0.8.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.8.7...nexa-monorepo-v0.8.8) (2026-06-05)


### Bug Fixes

* **docs:** remove historical notes section from documentation ([6fc39b9](https://github.com/MLGBJDLW/Nexa/commit/6fc39b93ea1d21c9d5a02623669e49184871dff7))
* **docs:** remove historical notes section from documentation ([a4d8005](https://github.com/MLGBJDLW/Nexa/commit/a4d80050be4ab4b2b516c6ef8a8c6383c30f7f91))

## [0.8.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.8.6...nexa-monorepo-v0.8.7) (2026-06-05)


### Features

* **chat:** add hierarchical model picker ([03a3a39](https://github.com/MLGBJDLW/Nexa/commit/03a3a39eeb48c9937e9e89fd4c89f89759c10c85))
* **chat:** add hierarchical model picker ([09d9bd5](https://github.com/MLGBJDLW/Nexa/commit/09d9bd5e30538084ea3b954ec748578f6c027f81))

## [0.8.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.8.5...nexa-monorepo-v0.8.6) (2026-06-05)


### Bug Fixes

* **agent:** preserve llm prompt cache continuity ([643c00f](https://github.com/MLGBJDLW/Nexa/commit/643c00f276780133f6e753bf9455170e0a8ef0d7))
* **agent:** stabilize llm prompt cache architecture ([4d30230](https://github.com/MLGBJDLW/Nexa/commit/4d302309f8def26a8589a7cf18d7b90501dbb1c9))

## [0.8.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.8.4...nexa-monorepo-v0.8.5) (2026-06-04)


### Features

* **agent:** add runtime architecture foundation ([5f3524e](https://github.com/MLGBJDLW/Nexa/commit/5f3524e0806f9041f2bda29ab6813dc82191a02d))
* **agent:** deepen task orchestration architecture ([26c23eb](https://github.com/MLGBJDLW/Nexa/commit/26c23ebca9a6b4e970628c5ad1b01de46caeaaf0))


### Bug Fixes

* **agent:** preserve DeepSeek prompt cache prefix ([883dbb3](https://github.com/MLGBJDLW/Nexa/commit/883dbb3a41850c2839d28765d53b93264742cfb8))
* **agent:** stabilize prefix cache layout ([79be184](https://github.com/MLGBJDLW/Nexa/commit/79be184cc89f2f3b0f5ac19219b4c507b0382ff8))
* **ci:** satisfy clippy lints ([79805ea](https://github.com/MLGBJDLW/Nexa/commit/79805eafa231162be4e8aebc6927363ef47202c4))

## [0.8.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.8.3...nexa-monorepo-v0.8.4) (2026-06-02)


### Features

* **anthropic:** add Claude Opus 4.8 support ([061453d](https://github.com/MLGBJDLW/Nexa/commit/061453dff94e83599c5a98947b01a5c56c56e094))


### Bug Fixes

* **agent:** stabilize DeepSeek prompt caching ([5941e71](https://github.com/MLGBJDLW/Nexa/commit/5941e71e8cea49a80ab164db3447f8c64b606ee0))
* **chat:** prevent mode toggle overlapping input ([7ce6f4b](https://github.com/MLGBJDLW/Nexa/commit/7ce6f4b19bf74a8f1605115c457f100047d0640a))
* **ci:** keep checks deterministic ([2276b08](https://github.com/MLGBJDLW/Nexa/commit/2276b0867655245a14980c9a46f7328bc5c9b7da))
* **llm:** stabilize provider prompt caching ([afc966c](https://github.com/MLGBJDLW/Nexa/commit/afc966c8402a2eea3e88babb0a510459865361d7))

## [0.8.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.8.2...nexa-monorepo-v0.8.3) (2026-05-28)


### Features

* **agent:** add OCR tool and Qwen thinking support ([72f63ee](https://github.com/MLGBJDLW/Nexa/commit/72f63eec83e762c1b0bcaeacbb8894067329884f))
* **agent:** add read-only plan mode ([35732ba](https://github.com/MLGBJDLW/Nexa/commit/35732bae5af85faca07358b2d9b8af30dd225eba))
* **agent:** add read-only plan mode ([67b26c4](https://github.com/MLGBJDLW/Nexa/commit/67b26c446c5149f6c6842b231ffc42ac19a522d1))
* **agent:** harden long-running task resilience ([0fd18c8](https://github.com/MLGBJDLW/Nexa/commit/0fd18c8fe8448a3b8b3ee82db42465de0553cc07))


### Bug Fixes

* **agent:** stabilize hidden tools and previews ([1ffb334](https://github.com/MLGBJDLW/Nexa/commit/1ffb334abd31ccb9328b46fbc1c89cb34141f234))
* **desktop:** auto-select tauri dev port ([7ba2f9e](https://github.com/MLGBJDLW/Nexa/commit/7ba2f9e8d90610b970f9950528b72acc996dce4b))
* **i18n:** localize remaining desktop UI copy ([3139e2e](https://github.com/MLGBJDLW/Nexa/commit/3139e2eef3ca17701d30e2d59a2d2d269566b9a2))
* **knowledge:** rework edge pulse as comet shape ([928278a](https://github.com/MLGBJDLW/Nexa/commit/928278a946ab683bd2a05b1392acb032c781a58c))

## [0.8.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.8.1...nexa-monorepo-v0.8.2) (2026-05-27)


### Bug Fixes

* **agent:** keep tool search discoverable ([16e4660](https://github.com/MLGBJDLW/Nexa/commit/16e466007cc4c3f7cd43299f3ef5a2f87f031ea2))
* **agent:** stabilize prompt cache inputs ([a144acd](https://github.com/MLGBJDLW/Nexa/commit/a144acd9e7e91ab4ad04affaef598eb6f889dbc4))
* **chat:** preserve input drafts across navigation ([ede5eb9](https://github.com/MLGBJDLW/Nexa/commit/ede5eb9b38c680d0a24ab4c86176b66d22a3c2cd))
* **core:** restore knowledge archive indexing ([426cd6d](https://github.com/MLGBJDLW/Nexa/commit/426cd6dd9d84191e10260228b67beacc970964d7))

## [0.8.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.8.0...nexa-monorepo-v0.8.1) (2026-05-26)


### Features

* **app:** update chat and workflow surfaces ([20c663d](https://github.com/MLGBJDLW/Nexa/commit/20c663dc70bca167dbeb3a655d3a3f6fca23b58d))
* **ecosystem:** add capability package catalog ([7aed04d](https://github.com/MLGBJDLW/Nexa/commit/7aed04d7ed0f0d25729e322592f03b20fabe62bc))


### Bug Fixes

* **chat:** refine session controls layout ([0f5b2d3](https://github.com/MLGBJDLW/Nexa/commit/0f5b2d3a923d8ea4c4c4a6c86da6c42c2e926387))
* **chat:** refine session controls layout ([820f090](https://github.com/MLGBJDLW/Nexa/commit/820f0907b80f07782cde799268fb9821158a5b28))
* **core:** satisfy web search clippy lint ([de28411](https://github.com/MLGBJDLW/Nexa/commit/de28411cbb03769f88efcbb70c2e402f303f0ec4))

## [0.8.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.7.6...nexa-monorepo-v0.8.0) (2026-05-25)


### ⚠ BREAKING CHANGES

* add slash command palette

### Features

* add slash command palette ([859974c](https://github.com/MLGBJDLW/Nexa/commit/859974c0e83ab8bd7f54cf71767e03bea970e95e))
* **agent:** add deferred tool discovery ([28cd8fc](https://github.com/MLGBJDLW/Nexa/commit/28cd8fc8d8b8f1c1acdc838ef546197cc8fbd667))
* **chat:** support latex and richer badges ([0e67235](https://github.com/MLGBJDLW/Nexa/commit/0e672356d715ba8ef8ae064bade99fa24ae9619c))
* **settings:** add OpenRouter and persona skill controls ([635a1bd](https://github.com/MLGBJDLW/Nexa/commit/635a1bd0c9621656631fafc957455fa0bd3ce95e))


### Bug Fixes

* satisfy CI clippy lints ([4d31649](https://github.com/MLGBJDLW/Nexa/commit/4d31649da19706deab5f372378e212ffe4bb3ef9))

## [0.7.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.7.5...nexa-monorepo-v0.7.6) (2026-05-24)


### Bug Fixes

* **chat:** improve compact feedback and context refresh ([878030a](https://github.com/MLGBJDLW/Nexa/commit/878030a7a3ff9938b6ebf1f927ed984110fea9d2))
* **chat:** improve compact feedback and context refresh ([4f74fbd](https://github.com/MLGBJDLW/Nexa/commit/4f74fbd7a42eb9b3b7efa8cd99c6f1024b69de0b))

## [0.7.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.7.4...nexa-monorepo-v0.7.5) (2026-05-24)


### Features

* **agent:** add persona switching and context breakdown ([596f1a3](https://github.com/MLGBJDLW/Nexa/commit/596f1a366f4f58eced4ddf861aeefb451474c674))
* **agent:** add usable memory tools ([656f782](https://github.com/MLGBJDLW/Nexa/commit/656f7828e48d7c62b9cbae8e9d251e1ea8ab72ea))
* **agent:** auto-load matching skills ([93be607](https://github.com/MLGBJDLW/Nexa/commit/93be607d7059b73812fc7bd096bf8a3a3825ed35))
* **agent:** improve prompt cache stability ([3e2c9c2](https://github.com/MLGBJDLW/Nexa/commit/3e2c9c2e59f43c31300374a3708375032f476fe0))


### Bug Fixes

* **chat:** simplify thinking status UI ([fa140d0](https://github.com/MLGBJDLW/Nexa/commit/fa140d0a39bb8194e04c21b6570bf79c1d0902ea))

## [0.7.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.7.3...nexa-monorepo-v0.7.4) (2026-05-23)


### Features

* **chat:** add thinking mood accents ([37a0c26](https://github.com/MLGBJDLW/Nexa/commit/37a0c267b0bad247933c46fd7b5d024428b7273b))
* **chat:** improve context budget visibility ([b682bed](https://github.com/MLGBJDLW/Nexa/commit/b682bed11923ecd2fd222684fc5ccd5d38daf86c))
* **chat:** surface turn skills in chat ([144702d](https://github.com/MLGBJDLW/Nexa/commit/144702dcf53f9374f56e198395c4e1a0647d342a))


### Bug Fixes

* **agent:** relax restrictive runtime limits ([f0ea143](https://github.com/MLGBJDLW/Nexa/commit/f0ea1434cd8ae9d17110c3c58d565e46b23dad3f))
* **chat:** improve tool traces and skill loading ([7d1905f](https://github.com/MLGBJDLW/Nexa/commit/7d1905f3ef3c1c7e897ee07ef284e27782b669e5))
* **streaming:** remove hidden timeout limits ([cb48256](https://github.com/MLGBJDLW/Nexa/commit/cb48256c6a444ae7afe4c13ca853d09bd622813f))

## [0.7.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.7.2...nexa-monorepo-v0.7.3) (2026-05-23)


### Bug Fixes

* **skills:** surface selected skills in chat trace ([b2a7541](https://github.com/MLGBJDLW/Nexa/commit/b2a754170494e500bac7dc0bbea0b28cada7e032))
* **skills:** surface selected skills in chat trace ([1e7304b](https://github.com/MLGBJDLW/Nexa/commit/1e7304b2eab34751c074fcdf6960e80a4441dbc9))

## [0.7.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.7.1...nexa-monorepo-v0.7.2) (2026-05-22)


### Features

* **chat:** improve tool call and skill trace UI ([b446b28](https://github.com/MLGBJDLW/Nexa/commit/b446b28fdafc5bbc0cc697b1ebd55d4debe6bfa5))
* **chat:** improve tool call and skill trace UI ([e52705f](https://github.com/MLGBJDLW/Nexa/commit/e52705f12bc247b8acb768cb249c54533de6e89a))

## [0.7.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.7.0...nexa-monorepo-v0.7.1) (2026-05-22)


### Features

* **knowledge:** add graph-guided retrieval pipeline ([773b479](https://github.com/MLGBJDLW/Nexa/commit/773b4798a19d89545a4aad0f4fec758de24565b7))
* **knowledge:** improve graph exploration view ([13b6874](https://github.com/MLGBJDLW/Nexa/commit/13b687439825fc440feb28d69c80226dd5a4a37f))
* **skills:** deepen fiction writing resources ([104a520](https://github.com/MLGBJDLW/Nexa/commit/104a52026774e56c3dcf8ed641e2f2930700f63b))

## [0.7.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.6.11...nexa-monorepo-v0.7.0) (2026-05-21)


### ⚠ BREAKING CHANGES

* deepen knowledge graph agent workflow
* The knowledge map tab now uses the new relationship graph experience and graph data contract.

### Features

* add knowledge graph relationship bundles ([27c7181](https://github.com/MLGBJDLW/Nexa/commit/27c71815b979d6e7fd8b1145137c962372fa0235))
* add knowledge relationship graph ([2bee23d](https://github.com/MLGBJDLW/Nexa/commit/2bee23db4e504ec8fa5e2caa3ff28af42633ea81))
* deepen knowledge graph agent workflow ([b5146a8](https://github.com/MLGBJDLW/Nexa/commit/b5146a8b8e09edc3439061d3704bdf8b21e05ab5))


### Bug Fixes

* restore graph data for legacy knowledge entities ([1cfb286](https://github.com/MLGBJDLW/Nexa/commit/1cfb286d5adc3119b0fa23399e475b88120920ac))

## [0.6.11](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.6.10...nexa-monorepo-v0.6.11) (2026-05-21)


### Features

* **core:** add AnySearch web search provider ([2eb494f](https://github.com/MLGBJDLW/Nexa/commit/2eb494f2585852e58ba07a2d86224bffd41c3ddf))


### Bug Fixes

* **core:** enforce web search provider priority ([c9f3f52](https://github.com/MLGBJDLW/Nexa/commit/c9f3f52f45787472952dca78466887166df823a7))

## [0.6.10](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.6.9...nexa-monorepo-v0.6.10) (2026-05-20)


### Features

* **agent:** add workflow automation workbench ([3ee41c9](https://github.com/MLGBJDLW/Nexa/commit/3ee41c9c744e7d6e2fac2363e237826e5d18501a))
* **core:** add web research profiles and context pack ([896943c](https://github.com/MLGBJDLW/Nexa/commit/896943ca0ed057528ea896e637603589e6b2ec87))
* **core:** harden native web search resilience ([dedf77e](https://github.com/MLGBJDLW/Nexa/commit/dedf77efb646fcb54dbfb95c20099ed18cd60b33))
* **core:** support configurable web search providers ([ee59bbb](https://github.com/MLGBJDLW/Nexa/commit/ee59bbbaec15a1454f6d5b9247cb7edb851f013e))


### Bug Fixes

* **chat:** show generated images before saving ([067aa97](https://github.com/MLGBJDLW/Nexa/commit/067aa97e830f0ae1593bd49df4c14afe42d1a4d8))
* **desktop:** localize workflow workbench ([8a3c663](https://github.com/MLGBJDLW/Nexa/commit/8a3c6634b2e41f81b36716b26aee94f0456bfb62))

## [0.6.9](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.6.8...nexa-monorepo-v0.6.9) (2026-05-19)


### Features

* **agent:** improve visual workflows and skill learning ([a253a20](https://github.com/MLGBJDLW/Nexa/commit/a253a203047c591707a845cd76323cd78d547b73))
* **core:** add native web search ([2ed0d27](https://github.com/MLGBJDLW/Nexa/commit/2ed0d27a006860e265689d07bf908a56a42d15e0))
* **core:** upgrade web fetch extraction ([9cd2ffc](https://github.com/MLGBJDLW/Nexa/commit/9cd2ffc75010aa0a5686c76dbbe34eef9a4e1d5d))
* improve trusted tool flow and resizable panels ([e8bb39b](https://github.com/MLGBJDLW/Nexa/commit/e8bb39b0a99a5ba8c473c28ad946ab1dcfe02eff))
* upgrade skills metadata activation ([c0b9b8c](https://github.com/MLGBJDLW/Nexa/commit/c0b9b8c88639421c66caea677842f72e58f4e048))

## [0.6.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.6.7...nexa-monorepo-v0.6.8) (2026-05-18)


### Bug Fixes

* **core:** Gate Windows process flags by target ([af1035f](https://github.com/MLGBJDLW/Nexa/commit/af1035f5e0bf7ef56f0a32f8d4ee2a0c6cea970c))
* harden cross-platform release checks ([41cb28c](https://github.com/MLGBJDLW/Nexa/commit/41cb28c927f40ce7d3b19b6ab1c08eb2c4483c6e))

## [0.6.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.6.6...nexa-monorepo-v0.6.7) (2026-05-18)


### Features

* **core:** expand persona skills ([892d9f6](https://github.com/MLGBJDLW/Nexa/commit/892d9f6b780e5cc0c4e71e93fec4817c285cb79e))
* **core:** gate completion on verification artifacts ([f33c837](https://github.com/MLGBJDLW/Nexa/commit/f33c8371c807bae7367bf56c5d6b7351dbfcd9bf))


### Bug Fixes

* **core:** accept simple run_shell command strings ([c2a203a](https://github.com/MLGBJDLW/Nexa/commit/c2a203acfc2a031880e91d0457d40ea6263e0143))
* **core:** support explicit platform shells in run_shell ([61fed8b](https://github.com/MLGBJDLW/Nexa/commit/61fed8bed35e17162be54f9b166266bd4856dc9e))
* **desktop:** hide conditional skills summary ([819d527](https://github.com/MLGBJDLW/Nexa/commit/819d5276ebf015e87fffd21efa2505fc5ca1c128))
* **desktop:** keep completed tool traces visible ([2a5b84f](https://github.com/MLGBJDLW/Nexa/commit/2a5b84f9e1c30ae0e9d8bdf35ef7f56c7e78f91c))
* **desktop:** restore steering and guard downloads ([15327b6](https://github.com/MLGBJDLW/Nexa/commit/15327b6eb8014fea6fd57eb9b1ea44c3f724b45c))
* **prompt:** tighten routing and shell guidance ([1e61561](https://github.com/MLGBJDLW/Nexa/commit/1e615614072bb2ee1ff8596b0377c94ecad9c8df))

## [0.6.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.6.5...nexa-monorepo-v0.6.6) (2026-05-17)


### Bug Fixes

* improve agent trace UX and unicode edits ([759cc9f](https://github.com/MLGBJDLW/Nexa/commit/759cc9f441c271c7f579b0c57bc7f2f8a720f79d))
* improve agent trace UX and unicode edits ([2fd141a](https://github.com/MLGBJDLW/Nexa/commit/2fd141a222decdf089ae05a0fd2146a5da81b7be))

## [0.6.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.6.4...nexa-monorepo-v0.6.5) (2026-05-16)


### Features

* compact chat trace UI ([4f32b22](https://github.com/MLGBJDLW/Nexa/commit/4f32b222766d2980747acdea6c231549d82178e1))
* **desktop:** refresh model catalog and trace UI ([181e8fc](https://github.com/MLGBJDLW/Nexa/commit/181e8fc1750bf8fa88d8768664bb8bd9d651026d))

## [0.6.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.6.3...nexa-monorepo-v0.6.4) (2026-05-16)


### Features

* **desktop:** add Aurora and Bloom themes ([aed3400](https://github.com/MLGBJDLW/Nexa/commit/aed3400a20d4586fa71ddd4561a3c797dce73842))
* **desktop:** unify agent streaming protocol ([fba1a83](https://github.com/MLGBJDLW/Nexa/commit/fba1a831dd9bf457c235ff67e7cf129ddbf55d0b))
* **streaming:** classify cancelled provider streams ([49d60a7](https://github.com/MLGBJDLW/Nexa/commit/49d60a76dd01d93403b32167fed63973a599929c))
* **streaming:** formalize task timeline events ([bedbc9f](https://github.com/MLGBJDLW/Nexa/commit/bedbc9ff77796fa5e705439e7c3d84c7cb163182))
* **streaming:** persist lifecycle status with run events ([fc4192f](https://github.com/MLGBJDLW/Nexa/commit/fc4192f14184f35a175c30e0fe0c537fdff85c9e))


### Bug Fixes

* **desktop:** accept canonical terminal stream events ([f7dfa21](https://github.com/MLGBJDLW/Nexa/commit/f7dfa21a77d82e72fbd2ed9cb1a8b7fd4f03edcc))
* **desktop:** align Nexa bundle identity ([b40082d](https://github.com/MLGBJDLW/Nexa/commit/b40082da6e3c44ef3a8c052c0685245f798e6da5))
* **desktop:** harden agent streaming payloads ([e92367d](https://github.com/MLGBJDLW/Nexa/commit/e92367db3ae4922871cb2514b97c1055ed8c9951))
* **desktop:** persist canonical terminal errors ([eab2591](https://github.com/MLGBJDLW/Nexa/commit/eab2591226b5774dbbfbfce9083b14652b537f21))
* **desktop:** preserve legacy text delta run payloads ([284f9ba](https://github.com/MLGBJDLW/Nexa/commit/284f9ba5799135aea398784d25f0a224ebe5efa4))
* **desktop:** replay canonical terminal stream events ([32ad0f9](https://github.com/MLGBJDLW/Nexa/commit/32ad0f94ef112e144ca6c37ff037446276d07249))
* **streaming:** avoid duplicate legacy plan task events ([716f6e3](https://github.com/MLGBJDLW/Nexa/commit/716f6e3126f063d034f1e43a544daebc8ba2a3d6))
* **streaming:** classify tool progress as tool events ([c69cf87](https://github.com/MLGBJDLW/Nexa/commit/c69cf87f7b02bbd8141e061520919e9201d2d79d))
* **streaming:** classify transient stream errors as recoverable ([398c9a4](https://github.com/MLGBJDLW/Nexa/commit/398c9a441302ae8845c57a06694f1afecc4a7050))
* **streaming:** finalize cancelled provider streams ([7ff2f76](https://github.com/MLGBJDLW/Nexa/commit/7ff2f760279bd0c50c1b2b747466cc393f4c9e39))
* **streaming:** gate duplicate terminal run events ([7270ad8](https://github.com/MLGBJDLW/Nexa/commit/7270ad8a633d836fee889a258fbc16b3e6a81685))
* **streaming:** hide completed live preview after persistence ([049354d](https://github.com/MLGBJDLW/Nexa/commit/049354de8b5c9ec6dfda0d9210f20977d157d9f7))
* **streaming:** keep cancelling runs resumable ([5896e0b](https://github.com/MLGBJDLW/Nexa/commit/5896e0b570f7201f1bb5ef2f486394dde297fc6c))
* **streaming:** keep persistence warnings nonterminal ([485c203](https://github.com/MLGBJDLW/Nexa/commit/485c2035d3feefae3db6481f74071bdc57134513))
* **streaming:** preserve cancelled done terminals ([5b975f4](https://github.com/MLGBJDLW/Nexa/commit/5b975f46837fc2be85772cd539716daeb64cbb93))
* **streaming:** preserve cancelled provider task status ([18e9ad1](https://github.com/MLGBJDLW/Nexa/commit/18e9ad1b248ffd9a8c170591fccf71dcef9eeb57))
* **streaming:** preserve cancelled terminal projection ([d825464](https://github.com/MLGBJDLW/Nexa/commit/d825464d8e58268502bb9c583b880d7763f031f7))
* **streaming:** preserve terminal task statuses ([f0d1b2a](https://github.com/MLGBJDLW/Nexa/commit/f0d1b2ae08d1524243b730a8f990413b54f23832))
* **streaming:** record stop lifecycle as run events ([926b74b](https://github.com/MLGBJDLW/Nexa/commit/926b74bec13a7c5b07ec70b820d58aa243d32767))

## [0.6.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.6.2...nexa-monorepo-v0.6.3) (2026-05-15)


### Features

* **core:** deepen image generation plugin ([7e4da61](https://github.com/MLGBJDLW/Nexa/commit/7e4da61afdb78290c9af422729eeda13da3f969d))
* **core:** deepen office documents plugin ([c73bdbb](https://github.com/MLGBJDLW/Nexa/commit/c73bdbbf3b099c3d1fb2105aad999d70bc19a53f))
* **core:** introduce plugin capability metadata ([7e215b7](https://github.com/MLGBJDLW/Nexa/commit/7e215b714e427942e949c0468ae1b853828ef390))
* **desktop:** compact image and diff panels ([e8a33fe](https://github.com/MLGBJDLW/Nexa/commit/e8a33fed1e88d66d9e907eff9354c44709e42267))
* **desktop:** redesign app logo ([ac8e8e3](https://github.com/MLGBJDLW/Nexa/commit/ac8e8e3ef13abf7fb6de59a578536d97db88c2f6))
* **desktop:** refine chat composer layout ([d17755d](https://github.com/MLGBJDLW/Nexa/commit/d17755d7932c024b2713d2188db5e2c830870f06))
* **desktop:** refine image settings and agent UI ([dee849a](https://github.com/MLGBJDLW/Nexa/commit/dee849a3f31f8fb3483fdf9774dffde0d58dc705))


### Bug Fixes

* **core:** route html ppt specs through stdin ([ae32bf1](https://github.com/MLGBJDLW/Nexa/commit/ae32bf135f604e35e30ff4e782df010b9ba77eaa))
* **desktop:** merge duplicate file diff cards ([e0b1990](https://github.com/MLGBJDLW/Nexa/commit/e0b1990cab73e2f458b8df72803d63129c7fbce6))

## [0.6.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.6.1...nexa-monorepo-v0.6.2) (2026-05-13)


### Features

* **desktop:** streamline agent panels and image settings ([42728ec](https://github.com/MLGBJDLW/Nexa/commit/42728ecd709747e44a68ac63b1673bdeeca58e45))
* **pptx:** add html-first deck pipeline ([05cb0fb](https://github.com/MLGBJDLW/Nexa/commit/05cb0fb684bd347b75108dcd555ed681411a691b))
* **pptx:** add transitions and spec discipline ([44eea2e](https://github.com/MLGBJDLW/Nexa/commit/44eea2e58c4ae0efc974f0b3243adb90bdebf573))
* **xlsx:** add internal model renderer and formula lint ([a02bed8](https://github.com/MLGBJDLW/Nexa/commit/a02bed83f804969f717944b8978ada330d0d47ca))


### Bug Fixes

* **agent:** harden tool arguments and steering ([43ba9f8](https://github.com/MLGBJDLW/Nexa/commit/43ba9f86dd269835bc3e5977e1f02a512a555350))
* **preview:** resolve shell file changes by absolute path ([6cda889](https://github.com/MLGBJDLW/Nexa/commit/6cda889db20b6170833946d01426699cb88bc0fa))

## [0.6.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.6.0...nexa-monorepo-v0.6.1) (2026-05-12)


### Features

* add project tool management panel ([97c783c](https://github.com/MLGBJDLW/Nexa/commit/97c783c8ff4a3f9abaf9ac842f4c31edaa959bcd))
* add typed stream block protocol ([e6f68b6](https://github.com/MLGBJDLW/Nexa/commit/e6f68b6be40410205b2917da174c28d759a7e964))
* **agent:** harden scoped context and citations ([def9453](https://github.com/MLGBJDLW/Nexa/commit/def94537ef43665b907cfd996d80a44cea72e2f7))
* show tool capability overview ([1229661](https://github.com/MLGBJDLW/Nexa/commit/12296612bd68c4fb9cc89c9639408439e4ffa099))
* upgrade tool architecture ([cef69f3](https://github.com/MLGBJDLW/Nexa/commit/cef69f31724f1a595830e328b1f7a5e14f5bc40b))


### Bug Fixes

* localize project tool settings ([abba345](https://github.com/MLGBJDLW/Nexa/commit/abba345050ed66e6f5ccb0dcc5af34e01bbd7701))

## [0.6.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.5.2...nexa-monorepo-v0.6.0) (2026-05-11)


### ⚠ BREAKING CHANGES

* harden agent streaming and slim runtime
* add resource-scoped tool scheduling
* enforce tool runtime capabilities
* upgrade tool runtime lifecycle

### Features

* add resource-scoped tool scheduling ([70d1b62](https://github.com/MLGBJDLW/Nexa/commit/70d1b62418846e8ca99953c5edd79ed0d49987d4))
* **agent:** refactor loop control plane ([9c6d228](https://github.com/MLGBJDLW/Nexa/commit/9c6d228a6520198de1246ec385f54406794d71e0))
* enforce tool runtime capabilities ([5ba0bc0](https://github.com/MLGBJDLW/Nexa/commit/5ba0bc0f4170318f5ea75a154148fd69b6b13f37))
* harden agent streaming and slim runtime ([4255344](https://github.com/MLGBJDLW/Nexa/commit/4255344f438a7c3b753be83d1352af99dd4e0890))
* **preview:** add structured PDF preview ([a3662d9](https://github.com/MLGBJDLW/Nexa/commit/a3662d9a003edd8964ac6c78676752cdfa85ef1f))
* upgrade tool runtime lifecycle ([6833e99](https://github.com/MLGBJDLW/Nexa/commit/6833e990d2247e89937c3c28a14be61723070533))


### Bug Fixes

* **agent:** restart streams and simplify document runtime ([f48ecb2](https://github.com/MLGBJDLW/Nexa/commit/f48ecb2442fedd8db569001b5f7287cfc335211e))

## [0.5.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.5.1...nexa-monorepo-v0.5.2) (2026-05-11)


### Features

* add structured Office previews ([833c5e4](https://github.com/MLGBJDLW/Nexa/commit/833c5e4b0119adf1df493ea14dac4c69dff5b650))
* **agent:** advance task plans during execution ([9d5cf8a](https://github.com/MLGBJDLW/Nexa/commit/9d5cf8ad35a9cb2dfe39cc765eda7a43e1ed5386))
* **chat:** improve attachments personas and previews ([1f95090](https://github.com/MLGBJDLW/Nexa/commit/1f9509022a33907001b1cfbc920f5c8e6ad878c0))
* **office:** strengthen artifact skill guidance ([8591f73](https://github.com/MLGBJDLW/Nexa/commit/8591f7376a81e37f6f6bbe53572b6b33410d7474))
* **tools:** add image generation adapter ([0cb9c52](https://github.com/MLGBJDLW/Nexa/commit/0cb9c5296662d05ce7360aeb375484eb824eabb3))

## [0.5.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.5.0...nexa-monorepo-v0.5.1) (2026-05-10)


### Features

* improve PPT design and office tooling workflows ([24181fb](https://github.com/MLGBJDLW/Nexa/commit/24181fb7c7f0a4f4d5a7bb0613aba49b8f84eff3))

## [0.5.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.4.2...nexa-monorepo-v0.5.0) (2026-05-10)


### ⚠ BREAKING CHANGES

* upgrade PPT skill pipeline

### Features

* add rich office file previews ([fd5312d](https://github.com/MLGBJDLW/Nexa/commit/fd5312d3ad7b96e19e205d23bd6bb29228be8de1))
* **agent:** improve memory skills and source diagnostics ([3e217c2](https://github.com/MLGBJDLW/Nexa/commit/3e217c2bfef11e8844445095bbc04e7a2d26464b))
* **chat:** show run_shell file diffs ([18a0e3b](https://github.com/MLGBJDLW/Nexa/commit/18a0e3b80e8da6081da1110d53412a2470ef58dc))
* materialize user skill resources in desktop ([6a81ee3](https://github.com/MLGBJDLW/Nexa/commit/6a81ee3fab736f08458071c80b82d7d4f5ca6b7c))
* **ppt:** support stdin deck specs ([b7638ed](https://github.com/MLGBJDLW/Nexa/commit/b7638ed8d1623282ca6d55753c565b9c7674b1e1))
* upgrade PPT skill pipeline ([cf07101](https://github.com/MLGBJDLW/Nexa/commit/cf0710141e56c88d72ba3864ce2ec252a78c6b0f))

## [0.4.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.4.1...nexa-monorepo-v0.4.2) (2026-05-09)


### Bug Fixes

* **agent:** restore full tool visibility by default ([5375ce1](https://github.com/MLGBJDLW/Nexa/commit/5375ce17056a31865b52aa5085f9d96b598c058e))
* **chat:** keep file diffs attached to turns ([65be7ea](https://github.com/MLGBJDLW/Nexa/commit/65be7ead8d84cbe9fb0860ad929671eb95693b5b))

## [0.4.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.4.0...nexa-monorepo-v0.4.1) (2026-05-09)


### Features

* upgrade RAG governance and context packing ([4757e7b](https://github.com/MLGBJDLW/Nexa/commit/4757e7b1c7f71e8bacdbf6d7848ff8b6691b0731))


### Bug Fixes

* improve file diff previews and skill lookup ([d861df4](https://github.com/MLGBJDLW/Nexa/commit/d861df492224b746c86d107467d6d0b8d5e16e08))

## [0.4.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.3.7...nexa-monorepo-v0.4.0) (2026-05-09)


### ⚠ BREAKING CHANGES

* prepare 0.4.0 release

### Features

* add file search and multi-edit tools ([e76e5eb](https://github.com/MLGBJDLW/Nexa/commit/e76e5eba076af8c530a0f91caaa4cf853014be68))
* allow custom project icon colors ([e56f06b](https://github.com/MLGBJDLW/Nexa/commit/e56f06bc8c4c6f61f7e1dfcf250aee10f97f1efe))
* **chat:** surface task progress and file diffs ([08db148](https://github.com/MLGBJDLW/Nexa/commit/08db148b628b552c143cacb2362f950f10e596b9))
* **desktop:** streamline settings and project controls ([716f444](https://github.com/MLGBJDLW/Nexa/commit/716f44486608d88c7b02d13d1bc121cfc27d210f))
* prepare 0.4.0 release ([b6f18af](https://github.com/MLGBJDLW/Nexa/commit/b6f18af90d15b04f4b709d985dad1d038170335b))
* show animated diff stats in tool cards ([510e94b](https://github.com/MLGBJDLW/Nexa/commit/510e94b9c879fd4cab043bd91acf4f372d944124))


### Bug Fixes

* align tool policy and namespacing ([a2a704a](https://github.com/MLGBJDLW/Nexa/commit/a2a704a92576c554e16273ab428e1548c65f20cf))
* **core:** tighten retrieval and source tree ordering ([89992d3](https://github.com/MLGBJDLW/Nexa/commit/89992d3930c676590619e11def9ba51e4a09a195))

## [0.3.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.3.6...nexa-monorepo-v0.3.7) (2026-05-06)


### Features

* **core:** add durable agent task primitives ([55fa94e](https://github.com/MLGBJDLW/Nexa/commit/55fa94e96b09ab9c31feca2d6bfb0906424170d5))
* **desktop:** add agent task center ([1eb264b](https://github.com/MLGBJDLW/Nexa/commit/1eb264bf7a40959d36e9edccfbcdf3ea8bc3e237))
* **desktop:** surface agent workflow controls ([d49a960](https://github.com/MLGBJDLW/Nexa/commit/d49a960b48adb36c7a21d29cf65c310332279e74))


### Bug Fixes

* restrict task board to update_plan progress ([d52ce9f](https://github.com/MLGBJDLW/Nexa/commit/d52ce9fa33c56f04a06400824e6cb7e3ed26c285))

## [0.3.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.3.5...nexa-monorepo-v0.3.6) (2026-05-04)


### Features

* allow unlimited agent turn timeout ([29a037f](https://github.com/MLGBJDLW/Nexa/commit/29a037fd25364f40e1cde6550ec87e24e71d0bd8))
* **core:** add typed agent planning and evidence audit ([77af537](https://github.com/MLGBJDLW/Nexa/commit/77af537a6a902f214efeb8ba4dca4d7d814a3ac6))
* **core:** persist subtask runs and memory lifecycle ([f4a9c0c](https://github.com/MLGBJDLW/Nexa/commit/f4a9c0c107761c92569d148e7464eabd3b0fd80e))
* **desktop:** surface delegated subtask execution ([85e8325](https://github.com/MLGBJDLW/Nexa/commit/85e8325487d51103ac5430fb385dfad06f406867))
* Upgrade agent intelligence architecture ([7db3e0b](https://github.com/MLGBJDLW/Nexa/commit/7db3e0b04ecf19bfdd40eedf71119cc2ed793a9c))


### Bug Fixes

* **ci:** resolve clippy warnings ([bb21140](https://github.com/MLGBJDLW/Nexa/commit/bb211402b8f62107821042657c026902046da9dc))
* preserve steering message order ([ed5d49b](https://github.com/MLGBJDLW/Nexa/commit/ed5d49b280b288215c47fa340ce5f284eca878c1))
* respect open access in file tools ([46469ea](https://github.com/MLGBJDLW/Nexa/commit/46469ea40d7cc3e41859fc7620f1a04fd5ed6521))
* show only plan progress in task board ([44b3387](https://github.com/MLGBJDLW/Nexa/commit/44b3387b078af7fd7eedca64ccfb9d9cdbea8bf7))

## [0.3.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.3.4...nexa-monorepo-v0.3.5) (2026-05-04)


### Features

* **chat:** add project context memory and task board ([8b40dde](https://github.com/MLGBJDLW/Nexa/commit/8b40dde1428047d2d58fec1bb07f978117e2aa27))
* **core:** add custom personas and skill activation ([324e9db](https://github.com/MLGBJDLW/Nexa/commit/324e9db548e15c279a0f7eb58205d6b979e85fe7))
* **desktop:** expose custom persona management ([2f1fbda](https://github.com/MLGBJDLW/Nexa/commit/2f1fbda00941c90e5206fb706427e196dc17d4b7))
* **shell:** support stdin payloads for run_shell ([d9795cd](https://github.com/MLGBJDLW/Nexa/commit/d9795cd7a4092841ab82b57acba29e61d237d9cd))
* **sources:** add file tree preview and manual indexing control ([3061d2e](https://github.com/MLGBJDLW/Nexa/commit/3061d2e600998b18d8f2d6a41bc6036ba9431b02))


### Bug Fixes

* **desktop:** localize persona settings copy ([9518e3b](https://github.com/MLGBJDLW/Nexa/commit/9518e3b6901f1429952549057fc942431f68e09a))
* **sources:** promote file tree into responsive detail tab ([8e7d2be](https://github.com/MLGBJDLW/Nexa/commit/8e7d2be36d9e68fc28ba563fd70235ffbb9dce7c))
* **sources:** soften source detail expansion animation ([55fc46a](https://github.com/MLGBJDLW/Nexa/commit/55fc46ac5b389b3892415001196a743fb6ff9a8a))
* **ui:** soften motion effects ([3d8e089](https://github.com/MLGBJDLW/Nexa/commit/3d8e0896e74c2bea4f2d60538aa9fbcec5a9e1fb))

## [0.3.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.3.3...nexa-monorepo-v0.3.4) (2026-05-02)


### Features

* **chat:** restore compact from command palette ([c96ffcf](https://github.com/MLGBJDLW/Nexa/commit/c96ffcf0b5244af79771a279d33a8a06ac6b506a))
* **sources:** allow refreshing source root paths ([7967fbe](https://github.com/MLGBJDLW/Nexa/commit/7967fbe4b66da8945a22f97252ee41de74aa74de))
* **tools:** run simple filesystem commands natively ([933ec30](https://github.com/MLGBJDLW/Nexa/commit/933ec30177baebdd4d038ea28d0fdf19bf4d9964))


### Bug Fixes

* **chat:** make steering messages visible and durable ([84c4777](https://github.com/MLGBJDLW/Nexa/commit/84c47770c320b149e621a078cddce0c81d0b2dec))
* **tools:** make edit_file tolerant of common edit shapes ([4e9b273](https://github.com/MLGBJDLW/Nexa/commit/4e9b2734fed2d15956be97e6f5baa15e53721d21))

## [0.3.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.3.2...nexa-monorepo-v0.3.3) (2026-05-01)


### Features

* add in-app file preview editor ([30af330](https://github.com/MLGBJDLW/Nexa/commit/30af3303d13038ce85a22aa4738d56f9cf137faa))
* add selected text agent edits ([6f9482f](https://github.com/MLGBJDLW/Nexa/commit/6f9482fa21733734e3cca66700f35ef1041a2b5c))


### Bug Fixes

* harden release workflow and office clippy ([7237fb2](https://github.com/MLGBJDLW/Nexa/commit/7237fb27bd602288c17471f1ce12869efb0c1175))
* restore release PR flow and enlarge file preview ([8923c91](https://github.com/MLGBJDLW/Nexa/commit/8923c91d6919daf9ae07ed37da041899dcf35d79))
* restore release PR flow and enlarge file preview ([e9d94fd](https://github.com/MLGBJDLW/Nexa/commit/e9d94fdcf5b32fa97195338ba39ac9da325c4bb8))
* route office text edits through document skills ([458de61](https://github.com/MLGBJDLW/Nexa/commit/458de611d844646dc8b1c2ec7c294cce2311a2b5))

## [0.3.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.3.1...nexa-monorepo-v0.3.2) (2026-05-01)


### Features

* add behavioral evals and file checkpoints ([281e0ad](https://github.com/MLGBJDLW/Nexa/commit/281e0adc1ce4556be642bce2cfad6f6305d9891d))
* add desktop automation and role workflows ([252ebac](https://github.com/MLGBJDLW/Nexa/commit/252ebac091ff6edb929cc9bb0ef2f8e0774d700b))
* collapse long settings panels ([ce9d555](https://github.com/MLGBJDLW/Nexa/commit/ce9d555334555c6779fd2f58c711d0709ea1a700))

## [0.3.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.3.0...nexa-monorepo-v0.3.1) (2026-04-30)


### Features

* improve agent run overview and time context ([342afd7](https://github.com/MLGBJDLW/Nexa/commit/342afd72a78952f3311dddc0ee07baee245b1856))

## [0.3.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.2.11...nexa-monorepo-v0.3.0) (2026-04-30)


### ⚠ BREAKING CHANGES

* improve settings model tools
* move office document workflows to skills

### Features

* improve settings model tools ([4be717c](https://github.com/MLGBJDLW/Nexa/commit/4be717cc96e447a9b3f273c351ce60740b07bf9d))
* move office document workflows to skills ([7367881](https://github.com/MLGBJDLW/Nexa/commit/736788139cd7aeea6be9a6dccec2f88a19ef30e6))

## [0.2.11](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.2.10...nexa-monorepo-v0.2.11) (2026-04-25)


### Features

* **agent:** add controlled self-evolution harness ([95b8f3d](https://github.com/MLGBJDLW/Nexa/commit/95b8f3da58906e438b064ce220bb93ddde107f9b))
* harden agent runtime contracts ([86ca794](https://github.com/MLGBJDLW/Nexa/commit/86ca79451d0cd3441a3e2ad7ef5680df202891f8))
* **office:** add document tools readiness setup ([6c8ef75](https://github.com/MLGBJDLW/Nexa/commit/6c8ef75f704a7f20755d03b7c009c393c1b7b9e3))
* **office:** adopt python-first document workflows ([0cec8fc](https://github.com/MLGBJDLW/Nexa/commit/0cec8fcc5f004e30cc5ca7d111c4fd1e510f4ea3))
* **office:** prepare optional document tools ([b020c6d](https://github.com/MLGBJDLW/Nexa/commit/b020c6d83fbdb454be27f2d259e9f0d9bc47a1e2))


### Bug Fixes

* **agent:** harden tools and provider switching ([897c52a](https://github.com/MLGBJDLW/Nexa/commit/897c52a037e2a7ee6920ddcff64593d3612376b3))
* **agent:** recover interrupted streams and improve docx generation ([d9d9939](https://github.com/MLGBJDLW/Nexa/commit/d9d9939092dcb6d2619b900cefc0e4007f762a4f))

## [0.2.10](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.2.9...nexa-monorepo-v0.2.10) (2026-04-25)


### Bug Fixes

* match reasoning controls to model capabilities ([f66d1a3](https://github.com/MLGBJDLW/Nexa/commit/f66d1a337f3384d9f7811701f820aa920438833d))
* sync providers skills and release notes ([06a197e](https://github.com/MLGBJDLW/Nexa/commit/06a197eb2bbabbbba41d6d19b4ad8a89330c3f66))
* update OpenAI presets for GPT-5.5 ([203efbc](https://github.com/MLGBJDLW/Nexa/commit/203efbcff1ce66665f18a011364b8596471d0d7b))

## [0.2.9](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.2.8...nexa-monorepo-v0.2.9) (2026-04-24)


### Bug Fixes

* harden release publishing workflow ([e061ebb](https://github.com/MLGBJDLW/Nexa/commit/e061ebbd1a7bf55f35aa18c2f86cd56fdf2c39fd))

## [0.2.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.2.7...nexa-monorepo-v0.2.8) (2026-04-24)


### Bug Fixes

* push error ([1f235a6](https://github.com/MLGBJDLW/Nexa/commit/1f235a6d8587349052d31cc709624a21191a5135))

## [0.2.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.2.6...nexa-monorepo-v0.2.7) (2026-04-24)


### Bug Fixes

* harden updater release manifests ([739b4c1](https://github.com/MLGBJDLW/Nexa/commit/739b4c1fd9cb06756d860d3d92092583bc1655b4))

## [0.2.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.2.5...nexa-monorepo-v0.2.6) (2026-04-23)


### Features

* rename desktop bundle to "Nexa" with new identifier ([0a3f20e](https://github.com/MLGBJDLW/Nexa/commit/0a3f20e7b6420736c2e8bec036fc138ec2789a18))
* **skills:** add doc-script-editor skill for advanced Office/PDF edits ([fcc62e0](https://github.com/MLGBJDLW/Nexa/commit/fcc62e029fe76888ee42f429429be46cfbf99b93))


### Bug Fixes

* **llm:** decode SSE chunks as lossy UTF-8 to survive split multibyte boundaries ([77ae3e5](https://github.com/MLGBJDLW/Nexa/commit/77ae3e5a5c91252b7e849f455002debf71c210ba))

## [0.2.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.2.4...nexa-monorepo-v0.2.5) (2026-04-23)


### Bug Fixes

* **updater,wizard,ui:** Three bug fix ([027dabc](https://github.com/MLGBJDLW/Nexa/commit/027dabca5658abdd7741a12e1842d24cf2fff52f))
* **updater,wizard,ui:** 三项关键 bug 修复 ([9fac5a9](https://github.com/MLGBJDLW/Nexa/commit/9fac5a99b6111b9f120931a79b9532f9564d9bf3))

## [0.2.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.2.3...nexa-monorepo-v0.2.4) (2026-04-23)


### Features

* approval pipeline, onboarding wizard, and office-document-design skill ([ea168d4](https://github.com/MLGBJDLW/Nexa/commit/ea168d4b9e1384081988c57a47400abaf61acf94))

## [0.2.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.2.2...nexa-monorepo-v0.2.3) (2026-04-21)


### Features

* **chat:** feedback loop UI, progressive disclosure, move conversation ([6344449](https://github.com/MLGBJDLW/Nexa/commit/6344449c3155f1340c0b630e7692f58f66d9fab6))
* **conversation:** auto-name titles + manual compact + embed retrieval ([d98f3e2](https://github.com/MLGBJDLW/Nexa/commit/d98f3e2d45dd476edf14cea6a4ca16f38ca70cba))
* **i18n:** externalize strings for mirrors, feedback, and skills ([ffed8da](https://github.com/MLGBJDLW/Nexa/commit/ffed8da6083eb31d6a7394a521c180069ee1857c))
* **learning:** LLM-based distillation for learned successes ([c058a1a](https://github.com/MLGBJDLW/Nexa/commit/c058a1a009f4fc3c5b0022f81dd8a3ef81462fdc))
* **llm:** parallel tool calls and new model presets ([a311f14](https://github.com/MLGBJDLW/Nexa/commit/a311f147a5c258b3e2c762410449e52649f7bffe))
* **mirrors:** configurable HF/ghproxy mirrors with fallback ([3ca5e03](https://github.com/MLGBJDLW/Nexa/commit/3ca5e03285eea937dfa256538ee9d3dd42cc5361))
* **search:** scope ask-AI context to current page selection ([c87ad53](https://github.com/MLGBJDLW/Nexa/commit/c87ad53d8cd57c1e9d759db261bd96b5858830df))
* **settings:** mirror config UI, model status cache, download anti-spam ([26f40be](https://github.com/MLGBJDLW/Nexa/commit/26f40be1a5e9f2e23235692e31f8e139e20891bf))
* **skills:** adopt Anthropic Agent Skills format with SKILL.md ([1787bd2](https://github.com/MLGBJDLW/Nexa/commit/1787bd22c2223d20a5f255512201924ac48cfae0))
* **tauri:** wire mirror, scratchpad, learning, and feedback commands ([7c2c608](https://github.com/MLGBJDLW/Nexa/commit/7c2c6089277d2834ec57a76cbd5c4363bedfde14))
* **tools:** add read_files batch tool and update_scratchpad ([cbda08a](https://github.com/MLGBJDLW/Nexa/commit/cbda08a162c785c51cdba6fdd96940dc0921b0ad))


### Bug Fixes

* **chat:** prevent circular JSON on in-chat new-conversation button ([07d6e98](https://github.com/MLGBJDLW/Nexa/commit/07d6e986bdc3f1101477b000553012d96a3d5707))

## [0.2.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.2.1...nexa-monorepo-v0.2.2) (2026-04-20)


### Features

* **ppt:** replace hand-crafted pptx tool with pptxgenjs renderer ([4b5ea60](https://github.com/MLGBJDLW/Nexa/commit/4b5ea604678446320003afefa6cde5f3abb70ca8))


### Bug Fixes

* **ppt:** address audit findings (capabilities, dedupe, validation) ([121352d](https://github.com/MLGBJDLW/Nexa/commit/121352d997d403162fe5e41a2cbea8feb31fdb5b))

## [0.2.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.2.0...nexa-monorepo-v0.2.1) (2026-04-20)


### Bug Fixes

* **build:** restore crate names lost in merge conflict resolution ([dc860f2](https://github.com/MLGBJDLW/Nexa/commit/dc860f2afa5064d46816e87ea1e46d1155d400a0))
* **clippy,eol:** resolve 9 lint errors and normalize line endings ([efb6885](https://github.com/MLGBJDLW/Nexa/commit/efb688557dab1751a04b1e459b4187f9d3ad08a1))

## [0.2.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-monorepo-v0.1.9...nexa-monorepo-v0.2.0) (2026-04-20)


### ⚠ BREAKING CHANGES

* Product rebranded from Ask Myself to Nexa. Bundle identifier has changed (com.askmyself.desktop → com.nexa.desktop) so the OS will treat this as a new application. On first launch, Nexa auto-migrates the existing database, model cache, and user preferences from the legacy paths. Users who pinned the old bundle identifier or rely on the old repo URL will need to reinstall. See CHANGELOG.md Unreleased entry for full migration notes.

### Features

* add 8 new agent tools, fix edit_file robustness, add TOOLS.md + LICENSE ([aedaaa0](https://github.com/MLGBJDLW/Nexa/commit/aedaaa0977d9f8656a086023eb9c4f7bab8341bb))
* add auto-update detection and in-app update ([14f8a8a](https://github.com/MLGBJDLW/Nexa/commit/14f8a8a860e84f0e74df5314af7638185b09e8da))
* add Chinese LLM providers, stream keepalive, document generation, and search improvements ([761281a](https://github.com/MLGBJDLW/Nexa/commit/761281ac6d50fb74ffeda0634dc820f6ed79752b))
* add edit_file tool, comprehensive UI/UX improvements, and README ([74bbb55](https://github.com/MLGBJDLW/Nexa/commit/74bbb55e9e5e01ed6b9e49c0ea5294f060e6e7e5))
* add ErrorBoundary, onboarding wizard, embedding warning, API key encryption ([05e0d75](https://github.com/MLGBJDLW/Nexa/commit/05e0d759e7d93be0054e4f9ce32877711a5e9ce2))
* add Knowledge page with full frontend integration ([a319008](https://github.com/MLGBJDLW/Nexa/commit/a3190088f89a4f5c2d875993928fa99c45c7d4fd))
* add mermaid visuals and richer document design ([0cd9285](https://github.com/MLGBJDLW/Nexa/commit/0cd928531907ccbed81b4c50c5c49c7170c8d1e9))
* add multimodal image support across full stack ([2a70e20](https://github.com/MLGBJDLW/Nexa/commit/2a70e20143df159bed3e3c45642dfdf0c200f6f4))
* add Qwen3.6 Plus model with full parameters ([6338b4f](https://github.com/MLGBJDLW/Nexa/commit/6338b4feb9e9a0011c2f09740dfbaa06240abef1))
* add support for .doc, .ppt, .epub, .odt/.ods/.odp and HTML tag stripping ([c2dcac7](https://github.com/MLGBJDLW/Nexa/commit/c2dcac7ff6ddb709df7bc312b2bdd435446fd037))
* add video analysis support with timeout config and context cockpit improvements ([3171bda](https://github.com/MLGBJDLW/Nexa/commit/3171bdaf8d377da98ba41281b91df73c1e3fab90))
* AI embedding system — local ONNX + OpenAI-compatible API ([5de5bba](https://github.com/MLGBJDLW/Nexa/commit/5de5bba910ce16af5b0187194a155a92b8ca2ea0))
* apply current workspace updates ([4179176](https://github.com/MLGBJDLW/Nexa/commit/41791767c56deeeab00661300a6c4d00e42cddb1))
* apply logo across the app ([0cb65de](https://github.com/MLGBJDLW/Nexa/commit/0cb65de6839421244e773f25c4bdac7a71f28185))
* auto-index + knowledge base dashboard - auto-scan + auto-embed when new source added (non-blocking) - auto-embed after Scan All completes - indexing progress badge on source cards - knowledge base overview panel on search page (sources/docs/embeddings counts) - source list with manage link - i18n: 10 new keys across all locales ([009ce8a](https://github.com/MLGBJDLW/Nexa/commit/009ce8a4194fbac921346f99524e2604d1c2ab12))
* built-in managed MCP server for web search (open-websearch) ([0fc2b77](https://github.com/MLGBJDLW/Nexa/commit/0fc2b7767688edc1268b701bc0259a701395b6a0))
* **chat:** add batch delete and delete-all for conversations ([427fdf8](https://github.com/MLGBJDLW/Nexa/commit/427fdf8d30b3d08fa49b72d92bbe6126fbcfdfa0))
* **chat:** add task planning and verification flow ([37054f2](https://github.com/MLGBJDLW/Nexa/commit/37054f254d8c81550ae5265bb96d149256db3524))
* **chat:** auto-collapse/follow thinking + persist image attachments ([b0df791](https://github.com/MLGBJDLW/Nexa/commit/b0df791e0c2359f1b1596970cbd2c0365843f8b1))
* clear search history button + clickable file paths in evidence cards - add one-click clear all recent search history (backend + frontend) - make file names clickable to open in default app - make directory paths clickable to show in explorer - i18n: search.clearHistory in all 10 locales ([4eb0f70](https://github.com/MLGBJDLW/Nexa/commit/4eb0f70ae56f35d01205b127e929bf4e67de66de))
* comprehensive prompt & tool upgrade - rewrite system.md: decision tree, multi-step reasoning, few-shot example, error handling, language mirroring, output format rules, boundaries - expose search filters to agent: file_types, date_from, date_to, source_ids - add list_sources tool: shows indexed sources with doc counts - add list_documents tool: browse documents in a source - rename summarize_evidence  retrieve_evidence (less confusing for LLMs) - add read_file start_line parameter for reading file middles - graceful max-iteration fallback: return partial answer instead of error - dynamic date/time injection into system prompt (chrono::Utc) ([9e85170](https://github.com/MLGBJDLW/Nexa/commit/9e8517017d103407eb912c7a0bea57c9a1f75c4b))
* comprehensive UX improvements - P0: streaming timeout recovery + auto-title conversations - P1: conversation-source scoping (DB + API + UI), sidebar search/grouping/pin, disable non-functional source types - P2: search pagination, react-markdown rendering, date range filters, message copy, system prompt editor, playbook citation edit/reorder, complete file type filters - 12 features across 46 files, all i18n (10 locales) ([00d5be6](https://github.com/MLGBJDLW/Nexa/commit/00d5be64eb25388f90865b1f3363e40af305b71b))
* connection fixes, settings page, i18n (10 languages) ([5cb19ac](https://github.com/MLGBJDLW/Nexa/commit/5cb19ac20511912715436d43841be5f759f64eaa))
* **core:** add persistent scan error tracking with retry backoff ([c588130](https://github.com/MLGBJDLW/Nexa/commit/c5881309ef06f3dbbe30976192543ed75ab95b31))
* **core:** split generate_document into specialized DOCX/XLSX/PPTX tools ([3cdd79c](https://github.com/MLGBJDLW/Nexa/commit/3cdd79cb97f60a6e14cee1465d4c49082ac8e520))
* **core:** upgrade built-in skills with structured imperative instructions ([8be04be](https://github.com/MLGBJDLW/Nexa/commit/8be04becc7dfa1bb9b5d7458d2d7c4cb55b87d16))
* **desktop:** add microphone device selector in settings ([55e42e1](https://github.com/MLGBJDLW/Nexa/commit/55e42e1f5268bd5a05a47c027ad209ce3690a80d))
* **desktop:** add periodic knowledge health checks and insights ([8e982d7](https://github.com/MLGBJDLW/Nexa/commit/8e982d71c10fd17b1433d01ec46622f2780a7727))
* **desktop:** add theme system with Dark/Light/Midnight presets ([048e469](https://github.com/MLGBJDLW/Nexa/commit/048e469dd708e490fd7a502fc6444a2851051dc6))
* **desktop:** auto-compile knowledge graph after file changes ([49767fe](https://github.com/MLGBJDLW/Nexa/commit/49767fe529ca15ba3609e84790b464c12f5563d7))
* **desktop:** draggable sidebar tabs and persistent UI/window state ([d09a622](https://github.com/MLGBJDLW/Nexa/commit/d09a6228c42051f6850b8aec5f57eb8eacda83da))
* **desktop:** improve accessibility and settings flows ([5bc91b9](https://github.com/MLGBJDLW/Nexa/commit/5bc91b97e174f6a0b4c16b27e48003cf326416a5))
* **desktop:** refactor chat session handling and add e2e tests ([610a260](https://github.com/MLGBJDLW/Nexa/commit/610a260a7e8e9b486bec992d634bbf16e1f04ed9))
* document metadata, answer cache, Anthropic prompt caching, chat UI improvements ([0fc1fa3](https://github.com/MLGBJDLW/Nexa/commit/0fc1fa37bc201b3498c57da276dfeadad7bc5016))
* dual multilingual embedding model + search improvements ([c984949](https://github.com/MLGBJDLW/Nexa/commit/c9849490eda486857d587f661d75fa82b57e5eb7))
* extract timeout to general settings, fix video tab blank, add clarification protocol ([9ad520e](https://github.com/MLGBJDLW/Nexa/commit/9ad520e6cdc12b868d385e8aa92512e4cc490354))
* fix thinking blocks for all providers + persist thinking in messages ([f05d005](https://github.com/MLGBJDLW/Nexa/commit/f05d005486b150ddc909b2c6d14f2afe4bbe37d0))
* implement Karpathy LLM knowledge compile pipeline ([4697714](https://github.com/MLGBJDLW/Nexa/commit/46977149ccf41083608fb5b7844417effbc67609))
* implement reasoning/thinking support for all LLM providers ([7fbad06](https://github.com/MLGBJDLW/Nexa/commit/7fbad0663daee3c1509268e05f6c3c4d8dc2485e))
* improve OCR and parsing pipeline ([fc59b65](https://github.com/MLGBJDLW/Nexa/commit/fc59b6577db6ef2cf78445095949a141bbb3714e))
* interactive citation badges for [doc:], [file:], [url:] formats ([aabb556](https://github.com/MLGBJDLW/Nexa/commit/aabb556097ffd449986e1929b63cf95684ff6d69))
* open-in-source, file watcher, feedback re-ranking, PDF support ([39b0b7f](https://github.com/MLGBJDLW/Nexa/commit/39b0b7fb1d2dfaf48a14d4a7da69a78018239c95))
* **personalization:** add user memory notes and query-aware preference summaries ([212faa8](https://github.com/MLGBJDLW/Nexa/commit/212faa8c92f58c8058d6ec3155d3ddac51b0ce54))
* Phase 1 complete - core engine + Tauri IPC + React UI ([b9ea114](https://github.com/MLGBJDLW/Nexa/commit/b9ea114b4562a19e575827fc5fbf6c9d933aa361))
* Phase 2+3  embeddings, hybrid search, feedback, performance, privacy, release build ([f388d3a](https://github.com/MLGBJDLW/Nexa/commit/f388d3a11f24888c1f3d2e9614791b2a68612d3e))
* rebrand to Nexa ([0b33bc1](https://github.com/MLGBJDLW/Nexa/commit/0b33bc1338b024cdc3cc7a2e3389f18d95c3f50e))
* resolve 8 user-reported issues + add edit_document tool ([396e6fe](https://github.com/MLGBJDLW/Nexa/commit/396e6fe6b1cf8f71015ce6c459310ac8bd247855))
* **search:** overhaul search pipeline for quality and reliability ([d5b0f18](https://github.com/MLGBJDLW/Nexa/commit/d5b0f18a532ffd4837f75e155a68d4060accf767))
* **tools:** add run_shell tool with program whitelist and confirmation ([2364a66](https://github.com/MLGBJDLW/Nexa/commit/2364a662a103d3a658ecc9ac5681f94b24db253e))
* UI/UX overhaul — design system, components, command palette ([57c9901](https://github.com/MLGBJDLW/Nexa/commit/57c9901175bb4cb8954e00d0bb6ffc53dcd8efaf))
* **video:** comprehensive video analysis pipeline with deep audit fixes ([0106843](https://github.com/MLGBJDLW/Nexa/commit/01068433baf3e486ebaf310bbb4c34eda88c5605))
* world-class agent framework with multi-provider LLM support ([612f65a](https://github.com/MLGBJDLW/Nexa/commit/612f65a72365e79cec6fc5d7ff2d7cb9312ccff8))


### Bug Fixes

* 4 integration bugs + feat: typewriter streaming effect - fix: system prompt now actually used by agent executor - fix: hybrid search pagination (limit/offset) - fix: date filters RFC3339 format conversion - fix: intermediate tool-call messages persisted to DB - feat: useTypewriter hook for smooth character-reveal during streaming ([7f63ea8](https://github.com/MLGBJDLW/Nexa/commit/7f63ea84a40fb06309cbb602e6a30b82e2176d75))
* 6 integration bugs - command name mismatches + agent error event field ([31124d4](https://github.com/MLGBJDLW/Nexa/commit/31124d49cfce99b79e51cb0a02e4e95dc861fbed))
* 8项修复+增强 ([babe80d](https://github.com/MLGBJDLW/Nexa/commit/babe80d91b7b07a7e433fbd44649ff7fda4ac842))
* add SystemPromptEditor barrel export, consolidate chat imports ([0153d3a](https://github.com/MLGBJDLW/Nexa/commit/0153d3aa4b2eba524cca9242b67180b94e638f75))
* address all audit issues for knowledge compile pipeline ([5087845](https://github.com/MLGBJDLW/Nexa/commit/50878453e2a51e9937565898c61c12c5af728821))
* align Rust formatting with cargo fmt ([ddf3db4](https://github.com/MLGBJDLW/Nexa/commit/ddf3db4dd199f2fb6890648a579dbe5e147a0776))
* **chat:** show unassigned conversations when no project is selected ([e94224a](https://github.com/MLGBJDLW/Nexa/commit/e94224a917041bb912c38dc30196b1c5127d2360))
* **chat:** streaming content disappearing during tool calls ([92c9267](https://github.com/MLGBJDLW/Nexa/commit/92c92677fb77e337c8a8574ecb8029b053e76ac0))
* citation links broken by rehype-sanitize stripping custom protocols ([5ca391c](https://github.com/MLGBJDLW/Nexa/commit/5ca391c415f9faf037f454114f538ddfc35d9623))
* convert icon.png to RGBA and fix compiler warnings ([50acc0f](https://github.com/MLGBJDLW/Nexa/commit/50acc0f6f5c954683d5cb77c2119c1999c42ae8e))
* **core:** correct column names and types in lint and knowledge_loop ([8cc1b59](https://github.com/MLGBJDLW/Nexa/commit/8cc1b59b1fd24c5ba323c9b1cba9da3e3ad6c4b4))
* **core:** handle UTF-8 char boundaries in edit_document str_replace ([69a7a40](https://github.com/MLGBJDLW/Nexa/commit/69a7a4058877dca18937258195598c7b97d48577))
* **core:** resolve all i64/String document ID mismatches across compile subsystem ([343e70c](https://github.com/MLGBJDLW/Nexa/commit/343e70cf8805c12595a812cd325e70b3ea3df98d))
* correct GitHub repo URL in README ([8a78482](https://github.com/MLGBJDLW/Nexa/commit/8a7848249fe8268cbf9224176d3da7ecbe17428e))
* **desktop:** remove theme switcher from sidebar, keep only in settings ([ff99aea](https://github.com/MLGBJDLW/Nexa/commit/ff99aea5f469ee54aa80674ab70b978226858563))
* document attachments, vision detection, agent search behavior, version sync ([6502ade](https://github.com/MLGBJDLW/Nexa/commit/6502ade48b3c8a824ac3d228a8b621761002da09))
* generate all Tauri icon sizes and upgrade Linux runner ([1dc210f](https://github.com/MLGBJDLW/Nexa/commit/1dc210f4394e421021ccc9c8706be549d7412801))
* handle models without token_type_ids input & add model management ([a0b4781](https://github.com/MLGBJDLW/Nexa/commit/a0b478154b19ae9eba9b290a7b5e8e2e2d12a1b4))
* **i18n:** replace all hardcoded UI strings with translation keys ([82a4132](https://github.com/MLGBJDLW/Nexa/commit/82a4132524d556b8b67357543aa966dd544b6ded))
* move release-please config to repo root for manifest mode ([191e371](https://github.com/MLGBJDLW/Nexa/commit/191e3714245dc53009ad383760a19a892bc9a53d))
* QA audit - 6 issues fixed ([2ff58e7](https://github.com/MLGBJDLW/Nexa/commit/2ff58e7f61d616a8070c1aec4a403eb14188c287))
* rebuild PNG/ICO icons via Pillow to eliminate tRNS warnings ([d0bb619](https://github.com/MLGBJDLW/Nexa/commit/d0bb619278a6b82729dd0e8766acf340fc4850f0))
* repair orphaned tool_calls in conversation history ([4a0f234](https://github.com/MLGBJDLW/Nexa/commit/4a0f234f1c41925d5621302ceb56224d714e3dca))
* resolve image paste not reaching LLM ([2a0c0ff](https://github.com/MLGBJDLW/Nexa/commit/2a0c0ff01da2d88fc3364a57f3ba4b17ac474c4f))
* resolve streaming freeze, render ordering, and iteration limit ([c4cf38d](https://github.com/MLGBJDLW/Nexa/commit/c4cf38da135e616eeca160f6ef84e5fed9ea77bf))
* resolve TS error + user-friendly Knowledge page language ([910adeb](https://github.com/MLGBJDLW/Nexa/commit/910adeb06f2b97ef47cf44dcb47d7e104c7da17d))
* resolve TS implicit any types + markdown lint ([a69a253](https://github.com/MLGBJDLW/Nexa/commit/a69a25391e4abacc6a239d32df9b331105ab932e))
* restore provider save and improve thinking streaming UX ([b425b32](https://github.com/MLGBJDLW/Nexa/commit/b425b323029adefa96444d8e9eba3a985be7ad93))
* restore streaming reply updates and round ordering ([d225969](https://github.com/MLGBJDLW/Nexa/commit/d225969f447d4a91a6f95c25190a609055f10e98))
* stabilize tool-calling flow and chat tool-call rendering ([8dd4c86](https://github.com/MLGBJDLW/Nexa/commit/8dd4c863984c998ef8bd9caafd237319cc2fafbe))
* suppress dead_code warning and fix libpng tRNS invalid chunks ([84b6245](https://github.com/MLGBJDLW/Nexa/commit/84b624555c79bb2c4eca9db6659c0aafe72dfc9a))
* sync release-please manifest to 0.1.9 and improve small-size logo ([5f16196](https://github.com/MLGBJDLW/Nexa/commit/5f16196b93104f309bb06a2e9a922473f2f3b257))
* tab state persistence, compile timeout, CI linting ([b61c16d](https://github.com/MLGBJDLW/Nexa/commit/b61c16d89607ec615ddf91485a1b16888b39d0b5))
* type implicit any params in Layout.tsx ([9f7e70d](https://github.com/MLGBJDLW/Nexa/commit/9f7e70d56ec84e7cee70da9914d4ae5da6b1b9bf))
* update @tauri-apps/plugin-dialog to v2.7.0 (match Rust crate) ([1242224](https://github.com/MLGBJDLW/Nexa/commit/1242224e8ab1ac372a6b5c340bcfb52688a5b784))
* **updater:** add createUpdaterArtifacts config and CI validation ([2413bed](https://github.com/MLGBJDLW/Nexa/commit/2413bed4bc2944fc29a2419c6f1686cee2564669))
* use jsonpath for TOML extra-file in release-please config ([dfaca88](https://github.com/MLGBJDLW/Nexa/commit/dfaca8889b426b7a32e200bb9c299207934de8ae))
* Windows npx.cmd, i18n, test connection cleanup for built-in MCP ([67f1522](https://github.com/MLGBJDLW/Nexa/commit/67f1522f3abfd8495afa0a3b6e87159dc56e225c))
* wire orphaned commands, fix i18n gaps, responsive sidebars ([b956e24](https://github.com/MLGBJDLW/Nexa/commit/b956e24e11d14e9f967fb63fec0ae0d62e52298e))


### Performance Improvements

* optimize data source scanning pipeline (9 improvements) ([cfb156e](https://github.com/MLGBJDLW/Nexa/commit/cfb156e7511b4baa8b5e85b7f9ee13787fc0ac95))

## [0.1.9](https://github.com/MLGBJDLW/Ask_Myself/compare/v0.1.8...v0.1.9) (2026-04-17)


### Features

* apply current workspace updates ([4179176](https://github.com/MLGBJDLW/Ask_Myself/commit/41791767c56deeeab00661300a6c4d00e42cddb1))
* **chat:** auto-collapse/follow thinking + persist image attachments ([b0df791](https://github.com/MLGBJDLW/Ask_Myself/commit/b0df791e0c2359f1b1596970cbd2c0365843f8b1))
* **desktop:** draggable sidebar tabs and persistent UI/window state ([d09a622](https://github.com/MLGBJDLW/Ask_Myself/commit/d09a6228c42051f6850b8aec5f57eb8eacda83da))
* **tools:** add run_shell tool with program whitelist and confirmation ([2364a66](https://github.com/MLGBJDLW/Ask_Myself/commit/2364a662a103d3a658ecc9ac5681f94b24db253e))


### Bug Fixes

* align Rust formatting with cargo fmt ([ddf3db4](https://github.com/MLGBJDLW/Ask_Myself/commit/ddf3db4dd199f2fb6890648a579dbe5e147a0776))
* **chat:** show unassigned conversations when no project is selected ([e94224a](https://github.com/MLGBJDLW/Ask_Myself/commit/e94224a917041bb912c38dc30196b1c5127d2360))
* **core:** handle UTF-8 char boundaries in edit_document str_replace ([69a7a40](https://github.com/MLGBJDLW/Ask_Myself/commit/69a7a4058877dca18937258195598c7b97d48577))

## [0.1.8](https://github.com/MLGBJDLW/Ask_Myself/compare/v0.1.7...v0.1.8) (2026-04-13)


### Features

* resolve 8 user-reported issues + add edit_document tool ([396e6fe](https://github.com/MLGBJDLW/Ask_Myself/commit/396e6fe6b1cf8f71015ce6c459310ac8bd247855))
* **search:** overhaul search pipeline for quality and reliability ([d5b0f18](https://github.com/MLGBJDLW/Ask_Myself/commit/d5b0f18a532ffd4837f75e155a68d4060accf767))


### Bug Fixes

* tab state persistence, compile timeout, CI linting ([b61c16d](https://github.com/MLGBJDLW/Ask_Myself/commit/b61c16d89607ec615ddf91485a1b16888b39d0b5))

## [0.1.7](https://github.com/MLGBJDLW/Ask_Myself/compare/v0.1.6...v0.1.7) (2026-04-11)


### Features

* **core:** split generate_document into specialized DOCX/XLSX/PPTX tools ([3cdd79c](https://github.com/MLGBJDLW/Ask_Myself/commit/3cdd79cb97f60a6e14cee1465d4c49082ac8e520))
* **core:** upgrade built-in skills with structured imperative instructions ([8be04be](https://github.com/MLGBJDLW/Ask_Myself/commit/8be04becc7dfa1bb9b5d7458d2d7c4cb55b87d16))
* **desktop:** add microphone device selector in settings ([55e42e1](https://github.com/MLGBJDLW/Ask_Myself/commit/55e42e1f5268bd5a05a47c027ad209ce3690a80d))
* **desktop:** add periodic knowledge health checks and insights ([8e982d7](https://github.com/MLGBJDLW/Ask_Myself/commit/8e982d71c10fd17b1433d01ec46622f2780a7727))
* **desktop:** auto-compile knowledge graph after file changes ([49767fe](https://github.com/MLGBJDLW/Ask_Myself/commit/49767fe529ca15ba3609e84790b464c12f5563d7))


### Bug Fixes

* **core:** resolve all i64/String document ID mismatches across compile subsystem ([343e70c](https://github.com/MLGBJDLW/Ask_Myself/commit/343e70cf8805c12595a812cd325e70b3ea3df98d))

## [0.1.6](https://github.com/MLGBJDLW/Ask_Myself/compare/v0.1.5...v0.1.6) (2026-04-11)


### Features

* **core:** add persistent scan error tracking with retry backoff ([c588130](https://github.com/MLGBJDLW/Ask_Myself/commit/c5881309ef06f3dbbe30976192543ed75ab95b31))


### Bug Fixes

* **core:** correct column names and types in lint and knowledge_loop ([8cc1b59](https://github.com/MLGBJDLW/Ask_Myself/commit/8cc1b59b1fd24c5ba323c9b1cba9da3e3ad6c4b4))
* **updater:** add createUpdaterArtifacts config and CI validation ([2413bed](https://github.com/MLGBJDLW/Ask_Myself/commit/2413bed4bc2944fc29a2419c6f1686cee2564669))

## [0.1.5](https://github.com/MLGBJDLW/Ask_Myself/compare/v0.1.4...v0.1.5) (2026-04-10)


### Features

* add auto-update detection and in-app update ([14f8a8a](https://github.com/MLGBJDLW/Ask_Myself/commit/14f8a8a860e84f0e74df5314af7638185b09e8da))
* add ErrorBoundary, onboarding wizard, embedding warning, API key encryption ([05e0d75](https://github.com/MLGBJDLW/Ask_Myself/commit/05e0d759e7d93be0054e4f9ce32877711a5e9ce2))
* add support for .doc, .ppt, .epub, .odt/.ods/.odp and HTML tag stripping ([c2dcac7](https://github.com/MLGBJDLW/Ask_Myself/commit/c2dcac7ff6ddb709df7bc312b2bdd435446fd037))


### Bug Fixes

* document attachments, vision detection, agent search behavior, version sync ([6502ade](https://github.com/MLGBJDLW/Ask_Myself/commit/6502ade48b3c8a824ac3d228a8b621761002da09))
* resolve image paste not reaching LLM ([2a0c0ff](https://github.com/MLGBJDLW/Ask_Myself/commit/2a0c0ff01da2d88fc3364a57f3ba4b17ac474c4f))

## [0.1.4](https://github.com/MLGBJDLW/Ask_Myself/compare/v0.1.3...v0.1.4) (2026-04-10)


### Bug Fixes

* handle models without token_type_ids input & add model management ([a0b4781](https://github.com/MLGBJDLW/Ask_Myself/commit/a0b478154b19ae9eba9b290a7b5e8e2e2d12a1b4))

## [0.1.3](https://github.com/MLGBJDLW/Ask_Myself/compare/v0.1.2...v0.1.3) (2026-04-08)


### Bug Fixes

* generate all Tauri icon sizes and upgrade Linux runner ([1dc210f](https://github.com/MLGBJDLW/Nexa/commit/1dc210f4394e421021ccc9c8706be549d7412801))

## [0.1.2](https://github.com/MLGBJDLW/Nexa/compare/v0.1.1...v0.1.2) (2026-04-08)


### Bug Fixes

* convert icon.png to RGBA and fix compiler warnings ([50acc0f](https://github.com/MLGBJDLW/Nexa/commit/50acc0f6f5c954683d5cb77c2119c1999c42ae8e))

## [0.1.1](https://github.com/MLGBJDLW/Nexa/compare/v0.1.0...v0.1.1) (2026-04-08)


### Bug Fixes

* citation links broken by rehype-sanitize stripping custom protocols ([5ca391c](https://github.com/MLGBJDLW/Nexa/commit/5ca391c415f9faf037f454114f538ddfc35d9623))
* move release-please config to repo root for manifest mode ([191e371](https://github.com/MLGBJDLW/Nexa/commit/191e3714245dc53009ad383760a19a892bc9a53d))
* use jsonpath for TOML extra-file in release-please config ([dfaca88](https://github.com/MLGBJDLW/Nexa/commit/dfaca8889b426b7a32e200bb9c299207934de8ae))
