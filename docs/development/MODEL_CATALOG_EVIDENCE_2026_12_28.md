# Provider and model review, December 28, 2026

[Development index](README.md) · [Maintenance procedure](MODEL_CATALOG_MAINTENANCE.md)

Base: `2555ea6eb5b8eaf8cc5403a8ca655dc4e4da1df0` (desktop
0.22.29, Android 0.6.26). #709 and #713 have already shipped. Do not
replay the seven TEE additions, SiliconFlow notices, or the newer Muse
Glimmer TEE and Singapore Macaron routes.

## Inventory and boundaries

At 02:42 UTC, the live catalog audit validated 2,342 projections across
122 operation/region endpoints, zero static errors. All twelve attempted
public inventories responded; 110 endpoint skips comprised 40 credential
requirements, 63 unsupported operation inventories, six alternate
discovery paths, and one local runtime requirement.

| Operation | Public inventory | IDs |
| --- | --- | ---: |
| Chat | OpenRouter / Vercel / Qiniu / Friendli / ZenMux | 496 / 281 / 95 / 5 / 183 |
| Images | OpenRouter | 70 |
| Embeddings | OpenRouter / Jina (mixed operations) | 42 / 32 |
| Transcription | OpenRouter, eligible for reviewed discovery | 41 |
| Speech synthesis | OpenRouter | 56 |
| Decisions | OpenRouter | 55 |
| Video | OpenRouter | 37 |

Supplemental 135 requests to service lists, documentation, lifecycle notices
and exact routes returned 94 HTTP 200, 27 HTTP 404, nine 403 and five 401
responses. Sources overlap; a documentation response does not prove account
entitlement or operation coverage. The public catalog still lists three
Claude Mythos entries and two GPT Cyber entries, but exact serving lookups
returned empty endpoint sets or HTTP 404. Do not add unserved IDs:
[Mythos 5](https://openrouter.ai/api/v1/models/anthropic/claude-mythos-5/endpoints),
[Mythos 5.1](https://openrouter.ai/api/v1/models/anthropic/claude-mythos-5.1/endpoints),
[Mythos 5.2](https://openrouter.ai/api/v1/models/anthropic/claude-mythos-5.2/endpoints),
[GPT-5.6 Cyber](https://openrouter.ai/api/v1/models/openai/gpt-5.6-cyber/endpoints),
[GPT-6.2 Cyber](https://openrouter.ai/api/v1/models/openai/gpt-6.2-cyber/endpoints).
Five additional missing text IDs were likewise empty or 404, without a
verified new removal notice. Qiniu's Kimi K3.2 Flash is absent in this
anonymous eligible list, not a confirmed retirement. Publicly advertised
limits and parameter drift vary by route; do not copy top-provider ceilings
to other backends. Dynamic, subscription and local providers keep the
runtime-discovery contract. No local model download, login or inference.

## Today's expiration advisories

The [OpenRouter text inventory](https://openrouter.ai/api/v1/models)
still reports December 28 for two Google preview IDs.
[Gemini 3.1 Flash Lite Preview](https://openrouter.ai/api/v1/models/google/gemini-3.1-flash-lite-preview-20260303/endpoints)
has three metadata routes; the
[Gemini 2.5 Pro Preview canonical endpoint](https://openrouter.ai/api/v1/models/google/gemini-2.5-pro-preview-06-05/endpoints)
returned HTTP 404 while its ID remains listed. Retain the existing dated
deprecated rows until expiration/removal is confirmed rather than treating
a single missing endpoint as proof of completed shutdown.

The [Decisions list](https://openrouter.ai/api/v1/models?output_modalities=decisions&endpoints=/api/v1/decisions)
still lists the December 28 expiration of paid Decider Flash V1.2 and its
paid latest alias. [V1.2 exact route](https://openrouter.ai/api/v1/models/perplexity/pplx-decider-flash-v1.2/endpoints)
advertises one endpoint; [alias lookup](https://openrouter.ai/api/v1/models/~perplexity/pplx-decider-flash-latest/endpoints)
is empty. Retain existing dated deprecations; leave both free selections
and the default/explicit-selection policy alone. No silent migration.

[Friendli](https://api.friendli.ai/serverless/v1/models) still lists
GLM-5.2 with `deprecation_date=2026-12-28T00:00:00Z`. Preserve the
existing deprecated row and saved ID; the passed notice time alone
does not verify the service rejects inference. No account-level request.

## Regional and runtime checks

[Moonshot international pricing](https://platform.moonshot.ai/docs/pricing)
still states Kimi K3.2 Flash is not available through its native API
platform without contacting sales. Leave the existing separately verified
gateway routes intact. The [Macaron Venti Max](https://www.alibabacloud.com/help/en/model-studio/macaron-v1-1-venti-max-by-mindlab)
and [Venti Ultra](https://www.alibabacloud.com/help/en/model-studio/macaron-v1-1-venti-ultra-by-mindlab)
documentation corroborates the Singapore-only international Model Studio
entries already shipped in #713: 1,048,576 context, 131,072 output/CoT,
text/image/video inputs and announced tool/schema/cache support. Anonymous
direct international docs access was restricted; indexed official pages
were accessible, but credentials and account activation were not checked.

DeepInfra's [public model list](https://api.deepinfra.com/models/list)
and [OpenAI-compatible inventory](https://api.deepinfra.com/v1/openai/models)
advertise Ling 3.3 Flash, Hy4.1 Flash and GLM 5.4, all created in
December 23–24, not new today. Nexa has no dedicated DeepInfra provider
preset; keep custom endpoint discovery and do not conflate DeepInfra
with gateway routes. No new native regional model is inferred from the
public aggregator list.

## ACP verified release pins

The [official ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
advertises 46 entries; the project has 47 presets including compatibility
entries. Three registry versions have advanced. Preserve the explicit
retired `kimi` alias exclusion and all same-version reviewed distributions.

- Grok Build 1.0.122: [exact npm metadata](https://registry.npmjs.org/@xai-official%2Fgrok/1.0.122)
  confirms package, entrypoint `bin/grok`, Node >=20 and integrity. Keep
  `agent stdio`.
- Kimi Code 2.11.1: [exact npm metadata](https://registry.npmjs.org/@moonshot-ai%2Fkimi-code/2.11.1)
  confirms `dist/main.mjs`, Node >=24.15.0, and integrity. Keep `acp`;
  do not replace the distinct retired Kimi registry entry.
- siGit Code 1.7.13: [exact npm metadata](https://registry.npmjs.org/@smbcloud%2Fsigit/1.7.13)
  confirms `lib/index.js` and integrity. The
  [publisher release](https://api.github.com/repos/getsigit/sigit/releases/tags/v1.7.13)
  was independently checked against all six registry macOS, Linux and
  Windows asset SHA-256 digests, x86-64 and ARM64, with no platform
  dropped; release published 2026-12-27 13:41:56 UTC, not draft or preview.

No agent installation, credential use or paid model call occurred.

## Validation

- Catalog fixture suite and six contracts passed.
- 92 desktop lifecycle, picker, routing, operation, image, speech and subscription tests passed.
- Seven document tests, all maintained documentation and 67 schema links passed.
- No Rust build or live authenticated provider call.
