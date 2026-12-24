# Provider and model review, December 24, 2026

[Development index](README.md) · [Maintenance procedure](MODEL_CATALOG_MAINTENANCE.md)

The review started at commit `637cf3f9a`. At 01:30 UTC the public audit validated
2,325 model records across 122 endpoint and operation pairs with no structural
errors. These totals include retired entries retained to recognize saved
selections and disabled video contracts. The command was
`node scripts/model-catalog-audit.mjs --live-public`.

| Operation | Presets | Records | Public inventories returned |
| --- | ---: | ---: | --- |
| Chat | 43 | 1,642 | [OpenRouter](https://openrouter.ai/api/v1/models) 489 across operations, [Vercel](https://ai-gateway.vercel.sh/v1/models) 282 interactive candidates, [Qiniu](https://api.qnaigc.com/v1/models) 94 marked available, [Friendli](https://api.friendli.ai/serverless/v1/models) 6, [ZenMux](https://zenmux.ai/api/v1/models) 185 |
| Images | 9 | 136 | [OpenRouter](https://openrouter.ai/api/v1/images/models) 70 |
| Embeddings | 17 | 135 | [OpenRouter](https://openrouter.ai/api/v1/embeddings/models) 43 and [Jina](https://api.jina.ai/v1/models) 32 mixed-operation records |
| Transcription | 22 | 116 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=transcription) 41 |
| Speech | 14 | 105 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=speech) 56 |
| Decisions | 12 | 89 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=decisions&endpoints=/api/v1/decisions) 56 |
| Video | 5 | 102 | [OpenRouter](https://openrouter.ai/api/v1/videos/models) 37 |

All 12 public probes returned a catalog. Forty other probes need credentials,
63 lack an operation-specific listing, six use other discovery paths (GitHub
Copilot API, Vertex Gemini, Vertex Claude, Bedrock, Ollama and LM Studio),
and Strata needs its local runtime. The [previous review](MODEL_CATALOG_EVIDENCE_2026_12_22.md)
documents the distinction between hosted profiles, regional model IDs and
subscriptions. This review ran no paid inference or model downloads.

Desktop and phone feature lookups covered all 1,198 non-removed chat records
and 121 aliases. Of those records, 755 declare image input, 1,037 explicitly
declare tool calling and 710 declare both. The counts describe published
contracts. Availability, limits and response quality still depend on the
selected account, region and runtime.

## Routes used by interactive agents

- The [Qiniu model list](https://api.qnaigc.com/v1/models) returned 98 IDs.
  All 98 corresponding public model cards were checked. Forty-nine had passed
  their individual retirement dates, including 45 still marked available by
  the generic list. The picker rejects these stale entries and their aliases
  only on Qiniu. Examples include [HY4 Preview](https://www.qiniu.com/ai/model/tencent/hy4-preview)
  and [DeepSeek V4 Pro](https://www.qiniu.com/ai/model/deepseek/deepseek-v4-pro).
  [Doubao Seed 2.0 Pro](https://www.qiniu.com/ai/model/doubao-seed-2.0-pro)
  remains deprecated until January 22, 2027. For tool support the card's
  function-calling field takes precedence over marketing tags.
- [Qiniu Kimi K3.2 Flash](https://www.qiniu.com/ai/model/moonshotai/kimi-k3.2-flash)
  appeared as available at 00:27 UTC. It disappeared from subsequent lists
  while its model card remained online. The preset requires account confirmation,
  has no assumed output limit and is never selected automatically. [Kimi Code](https://www.kimi.com/code/docs/en/kimi-code/models)
  has a separate plan ID. [Kimi API pricing](https://platform.kimi.ai/docs/pricing/chat)
  still excludes this model from general access.
- [SiliconFlow China](https://www.siliconflow.cn/models) listed 86 records.
  All 51 curated chat IDs and their explicit tool flags matched the cards.
  The stable DeepSeek Flash ID now points to 1214. The [China notice](https://docs.siliconflow.cn/docs/release-notes/overview)
  still lists the Qwen3 Coder 30B retirement despite its catalog presence.
  Keep the warning. XingChenGSR V1.0 has a December 25 deadline.
- [SiliconFlow International](https://www.siliconflow.com/models) has a
  separate origin, key scope and [chat discovery filter](https://docs.siliconflow.com/en/api-reference/models/get-model-list).
  Of 79 linked model pages, 57 described serverless chat, 55 listed tool
  support and 26 accepted images. Individual controls come from the model
  pages, including [DeepSeek 1214](https://www.siliconflow.com/models/deepseek-v4-1-flash-1214),
  [Kimi K3.1 Pro](https://www.siliconflow.com/models/kimi-k3-1-pro)
  and [GLM 5.3 Flash](https://www.siliconflow.com/models/glm-5-3-flash).
  The displayed context sizes are rounded. Fallbacks infer the corresponding
  binary token windows, such as 1,048,576 for 1049K. Exact output ceilings
  came from 56 model-specific schemas. The remaining preview has no fixed
  output ceiling in Nexa. Budget controls use the overlap with the
  [chat API](https://docs.siliconflow.com/en/api-reference/chat-completions/chat-completions).
  DeepSeek V3.1 requires thinking disabled when sending tools. The
  [regional lifecycle notice](https://docs.siliconflow.com/en/release-notes/overview)
  identifies GLM 4.7 as deprecated and GLM 5 and Kimi K2.5 as routed aliases.
- [Mistral's December 22 announcement](https://docs.mistral.ai/resources/release-notes/2026-12-22-deepseek-v4-1-flash-1214-release.md)
  replaces hosted DeepSeek 1017 with 1214. The new ID supports image input,
  tools, structured output and 128,000 output tokens. Old selections remain
  visible with a deprecation notice. Reviewed [Voxtral Small](https://docs.mistral.ai/models/voxtral-small-25-07)
  and [Ministral](https://docs.mistral.ai/models/ministral-3-14b-25-12)
  tool routes also retain ordinary assistant and tool history.
- Alibaba lists Qwen4 35B on [both Token Plan editions](https://help.aliyun.com/zh/model-studio/token-plan-product-updates).
  The extra [Beijing](https://help.aliyun.com/zh/model-studio/token-plan-team-overview)
  and [Singapore](https://www.alibabacloud.com/help/en/model-studio/token-plan-team-overview)
  Team selections are account-gated. [Chat parameters](https://help.aliyun.com/zh/model-studio/qwen-api-via-openai-chat-completions)
  prohibit sending Qwen4 reasoning effort and budget together. The
  [function calling guide](https://help.aliyun.com/zh/model-studio/qwen-function-calling)
  also documents GLM tool streaming. Preserve the selected route's Kimi tool
  history without borrowing a pay-as-you-go request switch.
- [Zhipu's vision family](https://docs.bigmodel.cn/cn/guide/models/vlm/glm-4.6v)
  supports native tools. Keep older vision entries scoped to China because
  the [international chat API](https://docs.z.ai/api-reference/llm/chat-completion)
  lists a narrower multimodal contract. [Baichuan](https://platform.baichuan-ai.com/docs-v2/api)
  and [Doubao](https://www.volcengine.com/docs/82379/1330310) also have
  tool-capable models without adjustable thinking controls.
- [Vercel batch IDs](https://vercel.com/docs/ai-gateway/models-and-providers/batch-processing)
  cannot run synchronously. The gateway returned 43 such language records.
  The filter leaves similarly named private deployments alone.
  [Ultrafast](https://ai-gateway.vercel.sh/v1/models/deepseek/deepseek-v4.1-flash-1214-ultrafast)
  is an opt-in preview. [MiniMax M4](https://ai-gateway.vercel.sh/v1/models/minimax/minimax-m4)
  lists a shared window of 1,048,576. Input and output share this limit.
  [Friendli](https://friendli.ai/docs/guides/tool-calling) checks tool availability
  per model. [ZenMux LongCat](https://zenmux.ai/meituan/longcat-2.6-flash-preview)
  uses the Chat Completions token field and has no advertised effort selector.

## Media, local models and external agents

The [speech catalog](https://openrouter.ai/api/v1/audio/speech/models) supplied
56 model contracts and 2,180 distinct curated voice IDs. Inworld TTS-2 and
Flash have 499 voices each, with 31 IDs also valid on Seed Audio 1.5.
[Chatterbox](https://openrouter.ai/resembleai/chatterbox-multilingual) uses
the default voice and MP3. [MAI-Transcribe 1.5](https://openrouter.ai/microsoft/mai-transcribe-1.5)
lost service on December 22. A private endpoint with the same model ID remains
usable. [Transcribe 1](https://openrouter.ai/fish-audio/transcribe-1) retires
December 31.

[Riverflow 2.7 Pro](https://openrouter.ai/sourceful/riverflow-v2.7-pro)
accepts up to ten references. [Seedance 2.6 Flash](https://openrouter.ai/bytedance/seedance-2.6-flash)
offers 720p and 1080p, 4–30 seconds and optional audio on OpenRouter.
The [direct ByteDance route](https://docs.volcengine.com/docs/ark/model-list)
stays disabled pending its own job adapter. [Runway's OpenAPI](https://docs.dev.runwayml.com/openapi.json)
matched all 37 video models and 91 model and operation pairs.

Public manifest checks covered 35 Ollama chat tags and eight embedding tags.
The previous Inkling latest tag returned 404. The [explicit local tag](https://ollama.com/library/inkling-2-small:594b-a17b)
returned 200. Local installed models remain discoverable. No weights were fetched.

Read-only [Codex](https://github.com/openai/codex/tree/main/codex-rs/app-server)
and [Copilot](https://github.com/github/copilot-sdk) discovery returned nine
visible and 29 enabled models in the tested environment. Nine and 28 respectively
advertised vision. The [ACP directory](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
returned 46 IDs including retired Kimi. All 45 supported entries matched after
21 updates. Hermes and custom ACP stay local. Eleven npm entrypoints and engine
ranges matched. Among 72 updated platform records, 54 matched publisher
digests from [GitHub releases](https://github.com/agentclientprotocol/claude-agent-acp/releases/tag/v0.119.2)
or the [Devin manifest](https://static.devin.ai/cli/3000.18.2/manifest.json).
The 18 Antigravity, Kiro and Muse Code records use directory digests and
responded to HEAD. [Qwen Code 0.31](https://github.com/QwenLM/qwen-code/blob/v0.31.0/packages/cli/src/config/parse-arguments.ts)
ignores its former experimental skills switch.

## Unresolved inventory differences

OpenRouter's [Ember](https://openrouter.ai/fireworks/ember-1) and Qwen 3.8
2.4T list January 19 expirations. [Ling](https://openrouter.ai/inclusionai/ling-3.0-flash),
[Hermes](https://openrouter.ai/nousresearch/hermes-4-405b),
[Nemotron](https://openrouter.ai/nvidia/nemotron-3-nano-30b-a3b)
and [Tev1](https://openrouter.ai/togethercomputer/tev1-4b-experimental)
lost their last serving providers on December 22. [ScaleDown](https://openrouter.ai/scaledown/toolcall-fast)
produces a single tool call and cannot end a general chat with an answer.
The free ID has no paid substitute.

The audit still reports drift. Three restricted Claude and two restricted
GPT routes lacked a public backend. The ERNIE free and GLM TEE variants
had no confirmed withdrawal notice. Hydrogen Latest remains a legacy alias.
Backend-dependent token limits and optional parameters still vary.
The paid [Decider Flash alias](https://openrouter.ai/api/v1/model/~perplexity/pplx-decider-flash-latest)
keeps its December 28 warning. No automatic change of price tier, provider,
region, model, embedding dimensions or credentials was made.
