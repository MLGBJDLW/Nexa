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
