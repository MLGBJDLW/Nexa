# Model catalog review, December 14, 2026

## DeepSeek Flash

The [December 14 release](https://api-docs.deepseek.com/updates/) updates
`deepseek-flash` in place. The [pricing table](https://api-docs.deepseek.com/quick_start/pricing/)
confirms that both old Flash IDs also resolve to DeepSeek V4.1 Flash 1214.
The picker keeps the verified revision when [model discovery](https://api-docs.deepseek.com/api/list-models/)
returns a generic family name. A later versioned name can still supersede it.
The [Responses API](https://api-docs.deepseek.com/guides/responses_api/)
supports parallel function calls. Nexa's existing client tools and image input
provide the [computer use](https://api-docs.deepseek.com/guides/computer_use/)
path. The release adds no permissions or background actions.

| Route | Request ID | Context / output tokens |
| --- | --- | ---: |
| [DeepSeek](https://api-docs.deepseek.com/api/list-models/) | `deepseek-flash` | 1,048,576 / 393,216 |
| [OpenRouter](https://openrouter.ai/api/v1/models/deepseek/deepseek-v4.1-flash-1214/endpoints) | `deepseek/deepseek-v4.1-flash-1214` and [its latest alias](https://openrouter.ai/api/v1/model/~deepseek/deepseek-flash-latest) | 1,048,576 / 393,216 |
| [Qiniu](https://www.qiniu.com/ai/model/deepseek/deepseek-v4.1-flash-1214) | `deepseek/deepseek-v4.1-flash-1214` | 1,000,000 / 384,000 |

OpenRouter's new route omits the parallel-call switch from its supported
parameters. Qiniu uses [Chat Completions](https://developer.qiniu.com/aitokenapi/13390/chat-completions)
with a thinking switch. Explicit 1017 snapshots elsewhere keep their own IDs.

## Other additions and retirements

- [MiniMax M4 Highspeed](https://platform.minimax.io/docs/api-reference/text-chat-openai)
  is a pay-as-you-go selection with five effort levels, mandatory reasoning and
  a 262,144-token output limit. [ZenMux](https://zenmux.ai/minimax/minimax-m4-highspeed)
  uses its own Chat Completions parameters. Tencent lists the high-speed route
  for [mainland accounts](https://cloud.tencent.com/document/product/1823/130051)
  and [international accounts](https://www-sg.tencentcloud.com/document/product/1300/78934).
  Only the mainland-account list published DeepSeek V4.1 Flash Economy.
  It covers both [Guangzhou and Singapore](https://cloud.tencent.com/document/product/1823/130079).
- Volcengine lists [GLM 5.4](https://console.volcengine.com/ark/region:cn-beijing/docs/model-list)
  as `glm-5-4-261123`. Its [Chat reasoning controls](https://console.volcengine.com/ark/region:cn-beijing/docs/deep-thinking)
  require thinking and map effort to low, high or max.
- [Alibaba's December 14 retirement](https://www.aliyun.com/notice/118907)
  covers `decision-model-preview`. The separately dated snapshot stays intact.
  The [current Decisions API](https://www.alibabacloud.com/help/en/model-studio/decision-model-api)
  lists the stable model for Beijing, Singapore, Hong Kong, Tokyo, Frankfurt
  and Virginia. Workspace hosts and credentials must match the selected region.
  Users select the stable model explicitly.
- [OpenRouter GLM 5.3 Free](https://openrouter.ai/api/v1/models/z-ai/glm-5.3:free/endpoints)
  and its free alias are opt-in. Its only backend reported status `-5`.
  Availability remains uncertain. The bundled context and output limits now
  correspond to a single published backend for [Qwen 3.8 27B](https://openrouter.ai/api/v1/models/qwen/qwen3.8-27b/endpoints),
  [Qwen3 VL 235B](https://openrouter.ai/api/v1/models/qwen/qwen3-vl-235b-a22b-instruct/endpoints)
  and [Inkling](https://openrouter.ai/api/v1/models/thinkingmachines/inkling/endpoints).

## Meeting transcription

Seven WebSocket presets cover 29 selectable realtime model IDs across six
providers. The phone recorder supplies 16 kHz PCM to six of those presets
(27 model IDs). Availability depends on the selected account and region.

| Provider | Live speaker labels | Verified contract |
| --- | --- | --- |
| [Deepgram](https://developers.deepgram.com/docs/diarization) | 14 [Nova 2 and 3 models](https://developers.deepgram.com/docs/models-languages-overview) | `diarize_model=v1` labels individual words. The two general aliases map to their respective families. |
| [Tencent](https://cloud.tencent.com/document/product/1093/131127) | `16k_zh_en_speaker_2.0` | The [Go SDK](https://github.com/TencentCloud/tencentcloud-speech-sdk-go/blob/master/asr/speakerrecognizer.go) uses sentence snapshots. Speaker IDs can arrive late. Cloud speaker context remains off. The standard `16k_zh_en_2.0` engine accepts speech without diarization. |
| [Mistral](https://docs.mistral.ai/studio/audio/speech-to-text/diarize-speakers) | Voxtral Mini Realtime 3 | Set `diarize` during [session setup](https://github.com/mistralai/client-python/blob/main/src/mistralai/extra/realtime/transcription.py). Consecutive `transcription.segment` fragments share a turn. Null timestamps require approximate playback positions. |
| [Google](https://aistudio.google.com/docs/live-api/live-transcribe) | Local estimate | Both Live Transcribe generations use manual endpointing. The live API rejects requests for speaker labels. |
| [OpenAI](https://developers.openai.com/api/docs/guides/realtime-transcription) | Local estimate | GPT Live Transcribe streams text during speech. GPT Transcribe begins at the committed turn. Both require 24 kHz PCM on this adapter. |
| [Alibaba](https://www.alibabacloud.com/help/en/model-studio/real-time-speech-recognition-user-guide) | Local estimate | [Fun-ASR](https://help.aliyun.com/en/model-studio/fun-asr-client-events) and [Paraformer](https://help.aliyun.com/en/model-studio/paraformer-client-events) share the task protocol with Qwen Audio. Only Qwen Audio 3.0 Streaming is listed for the [Frankfurt endpoint](https://help.aliyun.com/zh/model-studio/qwen-audio-asr-streaming-websocket-sdk-ios). The 8 kHz telephony models require a different input rate. |

Local speaker estimates are scoped to one recording. Live labels are anonymous
and can change after reconnecting. Protocol tests use local WebSocket fixtures.
The narrow-screen settings check used a simulated mobile credential store.
Neither check involved sending a recording to a provider.

## Coverage and limitations

At 13:16 UTC, `node scripts/model-catalog-audit.mjs --live-public` validated
1,977 records across 118 endpoint presets. All 12 anonymous inventories
responded. The counts include historical entries and regional variants.

| Operation | Presets | Records | Public inventory sizes |
| --- | ---: | ---: | --- |
| Chat | 41 | 1,352 | [OpenRouter](https://openrouter.ai/api/v1/models) 469, [Vercel](https://ai-gateway.vercel.sh/v1/models) 322, [Qiniu](https://api.qnaigc.com/v1/models) 93, [Friendli](https://api.friendli.ai/serverless/v1/models) 5, [ZenMux](https://zenmux.ai/api/v1/models) 178 |
| Images | 9 | 132 | [OpenRouter](https://openrouter.ai/api/v1/images/models) 67 |
| Embeddings | 17 | 131 | [OpenRouter](https://openrouter.ai/api/v1/embeddings/models) 43, [Jina](https://api.jina.ai/v1/models) 30 across operations |
| Transcription | 21 | 101 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=transcription) 37 |
| Synthesis | 14 | 96 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=speech) 49 |
| Decisions | 11 | 73 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=decisions&endpoints=/api/alpha/decisions) 47 |
| Video | 5 | 92 | [OpenRouter](https://openrouter.ai/api/v1/videos/models) 33 |

All 33 [Runway video IDs](https://docs.dev.runwayml.com/openapi.json) across
the three supported operations matched. The audit skipped 38 endpoints without
credentials, 61 without a supported operation inventory, six with other
discovery mechanisms and one local runtime. Anonymous probes of 29 protected
chat URLs yielded 27 HTTP 401 responses, Google HTTP 403 and retired Yi HTTP 410.
Three local model servers timed out. Public HTTP checks reached 276 of the
277 distinct non-OpenRouter model and preset documentation references after
retries. Jina's documentation timed out while its inventory succeeded.

Only OpenRouter chat reported drift. Three Claude Mythos 5 variants and GPT-5.6
Cyber listed zero endpoints. ERNIE Free, Particle Free and GLM 5.2 TEE remained
absent without a confirmed retirement. The remaining 22 limit and ten parameter
differences involve varying backends and routers. The
[SiliconFlow retirement notice](https://docs.siliconflow.cn/docs/release-notes/overview)
names Qwen3 Coder 30B, but its [public inventory](https://www.siliconflow.cn/models)
still includes that card. It retains its deprecation warning.

The [ACP directory](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
contained 47 IDs, including the retired legacy Kimi adapter. The six GitLab Duo
10.10.0 archive digests matched [GitLab package metadata](https://gitlab.com/api/v4/projects/46519181/packages/80441911/package_files).
[Qwen Code 0.30.0](https://registry.npmjs.org/@qwen-code%2Fqwen-code/0.30.0)
had an integrity record and no deprecation flag. Five other pin changes are
tracked in [PR 679](https://github.com/MLGBJDLW/Nexa/pull/679).

Read-only catalog calls returned nine visible models from Codex and 23 enabled
models from Copilot in the tested environment. These results depend on the
account and installed client. No inference or model download was requested.
The distinction between bundled fallback, live provider facts and account
availability follows [Pi](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/src/core/model-registry.ts),
[Codex](https://github.com/openai/codex/blob/main/codex-rs/models-manager/src/manager.rs),
[Hermes](https://github.com/NousResearch/hermes-agent/blob/main/hermes_cli/models.py),
[DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/llm/llm-deepseek/src/listed-catalog.ts)
and [Zed](https://github.com/zed-industries/zed/blob/main/crates/language_models/src/provider/open_router.rs).
