# January 2, 2027 model-catalog follow-up

Baseline: master ebc99dced477a091355f0f4d5403bc21105b3448 remains unchanged; reviewed existing draft #734 head ba0b1d0ce10e2a37861679c0fc4df049c77e26bf. This continues that draft, not a release claim. The prior [January 1 report](MODEL_CATALOG_EVIDENCE_2027_01_01.md) is retained. All 129 configured operation projections and seven native conversation protocols are enumerated below. No credentialed discovery, paid inference, local device access, external agent installation, or saved connection migration.

## New lifecycle evidence and scoped edits

Model Studio's [Chinese deprecation table](https://help.aliyun.com/zh/model-studio/model-depreciation) and [English deprecation table](https://docs.modelstudio.console.alibabacloud.com/en/model-studio/model-depreciation) list March 1, 2027 (UTC+8, subject to actual change). The [notice](https://www.alibabacloud.com/notice/detail?_p_lc=1&id=2345) dates legacy-model termination. The [rate-limit table](https://help.aliyun.com/zh/model-studio/rate-limit) and [Kimi model guide](https://help.aliyun.com/zh/model-studio/kimi-api-by-moonshot-ai) distinguish direct supplier slash IDs from Alibaba-hosted non-slash IDs. Scoped intersections with **current exact registered IDs**, not all vendor models:

| Operation / endpoint | IDs | Date | Action |
|---|---|---|---|
| text / alibaba-model-studio Beijing | kimi-k2.5, MiniMax-M2.5, qwen3.5-flash, qwen3-coder-flash, qwen3-vl-plus | 2027-03-01 | deprecated, no replacement |
| text / alibaba-model-studio Beijing | MiniMax/MiniMax-M2.7 | 2027-01-01 | dated but rate-limit table still lists; deprecated, no confirmed cutoff |
| image / qwen-dashscope-cn, qwen-dashscope-intl | qwen-image-2.0-pro-2026-03-03 (two regional rows) | 2027-03-01 | deprecated, preserve output controls |
| embedding / alibaba-model-studio-cn | text-embedding-v1, text-embedding-v2 | 2027-03-01 | deprecated, retain 1536 dimensions and existing index identity |
| recording ASR / alibaba-qwen-asr | qwen3-asr-flash | 2027-03-01 | deprecated, not removed |
| streaming ASR / alibaba-qwen-realtime | qwen3-asr-flash-realtime | 2027-03-01 | deprecated, not removed |
| synthesis / dashscope-cosyvoice | cosyvoice-v3-plus | 2027-03-01 | deprecated, preserve voice bindings |

12 future rows plus one Jan 1 advisory, 13 rows across five operations. No direct traffic checked. For the two ASR protocol presets whose other listed snapshot is already removed, no automatic model is offered when selecting that provider anew; current explicit selections remain available, maintaining their existing transport. Do not change a saved config, credential, model/voice or vector space to migrate. Native Qwen Audio 4 recording (prior draft) and streaming are separate. March notice names IDs not present on these native routes, including Qwen3 Omni historical realtime snapshot, Livetranslate, Wan/HappyHorse video and additional image/speech IDs; do not manufacture catalog entries. Token Plan is explicitly differentiated; absent a plan-specific announcement, keep plans unchanged. Direct MiniMax/Moonshot endpoints and OR routes unaffected. Three Jan 1 Kimi slash advisories remain; qwen3.5-plus Jan 19 already recorded; other Jan 19 IDs not registered in direct endpoint. Future date is not a removed tombstone. No new supported native video or duplex model discovered in this pass.

### Mobile explicit-selection regression follow-up

