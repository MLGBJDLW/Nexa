# December 30, 2026 — provider/operation follow-up after R7

Baseline: `25f4fd09202d491db766e0a8b53d11dfeab70210` (desktop 0.22.31 / mobile 0.6.28). The user's team shipped [#721](https://github.com/MLGBJDLW/Nexa/pull/721) after the previous catalog review. This follow-up **does not reimplement that change**. Its [R7 duplex report](R7_DUPLEX_MODELS.zh-CN.md), [speech report](R7_SPEECH_MODELS.md), [media report](R7_MEDIA_MODELS.md), [text report](R7_TEXT_MODELS.md), and [machine-readable snapshot](../../eval/provider-review-2026-12-29.json) are the December 29 official-document/contract baseline, not new account inference evidence on December 30.

## What changed in this draft

- [SiliconFlow mainland announcement of December 28](https://docs.siliconflow.cn/docs/release-notes/overview): January 8, 2027 provider-side retirement/redirect of the three existing Pro chat IDs and Pro BGE-M3. Their stored status is now advisory deprecated, with date; retain identities, dimensions, prompts, billing route, and no client replacement. The standard Kimi-K2.6 launch is announced for January 8, not today's live route; Pro K2.5 remains removed. Dedicated reranking is not implemented and cannot be made available by adding an embedding model. Existing six January 8 DeepSeek notices stay. Separate official December 10 key-rotation deadline January 1 applies only to siliconflow.cn; never inspect, rotate or test private keys here.
- [Baidu Qianfan model table](https://cloud.baidu.com/doc/qianfan/s/rmh4stp0j) and [v2 embedding request](https://cloud.baidu.com/doc/qianfan-api/s/qmwbl45cf): seven published text-vector rows versus four curated. Add Qwen3 Embedding 0.6B/4B/8B, fixed dimensions 1024/2560/4096, per-text 8192 tokens, max batch 16. API points to model-table IDs; prose explicitly names 0.6B and 4B, 8B is in linked official table; all account-enablement opt-ins, not attested account access. Same existing v2 generic array/input path, no change to existing vector space/default/reindex policy. Tests cover JSON, actual desktop picker dimensions and Rust catalog lookup.
- The dedicated-operation classifier now excludes the exact published Meta Muse realtime, three GLM-Realtime IDs, AWS Nova Sonic 2/2.5, and five Baseten Decision wire IDs from ID-only **chat** discovery. No fake duplex/decision presets, no ordinary chat exclusions for gpt-audio, stepaudio-3-chat or GLM text.
- ACP: four upstream versions, five stored entries. [Kimchi 1.71.0](https://github.com/getkimchi/kimchi/releases/tag/v1.71.0) (five publisher asset digests), [OpenCode 2.7.0](https://github.com/anomalyco/opencode/releases/tag/v2.7.0) (eight publisher digests, both aliases), [MiniMax Code 0.9.4](https://registry.npmjs.org/@minimax-ai%2Fcode-acp/0.9.4) and [Nova 1.1.72](https://registry.npmjs.org/@compass-ai%2Fnova/1.1.72). The npm version metadata matches existing repository/CLI/engines (MiniMax Node >=22.19 <23 or >=24 <27; Nova >=22.13) with published integrity and tarball. No executable installation, upgrade or invocation. Keep vetted launch arguments and scopes. The registry is [46 upstream records](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json) (two retired IDs excluded; local presets include compatibility/custom/runtime entries). Subscription and local runtime lists cannot be asserted without account/device; no sign-in was attempted.

## Supported operation inventory — actual December 30 run

The lists below enumerate every registered catalog endpoint, not every external provider's model account entitlement. The prior R7 documents provide per-endpoint source links and their evidence grades. Today's public probe uses no keys; a skip is not a pass. `operation_catalog_not_supported` means the auditor has no anonymous operation listing, not that the vendor has no such models. The endpoint ID encodes region/account scope and the base URL shows the exact configured endpoint. Counts include aliases, voices and historical rows, not unique foundation models. **No authenticated inference/session was sent.**

| Operation | Endpoints | Local rows (after) | Anonymous OK | Credential-gated | No operation catalog | Alternate discovery | Local runtime |
|---|---:|---:|---:|---:|---:|---:|---:|
| text | 43 | 1669 | 5 | 31 | 0 | 6 | 1 |
| image | 9 | 136 | 1 | 0 | 8 | 0 | 0 |
| embedding | 17 | 138 | 2 | 4 | 11 | 0 | 0 |
| speech_to_text | 23 | 119 | 2 | 4 | 17 | 0 | 0 |
| text_to_speech | 16 | 565 | 2 | 1 | 13 | 0 | 0 |
| decision | 12 | 89 | 1 | 0 | 11 | 0 | 0 |
| video | 5 | 102 | 1 | 0 | 4 | 0 | 0 |

Overall **125 endpoints, 2,818 projections (2,815 baseline + 3 Baidu)**, zero static errors; 14/14 attempted public inventories returned, 111 skips (40 credential, 64 no operation catalog, six alternate discovery, one local runtime). The public STT count for OpenRouter returned 41 interactive vs 40 yesterday; its one differential is already present as a known route. No new curated image, video, TTS or aggregate decision ID. Deepgram 15 Nova records versus 14 local, legacy nova-2-ea still lacks current language contract. Flux 356 and Aura 104 are voice/language IDs, not distinct base models. OpenRouter text five restricted listings without eligible endpoint remain pending, five saved IDs absent without dated retirement; Friendli one absent, embedding and decision free NVIDIA each absent. No tombstone from list absence or switch to paid. Qiniu relisted historical IDs remain pending current call entitlement. Zenmux public count 178 (previous 185) does not prove seven retired. Underlying public API model metadata can change across routes/queries.

### Exact configured operations and account boundaries

| Operation: endpoint | Configured base URL | Local rows | Today's check | Public advertised rows |
|---|---|---:|---|---:|
| `text:github-copilot-api` | `https://api.githubcopilot.com` | 0 | discovery_not_supported | — |
| `text:openai` | `https://api.openai.com/v1` | 66 | credential_not_configured | — |
| `text:openrouter` | `https://openrouter.ai/api/v1` | 618 | public inventory | 491 |
| `text:vercel-ai-gateway` | `https://ai-gateway.vercel.sh/v1` | 17 | public inventory | 280 |
| `text:qiniu-ai` | `https://api.qnaigc.com/v1` | 100 | public inventory | 96 |
| `text:anthropic` | `https://api.anthropic.com/v1` | 30 | credential_not_configured | — |
| `text:vertex` | `https://aiplatform.googleapis.com/v1/publishers/google` | 17 | discovery_not_supported | — |
| `text:vertex-anthropic` | `https://aiplatform.googleapis.com/v1/projects/{project}/locations/global/publishers/anthropic` | 20 | discovery_not_supported | — |
| `text:bedrock` | `https://bedrock-runtime.us-east-1.amazonaws.com` | 30 | discovery_not_supported | — |
| `text:google` | `https://generativelanguage.googleapis.com/v1beta` | 26 | credential_not_configured | — |
| `text:deepseek` | `https://api.deepseek.com` | 4 | credential_not_configured | — |
| `text:xai` | `https://api.x.ai/v1` | 15 | credential_not_configured | — |
| `text:xiaomi-mimo` | `https://api.xiaomimimo.com/v1` | 5 | credential_not_configured | — |
| `text:meta-model-api` | `https://api.meta.ai/v1` | 8 | credential_not_configured | — |
| `text:minimax` | `https://api.minimax.io/v1` | 13 | credential_not_configured | — |
| `text:minimax-us` | `https://api-us.minimax.io/v1` | 2 | credential_not_configured | — |
| `text:mistral` | `https://api.mistral.ai/v1` | 20 | credential_not_configured | — |
| `text:ollama` | `http://localhost:11434` | 35 | discovery_not_supported | — |
| `text:strata` | `http://127.0.0.1:8080/v1` | 0 | local_runtime_required | — |
| `text:lmstudio` | `http://localhost:1234/v1` | 0 | discovery_not_supported | — |
| `text:zhipu` | `https://open.bigmodel.cn/api/paas/v4` | 25 | credential_not_configured | — |
| `text:zhipu-intl` | `https://api.z.ai/api/paas/v4` | 10 | credential_not_configured | — |
| `text:moonshot` | `https://api.moonshot.ai/v1` | 23 | credential_not_configured | — |
| `text:siliconflow` | `https://api.siliconflow.cn/v1` | 73 | credential_not_configured | — |
| `text:siliconflow-international` | `https://api.siliconflow.com/v1` | 57 | credential_not_configured | — |
| `text:qwen-token-plan-cn` | `https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1` | 27 | credential_not_configured | — |
| `text:qwen-token-plan-global` | `https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1` | 27 | credential_not_configured | — |
| `text:qwen-cloud-intl` | `https://dashscope-intl.aliyuncs.com/compatible-mode/v1` | 36 | credential_not_configured | — |
| `text:alibaba-model-studio` | `https://dashscope.aliyuncs.com/compatible-mode/v1` | 72 | credential_not_configured | — |
| `text:doubao` | `https://ark.cn-beijing.volces.com/api/v3` | 34 | credential_not_configured | — |
| `text:yi` | `https://api.lingyiwanwu.com/v1` | 4 | credential_not_configured | — |
| `text:baichuan` | `https://api.baichuan-ai.com/v1` | 10 | credential_not_configured | — |
| `text:baseten` | `https://inference.baseten.co/v1` | 21 | credential_not_configured | — |
| `text:verda` | `https://inference.verda.com/v1` | 4 | credential_not_configured | — |
| `text:friendli` | `https://api.friendli.ai/serverless/v1` | 6 | public inventory | 4 |
| `text:zenmux` | `https://zenmux.ai/api/v1` | 13 | public inventory | 178 |
| `text:tencent-tokenhub-cn` | `https://tokenhub.tencentmaas.com/v1` | 41 | credential_not_configured | — |
| `text:tencent-tokenhub-cn-sg` | `https://tokenhub-intl.tencentmaas.com/v1` | 39 | credential_not_configured | — |
| `text:tencent-tokenhub-intl` | `https://tokenhub-intl.tencentcloudmaas.com/v1` | 41 | credential_not_configured | — |
| `text:tencent-token-plan-cn` | `https://tokenhub.tencentmaas.com/plan/v3` | 26 | credential_not_configured | — |
| `text:tencent-token-plan-intl` | `https://tokenhub-intl.tencentcloudmaas.com/plan/v3` | 21 | credential_not_configured | — |
| `text:ark-coding-plan` | `https://ark.cn-beijing.volces.com/api/coding/v3` | 16 | credential_not_configured | — |
| `text:ark-agent-plan` | `https://ark.cn-beijing.volces.com/api/plan/v3` | 17 | credential_not_configured | — |
| `image:openai` | `https://api.openai.com/v1` | 13 | operation_catalog_not_supported | — |
| `image:xai` | `https://api.x.ai/v1` | 4 | operation_catalog_not_supported | — |
| `image:google-gemini` | `https://generativelanguage.googleapis.com/v1beta` | 6 | operation_catalog_not_supported | — |
| `image:qwen-dashscope-cn` | `https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation` | 15 | operation_catalog_not_supported | — |
| `image:qwen-dashscope-intl` | `https://dashscope-intl.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation` | 15 | operation_catalog_not_supported | — |
| `image:zhipu-cogview` | `https://open.bigmodel.cn/api/paas/v4` | 2 | operation_catalog_not_supported | — |
| `image:openrouter-images` | `https://openrouter.ai/api/v1` | 79 | public inventory | 68 |
| `image:custom-openai-images` | `https://example.com/v1` | 0 | operation_catalog_not_supported | — |
| `image:meta-model-api` | `https://api.meta.ai/v1` | 2 | operation_catalog_not_supported | — |
| `embedding:openai` | `https://api.openai.com/v1` | 3 | operation_catalog_not_supported | — |
| `embedding:alibaba-model-studio-cn` | `https://dashscope.aliyuncs.com/compatible-mode/v1` | 6 | operation_catalog_not_supported | — |
| `embedding:alibaba-model-studio-sg` | `https://dashscope-intl.aliyuncs.com/compatible-mode/v1` | 3 | operation_catalog_not_supported | — |
| `embedding:alibaba-model-studio-hk` | `https://cn-hongkong.dashscope.aliyuncs.com/compatible-mode/v1` | 1 | operation_catalog_not_supported | — |
| `embedding:jina` | `https://api.jina.ai/v1` | 18 | public inventory | 32 |
| `embedding:mistral` | `https://api.mistral.ai/v1` | 2 | operation_catalog_not_supported | — |
| `embedding:siliconflow-cn` | `https://api.siliconflow.cn/v1` | 8 | credential_not_configured | — |
| `embedding:siliconflow-international` | `https://api.siliconflow.com/v1` | 3 | credential_not_configured | — |
| `embedding:zhipu` | `https://open.bigmodel.cn/api/paas/v4` | 2 | operation_catalog_not_supported | — |
| `embedding:baidu-qianfan` | `https://qianfan.baidubce.com/v2` | 7 | credential_not_configured | — |
| `embedding:voyage` | `https://api.voyageai.com/v1` | 22 | operation_catalog_not_supported | — |
| `embedding:cohere` | `https://api.cohere.com/v2` | 7 | operation_catalog_not_supported | — |
| `embedding:google-gemini` | `https://generativelanguage.googleapis.com/v1beta` | 2 | credential_not_configured | — |
| `embedding:openrouter` | `https://openrouter.ai/api/v1` | 46 | public inventory | 42 |
| `embedding:ollama` | `http://localhost:11434/v1` | 8 | operation_catalog_not_supported | — |
| `embedding:lmstudio` | `http://localhost:1234/v1` | 0 | operation_catalog_not_supported | — |
| `embedding:custom` | `https://example.com/v1` | 0 | operation_catalog_not_supported | — |
| `speech_to_text:local-whisper` | `(runtime/derived workspace or adapter)` | 1 | operation_catalog_not_supported | — |
| `speech_to_text:openai` | `https://api.openai.com/v1` | 7 | operation_catalog_not_supported | — |
| `speech_to_text:openrouter` | `https://openrouter.ai/api/v1` | 42 | public inventory | 41 |
| `speech_to_text:openai-live` | `https://api.openai.com/v1` | 3 | operation_catalog_not_supported | — |
| `speech_to_text:groq` | `https://api.groq.com/openai/v1` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:alibaba-qwen-audio-streaming` | `https://dashscope.aliyuncs.com/api-ws/v1/inference` | 6 | operation_catalog_not_supported | — |
| `speech_to_text:alibaba-qwen-audio` | `https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation` | 3 | operation_catalog_not_supported | — |
| `speech_to_text:alibaba-qwen-asr` | `https://dashscope.aliyuncs.com/compatible-mode/v1` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:alibaba-qwen-realtime` | `https://dashscope.aliyuncs.com/api-ws/v1` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:siliconflow` | `https://api.siliconflow.cn/v1` | 8 | credential_not_configured | — |
| `speech_to_text:siliconflow-international` | `https://api.siliconflow.com/v1` | 2 | credential_not_configured | — |
| `speech_to_text:sherpa-sense-voice` | `(runtime/derived workspace or adapter)` | 1 | operation_catalog_not_supported | — |
| `speech_to_text:sherpa-zipformer` | `(runtime/derived workspace or adapter)` | 1 | operation_catalog_not_supported | — |
| `speech_to_text:custom-openai` | `(runtime/derived workspace or adapter)` | 1 | operation_catalog_not_supported | — |
| `speech_to_text:google-transcribe` | `https://generativelanguage.googleapis.com/v1beta` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:elevenlabs-scribe` | `https://api.elevenlabs.io/v1` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:meta-transcribe` | `https://api.meta.ai/v1` | 1 | operation_catalog_not_supported | — |
| `speech_to_text:google-transcribe-live` | `wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:tencent-realtime` | `wss://asr.cloud.tencent.com/asr/v2` | 3 | operation_catalog_not_supported | — |
| `speech_to_text:deepgram-realtime` | `wss://api.deepgram.com/v1/listen` | 14 | public inventory | 15 |
| `speech_to_text:mistral-realtime` | `https://api.mistral.ai/v1/audio/transcriptions/realtime` | 3 | credential_not_configured | — |
| `speech_to_text:mistral` | `https://api.mistral.ai/v1` | 5 | credential_not_configured | — |
| `speech_to_text:deepgram-flux` | `wss://api.deepgram.com/v2/listen` | 6 | operation_catalog_not_supported | — |
| `text_to_speech:openai` | `https://api.openai.com/v1` | 5 | operation_catalog_not_supported | — |
| `text_to_speech:openrouter` | `https://openrouter.ai/api/v1` | 56 | public inventory | 56 |
| `text_to_speech:groq` | `https://api.groq.com/openai/v1` | 2 | operation_catalog_not_supported | — |
| `text_to_speech:deepgram-flux-tts` | `https://api.deepgram.com/v2` | 356 | operation_catalog_not_supported | — |
| `text_to_speech:deepgram-aura-tts` | `https://api.deepgram.com/v1` | 104 | public inventory | 104 |
| `text_to_speech:elevenlabs` | `https://api.elevenlabs.io/v1` | 9 | operation_catalog_not_supported | — |
| `text_to_speech:azure-speech` | `https://eastus.tts.speech.microsoft.com/cognitiveservices/v1` | 1 | operation_catalog_not_supported | — |
| `text_to_speech:minimax` | `https://api.minimax.io/v1` | 8 | operation_catalog_not_supported | — |
| `text_to_speech:qwen-audio-generation` | `(runtime/derived workspace or adapter)` | 1 | operation_catalog_not_supported | — |
| `text_to_speech:dashscope-cosyvoice` | `https://dashscope.aliyuncs.com/api-ws/v1/inference` | 8 | operation_catalog_not_supported | — |
| `text_to_speech:sherpa-onnx` | `(runtime/derived workspace or adapter)` | 3 | operation_catalog_not_supported | — |
| `text_to_speech:siliconflow` | `https://api.siliconflow.cn/v1` | 2 | operation_catalog_not_supported | — |
| `text_to_speech:siliconflow-international` | `https://api.siliconflow.com/v1` | 3 | operation_catalog_not_supported | — |
| `text_to_speech:google-gemini` | `https://generativelanguage.googleapis.com/v1beta` | 2 | operation_catalog_not_supported | — |
| `text_to_speech:mistral-realtime` | `https://api.mistral.ai/v1` | 2 | operation_catalog_not_supported | — |
| `text_to_speech:mistral` | `https://api.mistral.ai/v1` | 3 | credential_not_configured | — |
| `decision:typesafe` | `https://api.typesafe.ai/v1` | 5 | operation_catalog_not_supported | — |
| `decision:openai` | `https://api.openai.com/v1` | 1 | operation_catalog_not_supported | — |
| `decision:jina` | `https://api.jina.ai/v1` | 1 | operation_catalog_not_supported | — |
| `decision:openrouter` | `https://openrouter.ai/api/v1` | 69 | public inventory | 53 |
| `decision:siliconflow-cn` | `https://api.siliconflow.cn/v1` | 2 | operation_catalog_not_supported | — |
| `decision:siliconflow-international` | `https://api.siliconflow.com/v1` | 1 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-cn` | `(runtime/derived workspace or adapter)` | 3 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-intl` | `(runtime/derived workspace or adapter)` | 3 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-us` | `(runtime/derived workspace or adapter)` | 1 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-de` | `(runtime/derived workspace or adapter)` | 1 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-jp` | `(runtime/derived workspace or adapter)` | 1 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-hk` | `(runtime/derived workspace or adapter)` | 1 | operation_catalog_not_supported | — |
| `video:minimax-global` | `https://api.minimax.io` | 7 | operation_catalog_not_supported | — |
| `video:minimax-hailuo-global` | `https://api.minimax.io` | 8 | operation_catalog_not_supported | — |
| `video:runway-global` | `https://api.dev.runwayml.com` | 37 | operation_catalog_not_supported | — |
| `video:ark-beijing` | `https://ark.cn-beijing.volces.com/api/v3` | 7 | operation_catalog_not_supported | — |
| `video:openrouter-video` | `https://openrouter.ai/api/v1` | 43 | public inventory | 37 |


## Native realtime speech-to-speech / translation

R7 replaced the former Rust hardcoded model branches with shared [catalog](../../shared/duplex-provider-presets.json), Rust loader and front-end picker. Six routes, 30 assignments (29 unique), two separate translation model entries. All enumerated; today's run validates the static routes (not live authenticated audio). Team added Grok/StepAudio, Gemini Interactions Duplex, workspace Qwen3.8 and six OpenAI lifecycle warnings. The current GPT-Live WS only sends audio; upstream video/WebRTC is not proof of support. Existing account selection and defaults remain untouched in this draft.

| Route | Model count | Wire/profile(s) | Source |
|---|---:|---|---|
| openAiRealtime | 11 | gptLive, realtime | [official](https://developers.openai.com/api/docs/guides/realtime-conversations) |
| geminiLive | 5 | geminiBidi, geminiInteractions | [official](https://aistudio.google.com/docs/live-api) |
| qwenRealtime | 9 | omni, omniNested, qwenAudio | [official](https://help.aliyun.com/zh/model-studio/realtime-api-overview) |
| qwenAudioLive | 2 | qwenLive | [official](https://help.aliyun.com/zh/model-studio/qwen-audio-live-client-events) |
| grokVoice | 2 | grok | [official](https://docs.grok.com/developers/model-capabilities/audio/speech-to-speech) |
| stepRealtime | 1 | step | [official](https://platform.stepfun.com/docs/zh/api-reference/realtime/chat) |


### Still missing or separate: official publisher operations not yet represented by matching native adapters

These are engineering gaps, not unavailable models. No entry is advertised until exact authentication, regional transport, event/response semantics and picker tests are available. Some are offered through a different aggregator; those entries do not establish native support.

| Surface/provider | Exact model/operation or scope | Verified source / boundary |
|---|---|---|
| S2S, Meta | muse-realtime-voice-1.0 | [Realtime voice](https://dev.meta.ai/docs/muse-realtime-voice): first-frame key and handshake; turn-based barge-in/delegation, not proof of simultaneous video or full-duplex utterances. |
| Realtime audio/video, Zhipu China | glm-realtime, glm-realtime-flash, glm-realtime-air | [Native contract](https://docs.bigmodel.cn/cn/guide/models/sound-and-video/glm-realtime): audio/video frames, tool and VAD events; needs adapter, authenticated evaluation. |
| S2S, Amazon Bedrock | Nova 2.5 Sonic / Nova 2 Sonic | [Bedrock model card](https://docs.aws.amazon.com/bedrock/latest/userguide/model-card-amazon-nova-2-5-sonic.html): bidirectional streaming not Converse; AWS authentication and region. |
| S2S, Ark, Tencent | Seeduplex 3.0 / realtime interaction | [Ark voice events](https://docs.volcengine.com/docs/doubao-voice/access-must-read?lang=zh) and [Tencent realtime](https://cloud.tencent.com/document/product/647/140327); different application/session identity. No direct mapping from Ark chat ID. |
| Managed realtime | Vertex and Azure | [Vertex live list](https://docs.cloud.google.com/gemini/platform/models/live-api), [Azure realtime](https://learn.microsoft.com/en-us/azure/foundry/openai/how-to/realtime-audio-websockets); project/location, deployment names, credentials differ. |
| Live translation | Qwen3.8/3.5 LiveTranslate realtime | [Qwen translation](https://help.aliyun.com/zh/model-studio/qwen3-5-livetranslate-flash-realtime): dedicated transcript and input-finish semantics; not ordinary chat. |
| Streaming ASR, ElevenLabs | scribe_v3_live, scribe_v2_realtime | [Model overview](https://elevenlabs.io/docs/overview/models): same realtime speech-to-text socket, separate from existing file adapter and voice-agent product. |
| Async file ASR, DashScope | qwen-audio-3.1-asr-flash-filetrans, qwen3-asr-flash-filetrans | [Async file API](https://help.aliyun.com/zh/model-studio/non-realtime-speech-recognition-user-guide): URL/job/poll and diarization, not existing synchronous upload. |
| TTS, OpenAI | gpt-realtime-2.1-mini replacement | [Speech guide](https://developers.openai.com/api/docs/guides/text-to-speech): no substitution into /audio/speech after Jan 6 deadline. |
| Image native | Runway, MiniMax | [Runway image list](https://docs.dev.runwayml.com/guides/models/), [MiniMax native API](https://platform.minimax.io/docs/api-reference/api-overview); current native Runway video not image, native MiniMax image separate from OpenRouter. |
| Video native | Alibaba HappyWan, Google Gemini Omni | [HappyWan](https://help.aliyun.com/en/model-studio/happywan-video-generation-api-reference) workspace-only separate async generation/edit job; [Google models](https://aistudio.google.com/docs/models), Omni interactions not ordinary image API. Runway/OpenRouter hosted HappyWan already represented. |
| Embedding, Tencent TokenHub | kinfra-text-embedding-0.6b/4b (1024/2560), kinfra-vl-embedding-2b/8b (2048/4096) | [Mainland](https://cloud.tencent.com/document/product/1823/133515), [international](https://www.tencentcloud.com/document/product/1300/81297); text each ≤2000 characters, batch ≤128 recommended; 32K model limit distinct. Native text preset blocked on precise per-input character gate and same-endpoint credential/space test. VL structured multimodal endpoint needs separate adapter. Don't truncate queries. CN-account SG host entitlement not established. |
| Baidu Qianfan / Jina | text chat, native OCR, rerank | [Qianfan model list](https://cloud.baidu.com/doc/qianfan/s/rmh4stp0j) shows chat, image, video, rerank and speech; only embedding native currently. [Jina OCR](https://jina.ai/news/jina-ocr-v1-faster-document-parsing-on-low-budget-gpus), [rerank](https://jina.ai/models/jina-reranker-v3.5): no conflation with dense embeddings or generic chat. |
| Decision native | decision-models/baseten-bison-latest, groundhog-latest (131072), elephant-9b-latest/mammoth-27b-latest/joey-2b-latest with same prefix (16000) | [Baseten API](https://docs.baseten.co/inference/model-apis/decision-models): /v1/systemone bearer, typed questions; validate generic adapter, explicit route scope and mock before offering. |
| SiliconFlow China | Pro/BAAI/bge-reranker-v2-m3 | [Jan8 notice](https://docs.siliconflow.cn/docs/release-notes/overview) provider redirects; not dense embeddings, no native rerank. |

Account, deployment-region, media, local and paid-route checks remain unresolved where described; no exhaustive live catalog coverage is claimed. For next steps the most relevant user-visible adapter work is Zhipu/Meta/Ark/Bedrock realtime, live translation and live diarization (Scribe), then native Tencent embeddings and Baseten decision, with mock events and confirmed receipt before real paid validation. Use explicit region and account in tests. The deployed product's latest code and R7 docs supersede yesterday's draft-only gaps.

## Validation

`npm run catalog:audit:test`, 14 anonymous public operations on candidate; 52 Node provider lifecycle/operations/duplex/routing and 51 desktop picker/speech/image/subscription tests passed. No Rust toolchain available here; new Rust catalog test is included for CI. No account credentials, physical device, provider call, paid operation, external agent package install or release.
