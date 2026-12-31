# December 31, 2026 — Nexa catalog and wire-scope audit

Baseline: `7d0b2a72ce111f9088ac2a2883986ab95e6fc6be` (desktop 0.22.32 / mobile 0.6.29; #725 and #726 merged). #729 was open at start, unrelated Agent work; no overlap or merge. Yesterday's [full matrix](MODEL_CATALOG_EVIDENCE_2026_12_30.md), [R7 duplex](R7_DUPLEX_MODELS.zh-CN.md), [speech](R7_SPEECH_MODELS.md), [media](R7_MEDIA_MODELS.md), [text](R7_TEXT_MODELS.md), and [R7 source evidence JSON](../../eval/provider-review-2026-12-29.json) retain per-provider documented source links and evidence grades. **Inherited source checks are not fresh accounts,** and this run is not an exhaustive live provider validation. All seven catalog files, the eighth duplex registry, subscription presets, ACP and local/custom routes were enumerated from current code. No credential was inspected or inference requested. The official provider changes below are the fresh targeted checks (December 31 02:17–02:23 UTC).

## Applied changes, exact scope

- Tencent China TokenHub [official notice 2602](https://cloud.tencent.com/announce/detail/2602) specifies December 30 00:00 Beijing cutoff, five exact model parameters, two role IDs `hy-role` and `hunyuan-role-latest` do not automatically switch. Now past cutoff: mark exactly those two mainland rows removed, retain tombstone identity/limits and no replacement. The other two vision IDs are not present; don't add tombstones to unrelated regions. Hy3 has conditional *provider-side* redirect (eligible postpaid with new billing enabled, mainland personal Token Plan); [international notice](https://www.tencentcloud.com/announce/detail/101632) postpaid eligibility only. Retain the four existing Hy3 advisories because requests can still be redirected by provider; user must choose knowingly, no client remap or charge/availability assertion.
- OpenRouter Fish Audio [Transcribe 1](https://openrouter.ai/fish-audio/transcribe-1) and [S1](https://openrouter.ai/fish-audio/s1): already announced December 31 expiration, now absent from their respective anonymous transcription/speech inventories and exact `/api/v1/models/{author}/{slug}/endpoints` HTTP404. Mark removed on this route only; keep pro/free alternative rows and defaults, not a silent paid switch. TTS picker already hides removed models; previously Rust and desktop readiness could still accept them. Add endpoint-scoped readiness/selection guard and runtime contract so a saved withdrawn model is not sent even with private voice; off-origin custom services are unaffected. STT already guards same-provider removed models. MAI-Voice-2/Flash, Phi-4 and Codestral on OpenRouter still listed with endpoint(s), retain deprecated on this date. [Mistral Codestral](https://docs.mistral.ai/models/codestral-25-08) still labels itself deprecated, not proof of shutdown.
- OpenRouter [Claude Sonnet 4.5](https://openrouter.ai/anthropic/claude-sonnet-4.5) official /models expiration 2027-03-30, existing single Bedrock endpoint; date now recorded. Direct Anthropic and Vertex retired historical rows remain independent.
- [OpenRouter Decisions scoped listing](https://openrouter.ai/api/v1/models?output_modalities=decisions&endpoints=/api/v1/decisions) reports 2027-01-08 expiry for four free Perplexity Decider variants (both v1.3, both ~latest aliases). Keep all explicit IDs/limits, mark deprecated not removed, no paid replacement. Direct model endpoint lookup returns 200 for both physical IDs with Perplexity endpoints; aliases 200 with empty endpoint array but scoped list is still affirmative. Already removed paid routes remain removed. No reactivation.
- ACP registry 46 upstream records; compare all against 47 local entries (45 registry-backed entries including retained compatibility records, plus Hermes/custom). 5 version updates: [Amp ACP 0.15.0](https://github.com/tao12345666333/amp-acp/releases/tag/v0.15.0) and [Kimchi 1.72.0](https://github.com/getkimchi/kimchi/releases/tag/v1.72.0), 5 platform archive digests each matched publisher GitHub release REST metadata. [Kimi Code 2.12.0](https://registry.npmjs.org/@moonshot-ai%2Fkimi-code/2.12.0), [Qoder 1.2.8](https://registry.npmjs.org/@qoder-ai%2Fqodercli/1.2.8), [Qwen Code 0.35.0](https://registry.npmjs.org/@qwen-code%2Fqwen-code/0.35.0); npm exact version/integrity/bin/engines checked (Node >=24.15, >=20.9, >=22 respectively; unchanged vs prior). [Qwen official release](https://github.com/QwenLM/qwen-code/releases/tag/v0.35.0) published Dec 30 05:02 UTC, Kimi Code GitHub tag not available; npm is published identity. Preserve retired Kimi CLI, compatibility aliases, vetted launch args. No packages installed/executed.

## Native real-time and duplex discovered omissions

Current code adds OpenRouter Realtime from #726, so 7 protocols / 48 model assignments / 2 translation routes, not yesterday's 6/30. The [shared catalog](../../shared/duplex-provider-presets.json) drives Rust loader and TypeScript picker; actual route source in [protocol.rs](../../crates/core/src/live_analysis/protocol.rs) and [catalog.rs](../../crates/core/src/live_analysis/catalog.rs). No live authenticated verification. [OpenRouter alpha Realtime](https://openrouter.ai/docs/guides/overview/multimodal/realtime) separate GET catalog returned **401** without a key. Published matrix describes all 18 conversation IDs and native/translated event schemas; Global region/key access gate, account inventory remains unknown. Scribe, AssemblyAI, Inworld and Mistral realtime transcription, Inworld TTS are distinct STT/TTS native protocols, not conversation IDs. The actual user-visible router cannot be inferred from generic /models. No WebSocket opened (may place spend hold).

- **Urgent Qwen Audio Live 4 gap**: official [new workspace contract](https://help.aliyun.com/zh/model-studio/qwen-audio-live-websocket-access) says service query `model=qwen-audio-4-live` in Beijing and Singapore; `session.model` optional defaults to beta, `session.delegation.type` required. Its client-side delegation has created/update/get/cancel identity-dedup and commentary result; 3.1 has only created. Current Nexa `qwenAudioLive` uses one route-wide serviceModel `qwen-audio-3.1-live` for both rows, default UI label `qwen-audio-4.0-realtime-preview`; current Rust test explicitly asserts the 3.1 URL for that preview. This is a confirmed wire mismatch against the newer 4 service, **not** an authenticated failure of the older preview. Need model-dependent service and session fields, selected-account region and voice scopes, lifecycle and function/delegation mock events (including update/cancel/query races and interrupted generated audio), then actual picker/handshake/receipt test. Do not redirect existing configured defaults to new billable service or add unsupported picker row.
- **Qwen Audio 4 ASR**: [official realtime ASR guide](https://help.aliyun.com/zh/model-studio/real-time-speech-recognition-user-guide) `qwen-audio-4-asr-streaming` Beijing/Singapore workspace, not Germany; [WS protocol](https://help.aliyun.com/zh/model-studio/qwen-audio-asr-streaming-websocket-api) run-task, binary audio, result-generated, finish-task. Default per-sentence final; explicitly enable intermediate_result_enabled. Speaker separation invitation-only via speaker_diarization_enabled, final sentence.speaker_id optional and mutually exclusive with smoothing. Existing STT rows use old shared host default and no per-model workspace gate. New model needs endpoint+region guard, new readiness/feature semantics and optional speaker IDs with real partial/final and reconnection tests; not fake live functionality. Fun-ASR/Paraformer 8K models are 8K input and not represented by current fixed 16K streaming preset.
- **Qwen Audio 4 TTS**: [official realtime overview](https://help.aliyun.com/zh/model-studio/realtime-api-overview) and [WS TTS](https://help.aliyun.com/zh/model-studio/qwen-audio-tts-websocket-api) show new exact `qwen-audio-4-tts`; distinct native synthesis and workspace/voice schema, not voice conversation. Current DashScope TTS catalog 8 rows is 3.x/CosyVoice. Requires exact voice/output/streaming validation before exposing. All three Qwen4 operation identifiers explicitly exercised by the shared chat exclusion fixture; no generic chat route.
- Step stable `stepaudio-3-realtime` exists; [official realtime guide](https://platform.stepfun.com/docs/zh/api-reference/realtime/chat) confirms preview deadline Dec31 Beijing (no exact hour); no old preview row. Five other documented Step voice models remain out of shared presets (`stepaudio-2.5-realtime`, `step-1o-audio`, `step-audio-2`, `step-audio-2-mini`, `step-audio-r1.5`), with different voice settings. Don't copy 3.x defaults; verify per-ID voice, VAD/format/function settings and regional scope.
- Other native gaps explicitly rechecked: [GLM Realtime](https://docs.bigmodel.cn/cn/guide/models/sound-and-video/glm-realtime) China direct audio/video, [Meta Muse](https://dev.meta.ai/docs/muse-realtime-voice) turn-based native key-first handshake, [ElevenLabs](https://elevenlabs.io/docs/overview/models) Scribe v3 Live vs v3/v2 file (both files exist), [OpenAI deprecations](https://developers.openai.com/api/docs/deprecations) Jan6 Speech API replacements require Realtime and cannot guarantee verbatim read-aloud. Direct Bedrock Nova Sonic / Ark / Tencent voice and Vertex/Azure managed protocols and Qwen LiveTranslate remain separate adapter tasks in [previous matrix](MODEL_CATALOG_EVIDENCE_2026_12_30.md), not freshly tested or assumed available.

| Current native protocol | assignments | translation |
|---|---:|---|
| openAiRealtime | 11 | gpt-realtime-translate |
| geminiLive | 5 | gemini-4-live-translate |
| qwenRealtime | 9 | — |
| qwenAudioLive | 2 | — |
| grokVoice | 2 | — |
| stepRealtime | 1 | — |
| openRouterRealtime | 18 | — |

## Coverage denominators and operation-specific evidence

Anonymous catalog probes: 14/14 returned of 125 registered text/embedding/media/decision/speech endpoints, 111 skipped (40 credential limited, 64 unsupported anonymous operation list, 6 alternate discovery, 1 local runtime). Additional realtime catalog check was 1/1 attempted **401** and is excluded from the 14 successes. Static 2,818 model projections count aliases/voices/tombstones, not unique live foundation models. Two subscription runtimes require account session catalogs; 47 ACP configurations require installed runtime to know actual model list; no signed-in or machine probe. Text-only generic /models is not a proof of a WebSocket or paid route. Use per-endpoint evidence links in R7 documents (historical), today’s fresh official docs above/below, and explicit rows to see what still requires authentication. Any official service not represented in the current registry remains outside the denominator.

| Operation | Endpoints | Rows | Public OK | Credential gated | No anonymous op list | Alternate discovery | Local |
|---|---:|---:|---:|---:|---:|---:|---:|
| text | 43 | 1669 | 5 | 31 | 0 | 6 | 1 |
| image | 9 | 136 | 1 | 0 | 8 | 0 | 0 |
| embedding | 17 | 138 | 2 | 4 | 11 | 0 | 0 |
| speech_to_text | 23 | 119 | 2 | 4 | 17 | 0 | 0 |
| text_to_speech | 16 | 565 | 2 | 1 | 13 | 0 | 0 |
| decision | 12 | 89 | 1 | 0 | 11 | 0 | 0 |
| video | 5 | 102 | 1 | 0 | 4 | 0 | 0 |

- **Speech**: OpenRouter 40 file/interactive transcription routes and 55 speech routes after Fish withdrawal. Deepgram Nova15 (legacy nova-2-ea language contract unverified) / Aura104, not distinct models for every voice. Flux356 voice/language rows remain distinct no anonymous operation endpoint. ElevenLabs 9 TTS rows already include v4/v4 turbo, v3 conversational, etc. Workspace/account requires actual entitled credential.
- **Image/video**: OpenRouter image67 (Recraft v2 missing/404, no dated withdrawal found, not tombstoned on absence alone); video37 unchanged. [Runway native list](https://docs.dev.runwayml.com/guides/models/) includes native image generation while Nexa covers Runway video only; [MiniMax native API](https://platform.minimax.io/docs/api-reference/api-overview) separates M Plan subscription from pay-as-you-go, native image still missing. [HappyWan](https://help.aliyun.com/en/model-studio/happywan-video-generation-api-reference) workspace-specific separate async task in regional domains (Beijing/Singapore/Tokyo/Frankfurt/US), not global DashScope. Google Omni native video Interactions remains unadapted. Do not change media parameters based solely on /models.
- **Embeddings and decision**: OpenRouter embedding41; two NVIDIA free entries absent without retirement evidence. Jina public32 mixed operations, not 32 embedding models. [Tencent TokenHub text and VL](https://cloud.tencent.com/document/product/1823/133515) confirms text 1024/2560, per-item <=2000 chars and no dimension override, VL 2048/4096 via separate multimodal endpoint; currently absent as native preset, needs explicit char gate/account namespace. [Baseten Decisions](https://docs.baseten.co/inference/model-apis/decision-models) native /v1/systemone still missing; five exact IDs not chat. OpenRouter decision53 with four future free sunsets, one NVIDIA free absent without confirmed sunset. Jina rerank/OCR and Qianfan chat remain operation gaps. [SiliconFlow mainland announcement](https://docs.siliconflow.cn/docs/release-notes/overview): Jan1 key rotation deadline (no private-key check), Jan8 Pro redirects. Pro/BGE-M3 same dimension but no guarantee old vectors remain comparable; because storage namespace uses configured ID, provider redirect can preserve old namespace and silently change vector space. No model/index migration or default substitution: if affected, request authorized same-space parity and explicit opt-in rebuild only if warranted.
- **Text/aggregators**: OR491 text; 5 restricted new/5 absent as previous, not verified runnable. Vercel280, Qiniu96, Friendli4 and Zenmux175 (down from178, not evidence of three retirements). Friendli Flash1214 absent, no exact dated shutdown; no automatic tombstone. Do not equate public catalog with entitlement or bill. Direct credentials missing; previously documented known third-party/proxy/local scopes still not fully verified. ACP upgrades above separate from actual installed CLI runtime.

### Registry enumeration (explicit account URLs; descriptor transport)

| Operation endpoint | Base URL | Style | Rows | Fresh probe | Public rows |
|---|---|---|---:|---|---:|
| `text:github-copilot-api` | `https://api.githubcopilot.com` | `registered text transport` | 0 | discovery_not_supported | — |
| `text:openai` | `https://api.openai.com/v1` | `registered text transport` | 66 | credential_not_configured | — |
| `text:openrouter` | `https://openrouter.ai/api/v1` | `registered text transport` | 618 | anonymous inventory | 491 |
| `text:vercel-ai-gateway` | `https://ai-gateway.vercel.sh/v1` | `registered text transport` | 17 | anonymous inventory | 280 |
| `text:qiniu-ai` | `https://api.qnaigc.com/v1` | `registered text transport` | 100 | anonymous inventory | 96 |
| `text:anthropic` | `https://api.anthropic.com/v1` | `registered text transport` | 30 | credential_not_configured | — |
| `text:vertex` | `https://aiplatform.googleapis.com/v1/publishers/google` | `gemini_generate_content` | 17 | discovery_not_supported | — |
| `text:vertex-anthropic` | `https://aiplatform.googleapis.com/v1/projects/{project}/locations/global/publishers/anthropic` | `anthropic_messages` | 20 | discovery_not_supported | — |
| `text:bedrock` | `https://bedrock-runtime.us-east-1.amazonaws.com` | `bedrock_converse` | 30 | discovery_not_supported | — |
| `text:google` | `https://generativelanguage.googleapis.com/v1beta` | `registered text transport` | 26 | credential_not_configured | — |
| `text:deepseek` | `https://api.deepseek.com` | `registered text transport` | 4 | credential_not_configured | — |
| `text:xai` | `https://api.x.ai/v1` | `registered text transport` | 15 | credential_not_configured | — |
| `text:xiaomi-mimo` | `https://api.xiaomimimo.com/v1` | `registered text transport` | 5 | credential_not_configured | — |
| `text:meta-model-api` | `https://api.meta.ai/v1` | `registered text transport` | 8 | credential_not_configured | — |
| `text:minimax` | `https://api.minimax.io/v1` | `registered text transport` | 13 | credential_not_configured | — |
| `text:minimax-us` | `https://api-us.minimax.io/v1` | `registered text transport` | 2 | credential_not_configured | — |
| `text:mistral` | `https://api.mistral.ai/v1` | `registered text transport` | 20 | credential_not_configured | — |
| `text:ollama` | `http://localhost:11434` | `registered text transport` | 35 | discovery_not_supported | — |
| `text:strata` | `http://127.0.0.1:8080/v1` | `registered text transport` | 0 | local_runtime_required | — |
| `text:lmstudio` | `http://localhost:1234/v1` | `registered text transport` | 0 | discovery_not_supported | — |
| `text:zhipu` | `https://open.bigmodel.cn/api/paas/v4` | `registered text transport` | 25 | credential_not_configured | — |
| `text:zhipu-intl` | `https://api.z.ai/api/paas/v4` | `registered text transport` | 10 | credential_not_configured | — |
| `text:moonshot` | `https://api.moonshot.ai/v1` | `registered text transport` | 23 | credential_not_configured | — |
| `text:siliconflow` | `https://api.siliconflow.cn/v1` | `registered text transport` | 73 | credential_not_configured | — |
| `text:siliconflow-international` | `https://api.siliconflow.com/v1` | `registered text transport` | 57 | credential_not_configured | — |
| `text:qwen-token-plan-cn` | `https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1` | `registered text transport` | 27 | credential_not_configured | — |
| `text:qwen-token-plan-global` | `https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1` | `registered text transport` | 27 | credential_not_configured | — |
| `text:qwen-cloud-intl` | `https://dashscope-intl.aliyuncs.com/compatible-mode/v1` | `registered text transport` | 36 | credential_not_configured | — |
| `text:alibaba-model-studio` | `https://dashscope.aliyuncs.com/compatible-mode/v1` | `registered text transport` | 72 | credential_not_configured | — |
| `text:doubao` | `https://ark.cn-beijing.volces.com/api/v3` | `registered text transport` | 34 | credential_not_configured | — |
| `text:yi` | `https://api.lingyiwanwu.com/v1` | `registered text transport` | 4 | credential_not_configured | — |
| `text:baichuan` | `https://api.baichuan-ai.com/v1` | `registered text transport` | 10 | credential_not_configured | — |
| `text:baseten` | `https://inference.baseten.co/v1` | `registered text transport` | 21 | credential_not_configured | — |
| `text:verda` | `https://inference.verda.com/v1` | `registered text transport` | 4 | credential_not_configured | — |
| `text:friendli` | `https://api.friendli.ai/serverless/v1` | `registered text transport` | 6 | anonymous inventory | 4 |
| `text:zenmux` | `https://zenmux.ai/api/v1` | `registered text transport` | 13 | anonymous inventory | 175 |
| `text:tencent-tokenhub-cn` | `https://tokenhub.tencentmaas.com/v1` | `registered text transport` | 41 | credential_not_configured | — |
| `text:tencent-tokenhub-cn-sg` | `https://tokenhub-intl.tencentmaas.com/v1` | `registered text transport` | 39 | credential_not_configured | — |
| `text:tencent-tokenhub-intl` | `https://tokenhub-intl.tencentcloudmaas.com/v1` | `registered text transport` | 41 | credential_not_configured | — |
| `text:tencent-token-plan-cn` | `https://tokenhub.tencentmaas.com/plan/v3` | `registered text transport` | 26 | credential_not_configured | — |
| `text:tencent-token-plan-intl` | `https://tokenhub-intl.tencentcloudmaas.com/plan/v3` | `registered text transport` | 21 | credential_not_configured | — |
| `text:ark-coding-plan` | `https://ark.cn-beijing.volces.com/api/coding/v3` | `registered text transport` | 16 | credential_not_configured | — |
| `text:ark-agent-plan` | `https://ark.cn-beijing.volces.com/api/plan/v3` | `registered text transport` | 17 | credential_not_configured | — |
| `image:openai` | `https://api.openai.com/v1` | `openai_images` | 13 | operation_catalog_not_supported | — |
| `image:xai` | `https://api.x.ai/v1` | `xai_images` | 4 | operation_catalog_not_supported | — |
| `image:google-gemini` | `https://generativelanguage.googleapis.com/v1beta` | `gemini_generate_content` | 6 | operation_catalog_not_supported | — |
| `image:qwen-dashscope-cn` | `https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation` | `dashscope_multimodal` | 15 | operation_catalog_not_supported | — |
| `image:qwen-dashscope-intl` | `https://dashscope-intl.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation` | `dashscope_multimodal` | 15 | operation_catalog_not_supported | — |
| `image:zhipu-cogview` | `https://open.bigmodel.cn/api/paas/v4` | `openai_images` | 2 | operation_catalog_not_supported | — |
| `image:openrouter-images` | `https://openrouter.ai/api/v1` | `openrouter_images` | 79 | anonymous inventory | 67 |
| `image:custom-openai-images` | `https://example.com/v1` | `openai_images` | 0 | operation_catalog_not_supported | — |
| `image:meta-model-api` | `https://api.meta.ai/v1` | `openai_images` | 2 | operation_catalog_not_supported | — |
| `embedding:openai` | `https://api.openai.com/v1` | `openai_embeddings` | 3 | operation_catalog_not_supported | — |
| `embedding:alibaba-model-studio-cn` | `https://dashscope.aliyuncs.com/compatible-mode/v1` | `openai_embeddings` | 6 | operation_catalog_not_supported | — |
| `embedding:alibaba-model-studio-sg` | `https://dashscope-intl.aliyuncs.com/compatible-mode/v1` | `openai_embeddings` | 3 | operation_catalog_not_supported | — |
| `embedding:alibaba-model-studio-hk` | `https://cn-hongkong.dashscope.aliyuncs.com/compatible-mode/v1` | `openai_embeddings` | 1 | operation_catalog_not_supported | — |
| `embedding:jina` | `https://api.jina.ai/v1` | `jina_embeddings` | 18 | anonymous inventory | 32 |
| `embedding:mistral` | `https://api.mistral.ai/v1` | `openai_embeddings` | 2 | operation_catalog_not_supported | — |
| `embedding:siliconflow-cn` | `https://api.siliconflow.cn/v1` | `openai_embeddings` | 8 | credential_not_configured | — |
| `embedding:siliconflow-international` | `https://api.siliconflow.com/v1` | `openai_embeddings` | 3 | credential_not_configured | — |
| `embedding:zhipu` | `https://open.bigmodel.cn/api/paas/v4` | `openai_embeddings` | 2 | operation_catalog_not_supported | — |
| `embedding:baidu-qianfan` | `https://qianfan.baidubce.com/v2` | `openai_embeddings` | 7 | credential_not_configured | — |
| `embedding:voyage` | `https://api.voyageai.com/v1` | `voyage_embeddings` | 22 | operation_catalog_not_supported | — |
| `embedding:cohere` | `https://api.cohere.com/v2` | `cohere_embeddings` | 7 | operation_catalog_not_supported | — |
| `embedding:google-gemini` | `https://generativelanguage.googleapis.com/v1beta` | `gemini_embeddings` | 2 | credential_not_configured | — |
| `embedding:openrouter` | `https://openrouter.ai/api/v1` | `openai_embeddings` | 46 | anonymous inventory | 41 |
| `embedding:ollama` | `http://localhost:11434/v1` | `openai_embeddings` | 8 | operation_catalog_not_supported | — |
| `embedding:lmstudio` | `http://localhost:1234/v1` | `openai_embeddings` | 0 | operation_catalog_not_supported | — |
| `embedding:custom` | `https://example.com/v1` | `openai_embeddings` | 0 | operation_catalog_not_supported | — |
| `speech_to_text:local-whisper` | `(runtime/derived)` | `local_whisper` | 1 | operation_catalog_not_supported | — |
| `speech_to_text:openai` | `https://api.openai.com/v1` | `openai_transcription` | 7 | operation_catalog_not_supported | — |
| `speech_to_text:openrouter` | `https://openrouter.ai/api/v1` | `openai_transcription` | 42 | anonymous inventory | 40 |
| `speech_to_text:openai-live` | `https://api.openai.com/v1` | `openai_realtime_transcription` | 3 | operation_catalog_not_supported | — |
| `speech_to_text:groq` | `https://api.groq.com/openai/v1` | `openai_transcription` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:alibaba-qwen-audio-streaming` | `https://dashscope.aliyuncs.com/api-ws/v1/inference` | `dashscope_streaming_asr` | 6 | operation_catalog_not_supported | — |
| `speech_to_text:alibaba-qwen-audio` | `https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation` | `dashscope_audio_asr` | 3 | operation_catalog_not_supported | — |
| `speech_to_text:alibaba-qwen-asr` | `https://dashscope.aliyuncs.com/compatible-mode/v1` | `dashscope_asr` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:alibaba-qwen-realtime` | `https://dashscope.aliyuncs.com/api-ws/v1` | `dashscope_realtime_asr` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:siliconflow` | `https://api.siliconflow.cn/v1` | `openai_transcription` | 8 | credential_not_configured | — |
| `speech_to_text:siliconflow-international` | `https://api.siliconflow.com/v1` | `openai_transcription` | 2 | credential_not_configured | — |
| `speech_to_text:sherpa-sense-voice` | `(runtime/derived)` | `sherpa_onnx` | 1 | operation_catalog_not_supported | — |
| `speech_to_text:sherpa-zipformer` | `(runtime/derived)` | `sherpa_onnx` | 1 | operation_catalog_not_supported | — |
| `speech_to_text:custom-openai` | `(runtime/derived)` | `openai_transcription` | 1 | operation_catalog_not_supported | — |
| `speech_to_text:google-transcribe` | `https://generativelanguage.googleapis.com/v1beta` | `gemini_interactions_asr` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:elevenlabs-scribe` | `https://api.elevenlabs.io/v1` | `elevenlabs_asr` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:meta-transcribe` | `https://api.meta.ai/v1` | `meta_asr` | 1 | operation_catalog_not_supported | — |
| `speech_to_text:google-transcribe-live` | `wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent` | `gemini_realtime_asr` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:tencent-realtime` | `wss://asr.cloud.tencent.com/asr/v2` | `tencent_realtime_asr` | 3 | operation_catalog_not_supported | — |
| `speech_to_text:deepgram-realtime` | `wss://api.deepgram.com/v1/listen` | `deepgram_realtime_asr` | 14 | anonymous inventory | 15 |
| `speech_to_text:mistral-realtime` | `https://api.mistral.ai/v1/audio/transcriptions/realtime` | `mistral_realtime_asr` | 3 | credential_not_configured | — |
| `speech_to_text:mistral` | `https://api.mistral.ai/v1` | `openai_transcription` | 5 | credential_not_configured | — |
| `speech_to_text:deepgram-flux` | `wss://api.deepgram.com/v2/listen` | `deepgram_flux_realtime_asr` | 6 | operation_catalog_not_supported | — |
| `text_to_speech:openai` | `https://api.openai.com/v1` | `openai_speech` | 5 | operation_catalog_not_supported | — |
| `text_to_speech:openrouter` | `https://openrouter.ai/api/v1` | `openai_speech` | 56 | anonymous inventory | 55 |
| `text_to_speech:groq` | `https://api.groq.com/openai/v1` | `openai_speech` | 2 | operation_catalog_not_supported | — |
| `text_to_speech:deepgram-flux-tts` | `https://api.deepgram.com/v2` | `deepgram_flux_speech` | 356 | operation_catalog_not_supported | — |
| `text_to_speech:deepgram-aura-tts` | `https://api.deepgram.com/v1` | `deepgram_aura_speech` | 104 | anonymous inventory | 104 |
| `text_to_speech:elevenlabs` | `https://api.elevenlabs.io/v1` | `elevenlabs_speech` | 9 | operation_catalog_not_supported | — |
| `text_to_speech:azure-speech` | `https://eastus.tts.speech.microsoft.com/cognitiveservices/v1` | `azure_speech` | 1 | operation_catalog_not_supported | — |
| `text_to_speech:minimax` | `https://api.minimax.io/v1` | `minimax_speech` | 8 | operation_catalog_not_supported | — |
| `text_to_speech:qwen-audio-generation` | `(runtime/derived)` | `dashscope_audio_generation` | 1 | operation_catalog_not_supported | — |
| `text_to_speech:dashscope-cosyvoice` | `https://dashscope.aliyuncs.com/api-ws/v1/inference` | `dashscope_speech` | 8 | operation_catalog_not_supported | — |
| `text_to_speech:sherpa-onnx` | `(runtime/derived)` | `sherpa_onnx` | 3 | operation_catalog_not_supported | — |
| `text_to_speech:siliconflow` | `https://api.siliconflow.cn/v1` | `openai_speech` | 2 | operation_catalog_not_supported | — |
| `text_to_speech:siliconflow-international` | `https://api.siliconflow.com/v1` | `openai_speech` | 3 | operation_catalog_not_supported | — |
| `text_to_speech:google-gemini` | `https://generativelanguage.googleapis.com/v1beta` | `gemini_interactions_speech` | 2 | operation_catalog_not_supported | — |
| `text_to_speech:mistral-realtime` | `https://api.mistral.ai/v1` | `mistral_realtime_speech` | 2 | operation_catalog_not_supported | — |
| `text_to_speech:mistral` | `https://api.mistral.ai/v1` | `mistral_speech` | 3 | credential_not_configured | — |
| `decision:typesafe` | `https://api.typesafe.ai/v1` | `(adapter)` | 5 | operation_catalog_not_supported | — |
| `decision:openai` | `https://api.openai.com/v1` | `(adapter)` | 1 | operation_catalog_not_supported | — |
| `decision:jina` | `https://api.jina.ai/v1` | `(adapter)` | 1 | operation_catalog_not_supported | — |
| `decision:openrouter` | `https://openrouter.ai/api/v1` | `(adapter)` | 69 | anonymous inventory | 53 |
| `decision:siliconflow-cn` | `https://api.siliconflow.cn/v1` | `(adapter)` | 2 | operation_catalog_not_supported | — |
| `decision:siliconflow-international` | `https://api.siliconflow.com/v1` | `(adapter)` | 1 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-cn` | `(runtime/derived)` | `(adapter)` | 3 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-intl` | `(runtime/derived)` | `(adapter)` | 3 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-us` | `(runtime/derived)` | `(adapter)` | 1 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-de` | `(runtime/derived)` | `(adapter)` | 1 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-jp` | `(runtime/derived)` | `(adapter)` | 1 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-hk` | `(runtime/derived)` | `(adapter)` | 1 | operation_catalog_not_supported | — |
| `video:minimax-global` | `https://api.minimax.io` | `minimax_video_v2` | 7 | operation_catalog_not_supported | — |
| `video:minimax-hailuo-global` | `https://api.minimax.io` | `minimax_video_v1` | 8 | operation_catalog_not_supported | — |
| `video:runway-global` | `https://api.dev.runwayml.com` | `runway_tasks` | 37 | operation_catalog_not_supported | — |
| `video:ark-beijing` | `https://ark.cn-beijing.volces.com/api/v3` | `ark_video_v3` | 7 | operation_catalog_not_supported | — |
| `video:openrouter-video` | `https://openrouter.ai/api/v1` | `openrouter_video_v1` | 43 | anonymous inventory | 37 |


## Validation

Local `npm run catalog:audit:test` passed (fixture + six tests) and 112 affected Node/desktop contracts (including actual compiled pickers and readiness). Rust toolchain not present: scoped speech readiness/transport tests added for CI, no hardware or authenticated model inference; do not treat live-public probe as success for unsupported operations. No merge/release/approval, automatic model substitution, credentials, paid model calls, or external agent installs.
