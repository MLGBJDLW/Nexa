# Chat model review, December 13, 2026

The shared chat catalog now contains 1,340 entries across 41 endpoints, including
382 retired IDs retained for saved configurations. The review used the public
catalog audit and read-only HTTP lookups. No customer credentials, inference,
local model downloads or paid requests were involved.

## Changes

- The [OpenAI shutdown schedule](https://developers.openai.com/api/docs/deprecations)
  specifies December 11 for GPT-5, GPT-5 Mini, GPT-5 Nano, GPT-5 Pro, o3 and
  o3 Pro and their six dated snapshots. The bundled OpenAI preset now agrees
  with the shutdown-date filter used during live discovery. This closes the gap
  for offline pickers and saved snapshot IDs. OpenRouter still lists separate
  [GPT-5](https://openrouter.ai/api/v1/models/openai/gpt-5/endpoints),
  [Mini](https://openrouter.ai/api/v1/models/openai/gpt-5-mini/endpoints) and
  [Nano](https://openrouter.ai/api/v1/models/openai/gpt-5-nano/endpoints) routes.
- [OpenRouter GLM 4.7](https://openrouter.ai/api/v1/models/z-ai/glm-4.7/endpoints)
  still has three serving endpoints. The [public catalog](https://openrouter.ai/api/v1/models)
  now gives December 31 as its expiration date. The warning only applies to
  this exact chat ID. The native Zhipu and Z.ai entries stay unchanged.
- The [Ollama library](https://ollama.com/library?sort=newest) and public
  manifests confirm local tags for [Flint 1.1](https://ollama.com/library/flint-1.1),
  [Inkling 2 Mini](https://ollama.com/library/inkling-2-mini),
  [Molmo 3](https://ollama.com/library/molmo3),
  [MedGemma 2](https://ollama.com/library/medgemma2),
  [Ripple Preview](https://ollama.com/library/ripple-preview),
  [MiMo V2.6](https://ollama.com/library/mimo-v2.6),
  [LFM3](https://ollama.com/library/lfm3) and [LFM3 VL](https://ollama.com/library/lfm3-vl).
  Each entry is opt-in. Local discovery remains authoritative for installed tags
  and runtime limits. Molmo 3 has no advertised tools or thinking. The chat
  adapter only advertises text and image input for MedGemma 2.

## Coverage

The command `node scripts/model-catalog-audit.mjs --live-public` returned all
five public chat inventories. The counts reflect each adapter's chat filter.

| Public endpoint | Discovered models |
| --- | ---: |
| [OpenRouter](https://openrouter.ai/api/v1/models) | 466 |
| [Vercel AI Gateway](https://ai-gateway.vercel.sh/v1/models) | 322 |
| [Qiniu](https://api.qnaigc.com/v1/models) | 91 |
| [Friendli](https://api.friendli.ai/serverless/v1/models) | 5 |
| [ZenMux](https://zenmux.ai/api/v1/models) | 177 |

Anonymous model-list probes for the other 29 HTTP discovery routes yielded
27 HTTP 401 responses, HTTP 403 for Google and HTTP 410 for the retired Yi
endpoint. The remaining seven presets use Copilot account access, Vertex,
Vertex Anthropic, Bedrock, Ollama, LM Studio or Strata discovery. All 203
distinct documentation URLs in the pre-change chat presets outside OpenRouter
responded after up to one retry. Page reachability cannot establish an account's
entitlement or the availability of a specific deployment.

The [DeepSeek API](https://api-docs.deepseek.com/quick_start/pricing/) still
accepts both legacy Flash names and routes them to its newer Flash backend.
The existing legacy entries preserve those selections. Google's
[earliest possible shutdown dates](https://ai.google.dev/gemini-api/docs/deprecations)
alone do not establish that Gemini 2.5 Pro or Flash is already unavailable.

## Differences under observation

All 33 OpenRouter chat differences were checked against the corresponding
per-ID endpoint lists. No lifecycle or expiration mismatches remained on the
repeat audit. Three Claude Mythos 5 IDs and GPT-5.6 Cyber appeared in the
inventory with no serving endpoints. Three saved routes were absent from the
inventory and had empty endpoint lists, without a dated retirement notice.
These were [ERNIE Free](https://openrouter.ai/baidu/ernie-5.5-flash-preview:free),
[Particle Free](https://openrouter.ai/particle-ai/particle-1:free) and
[GLM 5.2 TEE](https://openrouter.ai/z-ai/glm-5.2:tee).
The remaining 18 limit and seven parameter differences involved aliases,
aggregate routing or inconsistent per-backend values. For instance,
[Qwen 3.8 Flash](https://openrouter.ai/api/v1/models/qwen/qwen3.8-flash/endpoints)
reports both 32,768 and 131,072 output ceilings. The reviewed defaults remain
unchanged where the backend determines the contract.

The split between reviewed presets, provider discovery and credential-specific
availability follows the same distinction used in the
[Pi model registry](https://github.com/earendil-works/pi/blob/267cac78c0265aa6d603b9d3fe998c889dd930d6/packages/coding-agent/src/core/model-registry.ts),
[Codex model manager](https://github.com/openai/codex/blob/main/codex-rs/models-manager/src/manager.rs),
[Hermes model catalog](https://github.com/NousResearch/hermes-agent/blob/main/hermes_cli/models.py)
and [Zed OpenRouter provider](https://github.com/zed-industries/zed/blob/main/crates/language_models/src/provider/open_router.rs).
