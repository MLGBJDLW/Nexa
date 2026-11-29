# Model catalog evidence: November 29, 2026

[Development guides](README.md) · [Audit reference](MODEL_CATALOG_AUDIT.md)

The initial check used master `c131b7ecb79cc408a239963cbbe6280ca44d6cb5`.
The later check used the merged [reasoning update](https://github.com/MLGBJDLW/Nexa/pull/608).

| Exact OpenRouter chat ID | Catalog and endpoint evidence |
| --- | --- |
| [`baidu/ernie-5.5-flash-preview:free`](https://openrouter.ai/api/v1/models/baidu/ernie-5.5-flash-preview:free/endpoints) | Public listing reports optional/default-enabled reasoning, supported efforts none, low, medium and high, with high as default. The exact Baidu free endpoint advertises `reasoning` and `reasoning_effort`. Preserve preview, billing scope and limits. |
| [`inclusionai/lingsante-3.1-air-vl`](https://openrouter.ai/api/v1/models/inclusionai/lingsante-3.1-air-vl/endpoints) | Public listing reports optional/default-enabled reasoning. Its exact DeepInfra-backed route lists `reasoning`, but neither source publishes an effort list or custom budget contract. |
| [`inclusionai/ling-3.2-flash`](https://openrouter.ai/api/v1/models/inclusionai/ling-3.2-flash/endpoints) | Same optional/default-enabled flag from the public listing and `reasoning` on its exact Ant Digital route, without published effort levels. The paid route remains opt-in. The separate free route returns zero endpoints; no dated retirement was confirmed and no paid substitution is configured. |

[Public chat inventory](https://openrouter.ai/api/v1/models) and exact provider
metadata need not agree on limits. Qwen3.8-27B and Nemotron 3 Ultra have different
limits on different backing providers; GLM 5.3 Flash likewise has mixed limits
and the two sources differ by one token for the higher output ceiling. GPT OSS
20B advertises a smaller top-provider cap than the curated record, while listed
routes still advertise the curated cap. GLM 4.7 Flash has one listed Cloudflare
record with a reduced context and unconfirmed route health. Pareto Latest and
DeepSeek V4 Flash Latest are aliases without exact endpoint rows in this probe.
Keep these static values and lifecycle advisories unchanged; do not convert a
changing top-provider selection or a missing route into a permanent contract.

The [Claude API Sonnet 4.5 date](https://platform.claude.com/docs/en/about-claude/model-deprecations),
[direct OpenAI image dates](https://developers.openai.com/api/docs/deprecations),
[Gemini Developer API reroutes and pricing](https://aistudio.google.com/docs/pricing)
and [SiliconFlow China Xing4.0 notice](https://docs.siliconflow.cn/docs/release-notes/overview)
are already represented or documented. Keep the notices scoped to their own
surfaces. These initial checks used public sources.

## Later verification

- OpenRouter reports that no provider has served Kimi K2 0711 since November 29 or Qwen3 235B Thinking 2507 since November 27. Both exact endpoint lists were empty and both IDs were absent from the public chat list. The bundled picker now excludes these routes and retains their saved IDs as removal records. Kimi K2 0905 still listed Novita. The Ling 3.2 Flash free card still showed no dated withdrawal. [Kimi 0711 card](https://openrouter.ai/moonshotai/kimi-k2) · [0711 endpoints](https://openrouter.ai/api/v1/models/moonshotai/kimi-k2/endpoints) · [0905 endpoints](https://openrouter.ai/api/v1/models/moonshotai/kimi-k2-0905/endpoints) · [Qwen card](https://openrouter.ai/qwen/qwen3-235b-a22b-thinking-2507) · [Qwen endpoints](https://openrouter.ai/api/v1/models/qwen/qwen3-235b-a22b-thinking-2507/endpoints) · [Ling free card](https://openrouter.ai/inclusionai/ling-3.2-flash:free)
- The direct DeepSeek model list specifies 1,048,576 context tokens and 393,216 output tokens for Flash and V4 Pro. The price table rounds these to 1M and 384K. The service publishes the legacy Flash IDs as redirects to the current Flash model. Nexa uses the exact capacities on this endpoint and consumes the account's declared limits, input and output types and effort levels through its existing discovery cache. DeepSeek Harness's provider fixtures exercise the same native catalog fields. [DeepSeek list schema and examples](https://api-docs.deepseek.com/api/list-models/) · [DeepSeek redirects](https://api-docs.deepseek.com/updates/) · [Harness provider tests](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/llm/llm-deepseek-api-key/tests/listing.spec.ts)
- xAI's seven direct model cards list 34 alternative IDs for the seven existing Nexa selections. The 4.5 and 4.3 cards specify 500,000 and 1,000,000 context tokens respectively. Both 4.20 chat variants specify 1,000,000. Each accepts text and images. The shared presets now select the corresponding request controls for these aliases, including the Responses-only multi-agent variants. The original selected ID stays in the request. [Grok 4.7](https://docs.x.ai/developers/models/grok-4.7) · [4.6](https://docs.x.ai/developers/models/grok-4.6) · [4.5](https://docs.x.ai/developers/models/grok-4.5) · [4.3](https://docs.x.ai/developers/models/grok-4.3) · [4.20 reasoning](https://docs.x.ai/developers/models/grok-4.20-0309-reasoning) · [4.20 non-reasoning](https://docs.x.ai/developers/models/grok-4.20-0309-non-reasoning) · [4.20 multi-agent](https://docs.x.ai/developers/models/grok-4.20-multi-agent-0309)
- ElevenLabs raised the single-request input limit for Eleven v4 and v4 Turbo to 100,000 characters. Nexa counts Unicode code points for both. Boundary tests used simulated synthesis. [ElevenLabs release notes](https://elevenlabs.io/docs/changelog/2026/11/23)
- SiliconFlow documents separate account listings for chat, embeddings and transcription. The audit now queries these subtypes on the existing Chinese and international presets. Anonymous requests returned HTTP 401. The public Chinese marketplace listed 87 records across operations, including eight embedding, seven transcription and two speech synthesis IDs already present. [China API](https://api-docs.siliconflow.cn/docs/api/models-get) · [International API](https://docs.siliconflow.com/en/api-reference/models/get-model-list) · [China marketplace](https://www.siliconflow.cn/models)
- Mistral's dated IDs refer to the same embedding models as their selection aliases. Mistral Embed returns a fixed 1,024-dimensional vector. Codestral Embed uses `output_dimension` for reduced or 3,072-dimensional output. Nexa retains the saved wire ID and uses the exact model's request parameters. [Mistral Embed](https://docs.mistral.ai/models/mistral-embed-23-12) · [Codestral Embed](https://mistral.ai/news/codestral-embed)
- Six Mistral Voxtral aliases now resolve to their existing file-transcription or realtime WebSocket models. The two deprecated February snapshots retain their April 30, 2027 removal date. [Realtime transcription](https://docs.mistral.ai/studio/audio/speech-to-text/transcribe-in-realtime) · [February realtime model](https://docs.mistral.ai/models/voxtral-mini-transcribe-realtime-26-02) · [February file-transcription model](https://docs.mistral.ai/models/voxtral-mini-transcribe-26-02)
- MiniMax's V2 video request accepts seven model IDs. Nexa added the three missing variants `MiniMax-H3-Max-Turbo`, `MiniMax-H3-MG` and `MiniMax-H3-NC`, with their supported durations, resolutions and operation-specific prices. RunningHub's 480P output uses the existing `MiniMax-H3` ID. [MiniMax V2 request schema](https://platform.minimax.io/docs/api-reference/video-generation-v2-create) · [MiniMax pricing](https://platform.minimax.io/docs/pricing/overview)

## Coverage

| Surface | Bundled endpoints | Model records including retirements | Public listing rows |
| --- | ---: | ---: | --- |
| Chat | 27 | 1,077 | OpenRouter 475 |
| Image | 9 | 128 | OpenRouter 68 |
| Embedding | 17 | 127 | Jina 30 across operations, OpenRouter 40 |
| Transcription | 18 | 41 | OpenRouter 30 in a separate discovery-only listing |
| Speech synthesis | 13 | 47 | OpenRouter 39 in a separate discovery-only listing |
| Decisions | 7 | 65 | OpenRouter 44 |
| Video | 5 | 82 | OpenRouter 30 |

The public audit validated all 96 endpoint presets and 1,567 records with zero static errors. Six shipped endpoints returned public inventories. The other 90 comprised 26 credential-scoped probes, 58 without an implemented operation-specific inventory and six outside the audit's supported protocols. The generated report lists every endpoint with its result. At the later check, the compatible public inventories contained no new or relisted IDs.

An additional anonymous check of the public-facing model APIs returned HTTP 401 for OpenAI, Anthropic, DeepSeek, xAI, Xiaomi, Meta, MiniMax, Mistral, Zhipu China and international, Moonshot, SiliconFlow, both Qwen Token Plan regions, both Alibaba PAYG regions, Doubao and Baichuan. The Gemini Developer API returned 403. Yi returned 410 and its four records already carry removal notices. Vertex and Bedrock discovery require project or regional account access. Their runtime adapters retain support for publisher models and inference profiles. [Zhipu China](https://docs.bigmodel.cn/cn/guide/start/model-overview) · [Z.AI international](https://docs.z.ai/guides/overview/overview) · [Kimi lifecycle](https://platform.kimi.ai/docs/models) · [Alibaba regional releases](https://www.alibabacloud.com/help/en/model-studio/newly-released-models) · [Vertex lifecycle](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/model-versions) · [Bedrock model cards](https://docs.aws.amazon.com/bedrock/latest/userguide/model-cards.html)

Five of the 69 non-chat presets supplied a public model list. Nine represent local or custom deployments. At least one upstream documentation page was reachable for each of the other 55 hosted presets, including the regional embedding references for Zhipu and SiliconFlow. SiliconFlow's transcription API still lists `TeleAI/TeleSpeechASR` in its request schema. Its China marketplace does not list that ID. Knowledge reranking uses the configured TEI deployment or local scoring. [Zhipu embeddings](https://docs.bigmodel.cn/api-reference/模型-api/文本嵌入) · [SiliconFlow international embeddings](https://docs.siliconflow.com/en/api-reference/embeddings/create-embeddings) · [SiliconFlow China transcription](https://docs.siliconflow.cn/docs/api/audio-transcriptions-post)

The ACP registry published 46 entries. All 44 monitored agents matched and both excluded entries matched the retired list. There were 33 upstream version differences. The Codex app server listed ten visible models for the connected account. Copilot CLI was absent from PATH, and the default Ollama and LM Studio addresses refused connections. Custom endpoints and private account inventories require their configured deployments. No paid inference or installation was performed. [ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json) · [Codex app server](https://github.com/openai/codex/tree/main/codex-rs/app-server)
