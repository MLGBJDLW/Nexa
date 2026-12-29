# Provider and model review, December 29, 2026

[Development index](README.md) · [Maintenance procedure](MODEL_CATALOG_MAINTENANCE.md)

Base: `7228d7cd037f183e0917110e7f7230f82bae102f` (desktop 0.22.30,
Android 0.6.27). Previous #716 is shipped; its original dependency
audit failure was resolved by the later maintainer commit. No open PR
overlap at the check.

## Public inventory and coverage

The live audit validated 2,352 model projections across 122 operation
and region endpoints, with zero static errors and all 12 attempted public
probes responding. The 110 skips comprise 40 credential requirements,
63 unsupported operation inventories, six alternate discovery paths,
and one local runtime requirement. Documentation and runtime discovery
are not authenticated serving verification.

| Operation | Public catalog | Discovered IDs |
| --- | --- | ---: |
| Chat | OpenRouter / Vercel / Qiniu / Friendli / ZenMux | 491 / 280 / 96 / 4 / 185 |
| Images | OpenRouter | 68 |
| Embeddings | OpenRouter / Jina (mixed operations) | 42 / 32 |
| Transcription | OpenRouter eligible | 41 |
| Speech synthesis | OpenRouter | 56 |
| Decisions | OpenRouter v1-scoped | 53 |
| Video | OpenRouter | 37 |

Supplemental 132 anonymous service, documentation and exact-route
requests returned 85 HTTP 200, 31 HTTP 404, 11 HTTP 403 and five
HTTP 401. Additional focused checks were made after that pass. Requests
overlap and do not represent 132 distinct providers. Credential-gated,
subscription, account-specific, custom and local discovery remain
runtime-bound; no provider inference, agent installation, user keys or
local model downloads.

## Confirmed removal from the advertised catalog after dated notices

- OpenRouter [text inventory](https://openrouter.ai/api/v1/models) no
  longer lists `google/gemini-3.1-flash-lite-preview` or
  `google/gemini-2.5-pro-preview` after their December 28 expiration
  recorded in [yesterday's review](MODEL_CATALOG_EVIDENCE_2026_12_28.md).
  Both short and canonical endpoints now return 404:
  [3.1 Flash Lite](https://openrouter.ai/api/v1/models/google/gemini-3.1-flash-lite-preview-20260303/endpoints),
  [2.5 Pro 06-05](https://openrouter.ai/api/v1/models/google/gemini-2.5-pro-preview-06-05/endpoints).
  Preserve the IDs as removed, with their historical dates and no
  replacement. This is OpenRouter-specific, not the native Google API.
- OpenRouter [Perplexity provider](https://openrouter.ai/perplexity/)
  announced December 28 for paid Flash V1.2 and paid Flash Latest.
  Both absent from the [generic](https://openrouter.ai/api/v1/models?output_modalities=decisions)
  and [v1-scoped](https://openrouter.ai/api/v1/models?output_modalities=decisions&endpoints=/api/v1/decisions)
  decision inventories. [V1.2](https://openrouter.ai/api/v1/models/perplexity/pplx-decider-flash-v1.2/endpoints)
  returns 404; [paid alias](https://openrouter.ai/api/v1/models/~perplexity/pplx-decider-flash-latest/endpoints)
  returns 200 without serving endpoints. Both retain removed tombstones
  with no replacement. Paid [non-Flash V1.2](https://openrouter.ai/api/v1/models/perplexity/pplx-decider-v1.2/endpoints)
  and [Flash V1.3 free](https://openrouter.ai/api/v1/models/perplexity/pplx-decider-flash-v1.3:free/endpoints)
  each still have one serving endpoint. Free alias remains listed. Leave
  all existing free choices and explicit-selection default unchanged.
- [Friendli's public catalog](https://api.friendli.ai/serverless/v1/models)
  returned four IDs and no longer lists `zai-org/GLM-5.2`, following
  the publisher's December 28 00:00 UTC deprecation notice captured
  yesterday. Preserve the historical ID with removed status. A guessed
  individual-model metadata URL returned 400, not evidence of a live
  inference rejection. Other regional GLM IDs and Friendli's recommended
  GLM-5.4 are unaffected. DeepSeek-V4.1-Flash-1214 absent without a dated
  notice, so retain that row.

## Future retirement (still serving)

The [Ling 3.2 Flash model card](https://openrouter.ai/inclusionai/ling-3.2-flash)
and public text inventory now announce January 4, 2027 for paid
`inclusionai/ling-3.2-flash`. Its [exact endpoint](https://openrouter.ai/api/v1/models/inclusionai/ling-3.2-flash/endpoints)
currently advertises one DeepInfra route, context 262144 and output
235929. Mark deprecated only; no replacement, no limits or pricing
changes. The separately removed free route remains removed.

## Remaining discrepancies, not removal evidence

OpenRouter's three Claude Mythos and two GPT Cyber text IDs remain
unserved (four empty endpoint sets, GPT-5.6 Cyber 404). Do not add.
Missing ERNIE free, Kimi K3 TEE, GLM5.2 TEE and Hydrogen/Kimi latest
aliases remain unchanged without a verified retirement date. Two image
preview routes (Gemini 3 Pro Image Preview and Gemini 3.1 Flash Image
Preview) are absent, with exact image endpoint 404, but no confirmed
dated notice; retain and recheck, including stable identifiers.
Nemotron 3.5 Embed 1B free and Decision 8B free absent and respective
exact lookups 404; preserve saved embedding and decision identities
without redirecting to paid versions. Qiniu's returning historical IDs
require separate route/entitlement evidence. Other advertised capability,
parameter and top-provider limit drift is not a universal per-route
capability contract. No new exact native model or account capability
inferred from a gateway list.

## ACP

[Official ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json):
46 rows versus 47 project presets with compatibility IDs. Verify exact
npm metadata and retain package, command, args, publisher continuity
and existing same-version distribution hashes. No retired Kimi alias
reintroduced.

- [MiniMax Code 0.9.3](https://registry.npmjs.org/@minimax-ai%2Fcode-acp/0.9.3):
  published Dec 28 09:45:06 UTC; bin `code-acp=acp.js`, Node
  `>=22.19 <23 || >=24 <27`, package repository MiniMax-AI/minimax-code.
  Preserve `acp`.
- [Qoder CLI 1.2.7](https://registry.npmjs.org/@qoder-ai%2Fqodercli/1.2.7):
  published Dec 28 12:01:36 UTC; unchanged qoder and qodercli bins,
  Node >=20.9.0, qoder-dev publisher; repo field absent both versions.
  Preserve `--acp`.
- [Qwen Code 0.34.0](https://registry.npmjs.org/@qwen-code%2Fqwen-code/0.34.0):
  published Dec 29 01:19:32 UTC; bin `qwen=cli-entry.js`, Node >=22,
  identical GitHub trusted-publisher identity, QwenLM/qwen-code.
  [Publisher release](https://api.github.com/repos/QwenLM/qwen-code/releases/tags/v0.34.0)
  published 01:00:39 UTC, non-draft/non-prerelease; preserve `--acp`.

All three exact npm integrity strings confirmed nonempty. MiniMax/Qoder
GitHub tags not independently retrieved (403); package metadata and ACP
registry are the basis, not a runtime certification.

## Validation

Catalog fixtures + six contract tests passed; 92 related desktop tests
passed. No Rust build, installs or paid calls. Final static/live audit
and docs check are recorded in the draft PR verification.
