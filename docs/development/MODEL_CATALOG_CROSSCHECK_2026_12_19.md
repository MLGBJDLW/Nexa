# Provider and model cross-check, December 19, 2026

This follow-up to [the December 18 review](MODEL_CATALOG_EVIDENCE_2026_12_18.md)
uses the reviewed #683 catalog as its baseline. It adds 46 operation and region
records, including one disabled direct-provider watchlist entry. Seven exact
chat IDs now have removal markers for old configurations. Defaults, credentials,
installed agents and embedding dimensions remain unchanged.

## Coverage

At 02:39 UTC, `node scripts/model-catalog-audit.mjs --live-public` validated
2,050 records across 118 endpoint projections. All 12 anonymous probes succeeded.

| Operation | Presets | Records | Public inventory counts |
| --- | ---: | ---: | --- |
| Chat | 41 | 1,398 | [OpenRouter](https://openrouter.ai/api/v1/models) 475, [Vercel](https://ai-gateway.vercel.sh/v1/models) 328, [Qiniu](https://api.qnaigc.com/v1/models) 93, [Friendli](https://api.friendli.ai/serverless/v1/models) 5, [ZenMux](https://zenmux.ai/api/v1/models) 181 |
| Image | 9 | 135 | [OpenRouter](https://openrouter.ai/api/v1/images/models) 69 |
| Embedding | 17 | 131 | [OpenRouter](https://openrouter.ai/api/v1/embeddings/models) 43, [Jina](https://api.jina.ai/v1/models) 30 across operations |
| Transcription | 21 | 102 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=transcription) 38 |
| Speech synthesis | 14 | 98 | [OpenRouter](https://openrouter.ai/api/v1/audio/speech/models) 51 |
| Decisions | 11 | 87 | [OpenRouter](https://openrouter.ai/api/v1/models?output_modalities=decisions&endpoints=/api/v1/decisions) 58 |
| Video | 5 | 99 | [OpenRouter](https://openrouter.ai/api/v1/videos/models) 35 |

Of the other 106 projections, 38 require credentials, 61 have no supported
operation inventory, six need another discovery method and one needs a local
runtime. A separate HTTP pass reached all 288 distinct non-OpenRouter documentation
links in the starting model and provider rows. Read-only discovery returned
nine visible Codex models and 27 enabled Copilot models in the tested environment.
All 14 bundled Nova IDs matched [Deepgram streaming metadata](https://api.deepgram.com/v1/models).
No inference, installation, paid generation or account-wide entitlement check ran.

## Route decisions

- [Helium](https://aistudio.google.com/docs/models/gemini-helium) and
  [Vertex](https://docs.cloud.google.com/gemini/platform/models/gemini/helium)
  expose five thinking levels, implicit caching and search. Vertex access is
  gated to eligible accounts in global and US locations. The chat adapters
  keep a 65,536-token generation segment. [Vercel](https://ai-gateway.vercel.sh/v1/models/google/gemini-helium)
  advertises the larger combined window. Smaller account limits still apply.
  OpenRouter's [old Hydrogen alias](https://openrouter.ai/api/v1/model/~google/gemini-hydrogen-latest)
  resolves to [Helium Latest](https://openrouter.ai/api/v1/model/~google/gemini-helium-latest).
  Its [five Helium endpoints](https://openrouter.ai/api/v1/models/google/gemini-helium/endpoints)
  all listed a 65,536-token maximum completion. The dated Hydrogen model stays available.
- [Gemini Live 1](https://aistudio.google.com/docs/models/gemini-live-1)
  supports the existing WebSocket and [asynchronous tools](https://aistudio.google.com/docs/live-api/tools).
  The Bidi protocol rejects model-role history. Prior turns travel as a separate
  JSON archive retaining their original roles, without starting a spoken response.
- DeepSeek Flash 1214 routing follows the exact [Alibaba](https://help.aliyun.com/zh/model-studio/deepseek-v4-1-flash),
  [Vanchin](https://docs.bailian.console.aliyun.com/zh/model-studio/deepseek-v4-1-flash-by-vanchin),
  [Token Plan](https://www.alibabacloud.com/help/en/model-studio/token-plan-product-updates),
  [Tencent mainland](https://cloud.tencent.com/document/product/1823/130051),
  [international](https://www-sg.tencentcloud.com/document/product/1300/78934),
  [MiniMax](https://platform.minimax.io/docs/guides/text-models-matrix),
  [Baseten](https://docs.baseten.co/inference/model-apis/reasoning) and
  [Verda](https://docs.verda.com/inference/models/deepseek-4-1-flash-1214/) contracts.
  The [mainland](https://cloud.tencent.com/document/product/1823/130060) and
  [international](https://www-sg.tencentcloud.com/document/product/1300/81315)
  Tencent plans also list Kimi K2.8 Preview and MiniMax M4 Highspeed.
  [Ark](https://console.volcengine.com/ark/region:cn-beijing/docs/model-list)
  serves the standard and Economy snapshots. Seed and Coze 2.2 Turbo use
  [encrypted continuation state](https://console.volcengine.com/ark/region:cn-beijing/docs/deep-thinking)
  and their own effort mapping.
- [Meta](https://dev.meta.ai/docs/muse-spark) withdrew both Spark Contributor
  variants on December 16. Their OpenRouter lookups also returned 404. The
  [Ember 1.1](https://dev.meta.ai/docs/muse-ember) and
  [Muse Image 2](https://dev.meta.ai/docs/muse-image) endpoints are opt-in.
  OpenRouter reports no serving providers since December 19 for
  [GLM 4.5](https://openrouter.ai/z-ai/glm-4.5), [GLM 4.5V](https://openrouter.ai/z-ai/glm-4.5v)
  or [GLM 5 Turbo](https://openrouter.ai/z-ai/glm-5-turbo). GLM 4.7 regained
  active status after its gateway expiration was withdrawn.
- [Kimi K3 TEE](https://openrouter.ai/api/v1/models/moonshotai/kimi-k3:tee/endpoints)
  and [Nex-IC](https://openrouter.ai/api/v1/models/nex-agi/nex-ic/endpoints)
  each listed one active endpoint. No attestation was performed.
  [Jev Preview](https://docs.typesafe.ai/models) now resolves to 1.16.0, with
  Latest still on 1.14.0. The gateway adds Celeris 1.1, Sage2, Guardian Latest
  and Gemini Decision Latest. The [Perplexity Flash alias](https://openrouter.ai/api/v1/model/~perplexity/pplx-decider-flash-latest)
  keeps its current recommendation and shows its December 28 expiry.
- [Recraft background removal](https://openrouter.ai/api/v1/images/models/recraft/remove-background/endpoints)
  requires one input image. The image adapter omits the text prompt for
  [image-only operations](https://openrouter.ai/docs/api/reference/images).
  The [Runway OpenAPI](https://docs.dev.runwayml.com/openapi.json) covers
  37 distinct IDs and 91 model-operation pairs on the three supported video
  endpoints. Seedance 2.6, Kling 4.5, PixVerse V7 and Muse Video 2 account
  for nine of those pairs. The existing adapter applies the [published
  billing rules](https://docs.dev.runwayml.com/guides/pricing/) and leaves
  the Muse price unavailable. OpenRouter uses its own Seedance 2.6 sizes.

## Remaining inventory differences

The report still detects drift. Three Claude Mythos 5 IDs and GPT-5.6 Cyber
listed no public OpenRouter backends. ERNIE Free, Particle Free and GLM 5.2
TEE remain absent without verified retirement dates. Gateway limits and
supported parameters can vary by backend. Mistral effort metadata conflicts
with Vercel's model descriptions. Keep the common settings documented in
the previous review. No account-specific model list is hard-coded.

The [ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
contained 46 IDs, including legacy Kimi on the existing retirement list.
Nexa bundles 45 directory entries plus Hermes and custom ACP. Nineteen pins
changed. Seven npm entries retained their package, executable and engine
contracts. Of 84 binary entries, 66 matched independent publisher digests,
including [Devin](https://static.devin.ai/cli/3000.17.20/manifest.json),
[GitLab Duo](https://gitlab.com/api/v4/projects/46519181/packages/81272337/package_files),
[Claude ACP](https://api.github.com/repos/agentclientprotocol/claude-agent-acp/releases/tags/v0.118.1)
and both [OpenCode IDs](https://api.github.com/repos/anomalyco/opencode/releases/tags/v2.6.4).
For Antigravity, Kiro and Muse Code, 18 publisher URLs responded to HEAD
and the pins use registry digests. Cursor lacks fresh digests. Auggie
changed its Node minimum and executable. Those two previous pins stay in place.
[Mistral Vibe](https://api.github.com/repos/mistralai/mistral-vibe/releases/tags/v3.2.4)
now lists Windows ARM64 and no Intel macOS archive for this version.
