# Provider and model review, December 27, 2026

[Development index](README.md) · [Maintenance procedure](MODEL_CATALOG_MAINTENANCE.md)

Base: `a33e5d06ae17e1dc02f3c5e5075f6cf7e73faa14` (desktop 0.22.27,
mobile 0.6.24). The December 26 Kimi, Hy4.1, retirement and ACP changes
already shipped; this change does not replay that work.

At 02:42 UTC, `node scripts/model-catalog-audit.mjs --live-public`
validated 2,339 projections across 122 operation/region endpoints with zero
static errors; 12/12 attempted public probes succeeded. Unprobed endpoint
reasons: 40 credential requirements, 63 unsupported operation catalogs, six
alternate discovery paths and one local runtime requirement. Counts by
public inventory:

| Operation | Public inventory | IDs |
| --- | --- | ---: |
| Chat | OpenRouter / Vercel / Qiniu / Friendli / ZenMux | 495 / 281 / 95 / 5 / 186 |
| Images | OpenRouter | 70 |
| Embeddings | OpenRouter / Jina (mixed operations) | 42 / 32 |
| Transcription | OpenRouter | 41 |
| Speech | OpenRouter | 56 |
| Decisions | OpenRouter | 55 |
| Video | OpenRouter | 37 |

The supplemental 128 requests returned 81 HTTP 200, 27 HTTP 404, nine 403,
six 503 and five 401 responses. Requests overlap multiple service surfaces;
a successful documentation response is not account-level inference evidence.
OpenRouter still reports drift in limits, optional parameters and missing
IDs. Missing free, TEE or gated listings are not verified retirements, and
different backends may publish different limits. The previously unresolved
Mythos and GPT-5.6 Cyber candidates stay uncurated; the new GPT-6.2 Cyber
listing has an empty serving endpoint array. Ling3.3 Flash exact
OpenRouter/Vercel lookups returned 404, not a retirement. No paid generation,
account entitlement check, local model discovery or ACP installation occurred.

## Seven exact OpenRouter TEE routes

