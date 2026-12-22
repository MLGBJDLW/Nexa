# Model catalog check, 2026-12-22 UTC

Base: `17fe454aa01ea2e5016576318d59fc8d16ad3466` (desktop 0.22.23 / mobile 0.6.20). The five rows are opt-in; existing order, defaults, billing, fallback, and embedding semantics are unchanged. No model execution, agent install, or account entitlement validation.

## Text routes added

| Route | Evidence and scope |
| --- | --- |
| OpenRouter Claude Opus 5.6 and Sonnet 5.6 | [Opus exact inventory](https://openrouter.ai/api/v1/models/anthropic/claude-opus-5.6/endpoints) and [Sonnet exact inventory](https://openrouter.ai/api/v1/models/anthropic/claude-sonnet-5.6/endpoints): 4 and 5 listed backends respectively, all with 1,000,000 context and 128,000 max output. Only parameters common to the returned endpoints are recorded. Public discovery does not imply that a specific account can use every backend. |
| Vercel Claude Opus 5.6 and Sonnet 5.6 | [Launch](https://vercel.com/changelog/claude-opus-5-6-and-claude-sonnet-5-6-now-available-on-ai-gateway) and [live model inventory](https://ai-gateway.vercel.sh/v1/models): 1,000,000 / 128,000, text/image/PDF. Opus advertises US and no ZDR; Sonnet advertises EU and US. No retention override or fallback on refusal is configured. No batch aliases added. |
| Vercel SubQ Savant 1.5 | [Launch](https://vercel.com/changelog/subq-savant-1-5-now-available-on-ai-gateway) and exact row in the same live inventory: 4,194,304 shared context and maximum output (not additive); text/image, tool calling, structured output, reasoning always on, low/high/max. No default-effort guess. This is a paid route, not a replacement for another model. |

## Holds and lifecycle

- [Anthropic Opus 5.6](https://platform.claude.com/docs/en/models/opus-5-6/overview) and [Sonnet 5.6](https://platform.claude.com/docs/en/models/sonnet-5-6/overview) direct IDs are documented. The current Anthropic Messages adapter's exact model list and reasoning payload still need dedicated contract tests for the two 5.6 IDs. Direct, Vertex and Bedrock routes are not added by this patch. Anthropic also documents a separate Opus 5.6 retention requirement.
- [OpenRouter MAI-Transcribe 1.5](https://openrouter.ai/microsoft/mai-transcribe-1.5) already has the December 22 deprecation marker. The [exact endpoint](https://openrouter.ai/api/v1/models/microsoft/mai-transcribe-1.5/endpoints) still listed Azure during the check; no inference call was made and no tombstone or default change is justified yet.
- [Alibaba Cloud Model Studio](https://www.aliyun.com/notice/118997) announced a December 22 10:00 Beijing target for switching the unchanged `deepseek-v4.1-flash` alias to snapshot 1214 without changing price. The explicit snapshot is already listed in Nexa; exact account rollout was not verified. No automatic route switch.
- [Voxtral 3.1](https://docs.mistral.ai/resources/release-notes/2026-12-21-voxtral-3-1-audio-family) is a direct Public Preview. OpenRouter's TTS operation list shows Mini TTS 3.1, but its detailed speech catalog timed out; format/voice and native transport still need validation. The video list reports Mischief 2; exact generation parameters are not established here. Neither is promoted from list presence alone.
- Draft [#695](https://github.com/MLGBJDLW/Nexa/pull/695) already handles December 21 ACP pins and two other OpenRouter routes. No duplicate ACP, subscription or local changes; runtime and plan eligibility remain account-specific.

## Verification and coverage

- Static audit: 121 endpoint projections, 2,097 → 2,102 model projections, zero validation errors.
- Live CLI: 3/12 public operation inventories responded (OpenRouter embedding 43, TTS 52, video 36); nine timed out. A separate detailed OpenRouter speech probe also timed out. Independent browser reads verified exact OpenRouter routes and Vercel's public inventory (566 raw rows, before operation filtering). The CLI's unauthenticated remainder: 39 credential-gated, 63 operation discovery unsupported, 6 generic discovery unsupported, 1 requires local runtime.
- Static audit fixtures, six existing contract regressions and the route-specific assertions passed. Public inventory data is not an inference or end-to-end compatibility test.
