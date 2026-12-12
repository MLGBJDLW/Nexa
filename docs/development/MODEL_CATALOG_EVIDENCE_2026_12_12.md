# Public model catalog checks for December 12, 2026

The anonymous `node scripts/model-catalog-audit.mjs --live-public` run checked
1,935 model entries across 114 endpoints. Static validation passed. All 12
public inventories responded. The remaining 102 endpoints were outside the
anonymous check. No account permissions or paid inference were tested.

## GPT-6.3 Astra

| Route | Evidence and behavior |
| --- | --- |
| OpenAI | The [model card](https://developers.openai.com/api/docs/models/gpt-6.3-astra) specifies a 1,050,000-token context window, up to 922,000 input tokens and 128,000 output tokens. Responses accepts audio. Fixed effort ranges from low through max. Fast mode is supported. |
| OpenRouter | The [inventory](https://openrouter.ai/api/v1/models) lists `openai/gpt-6.3-astra` and `~openai/gpt-astra-latest` with text, image, file and audio input, text output, tools and structured outputs. Both require reasoning, default to medium and accept low, medium, high, xhigh and max. [Serving endpoints](https://openrouter.ai/api/v1/models/openai/gpt-6.3-astra/endpoints) report the same token limits as OpenAI. The batch variant is outside interactive chat. |
| Vercel AI Gateway | The [gateway inventory](https://ai-gateway.vercel.sh/v1/models) lists `openai/gpt-6.3-astra` and `openai/gpt-6.3-astra-fast` separately. Both pass Nexa's language-model discovery filter with five efforts, 1,050,000 context tokens and 128,000 output tokens. Vercel advertises text, image and PDF input. Nexa keeps these IDs in live discovery. [Vercel launch announcement](https://vercel.com/changelog/gpt-6-3-astra-now-available-on-ai-gateway) |

The [Bedrock model directory](https://docs.aws.amazon.com/bedrock/latest/userguide/toc-contents.json),
[Azure Foundry catalog](https://learn.microsoft.com/en-us/azure/foundry/foundry-models/concepts/models-sold-directly-by-azure)
and [Copilot model list](https://docs.github.com/en/copilot/reference/ai-models/supported-models)
did not establish an exact 6.3 deployment or inference profile for Nexa.
OpenRouter's Amazon backend alone cannot establish a native Bedrock Converse ID.

## OpenRouter changes

- [Nemotron 3.5 Embed 1B](https://openrouter.ai/nvidia/nemotron-3.5-embed-1b)
  has a [paid serving endpoint](https://openrouter.ai/api/v1/models/nvidia/nemotron-3.5-embed-1b/endpoints)
  with a 32,768-token context and 2,048-dimensional vectors. The existing
  free selection keeps its own ID. [Clef 2](https://openrouter.ai/cloudflare/clef-2)
  has a [Decisions endpoint](https://openrouter.ai/api/v1/models/cloudflare/clef-2/endpoints)
  for text and images with a 65,536-token context.
- The December 11 deadlines passed for [GPT-5 Image](https://openrouter.ai/api/v1/models/openai/gpt-5-image/endpoints),
  [GPT-5 Pro](https://openrouter.ai/api/v1/models/openai/gpt-5-pro/endpoints),
  [o3](https://openrouter.ai/api/v1/models/openai/o3/endpoints),
  [o3 Pro](https://openrouter.ai/api/v1/models/openai/o3-pro/endpoints) and
  [Liquid d1.2 Ultra](https://openrouter.ai/api/v1/models/liquid/d1.2-ultra/endpoints).
  Each disappeared from its operation inventory and returned zero serving
  endpoints. Both GPT-5 Image entries retain the retired ID.
- [GPT-5](https://openrouter.ai/api/v1/models/openai/gpt-5/endpoints),
  [Mini](https://openrouter.ai/api/v1/models/openai/gpt-5-mini/endpoints) and
  [Nano](https://openrouter.ai/api/v1/models/openai/gpt-5-nano/endpoints)
  retained their Azure routes. OpenRouter cleared the expiration dates and
  lists `max_completion_tokens` for these routes. Nano returned backend status
  `-5` during the check, so its current availability remains unconfirmed.
  [LingSante 3.1 Air VL](https://openrouter.ai/api/v1/model/inclusionai/lingsante-3.1-air-vl)
  lists January 10, 2027 as its expiration date.

## Open questions

The public comparison still reports differences in OpenRouter chat. The three
Claude Mythos 5 IDs and GPT-5.6 Cyber appeared in the inventory with zero
serving endpoints. [ERNIE Free](https://openrouter.ai/baidu/ernie-5.5-flash-preview%3Afree),
[Particle Free](https://openrouter.ai/particle-ai/particle-1%3Afree) and
[GLM 5.2 TEE](https://openrouter.ai/z-ai/glm-5.2%3Atee) were missing from
the inventory without a confirmed retirement date. These saved IDs remain
unchanged.

The comparison also flagged 17 limit differences and seven parameter differences.
Individual serving backends disagreed. For example, the [Qwen3.8 Flash endpoints](https://openrouter.ai/api/v1/models/qwen/qwen3.8-flash/endpoints)
advertised 131,072 output tokens on Alibaba and 32,768 on Featherless.
Only Featherless advertised `min_p` and `repetition_penalty`. The curated
contract keeps the verified Alibaba settings.