The [public catalog](https://openrouter.ai/api/v1/models) and each exact
serving endpoint independently agree on context and output ceiling. Each
advertises one Chutes route and tools plus structured output. These are
separately selectable paid routes; no base route is replaced and none is
recommended by default. Supported parameters are the intersection of model
and endpoint evidence, not inherited from the public sibling.

| Exact model | Context / output | Inputs | Parallel tool calls |
| --- | ---: | --- | --- |
| [Hy4.1 Flash TEE](https://openrouter.ai/api/v1/models/tencent/hy4.1-flash:tee/endpoints) | 1,048,576 / 65,536 | text/image | not published |
| [DeepSeek V3.2 TEE](https://openrouter.ai/api/v1/models/deepseek/deepseek-v3.2:tee/endpoints) | 163,840 / 65,536 | text | yes |
| [Mistral Nemo TEE](https://openrouter.ai/api/v1/models/mistralai/mistral-nemo:tee/endpoints) | 131,072 / 65,536 | text | yes |
| [GPT OSS 120B TEE](https://openrouter.ai/api/v1/models/openai/gpt-oss-120b:tee/endpoints) | 131,072 / 65,536 | text | not published |
| [Qwen3 30B A3B Instruct 2507 TEE](https://openrouter.ai/api/v1/models/qwen/qwen3-30b-a3b-instruct-2507:tee/endpoints) | 262,144 / 65,536 | text | yes |
| [Qwen3 Coder Next TEE](https://openrouter.ai/api/v1/models/qwen/qwen3-coder-next:tee/endpoints) | 262,144 / 65,536 | text | yes |
| [Qwen3 VL 30B A3B Instruct TEE](https://openrouter.ai/api/v1/models/qwen/qwen3-vl-30b-a3b-instruct:tee/endpoints) | 262,144 / 16,384 | text/image | yes |

Hy4.1 reasoning is optional, high by default, with none/high choices;
V3.2 reasoning is optional and disabled by default (no advertised effort
range); GPT OSS has mandatory low/medium/high effort, default medium.
The other four rows publish no reasoning controls. These are gateway metadata
claims; TEE attestation, tool execution, privacy properties and live inference
were not independently verified.

## Regional lifecycle

The [December 24 SiliconFlow China notice](https://docs.siliconflow.cn/docs/release-notes/overview)
announces January 8, 2027 retirement for DeepSeek R1, V3 and V3.1-Terminus,
both `deepseek-ai/` and `Pro/deepseek-ai/` variants (six exact IDs).
Use deprecated status and the announced date, not removed; no named
replacement or cutoff hour is published. All six remain identifiable in
saved settings and all three international IDs plus the mainland V4.1 Flash
default are untouched.

## ACP updates

The [ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
contains 46 entries including the retired Kimi entry. Three current pins
advance without agent installation:
- Claude ACP 0.120.1: [publisher release](https://github.com/agentclientprotocol/claude-agent-acp/releases/tag/v0.120.1)
  independently supplies all eight archive SHA-256 digests. Six match the
  registry; the two Windows assets are present in the publisher release
  although omitted from this registry snapshot. Preserve both platforms.
  The exact npm version has integrity metadata and unchanged entrypoint.
- Grok Build 1.0.121: [npm metadata](https://registry.npmjs.org/@xai-official%2Fgrok/1.0.121)
  confirms package, bin, engines and integrity; preserve agent/stdio args.
- Qwen Code 0.32.0: [npm metadata](https://registry.npmjs.org/@qwen-code%2Fqwen-code/0.32.0)
  confirms package, bin, engines, repository and integrity; preserve --acp.

Cursor 2026.12.23 and Devin 3000.18.13 were already independently pinned
with hashes on the base; leave them unchanged. Subscription/local and
custom model IDs remain runtime-discovered.

## Verification

- Final static and live catalog audit: zero static errors; 12/12 public probes.
- Catalog fixtures and six registry/Runway contract tests passed.
- 92 desktop picker, lifecycle, routing, operation, image, speech and
  subscription model tests passed, including exact six-row scope and seven
  TEE routes. Base model records, defaults and all other provider presets
  remain identical.
- No Rust build, authenticated calls, remote CI, merge or release performed.

## Follow-up at 10:38 UTC

The second review validated 2,340 records across all 122 endpoints. All 12
public probes succeeded. OpenRouter returned 496 rows in the general
inventory. Other counts in the table above held steady. The shared desktop
and mobile picker resolved all 1,207 current chat entries and 121 aliases,
and excluded 450 retired entries across 43 presets. Of the current entries,
716 declare both vision and tool calling.

- The [Muse Glimmer 1.5 TEE endpoint](https://openrouter.ai/api/v1/models/meta/muse-glimmer-1.5:tee/endpoints)
  and two [OpenRouter inventories](https://openrouter.ai/api/v1/models) agree
  on text, image and video input, a 1,048,576-token context, 65,536 maximum
  output tokens and tool support. This opt-in route has its own limits.
- Two inventories and every listed backend agreed on parallel tool control
  for 11 additional routes and three aliases. This lets Fast control
  explicitly disable parallel calls on those routes. Examples include
  [DeepSeek 1214 TEE](https://openrouter.ai/api/v1/models/deepseek/deepseek-v4.1-flash-1214:tee/endpoints)
  and [GLM 5.3 Flash TEE](https://openrouter.ai/api/v1/models/z-ai/glm-5.3-flash:tee/endpoints).
  [Qwen 3.7 Flash](https://openrouter.ai/api/v1/models/qwen/qwen3.7-flash/endpoints)
  now permits 131,072 output tokens. [Vercel Hy4.1 Flash](https://ai-gateway.vercel.sh/v1/models/tencent/hy4.1-flash)
  lists a 1,048,576-token context and 131,072 output tokens. Other gateways
  retain their own limits. Mixed backend limits and optional parameters
  remain review items.
- [Friendli](https://api.friendli.ai/serverless/v1/models) lists a December 28
  deprecation for GLM-5.2. The audit now reads this UTC timestamp and keeps
  deprecation separate from confirmed removal. All 49 retired Qiniu models
  still have retirement notices on their individual pages even though
  [the general API](https://api.qnaigc.com/v1/models) advertises 45 as available.
- [Runway](https://docs.dev.runwayml.com/openapi.json) matched 91 operation
  pairs across 37 models, and [Deepgram](https://api.deepgram.com/v1/models)
  listed all 14 bundled Nova streaming selections. All 45 supported ACP
  versions matched the registry. Read-only discovery returned nine visible
  [Codex models](https://github.com/openai/codex/tree/main/codex-rs/app-server)
  and 29 enabled [Copilot models](https://github.com/github/copilot-sdk) out
  of 30. These counts apply only to the accounts checked. The default local
  ports for Ollama, LM Studio and Strata were offline. No paid inference ran.

Catalog fixtures, six ACP and Runway contracts and 92 desktop provider,
subscription and media tests passed. The five restricted chat candidates
above still had no confirmed public backend. Missing free, TEE and account
listings remain unconfirmed.

### OpenRouter Decisions

The [paid Decider Flash alias](https://openrouter.ai/api/v1/model/~perplexity/pplx-decider-flash-latest)
still points to version 1.2 with a December 28 expiration. The
[Decisions inventory](https://openrouter.ai/api/v1/models?output_modalities=decisions&endpoints=/api/v1/decisions)
lists its standard sibling at twice the input price. The free variant uses
a separate route. New OpenRouter Decisions configurations therefore ask for
a model. Existing selections stay intact and the settings panel shows the
deprecation date. The same check prevents bulk linking an empty selection.

### Singapore and embedding follow-up

The [December 25 release notes](https://www.alibabacloud.com/help/en/model-studio/newly-released-models)
add [Macaron Venti Max](https://www.alibabacloud.com/help/en/model-studio/macaron-v1-1-venti-max-by-mindlab)
and [Ultra](https://www.alibabacloud.com/help/en/model-studio/macaron-v1-1-venti-ultra-by-mindlab).
Both require Singapore activation, accept images and video and support
tools. The [six-model contract](https://www.alibabacloud.com/help/en/model-studio/macaron-mindlab)
uses top-level effort, optional thinking and historical reasoning replay.
Nexa omits parallel and streaming tool parameters on these routes.
The final picker check resolved 1,209 current chat entries and 121 aliases,
with 719 supporting both vision and tools. Static coverage reached 2,342
entries on 122 endpoints.

For [Qwen3 Embedding 8B](https://openrouter.ai/api/v1/models/qwen/qwen3-embedding-8b/endpoints),
all three serving backends and the [embedding inventory](https://openrouter.ai/api/v1/embeddings/models)
agree on a 32,768-token input ceiling. Dimensions and other services stay unchanged.
