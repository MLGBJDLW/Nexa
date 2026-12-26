# Provider and model review, December 26, 2026

[Development index](README.md) · [Maintenance procedure](MODEL_CATALOG_MAINTENANCE.md)

The review started from `66d224281`. At 01:20 UTC,
`node scripts/model-catalog-audit.mjs --live-public` validated 2,332 records
on 122 regional and operation endpoints, including 497 retirement records
and 12 pending video contracts. All 12 public probes returned a catalog.

| Operation | Presets | Records | Public inventories |
| --- | ---: | ---: | --- |
| Chat | 43 | 1,649 | [OpenRouter](https://openrouter.ai/api/v1/models) 490 across operations, [Vercel](https://ai-gateway.vercel.sh/v1/models) 282 interactive candidates, [Qiniu](https://api.qnaigc.com/v1/models) 95 marked available, [Friendli](https://api.friendli.ai/serverless/v1/models) 5, [ZenMux](https://zenmux.ai/api/v1/models) 186 |
| Images | 9 | 136 | [OpenRouter](https://openrouter.ai/api/v1/images/models) 70 |
| Embeddings | 17 | 135 | [OpenRouter](https://openrouter.ai/api/v1/embeddings/models) 43 and [Jina](https://api.jina.ai/v1/models) 32 mixed-operation records |
| Transcription | 22 | 116 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=transcription) 41 |
| Speech | 14 | 105 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=speech) 56 |
| Decisions | 12 | 89 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=decisions&endpoints=/api/v1/decisions) 56 |
| Video | 5 | 102 | [OpenRouter](https://openrouter.ai/api/v1/videos/models) 37 |

The shared desktop and phone picker resolved all 1,199 current chat records
and 121 aliases. It excluded all 450 retired chat records and recognized
their saved IDs. Of the current records, 758 declare vision, 1,038 tool
calling and 713 both. The lookup check covered every chat preset, including
the retired Yi provider. No existing default or saved choice changed.

## Chat and tool calls

| Model and route | Context | Maximum output | Published inputs and controls |
| --- | ---: | ---: | --- |
| [Kimi K3.2 Flash on Moonshot](https://platform.kimi.ai/docs/guide/kimi-k3-2-flash-quickstart) | 1,048,576 | 1,048,576 | Text, images and video. Requires sales approval. Sends top-level effort and `max_completion_tokens`. |
| [Kimi on OpenRouter](https://openrouter.ai/api/v1/models/moonshotai/kimi-k3.2-flash/endpoints) | 1,048,576 | 943,718 | Text, images and video. Nested effort defaults to max. |
| [Kimi on Vercel](https://ai-gateway.vercel.sh/v1/models/moonshotai/kimi-k3.2-flash) | 1,048,576 | 1,048,576 | Text and images. Nested effort. |
| [Hy4.1 Flash on OpenRouter](https://openrouter.ai/api/v1/models/tencent/hy4.1-flash/endpoints) | 1,048,576 | 65,536 | Text and images. Off or high. |
| [Hy4.1 on Vercel](https://ai-gateway.vercel.sh/v1/models/tencent/hy4.1-flash) | 1,024,000 | 64,000 | Text, images and video. Off or high. |
| [Hy4.1 on Qiniu](https://www.qiniu.com/ai/model/tencent/hy4.1-flash) | 1,048,576 | 64,000 | Text and images. Function calling and schema output. No published effort range. |
| [Hy4.1 on ZenMux](https://zenmux.ai/tencent/hy4.1-flash) | 1,048,576 | 64,000 | Text and images. Chat Completions lists tools and `max_tokens`. |

The [Chinese Kimi guide](https://platform.kimi.com/docs/guide/kimi-k3-2-flash-quickstart)
also requires the full assistant message after tools, fixed sampling settings
and always-on reasoning with five levels. [General access is pending](https://platform.kimi.ai/docs/pricing/chat).
The Qiniu selection remains gated. The [Tencent mainland catalog](https://cloud.tencent.com/document/product/1823/130051),
[international catalog](https://www-sg.tencentcloud.com/document/product/1300/78934)
and [mainland Token Plan](https://cloud.tencent.com/document/product/1823/130060)
use the existing `hy4-flash` request ID for Hy4.1. The [international Token Plan](https://www-sg.tencentcloud.com/document/product/1300/81315)
still lists Hy4 Flash. The two plans retain their text-only limits.

[OpenAI](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create)
and [OpenRouter](https://openrouter.ai/docs/api_reference/parameters)
default to parallel tool calls. Fast control now sends an explicit false
to the native OpenAI chat API and supported OpenRouter routes. For ordinary
turns, two public snapshots and serving backend records supported enabling
the parameter on nine more OpenRouter models and three rolling aliases.
Examples include [GLM 5.4](https://openrouter.ai/api/v1/models/z-ai/glm-5.4/endpoints),
[DeepSeek 1214](https://openrouter.ai/api/v1/models/deepseek/deepseek-v4.1-flash-1214/endpoints)
and [Kimi K3](https://openrouter.ai/api/v1/models/moonshotai/kimi-k3/endpoints).
Individual backends can differ. Free and TEE variants retain separate controls.

## Retirements and media

- [Baseten](https://docs.baseten.co/inference/model-apis/deprecation) stopped
  three older DeepSeek routes, GLM 5.2 Fast and Nemotron 3 Ultra on December 23.
  The five suggested replacements are active on the same service.
  [Inkling Small](https://openrouter.ai/thinkingmachines/inkling-small)
  lost interactive service on December 24. Its remaining batch listing
  cannot serve chat. [SiliconFlow China](https://docs.siliconflow.cn/docs/release-notes/overview)
  retired XingChen GSR on December 25.
- All 99 Qiniu model cards were checked. Of 49 past their retirement
  dates, 45 still appear as available in the generic listing. Keep the
  retirement filters. All 51 current SiliconFlow China chat IDs remain
  listed in its [public inventory](https://www.siliconflow.cn/models).
  The [international catalog](https://www.siliconflow.com/models)
  still links all 57 curated chat models.
- [OpenRouter speech](https://openrouter.ai/api/v1/audio/speech/models)
  matched 56 voice lists and 2,180 distinct voice IDs. The audit now
  compares text limits when the model and every backend agree. There were
  29 such limits, including 10,000 characters for all three HeyGen routes.
  No common limit was published for Kokoro. Private endpoints retain their
  own limits. The [Deepgram inventory](https://api.deepgram.com/v1/models)
  matched all 14 Nova streaming choices. [Runway](https://docs.dev.runwayml.com/openapi.json)
  matched 37 models across 91 text, image and video operation pairs.
- Realtime voice and translation use the [existing protocol catalog](MEDIA_MODEL_EVIDENCE_2026_12_22.md).
  The [OpenAI lifecycle](https://developers.openai.com/api/docs/deprecations),
  [Gemini lifecycle](https://ai.google.dev/gemini-api/docs/deprecations)
  and [Qwen Realtime guide](https://help.aliyun.com/zh/model-studio/realtime)
  supplied the current protocol boundaries.

## Subscriptions, ACP and remaining uncertainty

Read-only [Codex](https://github.com/openai/codex/tree/main/codex-rs/app-server)
discovery returned nine visible models, all with vision. [Copilot](https://github.com/github/copilot-sdk)
returned 30 models, 29 enabled, 28 with vision and 27 with effort controls.
These counts apply to the tested subscriptions. The [ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
listed 46 IDs including retired Kimi. All 45 supported IDs matched after
12 updates. Seven npm versions and entrypoints matched the registry.
Publisher digests matched all 27 updated archives across
[Amp](https://github.com/tao12345666333/amp-acp/releases/tag/v0.14.0),
[Crow](https://github.com/crow-cli/crow-cli/releases/tag/v0.1.56),
[Harn](https://github.com/burin-labs/harn/releases/tag/v0.10.205),
[Cursor](https://downloads.cursor.com/lab/2026.12.23-045d656/windows/x64/agent-cli-package.zip.sha256)
and [Devin](https://static.devin.ai/cli/3000.18.13/manifest.json).
Hermes and custom ACP remain local.

Of 110 endpoints outside anonymous discovery, 40 needed credentials, 63
lacked operation-specific lists and six used separate discovery paths
(Copilot API, Vertex Gemini, Vertex Claude, Bedrock, Ollama and LM Studio).
Strata required a local runtime. All 43 public Ollama tag manifests
responded. Ollama, LM Studio and Strata were offline on their default ports.
The review checked 385 additional reference URLs for reachability and
used no paid inference or model downloads.

Drift remains. Three restricted Claude and two restricted GPT listings
had no confirmed public OpenRouter backend. The [direct GPT-6.2 Cyber API](https://developers.openai.com/api/docs/models/gpt-6.2-cyber)
requires separate program approval and a dedicated request contract.
ERNIE Free, GLM TEE, Qiniu Kimi Flash and Friendli DeepSeek 1214 had no
confirmed withdrawal notice. Hydrogen Latest redirects to Helium.
Token limits and optional arguments vary across backends. The [paid Decider
Flash alias](https://openrouter.ai/api/v1/model/~perplexity/pplx-decider-flash-latest)
still has a December 28 expiration warning.