[CI 53239727493](https://github.com/MLGBJDLW/Nexa/actions/runs/53239727493) passed 722 of 723 browser tests. The synced Bailian phone dictation fixture assumed a nonempty default after selecting an account; the newly deprecated-only ASR preset intentionally supplies none. Guard the blank model on Save/Test microphone, show a model-selection hint and the announced date after explicit selection, and omit the unavailable input when testing independent read-aloud. Keep a previously saved model, the synced credential, custom endpoint behavior and exact transport unchanged. The browser fixture exercises the blocked blank state, read-aloud without overwriting dictation, explicit selection and saved account/endpoint/model identity. Rust core 3,882 passed with 56 ignored; the existing zbus advisory still blocks the dependency audit and was not altered in this patch. No Android device or provider inference was tested.

## Public inventory deltas and operation boundaries

- [OR public inventory](https://openrouter.ai/api/v1/models) 490 (+1): River-1 Base. [Exact endpoint](https://openrouter.ai/api/v1/models/river/river-1-base/endpoints) 200 with one River provider, 1048576 context, 131072 completion, raw text input/output, no tools/structured parameters in supported list; aggregate lists chat/completions but [model page](https://openrouter.ai/river/river-1-base) describes a raw-text continuation base, not instruction model. Keep out of normal agent chat until completion-only operation supported. Vercel 280 (+1) via dynamic discovery; no curated addition or parameter rewrite from inconsistent routes. Five gated candidates, five missing IDs and rolling GLM TEE discrepancy remain pending.
- [Raven exact endpoint](https://openrouter.ai/api/v1/models/langchain/raven-1/endpoints) now 200, one LangChain provider (previous 404). [Model page](https://openrouter.ai/langchain/raven-1) confirms separate fee for trajectory evaluation, 25% discounted $0.001875/M input and $0.0005625/request today. Endpoint context5000000, max prompt tokens16000, max completion4500000; context alone is not per-input allowance. Current generic decisions adapter needs explicit input envelope/limit and billing review before exposing specialized use. No paid substitution of raven-1:free or removal without dated proof. NVIDIA free decision/embedding absences unchanged.
- OR images67, videos37, transcription40, synthesis53, embeddings41, decisions53; Qiniu96, Friendli4, Zenmux175, Jina32; no resurrection of tombstones based only on appearance. Deepgram Nova15 including nova-2-ea (no documented native service contract), Aura104; Nova/Flux ASR and Aura/Flux TTS separate.
- [OpenRouter Realtime](https://openrouter.ai/docs/guides/overview/multimodal/realtime) anonymous /api/alpha/realtime/models HTTP401. No account access, actual conversation, interruption, video or WebRTC test. [Grok docs](https://docs.grok.com/developers/model-capabilities/audio/speech-to-speech) still advertise bidirectional voice, [Step release](https://platform.stepfun.com/docs/zh/announcements/stepaudio-3-release) stable Realtime after Dec31 preview expiry. Chat, Gen, Music, ASR, TTS distinct. Direct Step ASR/TTS need native adapter. [Gemini API changelog](https://aistudio.google.com/docs/changelog) and [Anthropic release notes](https://platform.claude.com/docs/en/release-notes/overview) reviewed, no new dated model route established. [OpenAI deprecations](https://developers.openai.com/api/docs/deprecations) / [Speech migration](https://developers.openai.com/api/docs/guides/text-to-speech): Jan6 legacy Speech shutdown, gpt-realtime-2.1-mini incompatible with /audio/speech; native realtime synthesis transport remains unimplemented. No model-ID-only swap.
- Retain earlier non-discovery protocol gaps with explicit operation and scope in [R7 evidence](../../eval/provider-review-2026-12-29.json) and [January 1 report](MODEL_CATALOG_EVIDENCE_2027_01_01.md): GLM/Meta/Ark/Bedrock/Vertex/Azure native duplex, Qwen realtime translation, ElevenLabs live Scribe, Runway/MiniMax image, HappyWan/Kling/PixVerse video, Jina OCR/rerank, Gemini Interactions video, Qwen Image3.5 workspace media, Qwen3.7 embedding HK/JP/US/DE workspace support. Sources historical where not refreshed today; not counted as discovery. SiliconFlow Jan8 Pro/BGE-M3 redirect remains embedding-space migration risk, no reindex/rotation/silent switch.

## ACP exact version refresh

[Official registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json): 46 advertised, 47 local presets (45 registry-backed, two local/custom). Four verified upgrades: [CodeBuddy Code 2.193.0](https://registry.npmjs.org/@tencent-ai%2Fcodebuddy-code/2.193.0) and [Qwen Code 0.36.0](https://registry.npmjs.org/@qwen-code%2Fqwen-code/0.36.0) exact npm tarball integrity, unchanged bin/engine requirements, [Qwen official tag](https://github.com/QwenLM/qwen-code/releases/tag/v0.36.0) Jan1; [Crow CLI 0.1.57](https://api.github.com/repos/crow-cli/crow-cli/releases/tags/v0.1.57) and [Harn 0.10.206](https://api.github.com/repos/burin-labs/harn/releases/tags/v0.10.206) 5 archives each match publisher asset URL and SHA256, unchanged launch argv. Cursor still upstream 2026.12.29 without publisher hashes, retain 2026.12.23 pin; retired Kimi excluded. No running SDK, local CLI, subscription model list or credential checked. No installation.

## Fresh coverage at 03:00 UTC

129 endpoint-operation rows, 2,834 model projections (include tombstones; not unique models). 14 anonymous probes successful; 115 skipped (40 credentials, 68 lack supported anonymous operation listing, 6 alternate discovery, 1 local runtime). 48 model assignments plus 2 translators across 7 native protocols. A successful metadata GET is not successful service execution. Matrix unchanged from prior draft except scoped lifecycle metadata; table reflects today's probe evidence, while previous per-provider documentation references are historical unless explicitly refreshed.

| Operation | Endpoints | Current rows | Public OK | Credential | No operation list | Alternate | Local |
|---|---:|---:|---:|---:|---:|---:|---:|
| text | 43 | 1672 | 5 | 31 | 0 | 6 | 1 |
| image | 9 | 136 | 1 | 0 | 8 | 0 | 0 |
| embedding | 19 | 142 | 2 | 4 | 13 | 0 | 0 |
| speech_to_text | 23 | 121 | 2 | 4 | 17 | 0 | 0 |
| text_to_speech | 16 | 566 | 2 | 1 | 13 | 0 | 0 |
| decision | 14 | 95 | 1 | 0 | 13 | 0 | 0 |
| video | 5 | 102 | 1 | 0 | 4 | 0 | 0 |

| Operation: endpoint | Configured base URL | Transport | Local rows | Jan 2 probe | Public rows |
|---|---|---|---:|---|---:|
| `text:github-copilot-api` | `https://api.githubcopilot.com` | `registered text transport` | 0 | discovery_not_supported | — |
| `text:openai` | `https://api.openai.com/v1` | `registered text transport` | 66 | credential_not_configured | — |
| `text:openrouter` | `https://openrouter.ai/api/v1` | `registered text transport` | 619 | anonymous inventory | 490 |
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
