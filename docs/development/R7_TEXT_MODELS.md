# Text, reasoning, agent and decision model review

[Development and validation](README.md) · [Catalog maintenance](MODEL_CATALOG_MAINTENANCE.md)

Review date — December 29, 2026. The baseline is Nexa commit `75ae84c0e`.
The review covers 43 text endpoints with 1,669 saved and available records,
12 decision endpoints with 89 records, 47 external agent presets and two
subscription runtimes. These totals include region-specific projections,
compatibility aliases and records retained for older settings.

## What changed

- Kimi K3.2 Flash is now a documented pay-as-you-go model in both the
  [international catalog](https://platform.kimi.ai/docs/models.md) and
  [Chinese catalog](https://platform.kimi.com/docs/models.md). Fresh
  [pricing](https://platform.kimi.ai/docs/pricing/chat.md) and the
  [quickstart](https://platform.kimi.ai/docs/guide/kimi-k3-2-flash-quickstart.md)
  supersede a cached sales-only notice. Direct Moonshot keeps five
  [reasoning levels](https://platform.kimi.ai/docs/api/models-overview.md),
  a 1,048,576-token context and the same maximum output. Qiniu independently
  lists the route as available in its [public feed](https://api.qnaigc.com/v1/models)
  and publishes the [canonical name and alias](https://www.qiniu.com/ai/model/moonshotai/kimi-k3.2-flash).
  Qiniu reports zero for its output limit, so Nexa leaves that limit unknown.
  Both routes remain explicit choices.
- On OpenRouter, [Gemini 3.1 Flash Lite Preview](https://openrouter.ai/google/gemini-3.1-flash-lite-preview)
  and [Gemini 2.5 Pro Preview](https://openrouter.ai/google/gemini-2.5-pro-preview)
  passed their December 28 cutoff. Both cards report no current provider.
  The chat inventory, exact metadata and canonical endpoint requests all
  agree the routes are unavailable. Saved IDs remain readable.
- OpenRouter also removed the paid [Decider Flash V1.2](https://openrouter.ai/perplexity/pplx-decider-flash-v1.2)
  and [paid latest alias](https://openrouter.ai/api/v1/models/~perplexity/pplx-decider-flash-latest/endpoints)
  from the [decision inventory](https://openrouter.ai/api/v1/models?output_modalities=decisions&endpoints=/api/v1/decisions)
  after the same cutoff. Both exact metadata requests returned 404.
  The alias landing page still mentions V1.3, but the paid alias endpoint
  array was empty. No free route was substituted.
- [Ling 3.2 Flash](https://openrouter.ai/inclusionai/ling-3.2-flash)
  has a January 4, 2027 retirement notice. Its current route remains
  selectable with a warning. The free ID remains retired.
- OpenRouter's [Sonar](https://openrouter.ai/api/v1/models/perplexity/sonar/endpoints),
  [Sonar Reasoning Pro](https://openrouter.ai/api/v1/models/perplexity/sonar-reasoning-pro/endpoints)
  and [Sonar Deep Research](https://openrouter.ai/api/v1/models/perplexity/sonar-deep-research/endpoints)
  now advertise `structured_outputs` in both their model list and every
  returned serving endpoint. None of those descriptors adds tool calling or
  `response_format`. Sonar Pro keeps its independent configuration.
- Updated the ACP distribution pins for [MiniMax Code 0.9.3](https://registry.npmjs.org/@minimax-ai%2Fcode-acp/0.9.3),
  [Qoder 1.2.7](https://registry.npmjs.org/@qoder-ai%2Fqodercli/1.2.7)
  and [Qwen Code 0.34.0](https://registry.npmjs.org/@qwen-code%2Fqwen-code/0.34.0).
  Checked all three package identities, published binaries, integrity metadata
  and launch arguments against the ACP feed. Qwen's
  [release](https://github.com/QwenLM/qwen-code/releases/tag/v0.34.0)
  is dated December 29. The local Qwen command still uses `qwen --acp`.
  MiniMax Code requires Node 22.19 to below 23, or Node 24 to below 27.

## Evidence levels and exclusions

**A** means a public machine-readable inventory or exact distribution
record was read. **B** means an official reference, model card or release
notice was checked. **C** means verification was partial because of a
dynamic website, stale snapshot, unavailable page or runtime-only contract.
Grades apply to the listed decision. A row never certifies every model
on the endpoint. The public audit used no account keys. A separate read-only
check queried the signed-in subscription runtimes without sending prompts.

The direct URL audit covered 379 distinct documentation links on active
and legacy non-OpenRouter presets, plus OpenRouter route checks, registry
and package metadata, model indexes, SDK sources and lifecycle notices.
A successful HTTP response alone was insufficient to promote a route.
Dated evidence was retained when a newly retrieved page looked older
than the repository snapshot.

## Text and reasoning

The count includes retained entries. OpenRouter's public catalog returned
491 chat IDs, Vercel 280, Qiniu 96, Friendli 4 and ZenMux 185. The
presets are a reviewed subset with history. Runtime discovery can add
eligible models that are absent from the static list.

| Endpoint and primary reference | Records | Level | Decision |
| --- | ---: | :---: | --- |
| [github-copilot-api](https://docs.github.com/en/copilot/reference/ai-models/supported-models) | 0 | B | The account determines available models and usage. Keep discovery separate from CLI and ACP subscriptions. |
| [openai](https://developers.openai.com/api/docs/models) | 66 | B | Checked Responses model IDs, current capabilities and [deprecations](https://developers.openai.com/api/docs/deprecations/). Retain distinct Sol and Astra configurations and restricted access rules. |
| [openrouter](https://openrouter.ai/api/v1/models) | 618 | A | Applied the two preview retirements, Ling notice and three Sonar structured-output changes above. |
| [vercel-ai-gateway](https://ai-gateway.vercel.sh/v1/models) | 17 | A | All 17 reviewed IDs appeared. Keep 65,536 output tokens for Gemini Helium because the generic max_tokens field equals its entire context. |
| [qiniu-ai](https://api.qnaigc.com/v1/models) | 100 | A | Promoted the Kimi Flash entry and preserved the routed alias. Runtime availability still depends on credentials. |
| [anthropic](https://platform.claude.com/docs/en/about-claude/models/overview) | 30 | B | Cross-checked Claude [model lifetimes](https://platform.claude.com/docs/en/about-claude/model-deprecations) and the [SDK type list](https://raw.githubusercontent.com/anthropics/anthropic-sdk-python/main/src/anthropic/types/model_param.py). Preserve exact listed snapshots. |
| [vertex](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/4-hydrogen) | 17 | B | Retain Google publisher routing and its [independent lifecycle](https://docs.cloud.google.com/vertex-ai/generative-ai/docs/learn/model-versions). |
| [vertex-anthropic](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/partner-models/claude/opus-5-5) | 20 | B | Keep Google-managed Claude endpoints separate from native Anthropic model IDs. |
| [bedrock](https://docs.aws.amazon.com/bedrock/latest/userguide/model-card-anthropic-claude-opus-5-5.html) | 30 | B | Checked the [lifecycle reference](https://docs.aws.amazon.com/bedrock/latest/userguide/model-lifecycle.html). Region and inference profile are part of model identity. |
| [google](https://aistudio.google.com/docs/models) | 26 | B | [Argon](https://aistudio.google.com/docs/deprecations#gemini-4-deprecated-models) is unavailable to new projects. Existing projects keep the explicit ID with a warning because Google now routes it to Carbon. Vertex and OpenRouter have independent lifecycles. |
| [deepseek](https://api-docs.deepseek.com/quick_start/pricing/) | 4 | B | Pricing lists all four direct IDs. The December 25 [update](https://api-docs.deepseek.com/updates/) covers Search API functionality. Keep the December 14 Flash snapshot. |
| [xai](https://docs.grok.com/developers/models/grok-4.7) | 15 | B | Checked Grok 4.7 and its [model directory](https://docs.grok.com/developers/models). Realtime voice follows a separate transport. |
| [xiaomi-mimo](https://mimo.mi.com/models/en-US/mimo-v2.6-pro) | 5 | B | Keep the MiMo 2.6 Pro and Flash routes distinct from the higher-speed variant. |
| [meta-model-api](https://dev.meta.ai/docs/muse-spark) | 8 | B | Preserve documented Muse availability and the direct API namespace. |
| [minimax](https://platform.minimax.io/docs/api-reference/text-openai-api) | 13 | B | Keep the global text API and listed M4 family. Reviewed [release notes](https://platform.minimax.io/docs/release-notes/models). |
| [minimax-us](https://platform.minimax.io/docs/guides/text-models-matrix) | 2 | B | The US matrix lists M4 and M4 Highspeed. Other regional models stay out. |
| [mistral](https://docs.mistral.ai/models/) | 20 | C | The 1214 card and release note returned 404. Current [rate limits](https://docs.mistral.ai/inference/rate-limits) still list 1214, and the [1017 card](https://docs.mistral.ai/models/deepseek-v4-flash-1017) remains available. Keep both IDs pending a dated change. |
| [ollama](https://ollama.com/search?c=tools) | 35 | B | Published tool tags are candidates. The installed server determines names and usable context. |
| [strata](https://github.com/Niko1221/Strata/blob/main/docs/AI_REFERENCE.md) | 0 | B | The runtime provides OpenAI-compatible model discovery. No local model assumed. |
| [lmstudio](https://lmstudio.ai/docs/developer/openai-compat/models) | 0 | B | Keep runtime discovery for loaded or downloaded models. |
| [zhipu](https://docs.bigmodel.cn/cn/guide/models/glm-5.4) | 25 | B | Reviewed domestic GLM 5.4, 5.3 and Flash documentation. |
| [zhipu-intl](https://docs.z.ai/guides/llm/glm-5.4) | 10 | B | Preserve Z.ai international IDs and account enablement on this endpoint. |
| [moonshot](https://platform.kimi.ai/docs/guide/kimi-k3-2-flash-quickstart) | 23 | B | Promoted K3.2 Flash. Keep existing-user K2 deprecations until the end-of-December retirement is confirmed. |
| [siliconflow](https://www.siliconflow.cn/models) | 73 | B | Retain the mainland model namespace, current snapshots and published historical records. |
| [siliconflow-international](https://www.siliconflow.com/models/deepseek-v4-1-flash-1214) | 57 | B | Keep the exact international Flash 1214 route and regional capabilities. |
| [qwen-token-plan-cn](https://help.aliyun.com/zh/model-studio/token-plan-personal-overview) | 27 | B | Checked the Beijing plan roster. No ordinary DashScope IDs were imported into this plan. |
| [qwen-token-plan-global](https://www.alibabacloud.com/help/en/model-studio/token-plan-personal-overview) | 27 | B | Checked the Singapore plan separately. Quota and plan eligibility remain account-specific. |
| [qwen-cloud-intl](https://www.alibabacloud.com/help/en/model-studio/models) | 36 | B | Keep the Singapore workspace separate from the direct Beijing catalog, including Singapore-only Macaron routes. |
| [alibaba-model-studio](https://help.aliyun.com/zh/model-studio/qwen4-max) | 72 | B | Keep Beijing Qwen and direct-supply tool history rules. Check the [regional updates](https://help.aliyun.com/zh/model-studio/new-features) independently. |
| [doubao](https://ark.volcengine.com/region:cn-beijing/docs/latest-model) | 34 | B | Keep dated Seed model identifiers and account-bound Ark endpoints. |
| [yi](https://platform.lingyiwanwu.com/docs) | 4 | C | The platform landing page did not supply an API inventory. All four historical IDs stay retired. |
| [baichuan](https://platform.baichuan-ai.com/docs-v2/api) | 10 | C | The web shell lists operation groups. The [medical API](https://platform.baichuan-ai.com/docs/medical) documents a specialized endpoint. No new general chat ID established. |
| [baseten](https://www.baseten.co/resources/changelog/glm-54-available-on-baseten/) | 21 | B | The GLM 5.4 launch notice supports the existing published route. |
| [verda](https://docs.verda.com/inference/models/glm-5-4/) | 4 | B | Keep the documented hyphenated Verda model name. |
| [friendli](https://api.friendli.ai/serverless/v1/models) | 6 | A | Four IDs returned. [The December 28 deadline](MODEL_CATALOG_EVIDENCE_2026_12_29.md) passed and GLM 5.2 is now marked removed. The [DeepSeek 1214 card](https://friendli.ai/models/deepseek-ai/DeepSeek-V4.1-Flash-1214) has no such notice. |
| [zenmux](https://zenmux.ai/api/v1/models) | 13 | A | All 13 curated IDs returned. Preserve the known Helium output ceiling for the same reason as Vercel. |
| [tencent-tokenhub-cn](https://cloud.tencent.com/document/product/1823/130051) | 41 | C | The mainland table returned an empty body. No cross-region inference was made. |
| [tencent-tokenhub-cn-sg](https://cloud.tencent.com/document/product/1823/130051) | 39 | C | The mainland account’s Singapore endpoint uses its own route. The shared source did not return the table. |
| [tencent-tokenhub-intl](https://www-sg.tencentcloud.com/document/product/1300/80632) | 41 | B | Checked the December 25 international roster. Preserve independent snapshot IDs and region availability. |
| [tencent-token-plan-cn](https://cloud.tencent.com/document/product/1823/130060) | 26 | C | Direct access to the plan table returned an empty body. No plan-specific change confirmed. |
| [tencent-token-plan-intl](https://www-sg.tencentcloud.com/document/product/1300/81315) | 21 | B | Checked the separate international plan roster. The standard TokenHub catalog cannot expand it. |
| [ark-coding-plan](https://docs.volcengine.com/docs/ark/coding-plan-personal-plan-overview?lang=zh) | 16 | B | Kept the plan-specific routing alias and documented limited-plan roster. |
| [ark-agent-plan](https://docs.volcengine.com/docs/ark/agent-plan-personal-plan-overview?lang=zh) | 17 | B | Checked the plan overview and the [account inventory API](https://docs.volcengine.com/docs/ark/list-ark-agent-plan-model-api?lang=zh). No authenticated request was made. |

Five OpenRouter text candidates remained unserved at the exact endpoint
lookup. The three Claude Mythos rows and two GPT Cyber rows therefore
stay outside the picker. The absent Baidu free preview and Moonshot and GLM
TEE variants lack a confirmed retirement notice. The old Hydrogen alias
still [resolves to Helium](https://openrouter.ai/api/v1/model/~google/gemini-hydrogen-latest).
The compatibility mapping stays intact. Backend-specific limits and
parameter differences remain visible in the audit.

## Decisions

| Endpoint and primary reference | Records | Level | Decision |
| --- | ---: | :---: | --- |
| [typesafe](https://docs.typesafe.ai/models) | 5 | B | The stable alias maps to Jev 1.14 and the preview to 1.16. The 24-month support policy on 1.16 does not change those aliases. |
| [openai](https://developers.openai.com/api/docs/guides/decisions) | 1 | B | Keep the dedicated Decisions operation for GPT-6 Luna. |
| [jina](https://docs.jina.ai/) | 1 | B | Retain the Jina Decision v1 API. A mixed-operation inventory is insufficient to infer text chat compatibility. |
| [openrouter](https://openrouter.ai/api/v1/models?output_modalities=decisions&endpoints=/api/v1/decisions) | 69 | A | 53 decisions were advertised. Retired the two dated paid Flash entries only. The NVIDIA free 8B omission needs a dated notice before removal. |
| [siliconflow-cn](https://docs.siliconflow.cn/docs/api/systemone-post) | 2 | B | Retain Kev-4b and SemIf on the mainland decision route. |
| [siliconflow-international](https://docs.siliconflow.com/en/api-reference/systemone/create-systemone) | 1 | B | Keep the international Kev-4B spelling. The mainland SemIf entry remains separate. |
| [alibaba-model-studio-cn](https://help.aliyun.com/zh/model-studio/decision-model-api) | 3 | B | Bind the workspace to cn-beijing. Keep the stable decision-model route explicit and preserve preview history. |
| [alibaba-model-studio-intl](https://help.aliyun.com/zh/model-studio/decision-model-api) | 3 | B | Bind the workspace to ap-southeast-1. Keep the stable decision-model route explicit and preserve preview history. |
| [alibaba-model-studio-us](https://www.alibabacloud.com/help/en/model-studio/decision-model-api) | 1 | B | Bind the workspace to us-east-1. Keep the stable decision-model route explicit. |
| [alibaba-model-studio-de](https://www.alibabacloud.com/help/en/model-studio/decision-model-api) | 1 | B | Bind the workspace to eu-central-1. Keep the stable decision-model route explicit. |
| [alibaba-model-studio-jp](https://www.alibabacloud.com/help/en/model-studio/decision-model-api) | 1 | B | Bind the workspace to ap-northeast-1. Keep the stable decision-model route explicit. |
| [alibaba-model-studio-hk](https://www.alibabacloud.com/help/en/model-studio/decision-model-api) | 1 | B | Bind the workspace to cn-hongkong. Keep the stable decision-model route explicit. |

## Subscriptions and external agents

| Runtime and primary reference | Level | Decision |
| --- | :---: | --- |
| [GitHub Copilot](https://docs.github.com/en/copilot/concepts/agents/about-copilot-cli) | B | Read models through the authenticated Copilot runtime. The [published CLI](https://registry.npmjs.org/@github%2Fcopilot/latest) was 1.0.129 and the [SDK](https://registry.npmjs.org/@github%2Fcopilot-sdk/latest) was 1.0.34. An SDK version does not establish account entitlement. |
| [ChatGPT and Codex](https://developers.openai.com/codex/models/) | B | The [published CLI](https://registry.npmjs.org/@openai%2Fcodex/latest) was 0.180.0. Preserve the selected account's runtime catalog, including model-specific reasoning options. |

Compared the [official ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
with all 45 bundled registry rows. Each version now matches the reviewed
feed. The 46th registry record is the retired Kimi CLI. It stays excluded
in favor of the existing Kimi Code adapter. Hermes and custom ACP use
locally configured executables. The registry supplies adapter versions.
Model lists come from the authenticated runtime. No adapter was installed,
updated on disk or executed by this audit.

| Agent and publisher reference | Adapter version | Local launch | Level | Review |
| --- | --- | --- | :---: | --- |
| [Amp](https://github.com/tao12345666333/amp-acp) | 0.14.0 | `amp-acp` | A | Registry version retained. |
| [Google Antigravity](https://antigravity.google/docs/ide/extensions) | 1.6.2 | `antigravity` | A | Registry version retained. |
| [Auggie](https://www.augmentcode.com/) | 1.3.1 | `auggie` | A | Registry version retained. |
| [Autohand Code](https://github.com/autohandai/code-cli/blob/main/docs/guides/ACP.md) | 0.9.16 | `autohand` | A | Registry version retained. |
| [Bob](https://bob.ibm.com) | 2.2.0 | `npx` | A | Registry version retained. |
| [Claude Code (ACP)](https://github.com/agentclientprotocol/claude-agent-acp) | 0.120.1 | `claude-agent-acp` | A | Registry version retained. |
| [Cline](https://cline.bot/cli) | 3.0.77 | `npx` | A | Registry version retained. |
| [Codebuddy Code](https://www.codebuddy.cn/cli/) | 2.192.0 | `npx` | A | Registry version retained. |
| [Codex CLI (ACP)](https://github.com/agentclientprotocol/codex-acp) | 2.18.0 | `codex-acp` | A | Registry version retained. |
| [Cortex Code](https://docs.snowflake.com/en/user-guide/cortex-code/cortex-code) | 1.0.73 | `cortex` | A | Registry version retained. |
| [Corust Agent](https://corust.ai/) | 0.6.0 | `corust-agent-acp` | A | Registry version retained. Publisher page timed out. |
| [crow-cli](https://crow-ai.dev) | 0.1.56 | `crow-cli` | A | Registry version retained. |
| [Cursor](https://cursor.com/docs/cli/acp) | 2026.12.23 | `cursor-agent` | A | Registry version retained. |
| [DeepAgents](https://docs.langchain.com/oss/javascript/deepagents/overview) | 0.1.7 | `npx` | A | Registry version retained. |
| [Devin](https://docs.devin.ai/cli) | 3000.18.13 | `devin` | A | Registry version retained. Publisher page timed out. |
| [DimCode](https://dimagent.cn/) | 0.5.50 | `npx` | A | Registry version retained. |
| [Dirac](https://dirac.run) | 0.6.9 | `npx` | A | Registry version retained. |
| [Factory Droid](https://factory.ai/product/cli) | 1.42.0 | `npx` | A | Registry version retained. |
| [fast-agent](https://fast-agent.ai) | 0.10.66 | `uvx` | A | Registry version retained. |
| [Gemini CLI](https://geminicli.com) | 0.74.1 | `gemini` | A | Registry version retained. |
| [GitHub Copilot CLI (ACP)](https://github.com/features/copilot/cli/) | 1.0.129 | `copilot` | A | Registry version retained. |
| [GitLab Duo](https://docs.gitlab.com/user/gitlab_duo_cli/use/#use-the-gitlab-duo-cli-in-an-acp-client) | 10.11.0 | `duo-linux-x64` | A | Registry version retained. |
| [GLM Agent](https://github.com/stefandevo/glm-acp-agent) | 1.21.1 | `npx` | A | Registry version retained. |
| [Goose](https://block.github.io/goose/) | 1.64.0 | `goose` | A | Registry version retained. |
| [Grok Build](https://x.ai/cli) | 1.0.122 | `npx` | A | Registry version retained. Publisher page returned HTTP 403. |
| [Harn](https://harnlang.com) | 0.10.205 | `harn` | A | Registry version retained. |
| [Junie](https://junie.jetbrains.com) | 4327.12.0 | `junie` | A | Registry version retained. |
| [Kilo](https://kilo.ai/) | 7.8.32 | `npx` | A | Registry version retained. |
| [Kimchi](https://kimchi.dev) | 1.70.1 | `kimchi` | A | Registry version retained. |
| [Kimi Code](https://moonshotai.github.io/kimi-code/) | 2.11.1 | `npx` | A | Registry version retained. |
| [Kiro CLI](https://kiro.dev/docs/cli/acp/) | 3.14.0 | `kiro-cli` | A | Registry version retained. |
| [MiniMax Code](https://agent.minimax.io) | 0.9.3 | `npx` | A | Updated from 0.9.2 with the acp subcommand. |
| [Minion Code](https://github.com/femto/minion-code) | 0.1.44 | `uvx` | A | Registry version retained. |
| [Mistral Vibe](https://mistral.ai/products/vibe) | 3.2.8 | `vibe-acp` | A | Registry version retained. |
| [Muse Code](https://dev.meta.ai/docs/muse-code) | 1.5.5 | `muse` | A | Registry version retained. |
| [Nova](https://www.compassap.ai/portfolio/nova.html) | 1.1.71 | `npx` | A | Registry version retained. |
| [OpenCode](https://opencode.ai) | 2.6.7 | `opencode` | A | Registry version retained. |
| [OpenCode V2](https://opencode.ai) | 2.6.7 | `opencode` | A | Registry version retained. |
| [pi ACP](https://github.com/svkozak/pi-acp) | 0.0.36 | `npx` | A | Registry version retained. |
| [Poolside](https://poolside.ai) | 1.0.16 | `pool-linux-amd64` | A | Registry version retained. |
| [Qoder CLI](https://qoder.com) | 1.2.7 | `npx` | A | Updated from 1.2.6 with the --acp flag. |
| [Qwen Code](https://qwenlm.github.io/qwen-code-docs/en/users/overview) | 0.34.0 | `qwen` | A | Updated from 0.33.1. Retained the installed CLI. |
| [siGit Code](https://github.com/getsigit/sigit) | 1.7.13 | `npx` | A | Registry version retained. |
| [Stakpak](https://stakpak.dev) | 0.3.88 | `stakpak` | A | Registry version retained. |
| [VT Code](https://github.com/vinhnx/VTCode/blob/main/docs/guides/zed-acp.md) | 0.96.14 | `vtcode` | A | Registry version retained. |
| [Hermes Agent](https://hermes-agent.nousresearch.com/docs/user-guide/features/acp/) | Local | `hermes` | B | Runtime discovery only. |
| [Custom ACP agent](https://agentclientprotocol.com/overview/agents) | Local | User-selected | B | Runtime discovery only. |

## Reproduce the checks

Use a clean environment without catalog credentials for the public audit.
The saved model counts and service inventories may change between runs.

```powershell
node scripts/model-catalog-audit.mjs --live-public --output target/r7-text/after
node --test scripts/model-catalog-audit.test.mjs apps/desktop/scripts/provider-operations.test.mjs apps/desktop/scripts/provider-picker.test.mjs apps/desktop/scripts/provider-lifecycle.test.mjs apps/desktop/scripts/provider-routing.test.mjs apps/desktop/scripts/subscription-model-catalog.test.mjs
```

The [post-change public audit](../../eval/provider-review-2026-12-29.json)
returned all fourteen configured operation inventories.
The six text and decision inventories had no remaining lifecycle,
expiration or capability changes. The audit still reports unverified
candidates and variations in parameter support and output limits. All
76 focused catalog and subscription tests passed.
