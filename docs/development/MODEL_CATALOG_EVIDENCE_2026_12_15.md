# Model catalog review, December 15, 2026

Reviewed master at `4977f452`, including #679 and #680. DeepSeek Flash 1214,
MiniMax M4 Highspeed, regional Alibaba Decisions changes and the December 14 ACP
pins already shipped. They are not repeated in this patch.

## OpenRouter lifecycle and Decisions

The [public chat inventory](https://openrouter.ai/api/v1/models) supplied
`expiration_date` for these IDs at 02:19 UTC. These are OpenRouter dates only.
The entries stay selectable as deprecated until separately confirmed removed.
No default, replacement model, price, access setting or model capability changes.

| Date | OpenRouter model IDs |
| --- | --- |
| 2026-12-28 | `google/gemini-3.1-flash-lite-preview`, `google/gemini-2.5-pro-preview` |
| 2027-01-08 | `anthropic/claude-opus-4.1` |
| 2027-01-14 | `openai/gpt-4.1-mini` |
| 2027-01-20 | `openai/gpt-audio`, `openai/gpt-audio-mini` |
| 2027-01-28 | `google/gemini-3.7-flash`, `google/gemini-3.6-flash` |
| 2027-02-09 | `openai/gpt-5`, `openai/gpt-5-nano` |

The [Decisions inventory](https://openrouter.ai/api/v1/models?output_modalities=decisions) and exact
[Drex Max v2](https://openrouter.ai/api/v1/models/nace-ai/drex-max-v2/endpoints)
and [Morph Prism](https://openrouter.ai/api/v1/models/morph/prism/endpoints)
records agree: one listed backend each, with text/image input and 262,144
context for Drex, text only and 16,384 context for Prism. Both are optional
Decisions models, not chat IDs, not replacements or defaults. No inference
request was made. The [Drex v1.5](https://openrouter.ai/api/v1/models/nace-ai/drex-v1.5/endpoints)
and [v2.0](https://openrouter.ai/api/v1/models/nace-ai/drex-v2.0/endpoints)
records still showed a backend with status 0; [Ling 3.0 Flash VL](https://openrouter.ai/api/v1/models/inclusionai/ling-3.0-flash-vl/endpoints)
still showed one with -5. These observations do not establish completed
retirement or account-level usability. Keep the preexisting warnings.
[Gemini Developer API Argon](https://aistudio.google.com/docs/changelog#12-01-2026)
has a provider-managed Carbon redirect on December 15, already documented in
Nexa. It does not apply to the Vertex or OpenRouter IDs in this patch.

## ACP

The [official registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
listed 46 agents (SHA-256 `4e254c866a3197671228b813fc892ac70a5d92ef006c0d8fa5c4b5533447c1a1`).
[Codex ACP v2.15.0](https://github.com/agentclientprotocol/codex-acp/releases/tag/v2.15.0)
matched its [npm metadata](https://registry.npmjs.org/@agentclientprotocol%2Fcodex-acp/2.15.0),
downloaded artifact integrity and internal package manifest. Only the catalog
pin changes; the native command, args and existing selected installation do not.
The registry [withdrew Agoragentic](https://github.com/agentclientprotocol/registry/pull/875),
not merely omitted it. Its bundled listing is retired and cannot relaunch via an
old registry selection. This does not erase saved setup data, uninstall software,
or change the explicit custom ACP path. No adapter was installed or run.

## Coverage

Baseline: 1,977 static records across 118 endpoint/operation projections;
12/12 anonymous inventories responded. The remaining 106 projections were
38 credential-gated, 61 without a supported public inventory for the operation,
six with other discovery mechanisms, and one local-runtime-only. Public counts:
OpenRouter chat 469, images 67, embeddings 43, STT 37, TTS 49, video 33, Decisions
49; Vercel chat 323, Qiniu 93, Friendli 5, ZenMux 178, Jina 30 across operations.
Counts include catalog rows, not successful model calls. Regional snapshots
were checked separately; no account-only, subscription, or local inventory
is inferred from these results. Extra OpenRouter limit/parameter differences
can reflect individual backends and router policy. No general capability change
is made from an aggregate field, empty endpoint list, or undated disappearance.

The supplemental HTTP pass covered 377 distinct non-OpenRouter documentation
references (311 HTTP 200, 63 HTTP 403, two HTTP 503, one network error) and 59
OpenRouter exact-model/endpoint URLs (all HTTP 200). HTTP success establishes
metadata reachability, not account or runtime support. Static validation after
the two Decisions rows passed on 1,979 records across the same 118 projections.

## December 16 follow-up on this draft

The 118-endpoint audit returned 12 anonymous inventories: OpenRouter chat,
image, embedding, speech, transcription, Decisions and video; Vercel chat,
Qiniu chat, Friendli chat, ZenMux chat and Jina embedding. It skipped 38
credential-gated projections, 61 without an operation catalog, six without a
supported discovery method and one requiring the local runtime. Public catalog
responses are not authenticated or paid inference tests. A supplemental
recheck of 81 official documentation, catalog and exact endpoint URLs returned
60 HTTP 200, five 401, nine 403 and seven 404. Documentation, runtime and
region-specific access remain distinct.

OpenRouter endpoint metadata on December 16 verified live-listed backends for
[Juice 1](https://openrouter.ai/api/v1/models/juice/juice-1/endpoints)
(32,000/28,800 context/output, text + image to text, no advertised tools),
[ScaleDown Toolcall Fast Free](https://openrouter.ai/api/v1/models/scaledown/toolcall-fast:free/endpoints)
(100,000/90,000, text with tools), and four exact Decisions IDs:
[Gemini Decision 2](https://openrouter.ai/api/v1/models/google/gemini-decision-2/endpoints),
[Liquid d1.3](https://openrouter.ai/api/v1/models/liquid/d1.3/endpoints),
[Nemotron 3.5 Decision 8B](https://openrouter.ai/api/v1/models/nvidia/nemotron-3.5-decision-8b/endpoints),
and its [free sibling](https://openrouter.ai/api/v1/models/nvidia/nemotron-3.5-decision-8b:free/endpoints).
All six are opt-in. Free and paid IDs remain distinct. No native Google
Decisions route was inferred from an aggregator. The chat test covers advertised
tool support and the Decisions test protects existing model order and default.

Drex v1.5, Drex v2.0 and Ling 3.0 Flash VL reached their advertised December 15
retirement date. In the December 16 check they disappeared from their operation
inventories and their exact endpoints return empty backend lists, unlike the
previous pre-cutoff check. Keep the exact rows as removed, without substitutes.
Drex Max and Drex Max Finance retain their separate December 19 deprecation.

Deferred: Qwen3.8 Flash Next had no ready backend (reported status -2);
Gemini Decision Latest had no exact endpoint. The DeepSeek Flash batch suffix,
Lyria audio output, background-removal operation, three new routed voice
entries and Vercel's new image/decision listings need their operation,
billing/request, and adapter contracts checked before adding presets.
PixVerse V7's native video API is documented, but Nexa has no native PixVerse
preset and the checked OpenRouter video inventory did not add V7. Local Sage
weights do not represent a provisioned local provider. No runtime was installed
or inference request made. No model defaults or installed configurations changed.
