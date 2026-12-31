# Changelog

## [0.6.30](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.29...nexa-mobile-v0.6.30) (2026-12-31)

### Highlights

- Slide along the right edge of a long conversation to preview a prompt, then release to jump. The markers sit beside the conversation and stay above the composer.
- Choose system, full or reduced motion. The interface picks up changes when the app returns to the foreground.
- In paired chat, follow advisor progress, read individual suggestions and see when a reviewer times out.
- Find active workers by name in Fleet and Tasks. Repeated names have numbers to distinguish them.
- Steer an active task or dismiss a pending approval while another chat starts. Interrupted approvals clear from the screen.
- Replies appear sooner after text arrives. Long tool histories reuse previous rows as new text streams in, with the existing reveal animation.
- Chat prepares less data before the first reply. The model picker loads details for each provider as needed.
- Inspect Word images and page sections, jump to a PowerPoint slide and open a distant Excel cell without rendering the entire workbook. Reopening a page checks the document version. CSV and TSV files use the same grid.
- Configure Qwen Audio 4 transcription for an eligible workspace in Beijing or Singapore. Switching the saved service address clears the previous credential. Existing voice defaults stay in place.

### Features

* **agent:** speed up first replies, show advisor feedback and interrupt active work ([#729](https://github.com/MLGBJDLW/Nexa/issues/729)) ([2d2e8ef](https://github.com/MLGBJDLW/Nexa/commit/2d2e8ef86e059db28a571f3e9f32049bbc0688ab))
* **office:** preserve existing documents, isolate scratch files and improve previews ([#731](https://github.com/MLGBJDLW/Nexa/issues/731)) ([9b6748c](https://github.com/MLGBJDLW/Nexa/commit/9b6748cc9c71e2bce6a2eafb5b223768602b5ecf))
* **speech:** support Qwen Audio 4 and retire expired OpenRouter speech routes ([#730](https://github.com/MLGBJDLW/Nexa/issues/730)) ([748e383](https://github.com/MLGBJDLW/Nexa/commit/748e3830adb405a802818183dfbb5ced8194abe3))

## [0.6.29](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.28...nexa-mobile-v0.6.29) (2026-12-30)

### Highlights

- Open an installed app by name, including supported English and Simplified Chinese launcher labels. If the right app is already in front, Nexa keeps your current page.
- Continue from opening an app to finding a named control. Nexa checks the screen again and can scroll a single identifiable list before asking for help.
- The mobile control panel displays and reads a reply only when it belongs to the completed task. It discards unfinished replies after interruption and respects late input receipts.
- Continuous voice input handles consecutive noise captions and recognizes more stop and takeover commands.
- Select compatible OpenRouter Realtime models for duplex calls. Voice tools require a separate choice for each call.

### Features

* **nexa-mode:** improve task continuity, voice, chat and worker controls ([#726](https://github.com/MLGBJDLW/Nexa/pull/726)) ([2c7440b](https://github.com/MLGBJDLW/Nexa/commit/2c7440b2c773bbc0eadd765b19fa04bcfcd7ed1c))

## [0.6.28](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.27...nexa-mobile-v0.6.28) (2026-12-29)

### Highlights

- Ask Android to tap a named control, enter text and scroll in one request. Nexa checks the effect at each step and can refresh a stale view before sending input.
- Taps survive unrelated animation and missing browser clicks. Use the pen, arrow or rectangle in a paired screen viewer to mark a point locally without operating the other device.
- Save, test or remove a dedicated voice key on the phone, including Grok Voice and StepAudio Realtime. Pick an account region and voice, and review suggested upgrades before saving. A removed voice key cannot silently send calls to a different account.
- Select Deepgram Aura voices and see when automatic read-aloud starts on supported devices.
- Get an immediate local result for short subtraction requests such as `82-17`, even when offline.
- Nexa checks the last page of control receipts before reporting completion. Confirmed phone actions no longer appear as uncertain after a successful tap or scroll.
- Updated the shared model catalogs and bundled SQLCipher.

### Features

* **nexa-mode:** verify continuous control, voice corrections and model routes ([#721](https://github.com/MLGBJDLW/Nexa/issues/721)) ([c3fb4d6](https://github.com/MLGBJDLW/Nexa/commit/c3fb4d6c9f4677b6ec18d3079c5e1f15eb779ab2))

## [0.6.27](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.26...nexa-mobile-v0.6.27) (2026-12-28)

### Highlights

- Share your Android screen with a supported live observation session. Choose what to share in Android and stop from the notification. Observation uses no microphone or input tools.
- Fill two or three named blank fields in one request. Nexa checks each field and the current screen before moving on, and stops if the target changes or the result is uncertain.
- Switching between paired computers now stops the old task first. A disconnected or replaced pairing cannot silently redirect a command.
- Keep named notes with local tasks and goals. New archived context and large chat image chunks use the device key. Back up your data before moving devices.

### Features

* **nexa-mode:** verify desktop actions and resume work across agent and device handoffs ([#717](https://github.com/MLGBJDLW/Nexa/issues/717)) ([e8d7c05](https://github.com/MLGBJDLW/Nexa/commit/e8d7c05cfe3fdbc482b065d316f61c47e80077d0))

## [0.6.26](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.25...nexa-mobile-v0.6.26) (2026-12-27)

### Highlights

- In Nexa Mode, turn on **Hands-free dictation** and **Keep voice active in the background**, then tap the microphone before switching apps. Turn on **Read replies automatically** to keep talking after a reply. Stop listening from the Android notification.
- Background voice is optional and remembers your choice for each device. Nexa uses one microphone session and keeps the selected paired computer connected during the call.
- Ask Nexa to open an installed app by name. On this phone, it checks for a unique launcher match and uses Android accessibility controls for supported taps, text entry and scrolling.
- Nexa rechecks the screen after the keyboard or a window moves. It protects unsent drafts near the edges of scaled buttons and avoids repeating an action when Android has not confirmed the result.


### Features

* **nexa-mode:** prefer native actions and keep Android voice active across apps ([#713](https://github.com/MLGBJDLW/Nexa/issues/713)) ([98355ef](https://github.com/MLGBJDLW/Nexa/commit/98355efbfe1327752b2752714f9ab217f1742e0d))

## [0.6.25](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.24...nexa-mobile-v0.6.25) (2026-12-27)

### Highlights

- Nexa Mode starts device tasks directly without a separate read-only setting. You can still ask to see where to tap or request a draft without sending it.
- Android taps, double taps and scrolling use the current screen size and orientation. Nexa checks the target again when the interface changes.
- Voice commands keep their intent when phrased as questions. Expand a longer reply for details without listening to tool output or internal plans.
- On a paired computer, Nexa can follow the visible desktop, restore an existing app and continue a task after a verified search.


### Features

* **computer-use:** unify desktop navigation, voice controls and mobile gestures ([#710](https://github.com/MLGBJDLW/Nexa/issues/710)) ([6afe997](https://github.com/MLGBJDLW/Nexa/commit/6afe9976f0eeae6a2f2071f8ba6c52d738a71542))

## [0.6.24](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.23...nexa-mobile-v0.6.24) (2026-12-27)

### Highlights

- Open Nexa Mode from the composer or **Computer Use** settings. The panel shows whether a request will run on this phone or on a paired computer. Opening it leaves the microphone off.
- Type, dictate hands-free or choose a compatible realtime voice connection. Interrupt a request, review an approval and optionally have replies read aloud. Listening pauses during playback.
- Ask where a button is to point it out without tapping it. With Android accessibility enabled, Nexa can match a uniquely named button locally and draw an arrow or circle. The guide disappears if the target changes.
- See simple calculations and conversions while the conversation is being saved. **Response timing** shows when requests start, when replies appear and when execution finishes.
- Improved microphone permission handling, layout stability on small screens and recovery after stopping a request. Late voice results cannot take over a new task.

### Features

* **computer-use:** add Pet controls, faster answers and Android voice guidance ([#706](https://github.com/MLGBJDLW/Nexa/issues/706)) ([44a91e7](https://github.com/MLGBJDLW/Nexa/commit/44a91e7941b7ba974f8dc679c297184eab917c53))

## [0.6.23](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.22...nexa-mobile-v0.6.23) (2026-12-26)

### Highlights

- Set a goal in chat, check progress with `/goal`, pause it, resume from the current objective or clear it. Goal controls stay separate from ordinary follow-up messages.
- When connected to a compatible desktop, your phone can pause the matching goal and running task together. Local goals can record verification after file changes.
- Phone settings explain how Nexa Mode handles local screen observations. Desktop and phone share updated model choices and speech limits.

### Features

* **agent:** run shell jobs concurrently, verify Fast actions and resume goals ([#703](https://github.com/MLGBJDLW/Nexa/issues/703)) ([0391f64](https://github.com/MLGBJDLW/Nexa/commit/0391f64eabb723bd0249ded4fb56ab9b4e3cdf3a))

## [0.6.22](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.21...nexa-mobile-v0.6.22) (2026-12-24)

### Highlights

- Choose **Retry** after stopping a task on the phone or a paired computer. Nexa reuses the original prompt, attachments and connection. Newer activity on another device protects the updated conversation from an outdated Retry. **Resume** continues from a checkpoint.
- Open **Settings → Computer Use** to choose Standard or Fast for local tasks and manage access for paired computers. Fast can use tokens and plan quota more quickly. Paired desktops keep their own speed and approval settings.
- Stop remains within reach while you type a correction on a narrow screen. Supported voice calls accept text without requiring you to unmute the microphone.
- Android rechecks the target before tapping or typing. Dismissing the task notification, blocking its channel or disabling accessibility ends remote control. After restoring permissions, explicitly grant access to the computer again.
- The updated model catalog reflects regional availability and the image and tool capabilities of the selected connection.

### Features

* **computer-use:** add Fast controls and retry interrupted turns ([#700](https://github.com/MLGBJDLW/Nexa/issues/700)) ([ac968fd](https://github.com/MLGBJDLW/Nexa/commit/ac968fdb4bf7f81b4759a98c61e416a61b16d07f))

## [0.6.21](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.20...nexa-mobile-v0.6.21) (2026-12-22)

### Highlights

- Start a voice call in an existing text chat. Nexa brings recent questions, answers and task outcomes into the call, even when the voice model differs from the chat model.
- Listen to long replies as audio arrives in bursts. A brief change of audio device can resume playback, and hanging up clears the queue.
- Stop a read-aloud request and start another without the previous request cutting it off. Android reads long text in smaller phrases and reports stalled playback so you can retry.
- Follow the current execution checklist in chat. Routine handoff notes stay out of the activity list.
- See the new particle animation during startup, with a still mark when reduced motion is enabled. Gemini Live Duplex 1 is available on supported connections.

### Features

* **live:** preserve duplex replies and chat history, improve read-aloud, progress and model support ([#697](https://github.com/MLGBJDLW/Nexa/issues/697)) ([7474ca4](https://github.com/MLGBJDLW/Nexa/commit/7474ca4f2261bc500911ae53efd4ac47d8db0e13))

## [0.6.20](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.19...nexa-mobile-v0.6.20) (2026-12-20)

### Highlights

- Choose a model in chat, restore the saved default, or make a model the default on this phone. A conversation override stays separate from the saved default.
- Paired chat now sends the selected model when you switch back to the same connection. The next message uses the settings shown in the picker.
- Pick a DeepSeek search account from one setting, including when multiple accounts share a display name.
- Follow provisional captions as they change and read consecutive remarks from one speaker together. Selecting a segment keeps its own timestamp and editing controls. Active Android captions refresh sooner while the screen is visible.

### Features

* **mobile:** simplify model selection and DeepSeek search settings and improve live captions ([#692](https://github.com/MLGBJDLW/Nexa/issues/692)) ([15f6f1c](https://github.com/MLGBJDLW/Nexa/commit/15f6f1c64124e8f2b9c04d02379a4fec2e2176f9))

## [0.6.19](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.18...nexa-mobile-v0.6.19) (2026-12-19)

### Highlights

- Archive an older chat after a question fails or expires. Restore a pending question and retry previously saved answers without typing them again. A paired desktop must also support saved-answer recovery.
- Stop acts on the selected run on this phone and on updated paired desktops. Reopening an interrupted chat no longer repeats a reply that was already saved.
- View the conversation and archive lists together on narrow screens. Replacing search text keeps the best matching model in view, including when the keyboard is open.
- While you inspect a paired screen, hidden chat polls pause. Pending approvals can still arrive, and the chat refreshes when you return.
- Keep speech and transcription choices tied to the correct account. When a provider retires a choice, you can select its replacement explicitly.

### Bug Fixes

* **agent:** preserve ACP follow-ups, close workspace sessions and recover failed chats ([#688](https://github.com/MLGBJDLW/Nexa/issues/688)) ([90b9a5c](https://github.com/MLGBJDLW/Nexa/commit/90b9a5cc62bd86e84c8391edf513d5ec8786dfab))

## [0.6.18](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.17...nexa-mobile-v0.6.18) (2026-12-19)

### Highlights

- Tap a choice, enter your own answer or explicitly skip an ordinary question. The card keeps your input if submission fails and prevents duplicate taps while it is sending.
- Continue the original task on the phone or on a paired desktop. A retry after a lost response checks the saved answer before starting any more work.
- Use the new Deepgram Flux streaming models on supported accounts. Meeting transcription keeps the latest turn when recording stops.
- Follow shared file, web and evidence references more easily on small screens.

### Features

* **agent:** improve screen control, mobile answers and memory reliability ([#686](https://github.com/MLGBJDLW/Nexa/issues/686)) ([747789a](https://github.com/MLGBJDLW/Nexa/commit/747789a102b09b517c27102367432616684e615d))
* **catalog:** update provider models, real-time audio, video and ACP support ([#684](https://github.com/MLGBJDLW/Nexa/issues/684)) ([fc56434](https://github.com/MLGBJDLW/Nexa/commit/fc564342893ef6d893158bc317c672c24cb11114))

## [0.6.17](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.16...nexa-mobile-v0.6.17) (2026-12-14)

### Highlights

- Choose a meeting transcription service and model separately from the analysis model. Android shows compatible 16 kHz routes and marks models with built-in speaker labels.
- Name a speaker once to update past and future lines in the meeting. When the service supplies no labels, Nexa estimates speaker groups on the device. Review similar or overlapping voices before relying on assignments.
- Copy one updated set of minutes, action items or open questions. Live translations and the corrected transcript remain in order.
- Mute and resume the microphone during a meeting. Stop capture releases the microphone while the remaining captions and recording finish saving.

### Features

* **meetings:** Add speaker grouping, rolling notes, responsive capture and DeepSeek Flash 1214 support ([#680](https://github.com/MLGBJDLW/Nexa/issues/680)) ([99cd97f](https://github.com/MLGBJDLW/Nexa/commit/99cd97fb5d5f96dca4e99ddfce50bb8eb8008ab9))

## [0.6.16](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.15...nexa-mobile-v0.6.16) (2026-12-13)

### Highlights

- Add a photo, take a picture or select a file from the + menu. Preview, zoom and remove attachments before sending. Large PNG, JPEG and WebP images can be compressed locally without changing the original.
- Read scrolling screenshots at a comfortable width. Switch conversations while an image is processing and return to the correct draft.
- Keep drafts and settings in place while switching views. Tab animations respect reduced motion, and long chats do less work while you type.
- Open live observation and meeting notes separately. Choose supported Deepgram Nova models and languages for realtime transcription.

### Features

* **runtime:** preserve long sessions, improve mobile attachments and refresh model support ([#674](https://github.com/MLGBJDLW/Nexa/issues/674)) ([f719c4f](https://github.com/MLGBJDLW/Nexa/commit/f719c4f2f61f09d3ae7570c8f1860c0d3bd41755))

## [0.6.15](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.14...nexa-mobile-v0.6.15) (2026-12-12)

### Highlights

- Keep standalone meeting audio through temporary database stalls and improve speech recovery after a connection drops. Previously sealed audio remains available after an interrupted recording.
- Use a separate persistent reasoning option for Astra 6.3 without shifting the fixed slider levels. Startup transitions also respect the device's reduced motion setting.
- Optimize event history on demand without rebuilding an entire database in memory. New Android databases return free pages incrementally and older files reuse them. Keep a backup before downgrading.
- Stop interrupted screen captures sooner and recheck visible targets before applying delayed taps.

### Features

* **runtime:** harden long sessions, refine reasoning controls and reclaim local storage ([#671](https://github.com/MLGBJDLW/Nexa/issues/671)) ([b6d2eb8](https://github.com/MLGBJDLW/Nexa/commit/b6d2eb835feac2e26046f07e6a5bdd76411764a4))

## [0.6.14](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.13...nexa-mobile-v0.6.14) (2026-12-12)

### Highlights

- Choose GPT-6.3 Astra in phone chat with a supported connection. Persistent can work for up to 24 hours per task and may cost more. Keep the host running and connected. Live meetings use a fixed reasoning level.
- Meeting playback releases finished audio chunks as it goes. Long transcripts and summaries stay responsive without dropping audio samples or hiding earlier entries.
- If phone chat cannot register its event listeners, retry from the chat screen. Nexa clears partial subscriptions before reconnecting.

### Features

* **models:** support GPT-6.3 Astra Persistent and reduce startup and meeting memory ([#667](https://github.com/MLGBJDLW/Nexa/issues/667)) ([a0d3e29](https://github.com/MLGBJDLW/Nexa/commit/a0d3e29424b66ffb163fae885cd5ed3aeb060f63))

## [0.6.13](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.12...nexa-mobile-v0.6.13) (2026-12-11)

### Highlights

- Start Meeting assistant from phone setup or the drawer without pairing a computer. Audio-only meetings can continue with the screen locked. Allow notifications to return, mute or stop.
- Use Tencent ASR V2 or Deepgram Nova-3 for speaker labels, then choose a model for translations, minutes, action items or open questions. Review speaker assignments after reconnecting.
- Streaming recognition can retry up to two minutes of unconfirmed audio. Dedicated OpenAI and Gemini translation reconnect with new audio. If you save audio, you can listen to marked caption gaps.
- Record offline with encrypted checkpoints. Reopen interrupted recordings, confirm the cloud dictation destination and resume transcription from the first unfinished segment before generating a report.

### Features

* **mobile:** run standalone meetings through screen lock and network interruptions ([#664](https://github.com/MLGBJDLW/Nexa/issues/664)) ([9228406](https://github.com/MLGBJDLW/Nexa/commit/922840669344455fb55f3dd2f0372bcd37f537b7))

## [0.6.12](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.11...nexa-mobile-v0.6.12) (2026-12-11)

### Highlights

- Choose minutes, live translation, action items or open questions in the phone meeting workspace. Switch between the transcript and results, mute from the pinned controls and confirm before closing an active capture.
- Record on the phone without a model connection, or opt in to an encrypted local copy during online meetings. Preview speakers while muted and listen back to recorded intervals that missed live captions.
- Correct speaker names and transcript lines, mark highlights and generate a report after capture. Standalone online meetings use native Live models. Pair with an updated desktop for incremental transcription and experimental speaker labels.
- Add a title, timestamps, key points and tasks to quick meeting notes. Review the prepared chat draft before sending it.
- Long reports on paired phones can now finish across multiple batches. Disconnecting the phone cancels the pending request.

### Features

* **live:** add editable meeting transcripts, live translation and local recording on desktop and mobile ([#662](https://github.com/MLGBJDLW/Nexa/issues/662)) ([03bca9d](https://github.com/MLGBJDLW/Nexa/commit/03bca9d4cdfda2c5d111ca577c649cf3d95d2fc1))

## [0.6.11](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.10...nexa-mobile-v0.6.11) (2026-12-08)

### Highlights

- On a standalone phone, OpenRouter now omits Amazon Nova Premier v1 from new chat connections. Existing connections keep their saved model IDs.
- The bundled catalog marks the free NVIDIA Nemotron 3 embedding route as retired and preserves its original model ID and 2,048 dimensions. Ling 3.0 Flash VL remains available through DeepInfra ahead of its scheduled December 15 retirement.

The catalog changes and route evidence are recorded in [PR #657](https://github.com/MLGBJDLW/Nexa/pull/657).

## [0.6.10](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.9...nexa-mobile-v0.6.10) (2026-12-08)

### Highlights

- Choose a voice for supported duplex models on a standalone phone or through a paired desktop. Reopen the same chat to continue with its saved conversation and recent task outcomes.
- GPT Live absorbs short gaps in incoming audio. If a Gemini call briefly loses its connection between turns, it can resume with a valid provider checkpoint.
- Tap or drag across Sunlit shoal, Forest stream or Moonlit pool during a call. The expanded transcript provides more space to read on a phone.
- Read aloud skips citation markers, footnotes and raw URLs. OpenRouter speech settings can refresh the voices available for the selected model.

### Features

* **catalog:** update serving models, video contracts, and speech voices ([9ccaf9f](https://github.com/MLGBJDLW/Nexa/commit/9ccaf9f057e96cb28a1b63886954b34a5baac7a7))
* **live:** restore chat history and honor duplex voice choices ([05507d8](https://github.com/MLGBJDLW/Nexa/commit/05507d8a5a601bb18044ed3e88d96274b52434fd))


### Bug Fixes

* **catalog:** retire unavailable OpenRouter routes ([#648](https://github.com/MLGBJDLW/Nexa/issues/648)) ([e09d7da](https://github.com/MLGBJDLW/Nexa/commit/e09d7daf0f9d8913f30ac1492b45d8f6cf87f47c))

## [0.6.9](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.8...nexa-mobile-v0.6.9) (2026-12-05)


### Highlights

- Connect to an Ollama, Strata, LM Studio or compatible server over HTTP to see the selected model’s reported window and thinking options. In Context & compaction you can save a ceiling and an effort value per connection and model.
- Long chats reserve room for a reply and compact or fork before reaching the configured budget. A server-reported allocation can lower a saved ceiling after the model reloads.
- On speakerphone, duplex calls filter reply audio that the microphone picks up and keep a caller’s interruption audible. Gemini Live follows the configured proxy and can make several tool calls for the same spoken request.
- OpenAI Realtime now accepts the Computer Use tool declaration during setup. Local tool calls preserve their arguments and get specific feedback when an input needs correcting.

### Features

* **chat:** honor self-hosted limits, repair live tools and rewind workspace steps ([#647](https://github.com/MLGBJDLW/Nexa/issues/647)) ([53e1018](https://github.com/MLGBJDLW/Nexa/commit/53e101857db924a170f77725c96277dcfd69f38b))

## [0.6.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.7...nexa-mobile-v0.6.8) (2026-12-04)

### Highlights

- Tap the waveform in an empty local or paired chat to enter the same overhead particle lake as on desktop. The scene follows speech and the active theme. A paired phone can use the computer’s custom colors.
- Configure duplex voice and its model in a collapsible settings section. Find camera and other available visual inputs in the capture menu. Qwen Audio Live skips overlapping reply audio.
- A paired GitHub Copilot CLI session now loads thinking options for the model you select. Local and shared connections use the thinking levels advertised by their runtime, including Qwen4 35B on a compatible Strata instance.
- Connection lists and model pickers use bundled provider artwork. OpenRouter speech offers model-specific voices and formats on compatible connections.

### Features

* **chat:** upgrade duplex calls, agent sidebars and provider controls ([#644](https://github.com/MLGBJDLW/Nexa/issues/644)) ([f782c40](https://github.com/MLGBJDLW/Nexa/commit/f782c40c0e681f12ac6b78cbb7bf71deddcc0493))

## [0.6.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.6...nexa-mobile-v0.6.7) (2026-12-03)

### Highlights

- Add your own summary instructions to a meeting, keep them with its transcript, and reopen either after closing the panel. Create summary opens an editable chat draft.
- Insert timestamps and attach photos while taking meeting notes. Stored transcript and prompt drafts belong to the selected conversation and connection.
- Open, close and delete Live recording details on Android and on a connected computer that supports recording management. Older recordings load one page at a time.
- Choose Gemini 4 Live when starting a native Live session with a supported Google connection.

### Features

* **workspace:** restore agent controls and manage recordings across devices ([#641](https://github.com/MLGBJDLW/Nexa/issues/641)) ([58a2d4c](https://github.com/MLGBJDLW/Nexa/commit/58a2d4c502bc1f454e9006df7f28c2f84f26e63d))

## [0.6.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.5...nexa-mobile-v0.6.6) (2026-12-02)

### Highlights

- Start a two-way voice call from the empty send button in local or paired chat. Typing or attaching a file restores Send. The phone can reuse an eligible saved API connection automatically. Local credentials stay on Android and paired credentials stay on the computer.
- Sent messages now fit their text. Copy and edit sit beside a short message and retain full-size touch targets on narrow screens.
- Start a Live session in local Android chat, choose the camera and save a summary in the conversation. Paired chats can follow approved tools and background tasks on the connected desktop.
- Use Qwen Audio 3.1 Live with a workspace-specific Model Studio connection in Beijing or Singapore. Mute pauses microphone transmission while the call stays connected. Hanging up releases the Android audio tracks.
- Open Fleet to see shared task status. Disconnecting or revoking the pairing closes the active computer workspace and releases its media capture.
- Select GLM-5.4 from regional API and plan presets, including Beijing Alibaba Model Studio, Zhipu, Z.AI, Tencent TokenHub and Volcengine Ark. The phone saves each connection's model ID and billing endpoint.
- Refresh an Alibaba Model Studio workspace connection on the phone to see its regional catalog and account-specific model IDs.


### Features

* **agent:** add Fleet workspaces, realtime tools and visible computer control ([#636](https://github.com/MLGBJDLW/Nexa/issues/636)) ([28163e8](https://github.com/MLGBJDLW/Nexa/commit/28163e88c0077d84b5a2f5fadb9d68cd332c3b01))

## [0.6.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.4...nexa-mobile-v0.6.5) (2026-12-02)

### Fixes

- Save a voice model in Nexa Desktop 0.22.6, then tap **Start voice chat** in a paired **Computer chat** on Android. Changes to the desktop voice model take effect on the next call.
- Tap **Mute microphone** to keep listening, or use the red **End voice chat** button to hang up. The phone confirms that the microphone is off and offers **Start voice chat again** in the same conversation. [Voice controls](https://github.com/MLGBJDLW/Nexa/pull/632) · [Android guide](https://github.com/MLGBJDLW/Nexa/pull/634)

## [0.6.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.3...nexa-mobile-v0.6.4) (2026-12-01)

### Improvements

- Open **Field work orders** in the paired workspace to download the missing Excel records assigned to this phone. Fill them offline by equipment or business identifier, attach a photo when requested, or record why an item could not be identified.
- Return saved answers after reconnecting. The desktop checks the current permission and matches each answer by its identifier, even after spreadsheet rows move. Review conflicts and approved changes before exporting an Excel draft. A failed return keeps the local draft available for review or retry.

## [0.6.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.2...nexa-mobile-v0.6.3) (2026-12-01)

- Start **Voice conversation** in the **Computer chat** composer when paired with a desktop that supports duplex chat. Replies play automatically, and you can interrupt by speaking.
- Ask the paired computer to use tools and run background tasks. Approvals, transcripts and task results stay in the same chat. You can give a follow-up instruction by voice while work is underway.

## [0.6.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.1...nexa-mobile-v0.6.2) (2026-12-01)

### Improvements

- Open Live in a paired computer chat to choose an OpenAI, Gemini or Qwen duplex voice model and reuse its saved API key. Press **Start Live** when you are ready to use the microphone.
- Start typing while the rich text editor loads. When you switch chats, unsent images can move to encrypted temporary storage to free up memory.
- Scroll through long conversations with fewer messages mounted on screen. Older messages stay available as you scroll back.

### Fixes

- Reconnect to a paired computer after its public address changes. Nexa verifies the computer’s identity before using the new address and drops retired routes.
- Keep local runs active and preserve their final status when a slow save temporarily fills the event queue.

## [0.6.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.6.0...nexa-mobile-v0.6.1) (2026-11-30)

### Improvements

- Hold a two-way voice conversation in a paired computer chat with OpenAI Realtime, Gemini Live or Qwen Realtime. Interrupt the reply and continue speaking. Older paired hosts keep their existing observation mode.
- Android requests microphone access through the native permission dialog. Leaving Live, switching hosts or putting the app in the background releases active media. Reopen Live to start a new capture.

## [0.6.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.5.2...nexa-mobile-v0.6.0) (2026-11-30)

### Improvements

- Enable workspace sharing on both devices when pairing, then open **Working sets** to browse the computer’s shared projects and sources. Accept a collection or project for offline use, send a phone file to a desktop project’s Inbox, or continue a conversation on the other device.
- In **This phone**, search saved passages offline and open their cited locations when the original is available. Default privacy rules protect full PDF and Office originals. Their permitted passages remain searchable with citations, and you can explicitly copy the full file to **Files**. Tightening privacy settings withdraws saved packs. Save them again to apply the new rules.
- Share documents into Nexa from Android or use the system file picker. Supported documents are indexed in the phone Inbox for local chat. Field notes keep timestamped observations and photos together, and you can reopen a photo from the saved conversation.
- Use the Quick Settings tile or home-screen widget to open frequent actions. Start a foreground chat with notifications turned off. Android Back closes the active preview or panel first. The floating assistant keeps a screen translation temporary until you choose to continue it in chat.
- Review skills, themes and redaction rules sent from a paired computer before accepting them. New skills arrive disabled. Selected search, dictation and read-aloud credentials can also be shared with recipient review.

## [0.5.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.5.1...nexa-mobile-v0.5.2) (2026-11-29)

### Improvements

- Type immediately after a reply or after opening a new chat. The composer keeps the first character and in-progress keyboard composition. Android Back can dismiss the keyboard or drawer and keep an active agent task alive.
- When connected to a computer, view the selected desktop share and enable input for its current window. Changing the source or reconnecting clears the previous frame and control selection. Delivery receipts show whether the computer received or verified an action.
- Share an Android app with a paired computer through the existing device permission. Unchanged app screens skip image encoding, stale taps are rejected and the control indicator stays in place across an active task. Turning off the grant ends its viewers.
- Paired connections reuse their network client. When the preferred route stalls, the phone can use another verified address for the same computer without repeating the action.

## [0.5.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.5.0...nexa-mobile-v0.5.1) (2026-11-28)

### Improvements

- Run tasks in multiple conversations at the same time. The Task Center in the conversation drawer shows active and previous runs. Drafts, files, approvals, steering and cancellation stay with their chat. The Android notification can stop all foreground tasks.
- Tap the message field to type immediately or long-press for the system editing menu. The rotating plus button opens a vertical action menu. Inline suggestions fit within the field, and expanded reasoning can be collapsed from its last line.
- Use slash commands for common chat tasks or choose **Improve prompt** to preview a draft rewrite. Apply a suggestion before sending it. Supported connections can use the selected model.
- Open **Meeting notes** from the conversation drawer to listen across speech segments, edit the transcript and prepare a summary or chat draft.
- The model picker wraps long route details and identifies retired saved IDs. New file rollback checkpoints can use verified lossless compression.

## [0.5.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.4.2...nexa-mobile-v0.5.0) (2026-11-25)

### Breaking changes

- Experimental Code Mode returns the selected script value directly. Each live tool call has its own activity receipt. Enable the feature in Agent behavior to use it.

### Improvements

- Enable experimental Code Mode in Agent behavior to call local tools from a script. The phone can read several files, combine their results and return just the answer to the model. A chat running on a paired computer uses that computer’s setting.
- Data & Privacy shows how much of the database allocation SQLite can reuse. A striped portion marks reusable pages. The storage total counts recent writes in the write-ahead log once.

## [0.4.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.4.1...nexa-mobile-v0.4.2) (2026-11-24)

### Improvements

- Nexa Mobile shows a loading indicator as soon as the app opens. Connected particles separate and regroup between a spiral, the Nexa mark and a helix. Reduced motion keeps the mark still.
- Paired chat displays average generation speed across measured requests. Reconnecting or receiving a repeated usage update preserves the average. Choosing another model or connection starts a fresh measurement.
- Update the cookie dependency to 0.18.3 for the upstream private-cookie security fix.

## [0.4.1](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.4.0...nexa-mobile-v0.4.1) (2026-11-23)

### Features

- Compose and paste Markdown in one editable field on the phone. Formatting updates as you type, and pasting formatted text inserts one copy.
- Install selected skills into the phone's private library from supported `npx skills add` commands and activate them for the agent.
- Choose compatible speech and web features after saving an API key. Linked features use the saved account, its region and its configured endpoint.
- Loading indicators cycle through a vortex, the Nexa logo and a DNA double helix. Reduced motion shows the stationary logo.

### Bug Fixes

- Preserve long drafts, caret position and mobile input-method composition when editing or sending a message.
- Verify privacy-protected context during Fork and restore the same checkpoint when a conversation reopens.
- Update the native URL parser to version 2.5.9.

## [0.4.0](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.16...nexa-mobile-v0.4.0) (2026-11-20)

### Features

- Expand the sidebar search button to find conversations by title or message text. Open an older reply directly, including conversations in other project folders or on a paired desktop. Archive results open read-only and can be restored explicitly.
- See Markdown while composing and in sent messages. Choose Fast or Ultrafast in the reasoning controls when your provider and account offer it.
- Give each phone project folder its own icon. Tap the current icon to choose among 30 styles.
- Expand storage categories to see locations, sizes and cleanup guidance, and control agent access to the measured report for the current app session. [Search, storage and model controls](https://github.com/MLGBJDLW/Nexa/pull/587)

### Bug Fixes

- Preserve valid DeepSeek tool turns, route Qwen4 Max on the supported Alibaba Token Plan endpoints, and keep paid speed choices tied to their original account and model.
- Keep a completed conversation idle while reading an older search result. Sending a message or returning to the bottom resumes the live transcript.

## [0.3.16](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.15...nexa-mobile-v0.3.16) (2026-11-19)

### Features

- Apply a GIF, MP4 or WebM background to a phone theme. The built-in themes skill can apply a local file on the host, and paired phones can display media shared by the desktop. Videos pause when the app is hidden. With reduced motion enabled, the background stays still. [Animated themes](https://github.com/MLGBJDLW/Nexa/pull/582)

### Bug Fixes

- Switch between chats and return to the same model, account and reasoning setting, including GPT-6.2 Astra on native OpenAI. Sending or retrying a turn now saves the accepted model with the message. [Chat model selection](https://github.com/MLGBJDLW/Nexa/commit/946ca7597254a1f3059fb8cf8ccaeafd7c2d5977)
- Resume a pinned task on its original provider and connection. [Pinned tasks](https://github.com/MLGBJDLW/Nexa/commit/53fb4b93d00d6746b31721c5ea468a3a9bfad385)

## [0.3.15](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.14...nexa-mobile-v0.3.15) (2026-11-19)

### Features

- Choose Gemini 4 Neon in chat through the paid Google Gemini API, an eligible Vertex AI project, or OpenRouter. All three routes support low, medium, high and xhigh thinking. [Model catalog](https://github.com/MLGBJDLW/Nexa/blob/64d1e0d13f1e8cf07c29eaf031cf56fb063a2917/docs/development/MODEL_CATALOG_EVIDENCE_2026_11_19.md)

### Bug Fixes

- View an entire display from a paired desktop and follow it across application switches. On Windows, the desktop preselects the primary monitor and also offers other monitors and application windows. [Paired display sharing](https://github.com/MLGBJDLW/Nexa/pull/579)
- Continue native OpenAI Responses tool turns when the service returns function calls alone or streams encrypted reasoning separately. [OpenAI replay fix](https://github.com/MLGBJDLW/Nexa/commit/c3d8be8e86b88cd3716c3a8fea935865a4a316c9)

## [0.3.14](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.13...nexa-mobile-v0.3.14) (2026-11-18)


### Features

* **chat:** reveal new streaming prose on desktop and phone ([1304444](https://github.com/MLGBJDLW/Nexa/commit/1304444917af912e46d4460bf2d260189e768689))
* **workspace:** update provider catalogs, browser input and transfer feedback ([fd24e4c](https://github.com/MLGBJDLW/Nexa/commit/fd24e4cbf044f697d8bb286d10cfcc0d61d50a8e))

## [0.3.13](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.12...nexa-mobile-v0.3.13) (2026-11-18)

### Improvements

- Open local citations on the phone at a PDF page and its extracted lines, a Word paragraph, worksheet cells or a PowerPoint slide. The reader checks the source revision before displaying the passage.
- Follow a citation deep into a large text file without loading the whole file into the preview. If the source has changed, the reader identifies the mismatch before displaying the cited location.

### Features

* **citations:** locate document evidence across desktop and phone ([59917cf](https://github.com/MLGBJDLW/Nexa/commit/59917cf5ca1d34d14214b4d773613b9aead0d43b))
* **mobile:** verify workspace text before highlighting cited lines ([4fffce4](https://github.com/MLGBJDLW/Nexa/commit/4fffce4b1aa42ef9351a8ec331e238f2042eb923))


### Bug Fixes

* **mobile:** open local document citations from verified snapshots ([6b6e766](https://github.com/MLGBJDLW/Nexa/commit/6b6e7664f5cdd524fc5e88c69c657aff239a3f3a))
* **preview:** stream verified text windows from the cited line ([cc8ce0a](https://github.com/MLGBJDLW/Nexa/commit/cc8ce0a91aea7c0a7d0f4f4341a4fc2b83c7b1c9))

## [0.3.12](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.11...nexa-mobile-v0.3.12) (2026-11-17)

### Improvements

- In Phone Files, tap the trash button and confirm the displayed path to delete a file from the phone workspace. A failed deletion leaves the file visible for retry.
- Find models such as Gemini 4 by typing `Gemini4` in the model picker. Web citations now show a site icon, with a globe for unavailable icons.
- Auto search can use the connected model's hosted search for a quick lookup. Requests for multiple sources use the shared research tools and can read up to 20 ranked results per search.

### Features

* **agent:** improve web search, citations, model discovery and phone files ([f098798](https://github.com/MLGBJDLW/Nexa/commit/f098798c4a717af21cb8b6adbe493a2e42357c97))
* **mobile:** delete individual files from the phone workspace ([11ca602](https://github.com/MLGBJDLW/Nexa/commit/11ca602fefdf071b4cce9faa1410ad8ed07968fe))

## [0.3.11](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.10...nexa-mobile-v0.3.11) (2026-11-16)

### Improvements

- Search the model list in phone connection settings for Gemini 4, Claude Fable 5.2 and other supported models. Keep a custom model ID when switching back to manual entry.
- See OpenRouter reasoning as it arrives in local chat and when connected to a desktop, including during hosted web search. Signed reasoning is preserved for the next tool call.
- Search and read ranked sources in one local research call. Up to three pages load concurrently, with stable citations and a snippet when a page cannot be read.

### Features

* **catalog:** reconcile account discoveries with current provider models ([2d3d92c](https://github.com/MLGBJDLW/Nexa/commit/2d3d92c52f2b9c04f477a497cddb13a8d69bab49))


### Bug Fixes

* **catalog:** honor endpoint retirements when selecting saved models ([3200739](https://github.com/MLGBJDLW/Nexa/commit/3200739d4568aa085990c7996714597855b90771))


### Performance Improvements

* **search:** overlap ranked page reads on desktop and mobile ([6961187](https://github.com/MLGBJDLW/Nexa/commit/696118720ee9e71db4d1132ed8268412d96f0c47))

## [0.3.10](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.9...nexa-mobile-v0.3.10) (2026-11-14)


### Improvements

- Keep complete Android accessibility nodes, original IDs and the current package in large phone observations.
- Prioritize focused and actionable controls, preserve native sensitivity flags and report how many nodes were omitted from model context.

### Features

* **computer-use:** improve cross-platform observation and verified input ([#557](https://github.com/MLGBJDLW/Nexa/issues/557)) ([43ca435](https://github.com/MLGBJDLW/Nexa/commit/43ca4359d5bd242bedd5cd35f86acf012aaf0f3a))

## [0.3.9](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.8...nexa-mobile-v0.3.9) (2026-11-14)


### Improvements

- Keep HTML, Nexa UI and Mermaid previews visible and interactive when thinking or tools are folded. Reopening a folded activity keeps the preview's current state.
- Show a short description of the latest tool or thinking activity in the collapsed row. Preserve it when loading earlier conversation turns.
- Use DeepSeek's hosted search on supported models and let Flash read pages directly. Follow-up questions retain successful page results when another page fails.
- Refresh provider and model choices, including reasoning options and retirement notices for existing selections.

### Features

* **chat:** improve cross-platform previews, web tools, and agent controls ([#554](https://github.com/MLGBJDLW/Nexa/issues/554)) ([5aa645d](https://github.com/MLGBJDLW/Nexa/commit/5aa645dbddd3de1fc2fad729228af50320c7bd28))

## [0.3.8](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.7...nexa-mobile-v0.3.8) (2026-11-13)

### Improvements

- Keep loaded conversation turns stable during streaming so older replies are not repeatedly processed.
- Preserve expanded replies, attachment and steering metadata across history refreshes, and avoid duplicate rows when message order changes.
- Handle temporary durable database queue pressure without incorrectly failing productive agent runs.
- Refresh verified model choices and retirement notices while preserving saved provider selections.

### Performance Improvements

* **agent:** reduce streaming overhead and refresh provider support ([#551](https://github.com/MLGBJDLW/Nexa/issues/551)) ([72128a9](https://github.com/MLGBJDLW/Nexa/commit/72128a9b142267d7368746985c77f113f8385d6d))

## [0.3.7](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.6...nexa-mobile-v0.3.7) (2026-11-13)

### Improvements

- View and control an explicitly shared Windows window from paired phone chat, with touch-friendly controls, text input, keyboard actions, scrolling, zoom and Stop.
- Open screen assistance in a compact floating image panel with a question field and optional continuous preview.
- Translate a frozen screenshot directly over its original text regions. Tap a translated region to briefly reveal the original; submitted questions and answers remain available in normal conversation history.
- Show a non-interactive animated border while Nexa applies phone input. Assistant feedback is hidden during capture, and preview frames remain in memory.
- Let an authorized desktop view and control the Android screen, including focused text entry while keyboard pixels remain masked.
- Persist phone action receipts and uncertain outcomes without replaying input after interruption.
- Keep storage scans independent of conversation and model loading, reduce repeated web requests, and refresh verified provider/model routes while preserving saved selections.

### Screen-assistance availability

Screenshot assistance requires Android 11 or newer, accessibility permission and an unobstructed app with a complete, non-sensitive accessibility tree. Protected content is excluded; pixels outside the observed app and keyboard pixels are masked. Translation requires a suitable vision model, and translation quality and placement depend on that model.

Paired screen views refresh approximately once per second after each capture completes. Translation applies to the submitted frozen image rather than continuously translating every preview frame. Closing the assistant cancels pending requests; screen-only assistant requests cannot call tools.

### Features

* **app:** add cross-device screen assistance and responsive persistent tools ([#547](https://github.com/MLGBJDLW/Nexa/issues/547)) ([ea08132](https://github.com/MLGBJDLW/Nexa/commit/ea08132dd99c28aba6b58d5164abc202bb78a06a))

## [0.3.6](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.5...nexa-mobile-v0.3.6) (2026-11-12)

### Improvements

- Update bundled SQLite to fix a disclosed WAL memory-exposure vulnerability, preserving existing database compatibility.

- Expand archive, restore, and delete gestures across the entire conversation row, with reduced-motion support.
- Move storage usage categories and storage locations into the Data & Privacy settings tab.
- Add double-tap screenshots and a long-press action menu to the Android floating assistant while preserving drag-to-dock behavior.
- Open screen translations as editable chat drafts, preserving existing input and protecting sensitive screens.
- Prevent finished tasks from repeatedly continuing without new tool progress.
- Refresh verified provider models and endpoint-specific reasoning settings.
- Apply shared eligibility rules to automatic model selection while preserving explicitly saved models.

## [0.3.5](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.4...nexa-mobile-v0.3.5) (2026-11-07)

### Fixes

- Restore active and archived conversation touch swipes and full-width chat tables.
- Display uploaded image attachments after sending and reloading; offer gallery and camera selection.
- Enable inline HTML timelines and workspace image previews in standalone phone chat using the shared preview host.
- Grant the camera picker access only to app-owned Pictures and retain native file sharing from chat previews.



### Features

* **chat:** restore mobile interactions, inline media and desktop tools ([#538](https://github.com/MLGBJDLW/Nexa/issues/538)) ([b64f679](https://github.com/MLGBJDLW/Nexa/commit/b64f679337d04e869bc4721650c03de043c64365))

## [0.3.4](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.3...nexa-mobile-v0.3.4) (2026-11-06)

### Android and conversation controls

- Scan pairing codes through a square viewfinder in portrait or landscape. The scanner follows the device rotation preference.
- The microphone expands into a live sound-level display. System recognition can show interim words, and cloud dictation measures the audio being recorded.
- Collapse individual model settings and connection forms. Scrolling compacts settings search into a single button, and tapping it restores the query and keyboard focus.
- Steer a running phone or paired-computer turn from the composer. Follow-up fences become actionable choices and an editable draft suggestion.
- Swipe a chat left to expand its archive button. In the archive, swipe right to restore or left to confirm permanent deletion. Use the trash icon in the archive header to confirm bulk deletion.
- Reading a local reply clears its Android notification, including when opening Nexa through its launcher.

### Scheduled tasks

- Create, edit, pause and resume cron jobs from the chat drawer. Review scheduled times in their saved timezone, Web tool grants, approvals and execution history.
- Android can wake the shared executor after the app process exits. Jobs use the durable occurrence ledger and the configured model connection protected by Android Keystore. Android network and battery scheduling affect delivery time. Reopening Nexa rearms jobs after a system Force stop.


### Features

* **mobile:** improve phone conversations, scheduled tasks and model support ([#535](https://github.com/MLGBJDLW/Nexa/issues/535)) ([8b488be](https://github.com/MLGBJDLW/Nexa/commit/8b488be46355fd70c0d2d3f3269271671239569a))

## [0.3.3](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.2...nexa-mobile-v0.3.3) (2026-11-06)

### Voice settings

- Dictation and read-aloud each have their own model connection selector. Choose a compatible account synced from a paired computer, including Alibaba Cloud Model Studio (Bailian), and use its saved key. Existing manual speech settings are preserved.

### Conversations and Projects

- Each turn has one collapsed “Thinking and tools” section for reasoning, intermediate updates and tool calls. Expand it to see the steps in order. Final answers, user clarifications and approval requests stay visible during a run and after reopening a chat.
- Swipe a conversation or tap its archive icon to archive it with a smooth transition. Open Archived conversations to delete individual chats or clear the archive.
- Create a Project in the phone sidebar and drag chats into it, or use the move menu. New chats started in a Project join it on the first send. Project membership survives restarts and archive/restore. Removing a Project returns its chats to the ungrouped list.
- Projects are organized on the phone, with a separate list for local conversations and for each paired computer.

[Changes in #532](https://github.com/MLGBJDLW/Nexa/pull/532)

## [0.3.2](https://github.com/MLGBJDLW/Nexa/compare/nexa-mobile-v0.3.1...nexa-mobile-v0.3.2) (2026-11-06)

### Android assistant and chat

- The floating assistant gently moves at rest. Release it closer to the middle of the screen for a stronger, faster elastic return to the edge. Motion pauses while the overlay is suspended and respects disabled system animations.
- Completed replies keep the final answer in front and fold thinking and intermediate tool activity. New chats generate titles without delaying the final answer or overwriting a manual rename.
- Search the phone settings and expand only the sections you need. Cloud dictation and read-aloud reuse compatible saved connections, including keys held in Android's encrypted store.
- Swiping a conversation progressively reveals its archive action. A confirmed bulk action clears archived conversations across pages and safely skips chats restored or deleted by another client.
- Mobile now has independent version and release PR maintenance and publishes its own signed ARM64 APK without bumping desktop for phone-only changes.
- Hold the message field to dictate and release to finish without sending. The animated Plan mode switch is available beside Access, outside the attachment menu.

### Features

* **assistant:** add hold-to-dictate and mobile chat controls ([#529](https://github.com/MLGBJDLW/Nexa/issues/529)) ([0b6a3f4](https://github.com/MLGBJDLW/Nexa/commit/0b6a3f46e2b96504dea2e011f77ce92bb690da81))

## 0.3.1

- Repair narrow-screen and landscape layouts for conversation actions, search providers, storage sheets, Markdown tables, charts and HTML previews. Add left-swipe archive confirmation and original-size Mermaid viewing.
- Let dictation and read-aloud independently use phone engines or configured providers. Keep recording and playback native, protect saved credentials, support cancellation, and honor the saved speech language. Recorded-file dictation supports up to 60 seconds per recording.
- Fix first-use microphone permission recovery, empty recognition results, locale changes during voice tests and incompatible preset voices after TTS model changes.
- Expose DeepSeek Search & Fetch in a phone-oriented form, with explicit reuse of an official saved DeepSeek connection.
- Recover from temporarily unreadable accessibility UI with Home or an explicit app launch, refresh observations, and retain fresh-target checks for text, clicks and coordinate input.
- Publish only this version's mobile release notes, independently of the desktop release.

Validation includes full source CI, responsive browser regressions, Android instrumentation and a complete Android application voice smoke test against a local provider fixture. Physical Samsung/QQ behavior, microphone recognition quality and paid-provider access remain device/account acceptance checks.

## 0.3.0

- Stream canonical answer/thinking blocks during execution with durable UTF-8 offsets for reconnect replay.
- Reuse blank drafts until the first send, combine Send and Stop, and add confirmed chat archiving and deletion in the drawer.
- Expose shared web search settings including DeepSeek Search & Fetch, with keys protected by an Android-keystore-wrapped settings key.
- Keep custom system prompts intact and validate requests against actual model context capacity instead of truncating policy at a fixed size.
- Enable continuous context by default: verified history checkpoints retain recent progress without a separate summarization request or routine compaction chatter.

- Let an explicitly enabled paired computer use phone control over the existing authenticated connection; stop pending actions on cancellation or disconnect without replaying input.
- Revalidate screen pixels before coordinate taps and return fresh observations after actions or stale targets, without a fixed model-delay expiry.
- Verify Unicode text after accessibility input and support Android 13+ native editor fallback for whole-field replacement.
- Add system/on-device speech mode, persisted language preferences, service diagnostics, a dictation test and Android speech settings links.
- Dock the optional floating assistant to either edge, restore its position and respect disabled animations.
- Add categorized storage usage with paginated bulk conversation archiving and confirmed deletion.
- Preserve conversation model choices, prefer inline interactive visualizations and show local follow-up choices when model metadata is missing.
- Refresh compatible provider models and scope shared frontend checks through the mobile import graph.

Reverse phone control requires Desktop 0.19 or later and explicit per-session enablement on the phone. Process restart, Stop or pairing revocation requires enabling it again. Android permissions, an unlocked phone and a reachable paired computer remain necessary. Physical microphones, OEM background policies and authenticated provider inference are separate acceptance boundaries.

## 0.2.0

- Add first-launch computer pairing, setup deferral and an offline QR scanner.
- Explain Android restricted settings, disconnected accessibility services, notifications and vendor battery restrictions with direct recovery links.
- Add native speech dictation and answer read-aloud using Android speech engines.
- Share searchable connection/model choices, web tools, image attachments, follow-up suggestions and paged thinking history with desktop.
- Add compact Ask/Allow all controls while preserving Plan mode's read-only tool policy.
- Add Android 11+ screenshot observations, verified coordinate taps, installed-app search and an optional draggable assistant overlay with Stop.
- Keep an already-active screen visible during phone-control tasks and report protected or unavailable screens without permission retry loops.
- Scale adaptive launcher icons to a consistent safe area.
- Keep foreground task progress silent and alert only for approval requests or completed replies while the app is in the background.
- Reserve signed APK packaging for mobile releases; keep PR checks lightweight and skip verified release-only metadata builds.

System speech engines, model vision support and explicit Android permissions are required for the corresponding features. Secure screens and device policy remain protected. Physical-device/OEM behavior and paid-provider inference are separate acceptance boundaries.

## 0.1.0

- Share portable model connections and API keys with paired Desktop 0.18 or later,
  with explicit pairing grants, encrypted native storage, key rotation and
  conflict-preserving updates. Keep the active model independent on each device.

- Introduce the native Android app with separate phone and computer execution targets.
- Run phone tasks through Nexa's shared agent runtime, durable conversations, event replay, explicit approvals, cancellation and recovery checkpoints.
- Keep local provider keys and per-computer pairing tokens encrypted with Android Keystore.
- Add app-owned file creation, editing and sharing, plus optional accessibility-based observation and verified-target phone actions.
- Reuse the existing computer chat, model selection, approvals and reconnection protocol through a native HTTPS/WebSocket transport.
- Add a restrained chat layout using Nexa branding, animated history drawers and bottom sheets, swipe dismissal, Android Back handling, keyboard avoidance and reduced-motion support.
- Ship an independently versioned, signed ARM64 APK through the mobile release workflow.

Android is the first supported native platform. iOS, native HarmonyOS, local voice capture and offline model inference are not included in this release. A configured model connection is required for phone tasks. Physical-device and paid-provider acceptance are separate from compilation and emulator checks.
