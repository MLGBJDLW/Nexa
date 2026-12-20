# Model catalog and ACP check, December 20, 2026

Baseline: master `fff43885a59bb703cc9b6691f3b5e1f33395ef75`.
[Desktop 0.22.22](https://github.com/MLGBJDLW/Nexa/releases/tag/nexa-monorepo-v0.22.22)
and [Android 0.6.19](https://github.com/MLGBJDLW/Nexa/releases/tag/nexa-mobile-v0.6.19)
already include the catalog portion of #688. Its [CI](https://github.com/MLGBJDLW/Nexa/actions/runs/50536646845)
passed all 11 jobs. This check does not reopen that change or test an installed copy.

## Discovery coverage

At 02:56 UTC, static validation passed for all 121 endpoint projections and
2,089 model rows. All 12 anonymous inventory probes succeeded. Of the other
109 projections, 39 require credentials, 63 have no operation inventory
supported by this audit, six use another discovery path, and one needs a local
runtime. Projection counts include separate operations and regions, not unique
providers. Supplemental probes checked 123 public metadata, documentation and
protected inventory URLs: 99 HTTP 200, five 401, nine 403 and ten 404. These HTTP
results are not account or inference verification.

| Operation | Anonymous inventory counts |
| --- | --- |
| Text | OpenRouter 479, Vercel 324, Qiniu 93, Friendli 5, ZenMux 182 |
| Image | OpenRouter 69 |
| Embedding | OpenRouter 43, Jina 32 on its multi-operation endpoint |
| Speech recognition | OpenRouter 38 |
| Speech synthesis | OpenRouter 51 |
| Decisions | OpenRouter 56 |
| Video | OpenRouter 35 |

## Route decisions

- [INTELLECT-4 paid](https://openrouter.ai/api/v1/models/prime-intellect/intellect-4/endpoints)
  and [free](https://openrouter.ai/api/v1/models/prime-intellect/intellect-4:free/endpoints)
  each exposed one serving backend with a 131,072-token completion cap. Keep
  the two opt-in presets separate. No fallback or default change.
- [Muse Glimmer 1.5](https://openrouter.ai/api/v1/models/meta/muse-glimmer-1.5/endpoints)
  exposed DeepInfra and Inworld, both with the same advertised completion
  ceiling. Optional parameters differ between those backends. This does not
  establish a direct Nexa DeepInfra route or availability on any local runtime.
- [Drex Max](https://openrouter.ai/api/v1/models/nace-ai/drex-max/endpoints) and
  [Drex Max Finance](https://openrouter.ai/api/v1/models/nace-ai/drex-max-finance/endpoints)
  still return metadata but both list zero OpenRouter backends. Keep the
  released tombstones. DeepInfra's separate [lifecycle notice](https://status.deepinfra.com/models/drex-max-finance)
  and [public listing](https://api.deepinfra.com/models/list) retain old entries
  for reference with the replacement noted; OpenAI-compatible discovery omits
  them. No automatic migration to v2.
- The paid [Perplexity Decider Flash Latest](https://openrouter.ai/api/v1/model/~perplexity/pplx-decider-flash-latest)
  advisory is already labeled in the preset for December 28. The rolling alias
  and dated route return different routing metadata; the dated paid 1.2 still
  lists a backend, so do not treat this as an early shutdown, alter the existing
  default or collapse the independent free variants.
- Four unbundled published chat IDs are metadata-only in the inventory review,
  not verified serving endpoints. Missing free/TEE listings and heterogeneous
  gateway limits or optional parameters are not grounds for removal or a global
  model capability change. Subscription, custom and local models depend on the
  runtime or account; this run did not install adapters or issue inference.

## ACP release pins

The [official ACP directory](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
lists 46 agents. The app retains 45 directory IDs, plus Hermes and custom ACP.

- [OpenCode 2.6.5](https://github.com/anomalyco/opencode/releases/tag/v2.6.5):
  match both the canonical and compatibility entries to all eight publisher
  assets and publisher SHA-256 metadata; executable names and the `acp`
  argument are unchanged.
- [Qwen Code 0.30.8](https://github.com/QwenLM/qwen-code/releases/tag/v0.30.8):
  the [npm version metadata](https://registry.npmjs.org/@qwen-code/qwen-code/0.30.8)
  retains the `qwen` entrypoint and Node >=22 across the intended update. The
  preset keeps its launch arguments. Package integrity metadata is published.
- Retain the reviewed Auggie pin while launcher compatibility is unverified.
  Keep the retired legacy Kimi entry out of the picker. Listing in a registry
  does not imply an installed, authenticated or working local agent.

The catalog audit, registry fixtures and 77 desktop catalog/provider tests
passed locally. No agent package or archive was installed, executed or queried
for account entitlements by this check.
