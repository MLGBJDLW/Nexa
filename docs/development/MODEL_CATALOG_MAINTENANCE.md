# Model catalog maintenance

[Development documentation](README.md) · [Provider guide](../guides/PROVIDERS_AND_MODELS.md)

The shared presets remain the reviewed fallback for desktop and mobile. Model
availability, a vendor's advertised capabilities, and working inference with a
particular account are separate evidence. Never retire a saved model merely
because a request failed or an account-scoped list omitted it.

## December 31, 2026 review

At 01:23 UTC the public audit checked 2,830 entries across 129 endpoint and
operation pairs. Counts include saved historical IDs and voices. All 14 public
inventories responded. Of the other 115, 40 require credentials, 68 lack a
supported operation inventory, six use other discovery methods and one requires
a local runtime. The separate live voice catalog passed static checks for 48
model assignments across seven protocols and two translation routes.

| Operation | Endpoints | Entries | Public inventories |
| --- | ---: | ---: | --- |
| Chat | 43 | 1,671 | OpenRouter 491, Vercel 280, Qiniu 96, Friendli 4, ZenMux 175 |
| Images | 9 | 136 | OpenRouter 67 |
| Embeddings | 19 | 142 | OpenRouter 41, Jina 32 across operations |
| Transcription | 23 | 119 | OpenRouter 40, Deepgram 15 |
| Speech synthesis | 16 | 565 | OpenRouter 55, Deepgram 104 |
| Decisions | 14 | 95 | OpenRouter 53 |
| Video | 5 | 102 | OpenRouter 37 |

