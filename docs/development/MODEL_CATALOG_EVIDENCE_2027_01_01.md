# January 1, 2027 catalog and speech audit

Baseline: `ebc99dced477a091355f0f4d5403bc21105b3448` (desktop 0.22.33 / Android 0.6.30; #729/#730/#731 released). This supersedes the December 31 pre-integration inventory. Current source enumeration includes all seven shared operation registries, the separate shared duplex registry, subscription and ACP presets, and local/custom paths. No user credentials, account inference, live audio, device calls, purchases, or default changes. Earlier per-provider official sources and evidence grades remain in [R7 source evidence](../../eval/provider-review-2026-12-29.json), [duplex](R7_DUPLEX_MODELS.zh-CN.md), [speech](R7_SPEECH_MODELS.md), [media](R7_MEDIA_MODELS.md), [text](R7_TEXT_MODELS.md), and the [Dec 31](MODEL_CATALOG_EVIDENCE_2026_12_31.md) and [Dec 30](MODEL_CATALOG_EVIDENCE_2026_12_30.md) audits. Inherited documentation is not a fresh successful discovery.

## Applied and verified metadata

- OpenRouter text [public inventory](https://openrouter.ai/api/v1/models), Jan 1 02:11 UTC: 489. Exact `microsoft/phi-4` and `mistralai/codestral-2508` missing from list and exact endpoint HTTP 404 after their prior Dec 31 expiration; keep removed tombstone IDs, do not silently remap. [Native Codestral](https://docs.mistral.ai/models/codestral-25-08) remains deprecated, not confirmed shut down; its direct record unchanged. Three OpenRouter IDs `openai/gpt-5.4-nano`, `openai/gpt-5.3-codex`, `openai/gpt-5.1` reported expiry April 1, 2027; endpoints 200 (3, 3, 4 serving records respectively); mark deprecated, not removed, no direct OpenAI lifecycle extrapolation.
- New selectable and explicitly opt-in [GLM 5.4 TEE](https://openrouter.ai/z-ai/glm-5.4:tee), [exact endpoint](https://openrouter.ai/api/v1/models/z-ai/glm-5.4:tee/endpoints) has Chutes FP4, context 262144, output 131072, text/image/video inputs, tools and structured output, documented mandatory reasoning max/high/low. The parameter set is the intersection of the aggregate and endpoint rows. Price listing 1.40/4.40 USD per million input/output, not a promise for any account; no default, no migration from base or free model. Rolling `~z-ai/glm-latest:tee` listing reports differing modalities/limits but exact endpoint returns 200 with zero providers and text-only architecture; leave pending. Five restricted Mythos/Cyber entries cannot establish access (exact endpoint 200 empty or 404), do not add. Missing Baidu free, Kimi3 TEE, GLM5.2 TEE and two rolling aliases remain pending (no dated retirement). Parameter/limit disagreements are not blanket acceptance of aggregate metadata.
- OpenRouter [speech-scoped inventory](https://openrouter.ai/api/v1/models?output_modalities=speech) 53, after Dec 31 expiry `microsoft/mai-voice-2` and `microsoft/mai-voice-2-flash` both missing and exact endpoint 404; mark removed on OR only. Preserve identities in settings, block existing endpoint-specific TTS readiness/runtime as tested with private relay unaffected. Fish S1/Transcribe1 already removed in released #730.
- Three Beijing Moonshot-direct Alibaba IDs `kimi/kimi-k2.6`, `kimi/kimi-k2.7-code`, `kimi/kimi-k2.7-code-highspeed` have today's [dated shutdown notice](https://help.aliyun.com/zh/model-studio/rate-limit); still listed in same rate-limit table and no exact hour/authenticated status, retain deprecated Jan 1 until cutoff confirmed. Distinct non-slash Kimi names, Singapore and Token Plan not included.
- [ACP upstream registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json) 46, 47 local presets (45 registry-backed, 2 local/custom). Six verified pin upgrades: Qwen Code 0.35.1, Qoder 1.2.9, Grok Build 1.0.124, Factory Droid 1.44.1 (exact [Qwen npm](https://registry.npmjs.org/@qwen-code%2Fqwen-code/0.35.1), [Qoder npm](https://registry.npmjs.org/@qoder-ai%2Fqodercli/1.2.9), [Grok npm](https://registry.npmjs.org/@xai-official%2Fgrok/1.0.124), [Droid npm](https://registry.npmjs.org/droid/1.44.1) integrity, bin, engine unchanged), [Fast Agent 0.11.10](https://pypi.org/pypi/fast-agent-acp/0.11.10/json) non-yanked wheel + source digests, Python >=3.12,<3.16, [Mistral Vibe 3.2.10](https://github.com/mistralai/mistral-vibe/releases/expanded_assets/v3.2.10) six platform SHA256 match upstream. [Qwen release](https://github.com/QwenLM/qwen-code/releases/tag/v0.35.1) confirms actual release. Cursor 2026.12.29 registry advertises six new archives without pins; leave 2026.12.23 pinned rather than drop SHA256. Kimi legacy retired intentionally, no package installation or execution.

## Speech and duplex operation boundaries

- Published #730 implemented distinct Qwen Audio 4 Live service/session with foreground delegation, region-scoped streaming ASR and synthesis; default remains documented 3.1 service / 4.0 preview. Existing [Qwen Audio live](https://help.aliyun.com/zh/model-studio/qwen-audio-realtime-user-guides) supports persistent streaming and different AOQ/WebRTC interfaces, not interchangeable. Anonymous [OpenRouter Realtime](https://openrouter.ai/docs/guides/overview/multimodal/realtime) `/api/alpha/realtime/models` returns 401, 18 published conversation IDs in our current registry, no authenticated session.
- Added **Qwen Audio 4 recording ASR** as a separate opt-in `qwen-audio-4-asr` in the existing bounded native HTTP transcription adapter. [Official HTTP](https://help.aliyun.com/zh/model-studio/qwen-audio-asr-http-api) accepts Base64 Data URI, `format: wav`, explicit `X-DashScope-SSE: disable`, top-level cumulative `text`, unlike 3.1 `output.text`. [User guide](https://help.aliyun.com/en/model-studio/non-realtime-speech-recognition-user-guide) max 5 minutes; existing managed chunks <=240s / 7 MiB before base64. New model requires real Beijing/Singapore/Frankfurt workspace HTTP URL (or explicit custom relay with its own credentials), excludes generic legacy host, token-plan/trial, unsupported regions and stream-only path. No auto-migration/default. The picker, readiness, async and ingestion blocking path are covered by fixtures. Exposing only final text, no diarization claim; vendor speaks of `diarization_enabled` + `sentences` and speaker IDs, while current adapter returns String. Separate cost rule: complete file including silence, not streaming final sentence cutoff or 3.1 token billing.
- [Step official cutoff](https://platform.stepfun.com/docs/zh/announcements/stepaudio-3-release) Dec 31 Beijing passed for preview Realtime / Chat / Gen / Music. Only stable Realtime is already in native conversation registry; do not add nonconversation output IDs to chat. Direct `stepaudio-3-asr` and `stepaudio-3-tts` are different from OpenRouter-prefixed listings, not currently native. Additional Step voice profiles from Dec 31 remain unadapted.
- [OpenAI deprecations](https://developers.openai.com/api/docs/deprecations) Jan 6 legacy Speech models remain deprecated, five historical exact IDs present. [Migration guide](https://developers.openai.com/api/docs/guides/text-to-speech) expressly uses Realtime for gpt-realtime-2.1-mini; cannot add it to /audio/speech. Different voices, text fidelity, output WAV and interruption lifecycle require a real separate adapter. Jan 20 and Feb 26 realtime/transcription retirements separate.
- [Gemini API changelog](https://aistudio.google.com/docs/changelog), [Anthropic API release notes](https://platform.claude.com/docs/en/release-notes/overview), [DeepSeek pricing](https://api-docs.deepseek.com/quick_start/pricing/), [Grok Voice](https://docs.grok.com/developers/model-capabilities/audio/speech-to-speech) rechecked; no authenticated inventory. Direct GLM Realtime, Meta Muse, Ark SeedDuplex, Amazon Nova Sonic, Vertex/Azure managed realtime, Qwen LiveTranslate and legacy/full-duplex/streaming distinction remain open per R7. Native ElevenLabs Scribe file already exists, Scribe Live may not be replaced by file transcription. No SKUs from unsupported protocols advertised.

## Cross-operation gaps (not callable catalog additions)

- [Alibaba embedding API](https://help.aliyun.com/zh/model-studio/embedding-interfaces-compatible-with-openai/) now documents Qwen3.7 Text Embedding in Beijing, Singapore, Hong Kong, Frankfurt, Virginia and Tokyo: exact workspace `https://{WorkspaceId}.{region}.maas.aliyuncs.com/compatible-mode/v1/embeddings`, 128000 per input, 20 rows, dimensions 256/512/768/1024(default)/1536/2048/2560. Current Beijing/SG preset has it, HK old host only v4, US/DE/JP missing operation presets. Do not introduce fake workspace origins or carry keys across regions. Enforce per-model workspace selection and namespace before adding. VL/rerank remain separate protocols.
- [SiliconFlow mainland release notes](https://docs.siliconflow.cn/docs/release-notes/overview): legacy keys created before Dec 9 20:00 disabled/removed Jan 1; no account/key access and no rotation. Jan 8 Pro/BGE-M3 provider-side redirect distinct (same 1024 dimensions), configured model+URL shape can't prove vector coordinate compatibility. Configured space identity and source-health count do not read backend revision. Synthetic 1024-dimensional four-vector rotation demonstrates same-space 4/4 each, crossed old-new 0/4 both directions, identical within-space cosine matrices. Not evidence of actual vendor drift. Confirm exact affected configuration before any real paid golden-set test; preserve old index and defaults, no auto rebuild.
- [Alibaba image release](https://help.aliyun.com/zh/model-studio/newly-released-models) qwen-image-3.5 Dec 30 worldwide regions; [generation/edit](https://help.aliyun.com/zh/model-studio/qwen-image-edit-guide) workspace-specific native multimodal JSON and separate compatible images/generations; input masks/multiple references/transparent image need explicit correct controls and endpoint scopes. Do not add to legacy static base blindly. Qwen Audio 4 TTS HTTP vs existing WS are separate transports; no automatic switch. HappyWan / HappyWan Prime workspace and Kling/PixVerse provider-specific video operations remain unadapted; Runway/MiniMax image gap, Gemini Omni video interaction remain distinct.
- OpenRouter Decisions 53: scoped listing new paid `langchain/raven-1` (5M advertised, request charge $0.00075 + tokens) but [public page](https://openrouter.ai/langchain/raven-1) redirects to free and exact endpoint returns 404 for both paid and free. Other view shows 16K and inconsistent price; don't add or silently switch free ID. Missing free NVIDIA embed & decision lack confirmed cutoff. Jina 32 multi-operation discovery not all embedding; Jina OCR/rerank separate. Deepgram Nova15 listing candidate nova-2-ea lacks documented locale contract; no new curated model. Images67/video37 stable. Friendli4 absent Flash1214 no confirmed retirement. Vercel279, Qiniu96 relisted historical IDs do not prove permission; ZenMux175. River/Agnes open weights are not yet verified native provider account listings or installed local models.
- Subscription account-specific Codex/Copilot catalogs and external ACP actual model lists remain unverified this run; no authentication or local device.

## Exact current source inventory and operation coverage

The January 1 baseline public probe returned 14/14 attempted anonymous inventories. Of 129 regular endpoint-operation projections, 115 skipped: 40 require credentials, 68 lack implemented anonymous operation listing, 6 alternate discovery, 1 local runtime. Counts include saved aliases/tombstones, not unique foundation models; 2,832 baseline model projections, 2,834 after the two new rows; no static errors. The next table's current rows reflect draft changes; public results from baseline. Seven native conversation protocols/48 assignments and two translators are separate from the denominator. Every skipped row remains unverified from a live account, not a failure or a pass.

| Operation | Endpoints | Current rows | Public OK | Credential | No operation list | Alternate | Local |
|---|---:|---:|---:|---:|---:|---:|---:|
| text | 43 | 1672 | 5 | 31 | 0 | 6 | 1 |
| image | 9 | 136 | 1 | 0 | 8 | 0 | 0 |
| embedding | 19 | 142 | 2 | 4 | 13 | 0 | 0 |
| speech_to_text | 23 | 121 | 2 | 4 | 17 | 0 | 0 |
| text_to_speech | 16 | 566 | 2 | 1 | 13 | 0 | 0 |
| decision | 14 | 95 | 1 | 0 | 13 | 0 | 0 |
| video | 5 | 102 | 1 | 0 | 4 | 0 | 0 |

| Operation: endpoint | Configured base URL | Transport | Local rows | Jan 1 probe | Public rows |
|---|---|---|---:|---|---:|
| `text:github-copilot-api` | `https://api.githubcopilot.com` | `registered text transport` | 0 | discovery_not_supported | — |
| `text:openai` | `https://api.openai.com/v1` | `registered text transport` | 66 | credential_not_configured | — |
| `text:openrouter` | `https://openrouter.ai/api/v1` | `registered text transport` | 619 | anonymous inventory | 489 |
| `text:vercel-ai-gateway` | `https://ai-gateway.vercel.sh/v1` | `registered text transport` | 17 | anonymous inventory | 279 |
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
| `text:tencent-tokenhub-cn` | `https://tokenhub.tencentmaas.com/v1` | `registered text transport` | 42 | credential_not_configured | — |
| `text:tencent-tokenhub-cn-sg` | `https://tokenhub-intl.tencentmaas.com/v1` | `registered text transport` | 40 | credential_not_configured | — |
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
| `embedding:tencent-tokenhub-cn` | `https://tokenhub.tencentmaas.com/v1` | `openai_embeddings` | 2 | operation_catalog_not_supported | — |
| `embedding:tencent-tokenhub-intl` | `https://tokenhub-intl.tencentcloudmaas.com/v1` | `openai_embeddings` | 2 | operation_catalog_not_supported | — |
| `embedding:baidu-qianfan` | `https://qianfan.baidubce.com/v2` | `openai_embeddings` | 7 | credential_not_configured | — |
| `embedding:voyage` | `https://api.voyageai.com/v1` | `voyage_embeddings` | 22 | operation_catalog_not_supported | — |
| `embedding:cohere` | `https://api.cohere.com/v2` | `cohere_embeddings` | 7 | operation_catalog_not_supported | — |
| `embedding:google-gemini` | `https://generativelanguage.googleapis.com/v1beta` | `gemini_embeddings` | 2 | credential_not_configured | — |
| `embedding:openrouter` | `https://openrouter.ai/api/v1` | `openai_embeddings` | 46 | anonymous inventory | 41 |
| `embedding:ollama` | `http://localhost:11434/v1` | `openai_embeddings` | 8 | operation_catalog_not_supported | — |
| `embedding:lmstudio` | `http://localhost:1234/v1` | `openai_embeddings` | 0 | operation_catalog_not_supported | — |
| `embedding:custom` | `https://example.com/v1` | `openai_embeddings` | 0 | operation_catalog_not_supported | — |
| `speech_to_text:local-whisper` | `workspace/custom/local` | `local_whisper` | 1 | operation_catalog_not_supported | — |
| `speech_to_text:openai` | `https://api.openai.com/v1` | `openai_transcription` | 7 | operation_catalog_not_supported | — |
| `speech_to_text:openrouter` | `https://openrouter.ai/api/v1` | `openai_transcription` | 42 | anonymous inventory | 40 |
| `speech_to_text:openai-live` | `https://api.openai.com/v1` | `openai_realtime_transcription` | 3 | operation_catalog_not_supported | — |
| `speech_to_text:groq` | `https://api.groq.com/openai/v1` | `openai_transcription` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:alibaba-qwen-audio-streaming` | `https://dashscope.aliyuncs.com/api-ws/v1/inference` | `dashscope_streaming_asr` | 7 | operation_catalog_not_supported | — |
| `speech_to_text:alibaba-qwen-audio` | `https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation` | `dashscope_audio_asr` | 4 | operation_catalog_not_supported | — |
| `speech_to_text:alibaba-qwen-asr` | `https://dashscope.aliyuncs.com/compatible-mode/v1` | `dashscope_asr` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:alibaba-qwen-realtime` | `https://dashscope.aliyuncs.com/api-ws/v1` | `dashscope_realtime_asr` | 2 | operation_catalog_not_supported | — |
| `speech_to_text:siliconflow` | `https://api.siliconflow.cn/v1` | `openai_transcription` | 8 | credential_not_configured | — |
| `speech_to_text:siliconflow-international` | `https://api.siliconflow.com/v1` | `openai_transcription` | 2 | credential_not_configured | — |
| `speech_to_text:sherpa-sense-voice` | `workspace/custom/local` | `sherpa_onnx` | 1 | operation_catalog_not_supported | — |
| `speech_to_text:sherpa-zipformer` | `workspace/custom/local` | `sherpa_onnx` | 1 | operation_catalog_not_supported | — |
| `speech_to_text:custom-openai` | `workspace/custom/local` | `openai_transcription` | 1 | operation_catalog_not_supported | — |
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
| `text_to_speech:openrouter` | `https://openrouter.ai/api/v1` | `openai_speech` | 56 | anonymous inventory | 53 |
| `text_to_speech:groq` | `https://api.groq.com/openai/v1` | `openai_speech` | 2 | operation_catalog_not_supported | — |
| `text_to_speech:deepgram-flux-tts` | `https://api.deepgram.com/v2` | `deepgram_flux_speech` | 356 | operation_catalog_not_supported | — |
| `text_to_speech:deepgram-aura-tts` | `https://api.deepgram.com/v1` | `deepgram_aura_speech` | 104 | anonymous inventory | 104 |
| `text_to_speech:elevenlabs` | `https://api.elevenlabs.io/v1` | `elevenlabs_speech` | 9 | operation_catalog_not_supported | — |
| `text_to_speech:azure-speech` | `https://eastus.tts.speech.microsoft.com/cognitiveservices/v1` | `azure_speech` | 1 | operation_catalog_not_supported | — |
| `text_to_speech:minimax` | `https://api.minimax.io/v1` | `minimax_speech` | 8 | operation_catalog_not_supported | — |
| `text_to_speech:qwen-audio-generation` | `workspace/custom/local` | `dashscope_audio_generation` | 1 | operation_catalog_not_supported | — |
| `text_to_speech:dashscope-cosyvoice` | `https://dashscope.aliyuncs.com/api-ws/v1/inference` | `dashscope_speech` | 9 | operation_catalog_not_supported | — |
| `text_to_speech:sherpa-onnx` | `workspace/custom/local` | `sherpa_onnx` | 3 | operation_catalog_not_supported | — |
| `text_to_speech:siliconflow` | `https://api.siliconflow.cn/v1` | `openai_speech` | 2 | operation_catalog_not_supported | — |
| `text_to_speech:siliconflow-international` | `https://api.siliconflow.com/v1` | `openai_speech` | 3 | operation_catalog_not_supported | — |
| `text_to_speech:google-gemini` | `https://generativelanguage.googleapis.com/v1beta` | `gemini_interactions_speech` | 2 | operation_catalog_not_supported | — |
| `text_to_speech:mistral-realtime` | `https://api.mistral.ai/v1` | `mistral_realtime_speech` | 2 | operation_catalog_not_supported | — |
| `text_to_speech:mistral` | `https://api.mistral.ai/v1` | `mistral_speech` | 3 | credential_not_configured | — |
| `decision:typesafe` | `https://api.typesafe.ai/v1` | `configured operation` | 5 | operation_catalog_not_supported | — |
| `decision:openai` | `https://api.openai.com/v1` | `configured operation` | 1 | operation_catalog_not_supported | — |
| `decision:jina` | `https://api.jina.ai/v1` | `configured operation` | 1 | operation_catalog_not_supported | — |
| `decision:tencent-tokenhub-cn` | `https://tokenhub.tencentmaas.com/v1` | `configured operation` | 1 | operation_catalog_not_supported | — |
| `decision:baseten` | `https://inference.baseten.co/v1` | `configured operation` | 5 | operation_catalog_not_supported | — |
| `decision:openrouter` | `https://openrouter.ai/api/v1` | `configured operation` | 69 | anonymous inventory | 53 |
| `decision:siliconflow-cn` | `https://api.siliconflow.cn/v1` | `configured operation` | 2 | operation_catalog_not_supported | — |
| `decision:siliconflow-international` | `https://api.siliconflow.com/v1` | `configured operation` | 1 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-cn` | `workspace/custom/local` | `configured operation` | 3 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-intl` | `workspace/custom/local` | `configured operation` | 3 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-us` | `workspace/custom/local` | `configured operation` | 1 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-de` | `workspace/custom/local` | `configured operation` | 1 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-jp` | `workspace/custom/local` | `configured operation` | 1 | operation_catalog_not_supported | — |
| `decision:alibaba-model-studio-hk` | `workspace/custom/local` | `configured operation` | 1 | operation_catalog_not_supported | — |
| `video:minimax-global` | `https://api.minimax.io` | `minimax_video_v2` | 7 | operation_catalog_not_supported | — |
| `video:minimax-hailuo-global` | `https://api.minimax.io` | `minimax_video_v1` | 8 | operation_catalog_not_supported | — |
| `video:runway-global` | `https://api.dev.runwayml.com` | `runway_tasks` | 37 | operation_catalog_not_supported | — |
| `video:ark-beijing` | `https://ark.cn-beijing.volces.com/api/v3` | `ark_video_v3` | 7 | operation_catalog_not_supported | — |
| `video:openrouter-video` | `https://openrouter.ai/api/v1` | `openrouter_video_v1` | 43 | anonymous inventory | 37 |

| Native conversation protocol | Assignments | Default | Translation | Source |
|---|---:|---|---|---|
| openAiRealtime | 11 | `gpt-realtime-2.1` | gpt-realtime-translate | [Docs](https://developers.openai.com/api/docs/guides/realtime-conversations) |
| geminiLive | 5 | `gemini-live-1` | gemini-4-live-translate | [Docs](https://aistudio.google.com/docs/live-api) |
| qwenRealtime | 9 | `qwen3.5-omni-flash-realtime` | — | [Docs](https://help.aliyun.com/zh/model-studio/realtime-api-overview) |
| qwenAudioLive | 2 | `qwen-audio-4.0-realtime-preview` | — | [Docs](https://help.aliyun.com/zh/model-studio/qwen-audio-live-client-events) |
| grokVoice | 2 | `grok-voice-3.0` | — | [Docs](https://docs.grok.com/developers/model-capabilities/audio/speech-to-speech) |
| stepRealtime | 1 | `stepaudio-3-realtime` | — | [Docs](https://platform.stepfun.com/docs/zh/api-reference/realtime/chat) |
| openRouterRealtime | 18 | `openai/gpt-realtime-2.1-mini` | — | [Docs](https://openrouter.ai/docs/guides/overview/multimodal/realtime) |
