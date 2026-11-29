# Model catalog evidence: November 29, 2026

[Development guides](README.md) · [Audit reference](MODEL_CATALOG_AUDIT.md)

Verified against master `c131b7ecb79cc408a239963cbbe6280ca44d6cb5`.
Anonymous metadata only: advertising does not verify execution or entitlements.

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
surfaces. No post-cutoff or authenticated observation was made.

The public audit validated 96 endpoint presets and 1,564 projections. Six
implemented catalog probes succeeded: OpenRouter text 476, image 68, embedding
40, Decisions 44, video 30, and Jina inventory 30. The unprobed presets included
22 credential-gated, 62 without an implemented operation inventory and six
unsupported. OpenRouter speech (39) and transcription (30) are separate
discovery-only probes. The [ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
listed 46 entries, matching all 44 Nexa-monitored IDs with 33 version differences.
No agents were installed or updated. No custom, local, subscription-account
or regional entitlements were inferred. No defaults, saved IDs, provider
routes, embedding index semantics or runtime code changed.