- [Tencent's model table](https://cloud.tencent.com/document/product/1823/130051)
  and [regional Chat Completions endpoints](https://cloud.tencent.com/document/product/1823/130079)
  cover Kimi K3.2 Flash on the Guangzhou and Singapore routes for mainland
  accounts. The international account and Token Plans retain separate rosters.
  [Vercel](https://ai-gateway.vercel.sh/v1/models/moonshotai/kimi-k3.2-flash)
  now reports 943,718 output tokens for its own route.
- [Mainland](https://cloud.tencent.com/document/product/1823/133515) and
  [international](https://www.tencentcloud.com/document/product/1300/81297)
  TokenHub text embeddings share a 2,000-character limit per input. The
  0.6B and 4B models have fixed dimensions of 1,024 and 2,560. Each endpoint
  has its own credential scope and vector space. The VL models use a separate
  protocol.
- [Hy Decision Flash](https://cloud.tencent.com/document/product/1823/143067)
  accepts 64 questions on the mainland text route. Its separate image asset
  format is outside this adapter. [Baseten's five decision models](https://docs.baseten.co/inference/model-apis/decision-models)
  use the same System One transport with a [512-option limit](https://docs.baseten.co/reference/inference-api/system-one).
  Both providers require explicit selection.
- Tencent retired [Hy3](https://www.tencentcloud.com/announce/detail/101632)
  and [legacy role models](https://cloud.tencent.com/announce/detail/2602)
  on December 30. The six affected records preserve saved IDs. Nexa leaves
  migration to the user. The [Alibaba direct Kimi routes](https://help.aliyun.com/zh/model-studio/rate-limit)
  carry a January 1 warning. OpenRouter lists January 8 for the four free
  [Perplexity Decider routes](https://openrouter.ai/perplexity/pplx-decider-flash-v1.3:free)
  and March 30 for [Sonnet 4.5](https://openrouter.ai/anthropic/claude-sonnet-4.5).

The [OpenRouter inventory](https://openrouter.ai/api/v1/models) still differs
from individual backends. Of 133 parameter or limit differences checked by
model ID, 109 returned serving endpoints. None of the extra parameters was
common to all serving endpoints for its model. Five additional restricted
listings had no confirmed serving endpoint. OpenRouter reports no provider
since December 30 for [Recraft V2](https://openrouter.ai/recraft/recraft-v2)
and [free Nemotron 3.5 Embed 8B](https://openrouter.ai/nvidia/nemotron-3.5-embed-8b:free).
Both IDs returned 404 and leave the active picker without an automatic
replacement. Other missing IDs, same-day expiration notices and Qiniu
relistings remain subject to review. The OpenRouter realtime inventory
required authentication.

Read-only discovery returned nine visible Codex models and 30 Copilot models,
29 enabled. The [ACP directory](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
matched 45 supported agent IDs after refreshing Amp, Kimchi, Kimi Code,
Qoder and Qwen Code. The ten binary digests matched publisher releases and
the three npm package versions had published integrity metadata. Ollama,
LM Studio and Strata were offline at their default addresses. No paid
inference or model download ran.

## December 29, 2026 review

At 04:50 UTC the [public audit](../../eval/provider-review-2026-12-29.json)
checked 2,815 records across 125 endpoints. All 14 public operation inventories
responded. The count includes 504 retired records. The [video review](R7_MEDIA_MODELS.md)
covers all 37 listed OpenRouter video models and seven direct Ark routes.
[Deepgram v1](https://api.deepgram.com/v1/models) supplies both streaming Nova
and Aura in a single anonymous request. The audit deduplicates versions and
languages within each operation. The [Flux API](https://developers.deepgram.com/reference/speak/v-2/audio/generate)
uses its own v2 model IDs.

The follow-up covered 589 distinct publisher links outside OpenRouter. After
retries, the only missing page was a Mistral release note. Its two references
now point to the [1017 model card](https://docs.mistral.ai/models/deepseek-v4-flash-1017)
and [1214 rate limits](https://docs.mistral.ai/inference/rate-limits).
For 130 OpenRouter chat IDs with parameter or token-limit drift, 107 exact lookups
returned serving backends and 23 returned empty lists. All 107 already have presets.
Of these, 84 differed in parameters only, nine in limits only and 14 in both.
Every extra parameter was absent on at least one backend. All five new chat IDs
lacked a serving endpoint. The [lifecycle decisions](MODEL_CATALOG_EVIDENCE_2026_12_29.md)
preserve historical selections and isolate direct, gateway and regional routes.

The [Claude SDK](https://github.com/anthropics/anthropic-sdk-python/blob/main/src/anthropic/types/model_param.py)
confirmed the dated Haiku 4.5 alias. [OpenAI Responses](https://github.com/openai/openai-python/blob/main/src/openai/types/shared/responses_model.py)
and [Vercel AI SDK](https://github.com/vercel/ai/blob/main/packages/gateway/src/gateway-provider.ts)
separate operation-specific models from ordinary chat. All 45 pinned agents
matched the [ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json).
Read-only subscription discovery returned nine visible Codex models and 30
Copilot entries, one disabled by policy. Ollama, LM Studio and Strata were
offline at their default addresses. No inference or model download ran.

The [review index](R7_DUPLEX_MODELS.zh-CN.md) covers all seven model
operations, agent presets, subscriptions and a separate duplex catalog.
Run `npm run catalog:audit:test` after editing the shared manifests.
The audit reports [duplex presets](../../shared/duplex-provider-presets.json)
separately because discovery on a chat endpoint cannot establish a streaming
audio contract. Change that JSON for models, replacements, deadlines, voices,
capability profiles or account options. Reuse an existing wire profile only
when the handshake and event contracts match. Add adapter tests for new
protocols. Keep authentication and host validation in the native runtime.
Rebuild both applications after changing the embedded presets.

## December 28, 2026 follow-up

At 09:43 UTC the public audit validated 2,352 model projections on 122
operation and region endpoints, including 497 removed entries retained for
saved settings. All twelve public probes returned inventories. The other 110
endpoints require credentials (40), operation-specific discovery outside
the audit (63), another discovery path (6) or a local runtime (1). The audit
also checked 435 distinct public reference URLs outside OpenRouter. Four
requests still failed on retry. No subscription login, paid inference or
account entitlement check was performed.

| Surface | Presets | Model records | Anonymous inventory |
| --- | ---: | ---: | --- |
| Chat | 43 | 1,669 | OpenRouter 496, Vercel 280, Qiniu 95, Friendli 4, ZenMux 185 |
| Image | 9 | 136 | OpenRouter 70 |
| Embedding | 17 | 135 | OpenRouter 42, Jina 32 across operations |
| Transcription | 22 | 116 | OpenRouter 41 |
| Speech | 14 | 105 | OpenRouter 56 |
| Decisions | 12 | 89 | OpenRouter 55 |
| Video | 5 | 102 | OpenRouter 37 |

- [Model Studio Beijing](https://help.aliyun.com/zh/model-studio/step-5)
  lists Step 5 with 1,048,576 context tokens and 65,536 output tokens.
  [The direct Step protocol](https://help.aliyun.com/zh/model-studio/stepfun)
  requires reasoning history for Step 5, its preview and Step 3.7 Flash.
  Their tool requests omit parallel-call and thinking switches. Singapore,
  Token Plan and gateways keep separate routing.
- The [OpenAI SDK](https://github.com/openai/openai-python/blob/main/src/openai/types/shared/responses_model.py)
  and [Responses API reference](https://developers.openai.com/api/reference/resources/responses/methods/create)
  identify Responses-only configurations. The picker now lists the seven
  [Healthcare](https://help.openai.com/en/articles/20001656-healthcare-model-configurations-in-the-openai-api)
  and two legal configurations as account-gated selections. Other restricted
  IDs require explicit selection or account discovery. Custom hosts keep their
  existing dialect. These configurations do not inherit Astra's persistent mode.
- [OpenRouter](https://openrouter.ai/api/v1/models) and the exact serving
  routes agreed on parallel tool controls for 56 additional IDs. Of 195
  exact route lookups, 161 returned backends, 29 returned empty arrays and
  five failed. Five new chat candidates had no confirmed serving endpoint.
  Mixed backend limits and parameters still account for drift.
- [ZenMux](https://zenmux.ai/api/v1/models) lists image input for Fugu Max v2
  and file input for Claude Sonnet and Opus 5.6. [Qiniu](https://api.qnaigc.com/v1/models)
  publishes revised limits for four Qwen routes. The [Friendli catalog](https://api.friendli.ai/serverless/v1/models)
  omitted two IDs whose [GLM-5.2](https://friendli.ai/models/zai-org/GLM-5.2)
  and [DeepSeek](https://friendli.ai/models/deepseek-ai/DeepSeek-V4.1-Flash-1214)
  cards still advertise Model API access. Keep the existing lifecycle states
  pending confirmation.
- Compared 46 [ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
  entries with the bundled directory. [Qwen Code 0.33.1](https://github.com/QwenLM/qwen-code/releases/tag/v0.33.1)
  matches the [published package](https://registry.npmjs.org/@qwen-code%2Fqwen-code/0.33.1)
  and retains `qwen --acp`. No installation is required for this audit.

## December 20, 2026 inventory follow-up

At 12:36 UTC, `node scripts/model-catalog-audit.mjs --live-public` validated
2,097 records on 121 operation and region endpoints. The totals include
435 retired IDs retained for saved configurations. All 12 public catalogs
responded on retry. The remaining 109 had 39 credential requirements, 63
unsupported operation inventories, six alternate discovery paths and one
local runtime requirement.

| Surface | Presets | Records | Public discovery |
| --- | ---: | ---: | --- |
| Chat | 42 | 1,434 | [OpenRouter](https://openrouter.ai/api/v1/models) 479, [Vercel](https://ai-gateway.vercel.sh/v1/models) 324, [Qiniu](https://api.qnaigc.com/v1/models) 93, [Friendli](https://api.friendli.ai/serverless/v1/models) 5, [ZenMux](https://zenmux.ai/api/v1/models) 182 |
| Images | 9 | 135 | [OpenRouter](https://openrouter.ai/api/v1/images/models) 69 |
| Embeddings | 17 | 135 | [OpenRouter](https://openrouter.ai/api/v1/embeddings/models) 43, [Jina](https://api.jina.ai/v1/models) 32 across operations |
| Transcription | 22 | 108 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=transcription) 38 |
| Speech synthesis | 14 | 98 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=speech) 51 |
| Decisions | 12 | 88 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=decisions&endpoints=/api/v1/decisions) 56 |
| Video | 5 | 99 | [OpenRouter](https://openrouter.ai/api/v1/videos/models) 35 |

The [Ollama library](https://ollama.com/search?c=tools) lists local tool
support for [Mistral 5 Nano](https://ollama.com/library/mistral-5-nano),
[Flash](https://ollama.com/library/mistral-5-flash),
[Nemotron 3.5 Lightning](https://ollama.com/library/nemotron-3.5-lightning),
[Ornith](https://ollama.com/library/ornith),
[Ornith 1.5](https://ollama.com/library/ornith-1.5) and
[Bonsai 2](https://ollama.com/library/bonsai-2). Only the last two selected
tags list image input. The local runtime supplies context and reasoning
options. [Clef 2](https://ollama.com/library/clef-2) and
[Nemotron 3.5 Decision](https://ollama.com/library/nemotron-3.5-decision)
require a local decision API. Exclude those tags from chat discovery.

[EmbeddingGemma 2](https://gemma.ai/models/embeddinggemma/model-card-v2/)
and [Biomedicine](https://huggingface.co/google/embeddinggemma-biomed)
use the same query and document prefixes for text search. Each has a
separate vector space. Keep the publisher's 8,192-token input limit and
768-dimensional default. The [Ollama adapter](https://docs.ollama.com/api/openai-compatibility)
accepts shorter dimensions. Biomedicine's publisher recommends evaluation
before using 128 dimensions.

OpenRouter reports medium effort for [Helium](https://openrouter.ai/google/gemini-helium)
and its [rolling alias](https://openrouter.ai/api/v1/model/~google/gemini-helium-latest).
Keep that default specific to OpenRouter. Its four additional chat listings
([Mythos 5](https://openrouter.ai/api/v1/models/anthropic/claude-mythos-5/endpoints),
[5.1](https://openrouter.ai/api/v1/models/anthropic/claude-mythos-5.1/endpoints),
[5.2](https://openrouter.ai/api/v1/models/anthropic/claude-mythos-5.2/endpoints)
and [GPT 5.6 Cyber](https://openrouter.ai/api/v1/models/openai/gpt-5.6-cyber/endpoints))
had no serving backends. No retirement date was verified for the missing
ERNIE Free, Particle Free or GLM 5.2 TEE routes. Mixed backend limits,
optional parameters and future expiration advisories still produce drift.

Supplemental checks matched all 14 Nova entries to [streaming metadata](https://api.deepgram.com/v1/models)
and 91 video operations across 37 [Runway models](https://docs.dev.runwayml.com/openapi.json).
The [SiliconFlow China inventory](https://www.siliconflow.cn/models) still
listed Qwen3 Coder 30B A3B. Of 368 distinct non-OpenRouter references, 367
responded successfully after retries and the Friendli GLM card returned 429.
The [ACP directory](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
had 46 agents including the retired Kimi record. Read-only local subscription
discovery returned nine visible Codex models and 27 enabled Copilot models
out of 28. Ollama, LM Studio and Strata were offline at their default
addresses. No paid inference, model download or account-wide access check ran.

## December 5, 2026 chat inventory

The shared chat catalog contains 1,307 records across 41 endpoint presets, including 342 retired records for saved configurations. All five public chat catalogs responded. OpenRouter listed 470 records, Vercel 327 language models, Qiniu 91 available models, Friendli five chat models and ZenMux 175 text-output models. Each gateway also supplies its account-specific catalog through discovery. Per-backend token ceilings can vary. [OpenRouter](https://openrouter.ai/api/v1/models) · [Vercel](https://ai-gateway.vercel.sh/v1/models) · [Qiniu](https://api.qnaigc.com/v1/models) · [Friendli](https://api.friendli.ai/serverless/v1/models) · [ZenMux](https://zenmux.ai/api/v1/models)

OpenRouter lists Qwen4-35B-A3B with a 1,048,576-token context, 65,536 maximum output tokens and four reasoning levels. Its hosted route accepts `none`, `low`, `high` and `xhigh`. A local copy obtains its controls from the serving runtime. [OpenRouter route](https://openrouter.ai/api/v1/models/qwen/qwen4-35b-a3b/endpoints) · [Strata Qwen4 template](https://github.com/Niko1221/Strata/blob/v0.2.26/terminal/serve/qwen4_dialect.py)

| MiniMax M4 connection | Request model ID | Context | Published output limit | Request contract |
| --- | --- | ---: | ---: | --- |
| MiniMax API | `MiniMax-M4` | 1,000,000 | 262,144 | Top-level reasoning effort and separate assistant reasoning on tool turns. [Chat API](https://platform.minimax.io/docs/api-reference/text-chat-openai) |
| OpenRouter | `minimax/minimax-m4` | 1,000,000 | 524,288 | Nested reasoning effort and JSON mode. The serving endpoint publishes no JSON Schema parameter. [Serving endpoint](https://openrouter.ai/api/v1/models/minimax/minimax-m4/endpoints) |
| Vercel AI Gateway | `minimax/minimax-m4` | 1,000,000 | 262,144 | Nested reasoning effort, tool calls and structured output. [Gateway model](https://vercel.com/ai-gateway/models/minimax/minimax-m4) |
| Tencent mainland account, Guangzhou and Singapore pay-as-you-go | `minimax-m4` | 1,000,000 | 524,288 | Tencent lists both base URLs and requires model activation. [Model limits](https://cloud.tencent.com/document/product/1823/130051) · [Regional API guide](https://cloud.tencent.com/document/product/1823/130079) |

Vercel's language inventory advertised effort controls for 245 models, switches for 149 and token budgets for 30. The picker reads the controls and budget bounds for each listed ID. Chat sends the selected effort or token budget in the gateway's `reasoning` object. [Gateway reasoning API](https://vercel.com/docs/ai-gateway/sdks-and-apis/openai-chat-completions/reasoning)

Step 5 Preview has had no serving provider since December 3. DeepSeek R1T2 Chimera returned to OpenRouter through Featherless and is selectable again. Solar Mini 4 and its dated ID resolve to Solar Mini 4.5. Google Cloud lists November 30 as its retirement date for the dated Sonnet 4.5 partner model. [Step 5 Preview](https://openrouter.ai/stepfun/step-5-preview) · [Chimera routes](https://openrouter.ai/api/v1/models/tngtech/deepseek-r1t2-chimera/endpoints) · [Solar redirect](https://openrouter.ai/api/v1/models/upstage/solar-mini4/endpoints) · [Google Cloud model card](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/partner-models/claude/sonnet-4-5)

All 197 distinct existing documentation links outside the OpenRouter preset responded, including three on retry. Anonymous model-list requests to 28 protected endpoints required authorization. Ollama, LM Studio and Strata were offline at their default local addresses. Account entitlements and paid inference were untested. SiliconFlow's mainland public site listed 56 chat-protocol cards, including three dedicated OCR or captioning models. Its Xing4.0-29B card still appeared on its announced retirement day, so the preset retains the dated deprecation pending confirmation. [SiliconFlow inventory](https://www.siliconflow.cn/models) · [Retirement notice](https://docs.siliconflow.cn/docs/release-notes/overview)

## December 5, 2026 ACP model controls

Desktop and paired mobile chats discover the reasoning choices for the model selected in that conversation. Each ACP discovery session selects the model and reads the returned `thought_level` option. Chat applies the selected option ID and value from the agent's response. A legacy model list or an implicit agent default can also carry a reasoning selector. [ACP session configuration](https://agentclientprotocol.com/protocol/v1/session-config-options)

On the tested account, Copilot CLI 1.0.120 returned 30 model choices. All 28 models with a reasoning selector accepted a different advertised value and returned it as the current value. Auto and Claude Haiku 4.5 exposed no selector. The check opened ACP sessions and changed configuration without sending inference prompts. [GitHub Copilot CLI release](https://github.com/github/copilot-cli/releases/tag/v1.0.120)

Eight bundled ACP adapters advanced in the latest registry snapshot. Their distributions cover four npm packages and 22 platform archive entries. Devin's versioned manifest supplies SHA-256 for its six archives. [ACP directory](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json) · [Devin release manifest](https://static.devin.ai/cli/3000.16.16/manifest.json)

## Daily drift monitoring

The existing [model catalog drift workflow](../../.github/workflows/model-catalog-drift.yml)
runs daily. It validates every preset and emits one coverage row per endpoint,
including aggregators independently of their upstream providers. The public
OpenRouter text, image, embedding, decision and video inventories and Jina's
embedding inventory work without credentials. New models are compared against
the whole relevant inventory; no release-specific required-ID allowlist hides
later additions. Batch-only and non-chat routes are excluded from streaming chat.

Run the same checks locally:

```sh
npm run catalog:audit:test
npm run catalog:audit
node scripts/model-catalog-audit.mjs --live-public
```

The report in `.artifacts/model-catalog-drift` identifies additions, unavailable
candidates, changed reasoning controls, supported parameters, capacities,
modalities and lifecycle announcements. It is a review proposal, not an automatic
preset rewrite. Follow the linked official model documentation before accepting
new operation semantics or retiring a route. A confirmed retirement should keep
an endpoint-scoped tombstone and replacement where known.

## Account-scoped catalogs

Endpoints without public discovery remain explicitly unverified in the report.
For local authenticated audits, set the credential environment variable named in
that endpoint's coverage row. Existing OpenAI, OpenRouter, DeepSeek and Alibaba
variables continue working. Other OpenAI-compatible endpoints use
`NEXA_<PRESET_ID_IN_UPPER_SNAKE_CASE>_CATALOG_API_KEY`; native Google and Anthropic
discovery use their own authentication and pagination. No inference is requested.
Google's model-list methods identify text generation and embedding operations;
image and speech endpoints are explicitly unprobed because `generateContent`
alone does not establish their output modality.
SiliconFlow's China and international services accept account-scoped `sub_type`
filters for chat, embedding and speech-to-text. Each preset queries its own
region and operation. [China model list](https://api-docs.siliconflow.cn/docs/api/models-get)
and [international model list](https://docs.siliconflow.com/en/api-reference/models/get-model-list).
Other generic OpenAI-compatible `/models` endpoints are audited for text only.
Image, embedding, speech, decision and video inventories require an explicit
operation contract; credentials alone do not make an untyped model list valid
for those surfaces. Dedicated OpenRouter operation paths and Jina's explicitly
typed embedding entries retain their existing coverage.

For Actions, the optional `NEXA_MODEL_CATALOG_CREDENTIALS` repository secret is a
JSON object mapping exact endpoint IDs to account credentials. For example, its
keys can include `text:siliconflow`, `text:qwen-token-plan-global`,
`text:qwen-cloud-intl`, `text:alibaba-model-studio`, `text:doubao`,
`text:mistral`, or any other supported discoverable
endpoint. This avoids adding a workflow variable whenever a provider is added.
Separate endpoints keep separate entries; one upstream account does not verify
an aggregator's entitlement. Unsupported discovery contracts, local servers,
subscription catalogs and deployment-specific Bedrock/Vertex access remain
clearly marked for their native account/deployment verification.

Requests have a single pagination-and-body deadline, validate continuation
origins and reject incomplete or malformed inventories. Reports do not contain
credentials, request headers or raw response bodies. The workflow updates its
existing drift issue and retains report artifacts for seven days.

## Runtime discovery

OpenRouter's existing provider catalog hook now retains explicit model names,
tool/JSON capabilities, reasoning controls, input modalities and context/output
limits. A newly listed model can therefore expose advertised capabilities before
the next built-in release. Unknown fields do not invent capabilities or effort
levels, and omitted optional metadata preserves reviewed facts. Explicit removed
controls can withdraw previously advertised controls.

The cache uses a hash of endpoint and credential identity, coalesces requests per
account, retains the last successful inventory on transport failure, and reports
that failed refresh honestly. A five-minute refresh interval and failure cooldown
avoid repeating catalog requests for every model step. At most 32 account caches
are retained. The ten-second complete discovery deadline fits inside the existing
twelve-second cloud picker deadline; unrelated accounts do not share an I/O lock.

These mechanisms follow the official [OpenRouter Models API](https://openrouter.ai/docs/api_reference/models),
[Gemini model-list API](https://aistudio.google.com/api-reference/models), and
[Anthropic model-list API](https://platform.claude.com/docs/en/api/models/list).
See the [upstream research](MODEL_CATALOG_AND_TPS_REFERENCES.md) and
[catalog audit](MODEL_CATALOG_AUDIT.md) for the dated implementation evidence.

## November 20, 2026 verification

The scheduled audit covered all 94 endpoint definitions. Six published a public
inventory, 22 required credentials, 60 had no operation inventory and six used
runtime discovery or an unsupported inventory operation. A second local pass
read all five public OpenRouter inventories. Jina timed out locally, and its
public inventory responded through an independent connection. These probes used
model listings. They did not run paid inference.
[Full endpoint audit](MODEL_CATALOG_EVIDENCE_2026_11_20.md) · [Jina model list](https://api.jina.ai/v1/models)

At 08:51 UTC the OpenRouter inventory and per-model endpoint lists confirmed
that Llama 3.2 3B was still served after its published deadline was withdrawn.
Llama 3.2 1B and the free Inkling 2 Small route had both passed their deadlines
and had zero endpoints. Kimi K2.7 Code and Llama 3.2 3B no longer advertised
`min_p`. GLM 5.3 Flash advertised a 131,072-token maximum output.
[OpenRouter models](https://openrouter.ai/api/v1/models) · [Llama 3B endpoints](https://openrouter.ai/api/v1/models/meta-llama/llama-3.2-3b-instruct/endpoints) · [Llama 1B endpoints](https://openrouter.ai/api/v1/models/meta-llama/llama-3.2-1b-instruct/endpoints) · [Inkling endpoints](https://openrouter.ai/api/v1/models/thinkingmachines/inkling-2-small:free/endpoints)

Alibaba's Beijing and Singapore plan lists include Qwen4 Max and its preview
alias. Google-managed Claude lists Mythos 5.2 with account-gated access and a
Fast tier. A local authenticated Codex `model/list` returned ten visible models,
all offering Fast and one offering Ultrafast. Other accounts can receive a
different list, so the runtime reads each model's advertised service tiers.
[Alibaba Beijing](https://help.aliyun.com/zh/model-studio/token-plan-personal-overview) · [Alibaba Singapore](https://www.alibabacloud.com/help/en/model-studio/token-plan-personal-overview) · [Google-managed Claude](https://platform.claude.com/docs/en/build-with-claude/claude-models-on-google-cloud/google-managed) · [Claude Fast mode](https://platform.claude.com/docs/en/build-with-claude/fast-mode) · [Codex app server](https://github.com/openai/codex/tree/main/codex-rs/app-server)

The Google-managed Claude catalog includes 18 publisher model IDs. Its Messages
adapter uses `rawPredict` and `streamRawPredict`, including the required
`@YYYYMMDD` snapshots for Opus 4.5, Sonnet 4.5 and Haiku 4.5. The Sonnet 4.5
entry uses its generally available 200,000-token input limit and carries Google's
November 30 shutdown date for existing customers. The three Mythos models
require account enablement. The archived Opus 4, Opus 4.1 and Sonnet 4 entries
still appear as deprecated in Anthropic's historical table. Google's current
publisher index omits them, so this release leaves them out of the picker
fallback. Project discovery continues to reflect the signed-in account.
[Publisher API IDs](https://platform.claude.com/docs/en/build-with-claude/claude-models-on-google-cloud/google-managed#api-model-ids) · [Google publisher index](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/partner-models/claude) · [Sonnet 4.5 lifecycle](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/partner-models/claude/sonnet-4-5)

Google's US and EU multi-region API hostnames now resolve the same native
publisher contract as the global and single-region endpoints. The configured
project location must match the hostname's region. Model access and availability
still depend on that project and location.
[Google multi-region endpoints](https://docs.cloud.google.com/gemini-enterprise-agent-platform/resources/locations#multi-region-endpoints)

The 09:19 UTC validation covered 94 endpoints and 1,526 model projections with
zero static errors. OpenRouter returned 477 chat, 70 image, 38 embedding, 43
decision and 35 video models. All newly listed IDs had catalog entries. Ten
top-provider limits exceeded the conservative saved limits. The absent
`cohere/north-mini-code:free` and `x-ai/grok-build-0.1` routes have no confirmed
retirement date, and remain available for account discovery. Jina's direct
connection on this machine still failed. The scheduled run reached its 30-model
public inventory.
[OpenRouter catalog](https://openrouter.ai/api/v1/models) · [Scheduled inventory evidence](MODEL_CATALOG_EVIDENCE_2026_11_20.md#coverage)
