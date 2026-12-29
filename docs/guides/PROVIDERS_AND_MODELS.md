# Models and providers

[Documentation](../README.md) / [Category overview](README.md)

To use GLM-5.4, add a connection in **Settings → AI Providers** on desktop or
**Model connections** on Android. Choose **Zhipu (GLM)** for mainland China or
**Z.ai (International)** for the international Model API, enter a key from that
region and select `glm-5.4`. Both direct connections accept images and inline
PDF, DOCX and PPTX documents. Existing GLM-5.3 selections remain available.
[Z.AI migration guide](https://docs.z.ai/guides/overview/migrate-to-glm-new)

For **Alibaba Cloud Model Studio in Beijing**, activate the Zhipu service in
the Model Studio console, add the Beijing connection, then select
`ZHIPU/GLM-5.4`. Use the Beijing workspace's API key. Alibaba recommends
`https://{WorkspaceId}.cn-beijing.maas.aliyuncs.com/compatible-mode/v1` and
also supports the existing Beijing DashScope endpoint. This service offers
multi-image input, streaming tool calls and low, high or max reasoning effort.
Its context window is 1,048,576 tokens, with up to 131,072 output tokens.
It also lists `ZHIPU/GLM-5.3-FlashX` and `ZHIPU/GLM-5.3-Flash`.
[Beijing Zhipu activation and API guide](https://help.aliyun.com/zh/model-studio/glm-zhipu) · [Beijing model limits](https://help.aliyun.com/zh/model-studio/glm-5-4-by-zhipu)

For a gateway account, select `z-ai/glm-5.4` on **OpenRouter**, **Qiniu AI** or
**ZenMux**, or `zai/glm-5.4` on **Vercel AI Gateway**. **Baseten** and
**Friendli Model APIs** use `zai-org/GLM-5.4`. **Verda Inference** uses
`glm-5-4`. Each service sets its own output limit.
[Gateway limits and model IDs](../development/MODEL_CATALOG_EVIDENCE_2026_12_02.md#glm-54-public-api-rollout)

Qiniu uses the same endpoint for pay-as-you-go and Token Plan. Enter the key
for the billing account you intend to use. The subscription console lists
the models included in that plan. [Qiniu subscription access](https://www.qiniu.com/ai/tokenplan) · [Qiniu model card](https://www.qiniu.com/ai/model/z-ai/glm-5.4)

With **Tencent TokenHub**, choose your account's billing site and serving region.
The mainland site serves Guangzhou and Singapore. The international preset uses
Singapore. The **Tencent Token Plan**, **Volcengine Ark Coding Plan** and **Ark
Agent Plan** presets take their own subscription keys for interactive AI tools.
All of these presets use `glm-5.4`. [Tencent Chat API](https://cloud.tencent.com/document/product/1823/130079) · [Tencent Token Plan](https://cloud.tencent.com/document/product/1823/130060) · [Ark Coding Plan](https://docs.volcengine.com/docs/ark/coding-plan-personal-ai-other-tools?lang=zh) · [Ark Agent Plan](https://docs.volcengine.com/docs/ark/agent-plan-personal-model-release?lang=zh)

To use an Alibaba **Qoder** subscription, add the Qoder agent and select the
model offered by your signed-in account. Alibaba Cloud Model Studio lists
models separately for each API workspace and region. Refresh that connection's
model list to see which IDs its regional catalog advertises. The console
shows whether the workspace has inference permission for each model. Enter your workspace's
`/compatible-mode/v1` base URL for Beijing, Singapore, Hong Kong, Tokyo or
Frankfurt, or the regional DashScope endpoint for Virginia. Nexa uses the
same host and key to read the paginated model list and preserves the returned
model IDs, including their case. [Qoder launch announcement](https://www.sina.cn/news/detail/5368477856826133.html) · [Model Studio discovery](https://help.aliyun.com/zh/model-studio/list-models) · [Workspace inference permissions](https://help.aliyun.com/zh/model-studio/list-model-permissions)

The catalog keeps provider-specific lifecycle and capability evidence. The latest
update adds Vertex AI and Bedrock connections, Jev 1.14 and the reviewed
OpenRouter Decisions models, Meta Muse Image generation and raster Recraft
Styles models. OpenAI's announced future retirements remain selectable with
`deprecated` metadata; retired entries stay out of active choices. Public
OpenRouter audits cover text, embeddings, images and decisions separately.
Anthropic discovery and health checks read authenticated `/v1/models` pages;
failure uses the curated fallback without claiming live discovery succeeded.

The current catalog also includes Mistral-hosted GLM 5.3 Flash, the paid
OpenRouter MiniMax M3.1 Flash route, and Qwen Audio 3.1 TTS Plus on the existing
speech transport. Flash TTS accepts the documented Beijing and Singapore
endpoints; Plus keeps its own voice list. The OpenRouter MiniMax free route
currently has no serving endpoints and stays as an unavailable historical ID,
with no automatic replacement by a paid model. Public catalogs and documentation
establish route metadata, not account entitlement or successful inference.

The November 6 review adds OpenRouter [Ling 3.0 Tiny](https://openrouter.ai/inclusionai/ling-3.0-tiny)
and [Auto Code](https://openrouter.ai/openrouter/auto-code) on the existing chat
transport. Auto Code chooses an upstream model; its catalog context is the
router's upper bound and its price depends on the selected route. Gemini Omni
1.1/1.2 Flash use the [OpenRouter video catalog](https://openrouter.ai/api/v1/videos/models)
for text, first-frame and first/last-frame generation; video editing is not
advertised by these entries. Four old MiniMax router IDs now have no serving
endpoints and remain historical unavailable choices, without changing saved IDs
or silently selecting a paid replacement.

OpenRouter also lists text output and the chat completions endpoint for both
Gemini Omni Flash IDs. Select them in Chat for text replies, or in Video to
generate a clip. Together Tev1 4B Experimental is available in Structured
decisions through OpenRouter's Together adapter. It accepts typed decision
questions. Clairic uses the separate Extractions transport.
[OpenRouter text routes](https://openrouter.ai/api/v1/models?output_modalities=text)
and [Decisions adapter reference](https://openrouter.ai/docs/guides/community/multimodal-decisions).

OpenRouter's announced shutdown dates are shown on 14 chat selections, including
the Mercury family (November 8) and Seed 2.0 Code (November 11). The NVIDIA
Nemotron 3.5 Content Safety free route has no serving endpoints. Existing
selections keep their identifiers, including the free suffix. The direct Yi API
has closed, and historical Yi connections remain identifiable.
[OpenRouter model lifecycles](https://openrouter.ai/api/v1/models),
[NVIDIA free route](https://openrouter.ai/api/v1/models/nvidia/nemotron-3.5-content-safety:free/endpoints)
and [Yi service announcement](https://platform.lingyiwanwu.com/assets/).

For text indexing, Jina offers [Omni v5.1 Small and Nano](https://jina.ai/embeddings/)
alongside the earlier Omni, text, CLIP and code models. Small supports 32 to
1,024 dimensions and Nano supports 32 to 768. Changing models or dimensions
requires rebuilding the index. Nexa keeps the selected model ID in settings and
uses the bare ID required by the [Jina API](https://api.jina.ai/openapi.json).
Code retrieval sends distinct query and passage tasks. CLIP v2 sets a task
only for queries. Fixed-size models use the provider's native dimensions.

The November 7 audit validates 92 endpoints and 1,307 model projections and
checks six public catalogs. OpenRouter's paid and free LFM3-1.7B routes use the
existing chat adapter, with 262,144 context tokens, an 8,192 output limit,
mandatory reasoning and tool/structured-output support. The LFM2.5 chat and
embedding routes remain deprecated until November 13; NVIDIA's older free
embedding route retires November 16. The Llama 3.2 1B/3B shutdown date moved to
November 20. Saved IDs and free/paid identities remain unchanged.
[OpenRouter text catalog](https://openrouter.ai/api/v1/models) and
[embedding catalog](https://openrouter.ai/api/v1/embeddings/models).
Authenticated catalogs and paid inference were not exercised.

Parallel Decisions Fast's free OpenRouter route accepts text/JSON state through
the existing Decisions adapter. Per-question refusals remain explicit outcomes,
and source annotations are retained in tool results; neither authorizes an action.
[Parallel integration contract](https://parallel.ai/articles/parallel-decisions-openrouter).

The November 13 audit covers all 92 endpoint projections across the seven shared
catalogs and checks six public inventories. New routes include native, Vertex and
OpenRouter Gemini 4 Hydrogen; Vertex Gemini 4 Carbon and Claude Fable 5.2;
Bedrock Fable/Mythos 5.2; Inkling 2 Small; Particle 1 free; Seedream 5.5; and
Perplexity Decider V1.3 free. Enterprise and application-only models retain
their access requirements. Hydrogen uses its native `xhigh` thinking level and
implicit-cache contract; other Gemini 4 models retain their own supported levels.
SiliconFlow's retired `Pro/zai-org/GLM-5.1` remains a historical identifier but is
hidden from new choices. Saved selections, custom models and free/paid identities
are preserved. Authenticated catalogs and paid inference require credentials and
were not exercised by the public audit.
[Hydrogen model contract](https://aistudio.google.com/docs/models/gemini-4-hydrogen.md),
[OpenRouter inventories](https://openrouter.ai/api/v1/models), and
[SiliconFlow lifecycle notices](https://docs.siliconflow.cn/docs/release-notes/overview).

The November 14 review adds Ling 3.2 Flash (free) to Chat, Recraft V4.1 Flash V2
and HY-World 2.1 Panorama to Images, and the paid Parallel Decisions Fast route
to Structured decisions. The previous free Parallel route and three LFM2.5
chat and embedding routes have no serving endpoints. Their saved IDs remain
identifiable. The shared catalog validator also checks for replacements that
have themselves retired. [OpenRouter model inventory](https://openrouter.ai/api/v1/models),
[image endpoints](https://openrouter.ai/api/v1/images/models) and
[Decisions endpoints](https://openrouter.ai/api/v1/models?endpoints=/api/alpha/decisions).

Bedrock connections can select GPT-6.1 Terra in US or global profiles and
Kimi K3.1 Pro Highspeed in US, India or global profiles. Nexa preserves prior
tool calls while omitting reasoning blocks that Kimi's Converse endpoint rejects.
Meta connections include Muse Spark 1.1 and 1.2 and the separately selectable
1.2 and 1.3 Contributor variants. Meta may use content sent to a Contributor
model for training. These variants expose thinking levels through `xhigh`.
[AWS Terra](https://docs.aws.amazon.com/bedrock/latest/userguide/model-card-openai-gpt-6-1-terra.html),
[AWS Kimi](https://docs.aws.amazon.com/bedrock/latest/userguide/model-card-moonshot-ai-kimi-k3-1-highspeed.html)
and [Meta Muse Spark](https://dev.meta.ai/docs/muse-spark).

## Usage statistics

Settings → AI Usage shows a daily contribution heatmap for the past 365 days.
Provider, model and operation filters apply to it; the date range controls the
summary metrics and breakdown below. The separate horizontal trend is removed.
The heatmap divides the observed range within the filtered year into up to six
shades, splitting the widest occupied intervals first on a square-root scale.
Equal totals share a shade. Select a day to see its exact token or request count. Token
counts use the canonical provider total.

The breakdown can group by provider or compare a model across providers. Public
vendor prefixes and Anthropic version punctuation are normalized for comparison,
while dated versions, private namespaces and route suffixes remain distinct.
Requests, tokens, exports and selected-range deletion use the same exact set of
underlying model IDs. Expand a row for cache, success, cost and per-request detail;
search narrows the displayed breakdown without changing the accounting filters.
Filter choices remain available after a selection returns no records.

## Connection and model identity

Gemini Argon uses native thinking levels and preserves the exact request across
`CONTINUATION` hops through the top-level `continuationToken`. A hop can contain
only thinking. Usage snapshots are cumulative inside a hop and additive across
hops; context occupancy is kept separate from repeated billed input. The adapter
does not replay checkpoint tokens after an uncertain transport failure or raise
the caller's output budget on `MAX_TOKENS`. Synchronous GenerateContent requests
are capped at the documented 32,768-token initial-request limit; streaming keeps
the supported 65,536-token limit. Sampling controls unsupported by Argon are
omitted, and cancellation drops the current hop and prevents the next one.

Nexa separates a saved connection, a selected model, and the capabilities of the
exact endpoint behind that connection. Model names alone do not authorize a
protocol, context limit, reasoning control, or credential route.

## Choose a connection

For a model running on another computer or in the cloud, open **Settings →
AI Providers → Add Provider**, select its server type and enter the address
reachable from the device running Nexa. Include any reverse proxy prefix and
the instance's API key if authentication is enabled. Use **Refresh models** and
select the served ID. The same model alias can have a different window on each
connection.

- **Ollama** accepts a base URL such as `http://inference.lan:11434` or
  `https://models.example.org/team/ollama`. After a successful refresh, the
  chat picker lists installed chat models and retains the saved selection.
  Nexa reads vision and tool support from `/api/tags` when available and
  requests detailed thinking controls only for the selected model.
  It uses the loaded model's `context_length` from `/api/ps` or the
  `serving_context_length` reported by `/api/show`. If allocation depends on
  loading the model, starting a chat can preload it and read the actual
  window before sending history. Older servers can report a configured
  `num_ctx` when they omit the serving limit.
  [Running models](https://docs.ollama.com/api/ps) · [Model details](https://docs.ollama.com/api-reference/show-model-details)
- **Strata** accepts an OpenAI-compatible base URL such as
  `https://models.example.org/team/strata/v1`. Nexa uses the model list and
  the matching loaded instance's health data, including server-declared aliases.
  [Strata API reference](https://github.com/Niko1221/Strata/blob/main/docs/AI_REFERENCE.md)
- **LM Studio** uses the active instance configuration from its native model
  list. When several instances serve one model key, Nexa uses the smallest
  reported allocation for requests addressed to the shared key.
  [LM Studio model list](https://lmstudio.ai/docs/developer/rest/list)
- **MiniMax US** is an optional pay-as-you-go connection for `MiniMax-M4` and
  `MiniMax-M4-Highspeed`. It sends Chat Completions to
  `https://api-us.minimax.io/v1` using a separately configured key. Existing
  global connections and their media credentials stay on the original host.
  [MiniMax US hosting](https://platform.minimax.io/docs/guides/text-models-matrix)
- **xAI** accepts both `https://api.x.ai/v1` and `https://api.grok.com/v1`
  for Grok chat. Choose the base URL for your connection. Each host has its
  own credential binding, even though both use the same model list.
  [Grok inference API](https://docs.grok.com/developers/rest-api-reference/inference)
- **Custom OpenAI-compatible servers** can publish limits such as
  `context_length` or `max_model_len` on the selected `/v1/models` entry.
  These checks also work with private model names such as `team/assistant`.

If the server omits its allocation, open **Context & compaction → Custom** in
chat and enter the window configured on that instance, in tokens. This sets
Nexa's budget for that endpoint and model. If the server later reports a
smaller allocation, the smaller window takes effect. Nexa reserves room for
the reply and triggers the conversation's selected compaction or history-fork
mode against the remaining input budget.

The chat reasoning menu shows the levels reported for the selected model.
With **Provider default**, the service chooses its own setting. If a self-hosted
service accepts an undocumented setting, enter its exact value in **Context &
compaction**. Ollama accepts a supported level or a boolean (`true` or
`false`). OpenAI-compatible services use `reasoning_effort`. Returned thinking
content and token counts depend on what the service actually includes in the
response. [Ollama thinking](https://docs.ollama.com/capabilities/thinking)

**GitHub Copilot API** is available in API models, separately from the SDK and ACP
external agents. It accepts a Copilot-enabled GitHub account token or an explicit
import from `gh auth login`. Refresh models after importing: available IDs, tools,
vision, reasoning levels and context limits come from the current account.
The saved token uses the normal encrypted provider credential store. Requests use
official Copilot HTTPS endpoints; arbitrary gateways are not accepted for this
credential type. Nexa owns execution, history and compaction for this direct entry.
See [External agents and subscriptions](SUBSCRIPTION_AGENTS.md) for ownership and
the distinction between readable summaries and opaque reasoning state.

The chat toolbar separates the provider icon, model, and reasoning controls.
Choose a provider to restore that connection's saved model and reasoning settings;
choose the model label to browse only its models. Subscription and ACP catalogs
still determine which saved choices are currently available.

Open the reasoning control and choose the lightning button to select a speed for
the current conversation. Available speeds depend on the connection and model.
OpenAI Fast and Ultrafast use the API service tier. Claude Fast uses the Messages
speed parameter. ChatGPT subscriptions use the speeds returned by the signed-in
Codex account. Premium speeds may cost more. Choosing Default restores the
provider or account setting. [OpenAI Fast](https://developers.openai.com/api/docs/guides/fast-mode),
[OpenAI Ultrafast](https://developers.openai.com/api/docs/guides/ultrafast-mode),
[Claude Fast](https://platform.claude.com/docs/en/build-with-claude/fast-mode).

On Alibaba Token Plan, choose the Beijing or Singapore connection for your
subscription and select Qwen4 Max. Both regions support the production
`qwen4-max` ID, text and visual input, tool calling and the Low, High and XHigh
reasoning settings. The two plan connections retain their own credentials.
[Token Plan for Beijing](https://help.aliyun.com/zh/model-studio/token-plan-personal-overview),
[Token Plan for Singapore](https://www.alibabacloud.com/help/en/model-studio/token-plan-personal-overview),
[Qwen4 Max](https://help.aliyun.com/zh/model-studio/qwen4-max).

### GPT-6.3 Astra and Persistent mode

Select **GPT-6.3 Astra** in the chat model picker, then open **Reasoning
Effort** and select **Persistent** to give a single task up to 24 hours.
This beta mode can spend significantly more tokens. Stop the task in chat when
you have enough information. Tool approvals, explicit budgets and configured
timeouts still apply. Keep the host running and connected. Closing the host
or losing its connection can interrupt the task.

With a direct OpenAI connection, Nexa sends the hosted clock and a deadline
through the Responses API. It omits fixed effort and keeps `store: false`.
For ordinary work, choose Low, Medium, High, XHigh or Max. Nexus mode alone
does not opt into Persistent. Astra supports Fast on this route.
[OpenAI model card](https://developers.openai.com/api/docs/models/gpt-6.3-astra)
and [Persistent reasoning guide](https://developers.openai.com/api/docs/guides/persistent-reasoning).

For a ChatGPT subscription, the signed-in Codex runtime supplies the available
reasoning levels and speeds. Refresh its models after updating the runtime.
Gateway models have their own options. A matching model name alone does not
enable OpenAI's hosted clock on a gateway.

### October 24, 2026 additions

- Direct Moonshot `kimi-k3.1-pro` and `kimi-k3.1-pro-highspeed` use
  `max_completion_tokens`, always-on reasoning with `low`/`high`/`max`, and the
  provider's `max` default. Fixed sampling fields are omitted. OpenRouter's
  `moonshotai/kimi-k3.1-pro` retains its normalized router contract. Existing K3
  saved/default effort remains unchanged. K2.6/K2.7 entries are deprecated,
  not removed before their announced December retirement.
  [Moonshot models](https://platform.kimi.ai/docs/models),
  [K3.1 guide](https://platform.kimi.ai/docs/guide/kimi-k3-1-pro-quickstart).
- TypeSafe's latest alias now resolves to stable Jev 1.14. OpenRouter adds its
  public latest alias and three decision-only models; they do not become chat
  models. NVIDIA Nemotron 3.5 embedding entries keep distinct 2,048/4,096-vector
  identities without inventing a dimension-override request option.
  [TypeSafe models](https://docs.typesafe.ai/models),
  [OpenRouter catalog](https://openrouter.ai/api/v1/models).
- Mistral's public-preview Voxtral 3 file-transcription models and TTS use their
  native request fields. Transcription omits the unsupported OpenAI response
  format field on the official endpoint. TTS uses `voice_id` and decodes the
  bounded `audio_data` response. These presets do not imply support for Mistral's
  different realtime protocol, vector-image output or another provider's video
  transport. [Mistral changelog](https://docs.mistral.ai/resources/changelogs).

The audit covers all static endpoint projections and anonymous public catalogs
where available. Account-specific entitlement and paid live inference are
separate checks; an inaccessible lifecycle page is not evidence of retirement.

### October 22, 2026 catalog audit

The shared catalog validates 85 endpoints and 1,126 model projections. The public
OpenRouter text catalog contains every active curated route; already-retired routes
remain tombstones rather than reappearing through saved configurations. Upcoming
retirements remain deprecated until their published shutdown dates.

New reviewed routes include [Recursive Flint on OpenRouter](https://openrouter.ai/recursive/flint-v1.0:free),
[GLM-5.3-FlashX-Legal](https://docs.bigmodel.cn/cn/guide/models/vlm/glm-5.3-flash)
(application required), [SiliconFlow DeepSeek V4.1 Flash 1017](https://docs.siliconflow.cn/docs/release-notes/overview),
and Alibaba's [pinned DeepSeek V4.1 Flash 1017](https://help.aliyun.com/zh/model-studio/deepseek-v4-1-flash)
on its Beijing and Singapore connections,
and [MiniMax M3.1 Flash direct supply](https://help.aliyun.com/zh/model-studio/minimax-api-by-minimax).
The [GLM-Legal application](https://z.ai/consultation/legal) remains required.
Alibaba's [MiMo V2.5 Pro route](https://help.aliyun.com/zh/model-studio/mimo),
retired on October 21, is hidden while retaining its replacement metadata.
Alibaba MiniMax keeps thinking on, exposes its five documented effort levels,
and replays `reasoning_content` alongside tool calls. Its fixed sampling and
unsupported stop/parallel-tool controls are omitted from requests. SiliconFlow's new route
retains provider defaults without inheriting the generic numerical thinking budget.

Alibaba's Beijing-only [Ling 3.1 Flash](https://help.aliyun.com/zh/model-studio/antdigital)
requires workspace activation. Its optional thinking defaults on; Nexa preserves
reasoning history and omits unsupported effort, numeric budget and parallel-tool
fields. Singapore and Token Plan do not inherit this route's contract.
The image fallback catalog also includes
[Riverflow V2.6 Pro](https://openrouter.ai/sourceful/riverflow-v2.6-pro), including
reference images and its per-model raster formats and sizes. Google's direct
`gemini-3.1-flash-image` remains selectable but is marked deprecated in favor of
`gemini-nano-banana-2.1`, following the
[official lifecycle notice](https://ai.google.dev/gemini-api/docs/changelog).

The November 3 review adds OpenRouter's
[GLM 5.3 FlashX Legal](https://openrouter.ai/z-ai/glm-5.3-flashx-legal), retaining
its mandatory reasoning, tool/structured-output support, and multimodal inputs.
OpenRouter's retired `x-ai/grok-imagine-image-quality` is hidden from new
selection; saved identifiers remain readable and are not silently rerouted.
[The xAI retirement notice](https://docs.x.ai/developers/migration/imagine-image-quality-nov-2)
is specific to the direct xAI behavior. Google's `gemini-2.5-pro` and
`gemini-2.5-flash` retain access for eligible existing accounts but now show
[their December 1 lifecycle and replacement metadata](https://aistudio.google.com/docs/deprecations).
Flash Lite remains active. Claude Sonnet 4.5 retains its deprecated state with
[the November 30 retirement date](https://platform.claude.com/docs/en/about-claude/model-deprecations).

This audit checks public documentation, shared projections and public discovery.
It does not establish paid inference, account entitlement, local model installation,
or authenticated discovery for credentials unavailable to the audit process.

| Connection | Setup and execution |
| --- | --- |
| API provider | Add a provider in Settings, configure its base URL and credentials, save it, then select an available model in Chat |
| Local model service | Configure the supported local endpoint and run that service on the computer; local inference still requires the service and model files |
| Subscription agent | Add GitHub Copilot or ChatGPT / Codex, sign in through its official runtime, and save the provider; see [Subscription agents](SUBSCRIPTION_AGENTS.md) |
| Installed ACP agent | Choose Gemini CLI, OpenCode or Hermes under External agents, set its executable/working directory and check its native model catalog; see [ACP agents](SUBSCRIPTION_AGENTS.md#installed-acp-agents) |

Use the model picker and refresh/discovery actions to inspect current choices.
If a custom endpoint does not support discovery, use its documented model ID.
A saved model choice is not proof that the endpoint will accept a request.
Verify a simple conversation before depending on that connection for a workflow.

API keys and subscription logins are separate credential paths. A subscription
does not become an API key, and selecting an API-only feature does not silently
switch to another connection. Model availability, entitlement, cost, and service
limits remain properties of the configured account and endpoint.

### Vertex AI and Amazon Bedrock

Both providers appear under **Settings → AI Providers** with their own icons.
Their credentials are saved in the existing endpoint-scoped secret store.

| Connection | Base URL and credential |
| --- | --- |
| Vertex Gemini Express | `https://aiplatform.googleapis.com/v1/publishers/google`; Google Cloud API key |
| Vertex Gemini project | `https://LOCATION-aiplatform.googleapis.com/v1/projects/PROJECT/locations/LOCATION/publishers/google`; OAuth access token with Cloud Platform scope |
| Vertex Claude | The same project/location form ending in `/publishers/anthropic`; OAuth access token and enabled partner-model access |
| Bedrock Converse | `https://bedrock-runtime.REGION.amazonaws.com`; Amazon Bedrock API key (Bearer token) |

For Vertex's `global` location, use the unprefixed `aiplatform.googleapis.com`
host. Replace project placeholders before sending a request. Manually supplied
OAuth tokens expire: this connection does not refresh ADC, service-account,
SSO or IAM credentials. Bedrock AWS access-key IDs are not bearer API keys.

Vertex Gemini uses GenerateContent/SSE; Vertex Claude uses rawPredict and
streamRawPredict with the native Claude body. Bedrock uses Converse and the
AWS binary event stream, including late errors and trailing usage metadata.
Native signed reasoning and tool-use IDs remain paired with their exact route.
The same provider-neutral tool loop consumes these transports.

Google Search uses the existing **Settings → Web Search** execution mode.
Verified Gemini 3/4 Developer API models can combine native search and workspace
tools; Nexa enables tool context circulation and retains the signed server-tool
parts for replay. Vertex Gemini and Gemini 2.5 support native search in a
search-only request. With workspace tools, **Auto/Hybrid** retains Nexa Router
search, while **Provider Native** explains the unsupported combination instead
of dropping tools or sending an invalid request. Capability checks follow the
actual endpoint and model, including Vertex project/location routes. See
[Gemini tool combinations](https://ai.google.dev/gemini-api/docs/generate-content/tool-combination)
and [Vertex grounding limits](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/grounding/grounding-with-google-search).

Bedrock model selection accepts regional or global inference-profile IDs and
full profile ARNs without rewriting them. Curated global profiles are examples;
account, source-region and model permissions still determine availability.
Discovery permission and inference permission are separate. The configured
connection test is the explicit model probe; a catalog listing alone is not
proof of successful inference. Native PDF input is not advertised for these
cloud routes; existing local extraction remains available.

Lifecycle metadata also stays endpoint scoped. For example, Vertex's Gemini
2.5 retirement schedule does not retire the same IDs on the Gemini Developer
API. Consult the provider's current lifecycle page before migrating a saved
connection: [Vertex model lifecycle](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/model-versions),
[Bedrock lifecycle](https://docs.aws.amazon.com/bedrock/latest/userguide/model-lifecycle.html),
[Gemini Developer API deprecations](https://ai.google.dev/gemini-api/docs/deprecations).

Implementation and focused wire tests live in
[Vertex routing](../../crates/core/src/llm/vertex.rs),
[Bedrock transport](../../crates/core/src/llm/bedrock.rs), and
[Bedrock tests](../../crates/core/src/llm/bedrock/tests.rs).

## OpenRouter credentials

Use a regular inference API key from [OpenRouter API keys](https://openrouter.ai/settings/keys).
Management/provisioning keys can query key metadata but cannot call models. This
can produce HTTP 401 `User not found` in both Check connection and Chat even when
the key-information endpoint accepts the same credential. Nexa preserves the 401
and explains the key-type distinction; it does not retry inference or create or
replace account credentials automatically. Invalid or expired inference keys and
service-side authentication failures can also return 401, so the message alone
does not prove which case applies.

Source: [OpenRouter management keys](https://openrouter.ai/docs/guides/overview/auth/management-api-keys).

## Capability resolution

The shared [provider presets](../../shared/provider-presets.json),
[core provider catalog](../../crates/core/src/provider_catalog.rs), and
[capability registry](../../crates/core/src/capability_registry) define known
endpoint/model facts. Runtime discovery and explicit configuration supplement
that catalog. The frontend projects the resolved choices instead of maintaining
an independent model inventory.

- Chat, tool use, images, audio, video, embeddings, and speech are distinct
  capabilities. Selecting a model for one does not enable all the others.
- Reasoning effort and thinking budgets appear only where the selected route
  supports them. Nexa orchestration profiles such as Code Ultra are not provider
  reasoning values.
- Unknown custom endpoints remain provider-managed where their capacity or
  protocol cannot be established. Nexa must not guess a public-provider limit
  from an alias or recognizable model name.
- Credentials stay scoped to their configured provider/endpoint. Model discovery
  is not permission to forward credentials to another host.
- Image and speech connections keep their own configuration and capabilities;
  changing one provider must not copy another provider's keys or model settings.

For output continuation, accepted-route replay, context management, and explicit
worker budgets, see [Orchestration runtime](../runtime/ORCHESTRATION_RUNTIME.md).

## Kimi tool calling

Kimi's OpenAI-compatible envelope does not imply support for arbitrary JSON
Schema. Moonshot uses a restricted dialect (MFJS). For example, a tool with
`type` beside `anyOf` can cause the entire request to fail before the model
produces output, even when that tool is not used in the current turn.

Nexa projects tool parameters at the Chat Completions serialization boundary
for Moonshot's public endpoints and known Alibaba Kimi routes. This covers
streaming and non-streaming requests, built-in tools, and MCP tools. Root object
alternatives expose their fields without making every alternative mandatory;
nested unions, primitive enums, nullable types, and array items use the supported
vocabulary. Local references are expanded with depth and work limits. Recursive
or unresolved references remain unconstrained in the wire description; remote
schema references are never fetched.

The projection is deliberately more permissive where MFJS cannot express the
original contract. Conditional/exclusive requirements and tuple constraints
remain model guidance. The original registered schema and tool execution
validation are unchanged; MCP servers remain responsible for their own full
validation. This is not a general JSON Schema compiler or a guarantee that every
external schema fits the service's size and depth limits.

Verified route distinctions on October 2, 2026:

| Service | Model examples | Thinking contract |
| --- | --- | --- |
| Moonshot public API (`api.moonshot.ai` / `api.moonshot.cn`) | `kimi-k3`, `kimi-k2.6` | Native Moonshot controls, selected per model |
| Alibaba-hosted Kimi | `kimi-k3`, `kimi-k2.6` | `enable_thinking`; hosted K3 is always on and has no numeric thinking budget |
| Moonshot direct supply through Alibaba | `kimi/kimi-k3`, `kimi/kimi-k2.6` | Direct-supply controls; K3 uses the documented `max` effort |
| Alibaba Coding Plan (`coding.dashscope.aliyuncs.com` / `coding-intl.dashscope.aliyuncs.com`) | `kimi-k2.5` | `enable_thinking` and reasoning replay, without borrowing pay-as-you-go budget controls |

Only documented HTTPS base paths receive these adaptations. Other Alibaba
model families, OpenRouter, and private proxy endpoints retain their own schema
contracts. Saved provider credentials, model choices, and retirement rules are
not changed by schema projection. API acceptance for a particular account still
requires a live check using that account's endpoint and entitlement.

Sources: [Moonshot MFJS](https://github.com/MoonshotAI/walle/blob/main/docs/mfjs-spec.md),
[Alibaba-hosted Kimi](https://help.aliyun.com/zh/model-studio/kimi-api),
[Moonshot direct supply](https://help.aliyun.com/zh/model-studio/kimi-api-by-moonshot-ai),
and [Coding Plan thinking controls](https://help.aliyun.com/zh/model-studio/coding-plan-faq).

## Claude Sonnet 5.5

Verified on September 29, 2026: Anthropic `claude-sonnet-5-5` and OpenRouter
`anthropic/claude-sonnet-5.5` have a 1M context window, a 128K output ceiling,
and five effort levels: low, medium, high, xhigh, max (API default: high).
OpenRouter's `~anthropic/claude-sonnet-latest` currently resolves to 5.5.
These catalog facts do not assert availability for a particular credential.

The native API uses adaptive thinking. Turning off **up-front thinking** selects
`between_tools`, which still returns signed progress between tool calls; it is
not a fully disabled thinking mode. Nexa uses high or a supported lower effort
for this mode and does not send removed manual-budget fields. OpenRouter exposes
always-on reasoning through its normalized effort contract. Subscription and ACP
agents continue to obtain model availability from their own runtimes.

Native assistant blocks, including empty signed thinking, retain their original
order in backend replay state. Adaptive requests opt into dropping thinking
invalidated by a changed prompt. For `between_tools`, which does not accept that
option, Nexa checks saved prompt fingerprints and removes affected thinking from
the first changed prefix onward, preserving text and completed tool exchanges.
The fingerprints are computed in a linear pass and exclude only protocol cache
hints. Sensitive interaction turns keep the existing non-replayable persistence
boundary. OpenRouter reasoning details remain gateway-native.

Sources: [Anthropic overview](https://platform.claude.com/docs/en/models/sonnet-5-5/overview),
[migration guide](https://platform.claude.com/docs/en/models/sonnet-5-5/migration-guide),
and [OpenRouter model](https://openrouter.ai/anthropic/claude-sonnet-5.5).

## Structured decisions

Settings → AI Providers → Structured decisions configures the optional
`evaluate_decisions` tool. It accepts supplied state and typed Choice, Score,
or Noul questions, returning probabilities and positional answers. Scores are
weighted positions on the supplied scale and may be fractional. A refusal
applies only to the affected question. Other answers remain available.
Results are advisory and cannot approve tools or satisfy completion gates.

The [separate System One catalog](../../shared/system-one-provider-presets.json)
includes TypeSafe, OpenRouter, Jina, OpenAI, SiliconFlow and regional Alibaba
Model Studio endpoints. The tool uses the selected account, endpoint and
model. Nexa applies the current privacy policy to source text before sending
it. Revoking access or cancelling stops the request. Question and option
identities remain stable when custom redaction changes their business labels.

[Jina Decision v1](https://jina.ai/models/jina-decision-v1/) accepts text and
JSON. The [hosted API](https://api.jina.ai/openapi.json) accepts up to 128
questions and requires at least two options per choice. [OpenAI Decisions](https://developers.openai.com/api/docs/guides/decisions)
uses GPT-6 Luna and accepts up to 400 questions.

TypeSafe supports [pinned Jev versions and rolling aliases](https://docs.typesafe.ai/models).
OpenRouter accepts `typesafe/jev-1.13` and `~typesafe/jev-latest` through `/api/v1/decisions`.
Saved OpenRouter selections of `jev-latest` send the router's namespaced alias.
The separately selectable OpenRouter chat model `typesafe/jev-router` chooses
the serving chat model and effort remotely. See the
[TypeSafe API](https://docs.typesafe.ai/api),
[OpenRouter System One contract](https://openrouter.ai/docs/guides/community/typesafe-sdk),
and [Jev Router contract](https://openrouter.ai/docs/guides/routing/routers/jev-router).

## October 8, 2026 compatibility refresh

The refresh adds 87 endpoint-scoped chat entries, eight image entries, and three
speech entries to the existing catalogs. OpenRouter's public catalog supplies
51 of the chat additions; batch-only and image-output models are not added as
ordinary chat candidates. Existing recommended models, saved configurations,
and still-supported Nexa effort defaults are retained. Absence from a discovery
response is not retirement evidence.

- [Claude Haiku 5.5](https://platform.claude.com/docs/en/models/haiku-5-5/overview)
  uses adaptive thinking without manual budgets. Its default effort is medium;
  disabled thinking accepts low/medium/high, while xhigh/max require thinking.
  Disabled requests omit adaptive binding controls and reconcile changed
  thinking prefixes locally. The provider's account-binding rules still apply.
- OpenRouter reasoning uses the same normalized controls for Chat Completions
  and native-search Responses. Explicit OFF removes stale effort/budget fields;
  mandatory models remain enabled. The provider's default enabled state is
  distinct from the effort selected when a user explicitly enables thinking.
  Opaque replay is checked against its route and model at serialization.
- Token Plan's newly listed Qwen, DeepSeek, and GLM IDs keep their own regional
  controls. GLM uses top-level `clear_thinking:false` on this route, distinct
  from direct BigModel's nested field. Direct GLM FlashX is not promoted into
  Coding Plan. New SiliconFlow IDs do not inherit undocumented budget knobs.
- Ark Seed 2.1 preserves standalone `encrypted_content` frames as opaque
  replay, separately from visible reasoning summaries. Model/endpoint changes
  cannot forward the old state. See the [Ark Chat API](https://docs.volcengine.com/docs/ark/chat-api?lang=en).
- Ark GLM 5.3 Flash and DeepSeek V4.1 Flash have separate native thinking
  controls and textual reasoning replay; they never inherit Seed ciphertext or
  direct-vendor fields. Jev Router and Token Plan Auto preserve returned
  reasoning without inventing router-level thinking controls.
- [Mistral Large 4](https://docs.mistral.ai/studio/conversations/reasoning)
  supports explicit none/high effort and Mistral thinking content chunks.
  Nexa preserves omission when no override is supplied; the upstream default
  for an omitted effort is not assumed.
- [Qwen Image 2.1 Pro](https://help.aliyun.com/zh/model-studio/qwen-image-generation-and-editing-api-reference)
  uses PNG and validated pixel/ratio limits on the existing single-image path;
  unsupported negative prompts are rejected. Nano Banana 2.1 uses Gemini
  GenerateContent's string-valued `imageConfig` fields.
- [Qwen Audio 3.1 TTS Flash](https://help.aliyun.com/zh/model-studio/qwen-audio-3-1-tts-flash)
  retains Beijing-only access and model-specific voices.
  [ElevenLabs dialogue](https://elevenlabs.io/docs/eleven-api/guides/how-to/websockets/realtime-tdd)
  adds v4 Turbo/v3 Conversational and requires the connection's final event
  before returning audio. Speech length checks use documented model limits;
  the previous generic 20,000-character rejection no longer hides larger limits.
- Runway Seedance 2.5 corrects 480p ratios and accepts 1080p and seeds under its
  [published schema](https://docs.dev.runwayml.com/openapi.json). The direct
  ByteDance API is documented but remains unselectable until Nexa has a
  production submission/recovery path. Other new video operations are not
  advertised as executable merely because their names appear in a directory.

The refresh uses official documentation and public catalog snapshots, request
fixtures, local HTTP/WebSocket servers, and browser settings tests. These checks
do not establish paid inference quality or access for a particular account.

## Model retirement

### September 30, 2026 catalog review

The review covered all 71 existing presets across chat, images, video, embeddings,
and speech, plus the subscription and ACP runtimes. Public sources verify model
contracts; account availability still comes from each authenticated runtime.
Existing provider defaults and saved selections stay in place; adding a gated
or preview model does not select it automatically.

- Added [GPT-6.1 Sol](https://developers.openai.com/api/docs/models/gpt-6.1-sol)
  on the direct Responses route, and nine new models verified through
  [OpenRouter's model API](https://openrouter.ai/api/v1/models), including Sol/Pro,
  GLM and Qwen Prime, Ember 1, Perceptron 1.5, Aion 3.5, and Solar Mini4. The
  individual model API's reasoning metadata determines each gateway's controls.
  Solar's default selection is `none`, matching its default-disabled reasoning.
- Added gated [MiniMax M3.1 Flash Preview](https://platform.minimax.io/docs/guides/text-generation)
  and [Claude Mythos 5.1](https://platform.claude.com/docs/en/models/mythos-5-1/overview).
  MiniMax M3.1 preserves separate `reasoning_content` through tool calls;
  M3 retains its own optional adaptive-thinking contract.
- Added Alibaba-hosted [DeepSeek V4.1 Flash](https://help.aliyun.com/zh/model-studio/deepseek-v4-1-flash),
  [GLM Flash/FlashX](https://help.aliyun.com/zh/model-studio/glm-zhipu),
  and [Step 5 Preview](https://help.aliyun.com/zh/model-studio/stepfun), with
  endpoint-specific reasoning fields. Their entries expose the text/image
  attachment transport implemented by Nexa.
- Added [Doubao Seed 2.1 and Evolving](https://docs.volcengine.com/docs/ark/model-list?lang=zh),
  [Mistral-hosted GLM 5.3/5.2](https://docs.mistral.ai/models/zai-glm-5-3), and
  the local [Gemma 4](https://ollama.com/library/gemma4) suggestion. For pages
  publishing abbreviated limits, Nexa uses conservative decimal budgets:
  Doubao 1,024,000/256,000 and Mistral GLM 1,000,000/128,000. It does not copy
  native Z.ai reasoning controls into Mistral's route or download local weights.
- Updated [Qwen Image 3.0](https://help.aliyun.com/zh/model-studio/qwen-image-generation-and-editing-api-reference)
  in Beijing and Singapore for the existing synchronous, single-image text-to-image
  tool. Added [MiniMax H3 Max](https://platform.minimax.io/docs/api-reference/video-generation-v2-create)
  with its own 480P/768P, 5–15 second limits and
  [output/reference pricing](https://platform.minimax.io/docs/pricing/overview).
- Added Cohere Embed v5 Pro/Fast and Qwen3.7 Embedding Flash; see
  [embedding providers](EMBEDDING_PROVIDERS.md). Speech and Live models continue
  to use their dedicated protocols, rather than appearing as chat completions.

The four Yi API models are retired following the
[platform shutdown](https://platform.lingyiwanwu.com/). Three Doubao IDs are
also retired: `doubao-seed-code-preview-251028`, `doubao-seed-1-6-251015`, and
`doubao-seed-1-6-flash-250828`. Seed 2.0 Pro remains selectable until its future
shutdown, and Gemini 2.5 is retained for eligible existing accounts. Sources:
[Ark retirement notice](https://docs.volcengine.com/docs/ark/model-deprecation-notice?lang=zh),
[Gemini lifecycle](https://ai.google.dev/gemini-api/docs/deprecations).

### Retirement behavior

Confirmed retirements are endpoint-scoped tombstones in the shared catalog.
They override old discovery caches and are excluded from desktop and phone
choices. The API provider boundary rejects both streaming and non-streaming
requests to those IDs, including documented retired aliases. Saved connections
remain editable with their original model ID and a suggested replacement;
Nexa does not select a differently priced model without a user selection.

`deprecated` and `legacy` do not mean unavailable. An announced future shutdown
does not remove a model early, and a missing account discovery result alone
does not establish retirement. A redirected retired ID also needs an explicit
replacement choice: its old model no longer serves requests even if the host
still accepts that spelling. Local and private deployments retain their own
availability authority.

For example, the [Moonshot model list](https://platform.kimi.ai/docs/models)
retires K2.5 and Moonshot V1, while [Alibaba's retirement notice](https://help.aliyun.com/zh/marketplace/three-party-direct-supply-model-kimi-k2-5-offline-notification)
applies to its third-party direct-supply route. Alibaba's separately hosted
`kimi-k2.5` is not the same route as `kimi/kimi-k2.5`. Similarly,
[DeepSeek's current service notice](https://api-docs.deepseek.com/quick_start/pricing/)
keeps V4 Pro available after the previously announced deadline. Record current
source links and verification dates when changing lifecycle facts.

## Select the right execution surface

| Task | Boundary |
| --- | --- |
| Normal API chat | Nexa owns the agent loop and dispatches available tools under current policies |
| Subscription chat | The official runtime owns its model loop; Nexa owns tool dispatch and durable conversation state |
| Subagent work | API, Copilot and Codex workers inherit the active account and model; `list_subagent_models` and an explicit `agent_config_id` select another route |
| Dictation | A speech connection that actually supports the selected input and interim/final delivery mode |
| Live | A supported native realtime protocol or a configured vision plus streaming-transcription route; see [Voice and Live](LIVE.md) |
| Embeddings | A configured local or API embedding runtime; API embeddings disclose the text sent for embedding |
| Phone chat | Desktop-backed model choices and execution; the phone does not receive model credentials |

Controls changed during an active response apply according to their owning
next-turn selection contract; they must not mutate an already accepted provider
route mid-sample. A failed or unavailable route should report its actual failure.

## Troubleshooting

| Symptom | Next check |
| --- | --- |
| Signed in, but no subscription provider in the picker | Complete Add Provider and save the provider after enrollment |
| Models cannot be refreshed | Check the endpoint, account entitlement, and discovery support; retain or enter a documented model ID instead of inventing one |
| Reasoning or a media mode is unavailable | Inspect capabilities for the exact selected connection; model-family support is insufficient |
| Dictation only appears after recording stops | Check the adapter's delivery mode; a batch engine is not an interim streaming adapter |
| Context or output limits differ between connections | Check endpoint/model capacity authority and explicit overrides before changing orchestration budgets |

## Implementation and checks

The October 18 refresh updates the canonical DeepSeek Flash label to
DeepSeek-V4.1-Flash-1017 and adds the new compatible OpenRouter text and image
routes. Krea K3 Edit uses the existing OpenRouter Images endpoint with 1–8
local references. `generate_image.reference_image_paths` follows the same file
access and pixel-disclosure approval as native image reads, preserves accepted
PNG/JPEG/WebP bytes, and sends typed `input_references` content parts. Nexa caps
inputs at 12 MiB each, 32 MiB total, 8192 pixels per edge and 16 million pixels
per image; these are host resource limits, not advertised provider limits.
Missing references and unsupported options fail before generation. See the
[OpenRouter Images OpenAPI](https://openrouter.ai/docs/openapi/openapi.yaml).

### Independent web search providers

In **Settings → Extensions → Web search**, select **Nexa Router** to use the
configured sources on every search. Choose custom sources first to prefer
these APIs over built-in engines. Each source is disabled by default. When you
enable DeepSeek or Alibaba Cloud Model Studio on desktop, a single compatible
saved connection fills an empty account slot automatically. With several
accounts, expand the row to select one. A linked source stores the connection
ID and rechecks the destination before each use. Editing the endpoint detaches
the saved account. An existing manual key takes precedence.

DeepSeek Search accepts a text query of up to 10,000 Unicode characters.
For images, Nexa sends the request only to the enabled DeepSeek Search
account. The following examples show the arguments to the `web_search` tool.

```json
{"type":"text_to_image","query":"mountain trail map","limit":5}
```

```json
{"type":"image_to_image","image":{"url":"https://example.org/map.webp","region":{"x_min":0.2,"x_max":0.8}}}
```

An image query can include optional text and an optional crop with normalized
coordinates. Use one public HTTP(S) URL or raw `image.base64` data. The
entire tool call must fit 256 KiB, so use an authorized URL for larger images. The image
is shared with the search provider. A crop is applied remotely after the
provider receives the whole image. Inline uploads use the image disclosure
confirmation flow. Use only material approved for external search. Results keep the source page separate from the original image and
temporary preview links, which expire after seven days.
[DeepSeek Search guide](https://api-docs.deepseek.com/guides/search/).

Alibaba Cloud Model Studio uses DashScope with `qwen3.5-flash`, forced
`turbo` search, and source reporting. Nexa reads the returned source list,
ignores generated answer text and supports domain filters and 7, 30 or
365-day freshness filters. Both model usage and web searches may incur charges.
The preset accepts Beijing and Singapore pay-as-you-go connections as well as
workspace endpoints in Beijing, Singapore and Virginia. Token Plan and Coding Plan accounts have
separate credentials. [Alibaba Cloud web search](https://help.aliyun.com/en/model-studio/web-search).

### Provider-native search

On the official DeepSeek connection, desktop and mobile can also use native
search inside a chat request. Flash declares `deepseek_web_search` and
`deepseek_read_url` on the Responses API. DeepSeek runs the operations on its
servers and includes their results in the model context, the same execution
model its chat demo uses through the Messages API. V4 Pro accepts the distinct
Responses tool `web_search`. [DeepSeek chat demo streaming client](https://github.com/deepseek-ai/chat-demo/blob/5d5dd754ebc1948e977ddb880a9eb5aa25f37b4c/src/services/api/client.ts#L141-L179),
[Web Tools](https://api-docs.deepseek.com/guides/web_tools/) and
[Responses tool compatibility](https://api-docs.deepseek.com/guides/responses_api/).

In Auto mode, a quick lookup can use the current model's hosted search in the
same response. Nexa keeps the configured reasoning settings. For comparisons
and original passages, the agent can use `web_research_context` to search and
read pages together. Explicit multi-source research requests and turns requiring
multiple evidence sources, including Deep and Research Ultra, use Nexa Router
for web searches. Explicit search
modes take precedence. The same routing runs on desktop and on the phone.

The demo streams search and page-read results as typed blocks on the same
request. DeepSeek Harness also supports a standalone retrieval path. It
deduplicates queries within a batch, starts their searches concurrently and
collects individual outcomes. These are separate sources of responsiveness.
[Demo stream events](https://github.com/deepseek-ai/chat-demo/blob/5d5dd754ebc1948e977ddb880a9eb5aa25f37b4c/src/services/api/parseEvent.ts#L52-L138),
[Harness query handling](https://github.com/deepseek-ai/deepseek-harness/blob/39163dd30f703a79079e2d2446545cff3c453738/packages/web/tool-web/src/search.ts#L48-L62),
[Harness batch dispatch](https://github.com/deepseek-ai/deepseek-harness/blob/39163dd30f703a79079e2d2446545cff3c453738/packages/web/tool-web/src/search.ts#L253-L290).

SiliconFlow's retired `diffusiongemma` decision route is no longer selectable;
saved selections produce a migration error instead of silently choosing a
different model. Deprecation notices with a future shutdown date do not remove
currently supported routes.

Copilot reasoning controls follow the official runtime's model capabilities and
advertised effort IDs. An explicit `supports.reasoningEffort: false` takes
precedence over a stale effort list. A model without configurable levels shows
provider-managed reasoning. Native Google capabilities are not copied into a
Copilot model with the same family name; see the
[Copilot model reference](https://docs.github.com/en/copilot/reference/ai-models/supported-models).

The October 15, 2026 catalog audit covers 81 API/local presets and 1,068 model
projections. Public discovery probes cover OpenRouter text, images and its
separate embedding endpoint; the report lists unprobed endpoints explicitly.
Public catalog presence, implemented request contracts and account entitlement
are separate evidence levels. Missing listings never remove a model by themselves.

This update adds Ollama Qwen 3.8, pinned Alibaba decision-model choices, four
current OpenRouter embedding routes, native Gemini TTS/ASR and Meta file ASR.
The October Runway adapter catalog covered 25 models with 76 explicit operation
contracts, including 22 additional models. Per-operation ratios, duration,
reference media, audio, seed and video field names come from the
[Runway OpenAPI](https://docs.dev.runwayml.com/openapi.json). Unsupported optional
features such as automatic duration, multishot and timed Aleph keyframes are not
advertised. Unknown prices remain unknown instead of inheriting another model's
tariff. Local fixture tests do not establish paid-generation quality or access.

In **Settings → AI Providers → Video generation**, choose a default provider
and model, then bind a saved connection for that provider or enter a dedicated
API key. `generate_video` lists the selected default and the supported
operations. Approved jobs use the exact model's OpenRouter, Runway, MiniMax H3,
MiniMax Hailuo or Volcengine Ark adapter. Status checks recover the original provider account
and API version. Direct adapters verify public HTTPS reference media before
submission. HEIF images, audio and video references require the media-processing build and
a working ffprobe installation.

For **Volcengine Ark (Beijing)**, bind a Doubao pay-as-you-go connection at
`https://ark.cn-beijing.volces.com/api/v3` or enter a dedicated video key.
The Coding and Agent plans have different endpoints. Choose a direct Seedance
model from the account's [enabled models](https://docs.volcengine.com/docs/ark/model-list?lang=zh).
Use 4–15 seconds with the 2.0 family and 4–30 seconds with 2.5 or 2.6.
First-frame and first/last-frame requests on 2.5 and 2.6 use an adaptive ratio.
The provider's [task status](https://docs.volcengine.com/docs/ark/get-video-generation-task-api?lang=zh)
returns a video URL valid for 24 hours. Retrieve the result promptly.

When a model lists `durationSource`, supply the length of the indicated input
rounded up to whole seconds. Nexa verifies it before submitting the job.
OpenRouter's FLUX Edit and Aleph 2 use `SOURCE` resolution. FLUX Upscale V2
offers precise scaling through 3× and creative scaling through 5×.
HeyGen's Avatar models use the supplied audio to determine the output length.

The MiniMax v1 picker follows the three Hailuo models in the current model and
price lists. Older `T2V-01`, `I2V-01`, Director, live and `S2V-01` identifiers
still appear in individual legacy API schemas. Their current account availability
is unconfirmed. `MiniMax-H3-RH` has a price entry but does not appear in the
v2 create-task model enum. [MiniMax model list](https://platform.minimax.io/docs/guides/models-intro),
[pricing](https://platform.minimax.io/docs/pricing/overview),
[legacy text-to-video](https://platform.minimax.io/docs/api-reference/video-generation-t2v),
[image-to-video](https://platform.minimax.io/docs/api-reference/video-generation-i2v),
[subject reference](https://platform.minimax.io/docs/api-reference/video-generation-s2v)
and [v2 create-task contract](https://platform.minimax.io/docs/api-reference/video-generation-v2-create).

OpenRouter Gemini Embedding 2 uses distinct query/document text preparation.
Changing those semantics changes its vector-space identity and requires reindexing;
existing vectors are never silently reinterpreted. NVIDIA Nemotron VL retains the
router's advertised capacity separately from its conservative serving capacity,
which controls document splitting. Other missing router embedding candidates
include older compatibility models: a dot-product model is not advertised through
Nexa's cosine retrieval, and an undocumented Gemini 001 gateway task mapping is
not guessed. Existing selections and defaults are preserved.

OpenAI `tts-1-hd` retains availability until its documented January 6, 2027
shutdown. The audit found no additional confirmed immediate retirements beyond
the existing endpoint-scoped tombstones.

If you saved the `zoe` voice for OpenRouter's Orpheus 3B, choose another
voice in Speech settings before using read-aloud. [Together retired its
Orpheus deployment](https://docs.together.ai/docs/deprecations.md), and the
[OpenRouter speech catalog](https://openrouter.ai/api/v1/audio/speech/models)
no longer lists that voice. Desktop and phone keep the saved ID visible.
Private speech gateways retain their own voice and transcription model IDs.

- [Model choices](../../apps/desktop/src/features/models/modelChoices.ts) and
  [desktop model resolution](../../apps/desktop/src-tauri/src/commands/model_choices.rs).
- [External agent execution](../../apps/desktop/src-tauri/src/agent_runtime): official
  subscription adapters and installed ACP agents; kept separate from API LLM adapters.
- [Catalog audit](../../scripts/model-catalog-audit.mjs): run root
  `npm run catalog:audit` and `npm run catalog:audit:test` after catalog changes.
- [Provider settings browser coverage](../../apps/desktop/e2e/settings-provider-models.spec.ts).

Static catalogs and mocked UI tests do not establish real account entitlement
or live provider availability. Keep those acceptance results separate.

## Editing part of an image

Open a chat image or an attachment preview and select **Edit image**. Paint the
area to change, erase unwanted selection, undo strokes, zoom, or compare with
the original. Describe the change and choose **Send edit**. The source image is
not overwritten; the generated result appears in the same chat. A failed send
keeps the selection and prompt available for retry.

The editor keeps strokes instead of full-resolution undo snapshots, loads only
when opened, and exports matching PNG original/mask/guide attachments. The image
tool reads only the current turn's submitted edit, never another chat's images.
GPT Image uses the native alpha-mask edit request. Gemini, xAI, supported
OpenRouter image models, and the Codex subscription adapter use the original
plus the visual selection guide. These are model-guided edits, not a promise of
pixel-exact preservation outside the selected area. Unsupported routes return an
explicit configuration error instead of discarding the selection or falling back
to another billing route.

Implementation: [editor](../../apps/desktop/src/components/chat/ImageEditorDialog.tsx),
[current-turn inputs](../../crates/core/src/tools/image_generation_tool/edit.rs),
[image tool](../../crates/core/src/tools/image_generation_tool.rs).
The wire contract follows [OpenAI image edits](https://developers.openai.com/api/reference/resources/images/methods/edit),
[Gemini image generation/editing](https://aistudio.google.com/docs/image-generation),
and [xAI multi-image editing](https://docs.x.ai/developers/model-capabilities/images/multi-image-editing).

### OpenRouter video and Recraft vector output

Use an official OpenRouter model connection in desktop chat to generate video.
The agent can list model-specific options, submit after approval, and check the
same local job ID in a later turn. A completed job saves verified video files
locally. Reference inputs use public HTTPS URLs. The catalog lists video editing,
upscaling, and avatar routes separately while their request contracts are pending.
[OpenRouter video API](https://openrouter.ai/docs/api/api-reference/video-generation/create-videos)

Recraft vector models use the OpenRouter Image API and save validated SVG output.
Choose an SVG model in image settings to preview and save an editable vector.
[OpenRouter vector output](https://openrouter.ai/blog/tutorials/image-generation-models/)

Mistral Voxtral realtime transcription sends microphone audio over the official
WebSocket and displays text as it arrives. The realtime speech synthesis preset
uses the Voxtral WebSocket and saves the assembled audio when synthesis finishes.
[Mistral realtime transcription](https://docs.mistral.ai/studio/audio/speech-to-text/transcribe-in-realtime)
[Mistral realtime synthesis](https://docs.mistral.ai/studio/audio/text-to-speech/speak-in-realtime)
