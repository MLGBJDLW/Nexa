# Runtime model and ACP distribution review, December 14, 2026

[External agent setup](../guides/SUBSCRIPTION_AGENTS.md) ·
[Prior evidence](AGENT_CATALOG_EVIDENCE_2026_12_13.md)

## ACP pins

The [official ACP v1 directory](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
contained 47 IDs, with no new or removed agent. The reviewed payload's SHA-256
is `869e97383dec7353aa26d871e03423b26f32ee75366c0d54b03176818f5ca1c5`.
The same 46 directory entries remain in the bundled catalog, plus Hermes and
custom ACP. Legacy `kimi` remains excluded; `kimi-code` is unchanged.

| Registry ID | Previous → reviewed | Independent publisher metadata |
| --- | --- | --- |
| `kimchi` | 1.58.2 → 1.59.0 | [Five GitHub release assets and digests](https://api.github.com/repos/getkimchi/kimchi/releases/tags/v1.59.0) |
| `sigit` | 1.7.11 → 1.7.12 | [Six GitHub release assets and digests](https://api.github.com/repos/getsigit/sigit/releases/tags/v1.7.12) and [exact npm metadata](https://registry.npmjs.org/@smbcloud%2Fsigit/1.7.12) |
| `nova` | 1.1.70 → 1.1.71 | [Exact npm metadata](https://registry.npmjs.org/@compass-ai%2Fnova/1.1.71) |
| `codebuddy-code` | 2.191.0 → 2.191.1 | [Exact npm metadata](https://registry.npmjs.org/@tencent-ai%2Fcodebuddy-code/2.191.1) |
| `dirac` | 0.6.6 → 0.6.7 | [Exact npm metadata](https://registry.npmjs.org/dirac-cli/0.6.7) |

Eleven archive names and SHA-256 digests matched publisher release metadata.
All four exact npm versions had an integrity field and no deprecation marker.
The diff changes release pins only: no platform, entrypoint, launch-mode,
model list, provider credential, or default changes. Nothing was installed.
ACP model discovery stays scoped to the running agent and the user's account.

## Model directory cross-check

Nexa's static audit covered 114 operation endpoint projections and 1,956
model projections. Twelve of twelve public probes completed: text catalogs
from OpenRouter (466), Vercel (322 text), Qiniu (91), Friendli (5) and ZenMux
(177); OpenRouter image (67), video (33), embedding (43), decision (47),
speech-to-text (37) and text-to-speech (49); and Jina embeddings (30).
The other 102 endpoints comprise 38 credential-gated, 57 without a supported
operation inventory, six with unsupported discovery and one local runtime.
Local model suggestions, Codex, Copilot, subscription adapters, custom
providers and nonpublic region entitlements are not verified installed or
usable by any particular account.

OpenRouter's new public-only rows had no exact active endpoint. Three older
missing list rows still have no exact active endpoint but no dated removal
was verified. Limit and parameter differences are not uniform across
backends: for example, Qwen3.8-27B exact rows advertise differing capacities
under [the same slug](https://openrouter.ai/qwen/qwen3.8-27b). No generic
limits, model availability or index settings were changed.
[Deepgram's public metadata](https://api.deepgram.com/v1/models) remains
inventory-level evidence, not regional speaker recognition validation.

- [Alibaba's notice](https://www.aliyun.com/notice/118907) gives December
  14 for the exact preview alias without a verified runtime cutoff hour.
  Keep the existing warning; do not infer the dated snapshot was removed
  or silently move to the paid stable model. The
  [API docs](https://help.aliyun.com/zh/model-studio/decision-model-api)
  also document stable-only workspace routes in Virginia, Frankfurt, Tokyo
  and Hong Kong. Nexa currently allows Beijing and Singapore only; these
  routes are not enabled by this pin refresh.
- [Vertex lifecycle](https://docs.cloud.google.com/gemini/platform/models/model-versions)
  marks the old Gemini 2.5 Live audio route for December 13 retirement.
  Nexa already presets its replacement. Separate Gemini Developer
  [Argon redirection](https://ai.google.dev/gemini-api/docs/deprecations)
  is scheduled for December 15. These are not OpenRouter or other gateways.
- [Drex v1.5](https://openrouter.ai/nace-ai/drex-v1.5),
  [Drex v2.0](https://openrouter.ai/nace-ai/drex-v2.0) and
  [Ling 3.0 Flash VL](https://openrouter.ai/inclusionai/ling-3.0-flash-vl)
  still showed DeepInfra-backed exact endpoints ahead of their dated
  December 15 retirement. No receipt from a user-authorized inference
  request was checked. No subsequent migrations, prices or defaults were set.
