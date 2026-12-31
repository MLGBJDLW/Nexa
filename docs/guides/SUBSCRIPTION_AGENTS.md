# External agents and subscriptions

[Documentation](../README.md) / [Category overview](README.md)

Settings → AI Providers separates **API models** from **External agents**.
Add **GitHub Copilot** or **ChatGPT / Codex** from External agents → Add Provider.
Sign in through the official runtime and save the provider.
Choose the model and reasoning level in Chat. The saved provider and its currently available models
then appear in the Chat model picker. Reasoning levels come from that account's
model catalog. New Codex profiles use the account's declared default, including
when it appears on a later catalog page. ACP discovery puts a valid selected
model first, then falls back to the runtime's active model. Copilot lists all models available under the account's model
policy. Each saved profile keeps its explicit model selection. Save a provider
after sign-in to add it to Chat.

For agents advertising [ACP v1 session options](https://agentclientprotocol.com/rfds/session-options),
opening the model picker normally reads `session/options` without creating
a session. A profile that must switch providers or modes to reveal its models
can still need a session. Connection checks and sign-in always verify a real
session before recording a usable account. New sessions send supported
initial settings in the agent's order and verify the response. Changing
models refreshes the available reasoning levels before applying a choice.

Copilot discovery and execution use the same editor integration catalog through
the official SDK. The bundled CLI is pinned to `1.0.103` with upstream archive
hashes; `status.get` reports the actual SDK runtime version (a standalone
`--version` command may follow a newer locally installed CLI). Gemini 4 Argon's
reasoning levels are read from the account catalog and passed to the session;
Nexa does not infer them from the model name. Explicit CLI path overrides remain
user-managed and need a version that supports the selected model.

Nexa explicitly requests concise reasoning summaries and enables their events.
Readable deltas and final summaries share the same ordered thinking block.
Collapsed blocks show only a short activity label beside the thinking mood;
expanding the block hides that label and reveals the full trace. This label is
derived locally from readable reasoning or tool progress and adds no model call.
Image generation stays visible outside the collapsed trace, with an indeterminate
neural connection animation followed by the loaded image. It does not claim a
provider progress percentage and respects reduced-motion preferences. An
individual response can contain only opaque reasoning, or omit summaries, even
when summary visibility is enabled. Nexa never renders opaque data: the status
row keeps showing model progress and explains when that response did not include
a readable summary. Absence on one prompt or effort setting is not evidence that
the model cannot provide summaries. When comparing clients, use the same model,
reasoning effort, prompt and native runtime version. In particular, an unset
Copilot effort uses the runtime's default; Nexa does not silently raise it to make
summaries appear.
Both Copilot connections preserve readable summaries independently of the selected
effort. The SDK's native activity/intent is shown as progress, separately from
thinking. Copilot ACP also reports when a completed reasoning-enabled response
contains no readable summary; a summary delivered before a tool call remains valid.
This message describes the response, not model support or whether reasoning ran.
Reasoning strength does not guarantee that the provider exposes its reasoning.
The pinned [CLI 1.0.103](https://github.com/github/copilot-cli/releases/tag/v1.0.103)
also includes Gemini tool-schema and native ACP sandbox corrections, following
the long-command and overload-retry fixes in
[1.0.102](https://github.com/github/copilot-cli/releases/tag/v1.0.102).

The two external-agent Copilot entries use the official CLI: the SDK entry
exposes Nexa tools directly, while ACP can call both native Copilot tools and the Nexa host MCP server. **GitHub Copilot
API**, under API models, is a separate direct connection: Nexa owns its model loop,
tool replay, Fork and compaction. Import an explicitly selected GitHub CLI account
or enter a Copilot-enabled GitHub account token, refresh its model catalog and
save the connection. Importing does not read Zed's credentials or change either
external agent's login. Zed's own direct provider has a separate OAuth account owner.
This architecture is not a summary-visibility setting. Direct API comparisons must preserve
the actual wire effort, model route and task. In particular, the Chat Completions
request in [Zed's inspected implementation](https://github.com/zed-industries/zed/blob/9e84b066b55bc3609a30dd965075c12255b38b45/crates/copilot_chat/src/model.rs#L774)
does not serialize the UI effort selection. [Google's summary contract](https://ai.google.dev/gemini-api/docs/thinking)
also permits a thought signature without a readable summary. Nexa neither displays
encrypted state as text nor changes effort to force a summary.

Direct API discovery selects the account's official Copilot endpoint and advertised
protocol for each model: Messages first, then Responses, then Chat Completions.
Claude adaptive thinking explicitly requests summarized output; Responses requests
reasoning summaries. Supported efforts are passed exactly. Chat's `reasoning_text`
is visible, while `reasoning_opaque` is retained only as account-, endpoint- and
model-scoped replay state. The API entry uses the normal Nexa cancellation and
tool-integrity gates and starts no Copilot CLI process. Its context and capability
metadata comes from authenticated discovery; neither discovery nor a successful
response guarantees a readable summary on every subsequent response.

The gauge beside the Chat model and reasoning controls opens **Account usage**.
It shows provider-reported used and remaining percentages, individual quota
windows and reset times. Settings uses the same quota presentation. Opening or
refreshing the panel reads the account; while it remains visible it refreshes
once per minute without overlapping requests. Closing it stops polling. A failed
refresh clears old percentages, and changing profiles discards late responses.
Transient read failures retry on the same visible-panel schedule.
Chat and Settings share bounded in-flight account reads. A stalled read settles
as unavailable with Refresh enabled; late responses cannot replace a newer read.
Codex version probes and process trees are bounded, and optional cumulative token
statistics do not delay quota. Copilot quota and model discovery run independently
within the account read, so a stalled model catalog does not discard valid quota.

Copilot Context policy offers the native `default` and, only when the current
account catalog advertises it, `long_context` tier. The choice is saved through the
existing endpoint/model policy and applies on the next turn. Prompt limits are
shown as prompt limits, not invented total context windows; the active runtime's
usage event remains the authority for occupancy. Native runtimes continue to own
their compaction thresholds.

Background compaction and foreground streaming can coexist. ACP negotiates
`session.compaction` and projects compaction IDs and terminal statuses separately
from answer/tool activity. Compaction summaries never become assistant answers;
notices do not terminate prompts. Native model changes update usage identity,
while the composer selection only configures the next request.

Copilot SDK and ACP stdio share a temporary event inbox backed by the existing
receipt store. Slow UI or database consumers cannot fill a small in-memory queue
and stop the native process from writing. Unread events, including completion and
usage, retain their order; consumed rows are reclaimed and the private store is
removed with the connection. Failed or cancelled prompts are still reconciled
from durable evidence rather than automatically replayed.

| Connection | Account quota source |
| --- | --- |
| ChatGPT / Codex | Official app-server `account/rateLimits/read`, including all returned buckets |
| GitHub Copilot | Official SDK `account.getQuota` |
| Hermes | Installed `hermes usage --json --provider <provider>` with the saved executable/environment and the provider encoded in the selected ACP model |
| Other ACP connections | Explicitly unavailable until the runtime exposes a supported account-usage contract |

Hermes needs a version that implements `usage --json`. Only its standard `acp`
argv and unmodified native config options are supported for this query; custom
wrappers and ambiguous model/provider identities show unsupported instead of
reading a different account. Quota probes resolve the current conversation's
workspace/worktree (or the selected project's workspace for a draft), exactly as
ACP execution does. A new projectless chat without a configured directory waits
until its conversation directory exists; it never substitutes a discovery folder.
This also keeps relative saved or inherited `HERMES_HOME` values on the same
account. CLI credentials remain owned by the CLI. A Hermes
credential pool may select a different entry for an active turn; this panel
reports the configured profile account returned by the standalone usage command.
Missing percentages remain unknown; unlimited entitlement is a label rather than
a fabricated 100% gauge. Context occupancy and the chat's token/cost totals do not
measure subscription quota, and neither implies that an ACP agent has a paid plan.

External-agent icons are bundled SVGs keyed by runtime identity, so selecting a
GPT or Claude model inside pi, Hermes, Copilot or another agent keeps that agent's
icon. The reasoning slider uses discrete provider-advertised options, a circular
handle and Nexa's paired flowing strands. List mode remains available; both modes
save the same model and reasoning settings, and reduced motion disables the flow.

For API/local connections and endpoint capability resolution, see
[Models and providers](PROVIDERS_AND_MODELS.md). Subscription support follows
the bundled driver contract; it is not a promise of parity with every upstream
runtime feature or account plan.


## Cursor and Grok API keys

Choose **AI Providers → External agents → Cursor** to use a Cursor API key.
The optional masked key field forwards the key as `CURSOR_API_KEY` to the
Cursor runtime. Leave it empty to reuse Cursor CLI sign-in, then check the
connection and select a model from that account's live catalog. Nexa does not
assume that a model available to another Cursor account is enabled for yours.
Cursor documents both [API-key authentication](https://cursor.com/docs/cli/reference/authentication)
and the [ACP integration](https://cursor.com/docs/cli/acp).

Chat negotiates Cursor's parameterized model picker and reads the reasoning choices
for each available model. Older saved variant IDs use the legacy picker when needed.

If Cursor replies “Add a payment method to continue,” check the model on that
turn and the profile's **Default model**. On The X Subscription, Grok and
Composer draw from the included weekly pool. A third-party model such as Claude
uses prepaid credit on eligible plans, even for the first request. Select an
included model in the chat and save it as the Cursor profile default for future
chats. For a payment prompt on an included model, run `agent status` to confirm
the CLI account, then check its remaining weekly usage and reset date under
**Usage** in the Grok dashboard. [Cursor models and pricing](https://cursor.com/docs/models-and-pricing)
and [account usage](https://grok.com/dashboard).

The speed display uses the Copilot SDK's per-request output tokens and API duration.
For ACP and Codex turns with reported output tokens and turn duration, **Agent turn
throughput** includes tool and approval time. A dash means the runtime has not
reported enough information to calculate a rate.

A dashboard can offer separate Cursor and Grok keys. A Grok API key belongs in
Nexa's **xAI** API provider (`https://api.x.ai/v1`); a Cursor key belongs in the
Cursor external agent. They authenticate different APIs. Cursor's Cloud Agents
API is an agent API, not an OpenAI-compatible chat endpoint. The unified
subscription does not make the two key types interchangeable, and
[Grok API usage is billed separately](https://cursor.com/docs/models-and-pricing)
from the shared subscription pool. Nexa never reads another application's
private credential database to guess a key.


## Execution ownership

`DesktopAgentBackend` selects Nexa's direct API executor in `core::llm` or an
externally owned loop in desktop `agent_runtime`. The latter contains separate
Copilot, Codex and ACP adapters. An external agent is not an HTTP model endpoint;
it can use a subscription, its own API connection, or a local model.
Copilot's SDK and Codex's app-server own their model loops. They use the same
Nexa tool dispatcher, approval callback, activity database, cancellation token,
browser observation fence, message persistence and ordered Run Event outbox as
direct chat. Tools retain their actual names and schemas.

Copilot and Codex create one upstream session per Nexa turn; ACP can reuse a completed session only when no Nexa host tools were offered. The driver remains in the backend
when the renderer reloads; reconciliation reads the existing outbox instead of
submitting another upstream turn. Nexa's bounded reference history is supplied
as reference context, without replaying another provider's native tool records.
Historical skill mentions are outside new user input. The upstream runtime owns
compression within its session; Nexa remains the owner of cross-turn history.

Copilot/Codex tool callback IDs are idempotent within the live session. Reusing an ID with
different arguments fails the run. Tool effects are serialized through the
shared dispatcher; invalid schema and denied actions produce structured errors
without an effect. The configured tool budget also applies to external callbacks
(automatic has no hidden lifetime call limit). Completed receipts spill into a
private temporary database so long runs retain idempotency without accumulating
all callback payloads in memory. Renderer reload never replays
callbacks. Process loss terminates the turn; it does not transparently resend
an uncertain action.

## Installed ACP agents

The [bundled catalog](../../shared/external-agent-presets.json) includes
supported directory entries, Hermes and a custom ACP profile. Settings reads the
[official ACP directory](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
through one host-owned cache, checking at most hourly unless explicitly refreshed.
Directory discovery and version activation are separate: each agent keeps its
selected descriptor until **Use version** prepares the candidate and verifies its
ACP handshake. A failed refresh or candidate keeps the previous selection; new
agents also retain their first discovered version. Running sessions keep their
existing process. Model/account discovery remains the agent runtime's authority.
The archived Python Kimi CLI is excluded; select the separately published Kimi
Code adapter to migrate. Existing profiles are not silently redirected. Kiro's
official registry currently provides macOS and Linux distributions, so native
Windows installation is not advertised. Choose OpenCode for new profiles.
Saved OpenCode V2 profiles keep their original registry identity and launcher.
Common CLI entrypoints include:

| Agent | Command | Preparation |
| --- | --- | --- |
| Gemini CLI | `gemini --acp` | Install the official CLI and complete its login |
| Google Antigravity | `agy acp --process-per-session` | Choose the bundled registry release or select an installed AGY executable in Advanced |
| GitLab Duo | `duo acp` | Authenticate in the standalone Duo CLI or run `glab auth login` with `glab` on Nexa's PATH |
| OpenCode | `opencode acp` | Install and configure its native providers/account |
| Hermes Agent | `hermes acp` | Install with the ACP extra and configure its native account |
| GitHub Copilot CLI (ACP) | `copilot --acp` | Use the official CLI login; this route supports native Copilot tools and Nexa host MCP tools |
| Claude Code (ACP) | `claude-agent-acp` | Install the Agent Client Protocol Claude adapter and authenticate Claude Code |
| Codex CLI (ACP) | `codex-acp` | Install the Agent Client Protocol Codex adapter and authenticate Codex |
| Qwen Code | `qwen --acp` | Install and authenticate the official CLI |
| Goose | `goose acp` | Install and configure a native provider |
| Auggie | [`auggie --acp`](https://docs.augmentcode.com/cli/reference) | Authenticate the Augment CLI. The [Auggie 1.x package](https://registry.npmjs.org/@augmentcode%2fauggie/1.3.0) requires Node.js 22.19 or later. |

**Download / check connection** prepares the selected directory version using
its exact `npx`/`uvx` package or official platform archive. An explicit executable
override remains user-managed. Publisher SHA-256 values are verified when
present. Only descriptors obtained from the official HTTPS directory may omit
that pin; Nexa records the observed archive digest and validates the extracted
file tree on reuse. This receipt detects local changes but is not a publisher
signature. Refresh retains reviewed pins only for an unchanged archive URL and
entrypoint. Offline startup uses the last good cache and bundled fallback.
For automatic package preparation, custom arguments belong to the adapter;
Nexa supplies the pinned package invocation. A previously displayed complete
runner prefix for the same package, including its older version, is normalized
to the current reviewed pin without duplication. Explicit executable
overrides retain their complete process argument contract.
Claude's publisher also provides Windows x64 and ARM64 archives. A directory
refresh for the same release keeps their published SHA-256 checksums.
[Claude ACP release assets](https://github.com/agentclientprotocol/claude-agent-acp/releases) ·
[December 13 distribution review](../development/AGENT_CATALOG_EVIDENCE_2026_12_13.md)

Archive installation preserves companion executables and publishes only a
complete extracted directory.
Cached installations are checked against a host-created receipt covering every
extracted file, permission mode and safe link. Missing helpers, changed bytes,
unexpected files or an old/incomplete receipt trigger a fresh pinned download
and atomic replacement; a failed publication restores the preceding directory.
A missing
package runner or unsupported platform produces an actionable setup error.
**Advanced** accepts a JSON argv
array and environment object, including custom ACP servers. These preferences
are encrypted at rest; legacy preferences remain readable. Windows batch shims
reject shell metacharacters in custom arguments; use a native executable when
literal arguments require those characters. Registry inclusion proves a launch
contract, not account access or every upstream feature. External ACP wire
negotiation remains version 1; Zed's private internal protocol is separate.

The working directory follows the current chat automatically. A chat worktree
or project's primary folder takes priority. A projectless chat gets a stable,
separate folder under the application data directory's `workspaces/external-agents`;
catalog discovery uses its own managed folder. An explicitly empty or unavailable
project workspace remains an actionable error rather than selecting another folder.
An optional custom fallback directory is available under **Advanced**, and an
absolute executable path can be supplied when the CLI is not on PATH.
Launch preferences are stored separately from API credentials under the exact
saved profile ID. Editing one profile cannot redirect another profile. A project's
primary workspace folder overrides the profile's fallback directory. The process
cwd and ACP session cwd always agree; Nexa never infers an ACP cwd from its own
process directory. On Windows the launcher respects an explicitly configured
PATH, otherwise includes current registered and common per-user CLI paths. Known
npm shims use their Node entry point to preserve literal argv. Adapter preparation
is part of connecting the selected profile; sign-in requires a separate action.

When a server requires authentication, Settings presents its advertised methods.
Agent methods use the ACP authentication request. Terminal methods open the same
adapter in Nexa's existing terminal, and a successful exit triggers a new connection
check. Editing or closing setup cancels outstanding work. Startup errors include a
bounded, redacted stderr tail, while credential values remain encrypted at rest.
The explicitly selected agent method is saved with the profile and reused when a
fresh process requests authentication. Nexa never selects a method automatically
or invokes terminal login as part of a chat connection.
If that saved attempt is rejected or its process fails, Settings keeps the
advertised recovery choices available. An explicit attempt never retries an old
method, and its acknowledgement counts as success only after session creation.
Changing the selected method participates in the unsaved-settings guard.

**GLM Agent** is the third-party GLM Coding Plan ACP adapter, not ZCode's native
account session. Enter its Coding Plan key in the dedicated password field, pass
`Z_AI_API_KEY`, or use the adapter's own `glm-acp-agent --setup` credential file.
The standard launch checks credential presence before discovery and chat. A
custom executable can supply credentials itself. ZCode account sign-in is not
imported. This key can authenticate the Coding Plan endpoint; it does not imply
pay-as-you-go billing. Mainland and international endpoints must match the key's
service. Select the region in the GLM Agent profile, enter the matching key and
check the connection. Select **glm-5.4** in **Default Model** and save. Existing
profiles keep their selected model until you change it. Changing the region keeps
the key in the password field. Check the connection to verify the new configuration.
Automatic selection uses the adapter's configured endpoint. The selected endpoint
serves model and quota requests. The bundled adapter's web search, web reader and
vision tools use international services. Z.AI lists GLM-5.4 for Lite, Pro and Max, and the mainland
plan also lists GLM-5.3 and GLM-5.3-Flash. Quota eligibility depends on the
provider's supported client and environment.
[Z.AI model switching](https://docs.z.ai/devpack/latest-model) ·
[Mainland Coding Plan](https://docs.bigmodel.cn/cn/coding-plan/overview).
The bundled adapter reports a 1M-token context for GLM-5.4. Older installations
can report the 128,000-token fallback. The context meter reflects the adapter's
report. [Adapter model metadata](https://github.com/stefandevo/glm-acp-agent/blob/v1.21.0/src/llm/glm-client.ts).
The adapter's ACP `authenticate` acknowledgement is a no-op. Discovery confirms
the connection and available models, not key validity, quota or subscription
entitlement. A missing key is reported before any prompt is sent.

For **Google Antigravity**, use **Settings → AI Providers → Add Provider →
External agents**. The managed release runs the CLI's native ACP server.
If you already use AGY, set the absolute path to `agy` or `agy.exe` under
**Advanced** and leave the argument override blank. Check the connection and
choose a sign-in method offered by that CLI if prompted. Older profiles that
point to `agy_acp_server` need their executable and arguments updated.

**GitLab Duo** runs the experimental ACP command from the standalone CLI.
For an existing installation, select the `duo` executable under **Advanced**
and leave the argument override blank. Version 10.5.0 or later accepts
`acp` without a feature flag. Set up credentials before checking the
connection. The CLI also accepts `GITLAB_HOST` and `GITLAB_TOKEN` in the
profile environment. A token there takes precedence over saved CLI logins.
[GitLab Duo authentication](https://docs.gitlab.com/user/gitlab_duo_cli/use/#authenticate-the-gitlab-duo-cli)

If session creation instead fails with a generic configuration error, Settings
retains both the diagnostic and the advertised native setup methods. This does
not classify the error as an authentication failure, mark the connection as
verified or permit saving an unverified selection. Runtime chat still propagates
the failed session. RPC diagnostics include bounded redacted messages and stderr,
retaining the final cause of long startup tracebacks without exposing arbitrary
error payloads.

Transient connection and configuration handshakes reconnect through the same
five-attempt backoff policy used by Nexa's model connections. Cancellation stops
the wait immediately. A native prompt is never blindly replayed after tool effects
may have started: interruptions retain the existing resumable checkpoint and
partial output. Native Codex retry notices remain visible while its own loop is
recovering. An incomplete Nexa tool callback returns a validation result to that
loop for correction, with no effect or malformed transcript record; normalized
arguments share the same execution receipt for replay.

A first package-runner installation shares the archive installer's ten-minute
startup window; later session/authentication operations keep their own deadlines.
Closing setup cancels the owned process tree. Reviewed `runnerArgs` belong to the
package manager, while profile arguments still belong to the ACP adapter. For
example, Minion Code 0.1.44 is constrained to its compatible Python ACP SDK rather
than resolving an incompatible newer SDK on every fresh install. Registry import
preserves such a constraint only while the exact package pin remains unchanged.

The Windows audit on 2026-10-13 exercised all 43 presets through real adapters
with isolated homes. Gemini, Claude, Copilot and OpenCode created sessions;
Codex, Qwen and Pi reached their advertised authentication boundary. Pi still
requires its separate CLI (the audit used 0.81.0 with pi-acp 0.0.34); installations
that expose only `pi.exe` can set the adapter's `PI_ACP_PI_COMMAND`. Hermes 0.21.7
with ACP extras initialized and exposed its terminal setup method; an empty
provider configuration returned a session error, not a verified connection.
These checks did not request authentication or inference.

Some published registry entries have upstream limitations that a successful
download cannot resolve:

| Audited release | Confirmed limitation |
| --- | --- |
| Agoragentic 1.3.0 | The published package omits authentication IDs and the ACP chat session methods; it exposes MCP-style tool methods instead. |
| Cortex Code 1.0.73 Windows | Its archive includes Unix venv links, including `/usr/bin/python3.12`; Nexa does not bypass archive containment checks. |
| Devin 3000.11.3 Windows | The isolated process fails to determine its config directory despite an explicit APPDATA. The cause is unresolved, not assumed to be authentication. |
| Harn 0.10.165 | Session admission requires a nonstandard `environmentPolicy` field. Nexa does not invent an environment grant. |
| Minion Code 0.1.44 Windows | The SDK constraint restores imported APIs, but its global stdout redirection sends the older SDK's Windows protocol writer to stderr. A publisher fix is still needed for Windows ACP. |

Settings keeps genuine startup/session errors visible. A completed handshake,
native setup availability and a created session are distinct outcomes; none
alone verifies account quota or a model response.

**Check connection** runs `initialize` and `session/new` without a prompt. It
loads the real catalog, not a hard-coded cloud model list. Success means the
session was created; it does not prove an account has quota or can infer.
Config-options model selection is preferred when advertised; legacy
`models`/`session/set_model` remains supported. Model IDs are opaque and an
unconfirmed change fails before submission. A runtime without model discovery
can expose only its own default. API keys/endpoints cannot be saved on a runtime
profile, and unavailable models never silently switch providers.

Native select options are discovered, including mode, provider and reasoning.
Provider/mode changes are applied before model selection, and model-dependent
options are refreshed afterward. Successful native responses replace the complete
option list; normalized values (such as Qwen's default reasoning level) are kept.
Reasoning controls appear below the chat composer, with a list or intensity
slider presentation. Both send the same advertised option IDs, including opaque
ACP values; Settings no longer duplicates the reasoning toggle.
The final model must still match the user's selection. Model-dependent preferences
are bound to the model verified in Settings, so a chat model switch cannot replay
obsolete effort/Fast options. Discovery returns replacement choices after a saved
model retires; inference rejects it until the user selects a replacement.
Available native slash
commands are sent verbatim without a Nexa instruction wrapper; running a command
in a fresh session does not consume the pending project context for its next prompt.
Namespaced commands retain their prefix. Silent command completion emits a typed
status receipt without inventing an assistant reply. Queued commands and ordinary
steering messages execute as separate prompts so the latter are not swallowed.

Chat sessions expose the active Nexa tool catalog as `nexa-host`. Nexa supplies an absolute-path stdio executable in `session/new`, the transport required by [ACP v1](https://agentclientprotocol.com/protocol/v1/session-setup). The subprocess forwards requests to a private loopback listener for this turn. Each call goes through the existing Nexa approval, workspace, cancellation and receipt checks; native tool reports are display events and never trigger a second execution. Discovery and sign-in do not receive this bridge. When the turn ends, the host revokes access. A later turn with host tools gets a new capability and a new session because MCP requests do not identify their originating ACP turn.

Profiles can also explicitly select enabled user-managed MCP connectors to forward.
Stdio is supported by ACP; HTTP/SSE requires the agent's advertised capability.
Selected connector environment variables/headers are passed to the native agent,
which owns execution and permissions. Built-in Nexa connectors are not forwarded.

On Windows, an isolated ACP worker uses the configured WSL distribution's
Bubblewrap and `/usr/bin/python3`. Nexa starts an authenticated loopback
endpoint in that distribution and forwards MCP requests over a private process
pipe. HTTP-capable adapters use this endpoint directly. Stdio-only adapters
use a helper inside the checkout sandbox. Ending the turn closes the endpoint.

The agent’s own ACP tools execute in the external process with its native configuration and
permission policy. Nexa projects `tool_call` reports with `providerExecuted` and
does not run them again. ACP permission requests use Nexa's approval UI, bind to
the profile, working directory and stable action arguments, and select only a
corresponding one-time option. Transient RPC/session IDs do not invalidate a
reusable Nexa decision, but incomplete action details remain invocation-specific.
A reusable Nexa decision is never promoted into an upstream `allow_always` grant.
Nexa advertises and serves text-file and terminal RPCs. File access uses the
existing workspace/source policy; writes retain checkpoints and change records.
Terminals preserve cwd/environment, bound output, stream their state into tool
cards, and support asynchronous wait, kill and release with process-tree cleanup.
Commands without argv use the host shell, as required by Goose; explicit argv
remains literal. Native tool reports, including file diffs and released terminal
output, are projected without executing their effects again. These client services
do not sandbox the external process's own tools.

Native questions with multiple one-time choices require the exact selected
answer. Generic allow-all policy and reusable tool approval cannot choose an
answer or promote a one-time decision into a permanent native grant.
The same exact-choice flow is available on the phone and projects a selected
answer separately from an allowed/denied tool permission. Waiting for an answer
does not block filesystem requests, terminal output or cancellation.

Text/thinking, native tool lifecycle, context usage snapshots and final message
IDs flow through the existing ordered outbox. On a fresh ACP turn Nexa puts the
current request ahead of reference material. This keeps it visible to adapters
that flatten text blocks and retain only a prefix. Nexa uses the standard
`systemPrompt` append mode for fixed host guidance only when the adapter
advertises it. User messages, prior turns and skill text never enter that field.

Nexa targets 128 KiB for ACP text by reducing generated context first. It keeps
recent history, labels excerpts and includes complete instructions for active
skills that fit. When skill activation is available, a compact index lets the
agent request additional skills by ID. Without that tool, an oversized active
skill produces a notice. The text target never clips the current request.
The full JSON-RPC frame, including any encoded images, must fit in 8 MiB.
An oversized frame fails before transmission. An adapter or model can still
impose its own limits.

Completed sessions without host tools can reuse their conversation when the
profile, transcript and launch configuration still match. A warm turn sends
only new input and changed context. For a tool-enabled turn, Nexa revokes the
old bridge and asks adapters that advertise [session closure](https://agentclientprotocol.com/protocol/v1/session-setup)
to close the session. After confirmation it can reuse the initialized process.
Every such turn has a new session, a fresh bridge and a new check of the
selected options. An unsupported or stalled close falls back to a fresh process.
Nexa keeps at most four idle connections for up to five minutes. A change of
account, workspace, tool permissions, model or privacy policy invalidates reuse.
An installed executable has 25 seconds to acknowledge initialization. Package
runners such as npx and uvx retain a ten-minute window for first installation.
These handshake deadlines do not limit generation or tool execution.
Interrupted actions are never replayed automatically. Startup and
waiting stages project into a single compact composer status row. Live renderer
reload reads the existing outbox without resending a prompt. Nexa injects text into an active
turn when the adapter advertises `_session/steering`. Baseline ACP cancels the outstanding
prompt, reconciles open tool reports and sends the correction in the same session.
Native slash commands retain their own prompt. A follow-up accepted as a
command finishes is delivered separately before the turn closes.
Stop sends `session/cancel` and tears down the process tree; transport loss and
incomplete/unknown stop reasons retain partial text without emitting success.
Native tool reports must finish before a successful terminal event. Context
usage is not added as billable usage; missing native token/cost data is not
estimated from an API price table.

Context usage retains the native capacity, occupied tokens and provider/model
identity. Compaction can lower occupancy; billing remains cumulative and separate.
Copilot's `session.usage_info`, Codex's thread token snapshot and ACP's `usage_update`
feed this state through live events and durable conversation usage. Switching
models cannot reuse another runtime/model's context capacity. Completed progress
and questions are checkpointed during a turn instead of consuming a lifetime
block limit. Copilot's event queue is drained into a temporary spool so a slow
renderer/database does not lose ephemeral usage, filter or completion events.

AI Usage also records external-runtime consumption in the same invocation ledger
as API calls. Codex cumulative token snapshots and Copilot usage events are
persisted while the turn runs and settled on success, cancellation, or failure.
Repeated snapshots do not add consumption again; model changes retain separate
model attribution. External records aggregate a runtime turn per model, so their
request count is not an inferred count of hidden native model calls.

ACP adapters that supply `session/prompt` response `usage` are supported. Gemini
CLI reports per-prompt totals; Hermes currently reports cumulative session totals,
so Nexa retains a baseline with the pooled ACP session and records only the new
consumption. Counter resets start a new accounting epoch. Missing snapshots keep
the last valid baseline; later catch-up usage includes the intervening consumption
and is explicitly marked as a session interval observed on that turn, not an
exact per-turn measurement. Cache and reasoning details never get added to a
provider's already reported total. Adapters such as pi ACP that only expose
context occupancy retain an unknown usage record. Subscription price and account
quota are not fabricated from these token totals.

Nexa's tools, subagent scheduler, MoA and strict read-only Plan
policy are not exposed by this ACP adapter. The composer hides controls it cannot
honor. Native agent tool/configuration capabilities remain owned by that agent.
Image input requires the runtime's advertised capability. Upstream persisted
session/load, native audio and interactive terminal login are not implemented.
Nexa's explicit checkpoint Resume can continue in a fresh native session after
restart, carrying retained output and reconciliation instructions. It does not
claim exact restoration of an interrupted native tool or replay it automatically.

Protocol references: [Zed external agents](https://zed.dev/docs/ai/external-agents),
[ACP v1](https://agentclientprotocol.com/protocol/v1/initialization),
[Gemini authentication](https://geminicli.com/docs/get-started/authentication/),
[OpenCode ACP](https://opencode.ai/docs/acp/),
[Hermes ACP](https://github.com/NousResearch/hermes-agent/blob/main/website/docs/user-guide/features/acp.md).

Malformed historical activity records or event journals are isolated by their
database key. Their original rows remain available for repair, and their IDs
cannot be observed, mutated or reused as valid activities. Unrelated new chats
retain durable activity storage. SQL/storage failures still fail initialization;
the runtime does not silently switch to an in-memory journal.

## Official runtime boundaries

- Copilot uses the pinned SDK/verified CLI in Empty mode, explicitly selects
  custom Nexa tools and denies native permissions. Its official home remains the
  credential owner; Nexa does not copy tokens. During an active exchange, text steering uses the
  SDK’s immediate delivery mode. Inputs queued before the session becomes active
  or after the exchange settles are sent as follow-ups in the same session.
  Empty mode's forced keychain-disable environment setting is overridden with
  the caller's original setting, so enrollment and execution use the same
  system-keychain or explicitly selected file credential backend.
  Nexa registers the complete custom tool inventory and explicitly enables the
  SDK's deferred discovery. Assigned worker controls stay immediately available.
  Discovered definitions keep their Nexa callbacks,
  and editing tools remain callable above the SDK's default deferral threshold.
  The separately labelled Copilot CLI ACP
  route retains native tools and permissions alongside its Nexa host MCP connection.
- Codex uses a fresh ephemeral app-server thread, no executor environments,
  read-only policy and disabled shell, web, plugins, hooks, agents and automation.
  Effective MCP names and skill paths are inventoried and disabled for that
  thread without changing global config. An inventory error prevents submission.
  This enumeration is not an OS sandbox or an atomic ban on skills created after
  the inventory. The supported CLI must accept the complete execution contract.
  Its stock executor-permission prompt is disabled because it incorrectly labels
  Nexa's host tools as read-only. Nexa supplies the actual host-tool scope and
  approval guidance; the Codex executor's read-only policy remains enforced.
- During a workspace task, the Codex subscription route groups the permitted file,
  shell and desktop tools under `nexa`. For example, a code-mode model can call
  `tools.nexa__list_dir` when directory access is enabled. The thread receives
  the callable names even when its MCP resource list is empty. Older app-servers
  that reject the namespace parameter receive flat tools and matching instructions.
  The separate Codex ACP route receives its filtered host tools through `nexa-host`.
- Codex reserves the `mcp__` dynamic-tool namespace. Nexa sends stable protocol
  aliases and restores the original registered names at dispatch, preserving
  connector identity, permission rules and tool receipts. Runtime warnings remain
  visible in the status row and ordered trace.
- Codex native clock requests receive the actual host time. Native asynchronous
  questions/status are persisted visibly, and are never interpreted as terminal
  answers. Real user replies use `turn/steer`; no suggested option is auto-sent.
  Unknown native requests receive a correlated error and terminate visibly.
- Copilot assembles response chunks by `apiCallId` and `chunkIndex`; empty
  reasoning-boundary chunks count toward completeness but reasoning is not
  included in the answer. Missing or conflicting chunks cannot emit success.
  Completed responses are saved before queued steering is submitted.
  Retry events must match the active native turn. They discard its abandoned
  completed and delta-only drafts before failure recovery and clear the same
  live blocks with canonical snapshots, preserving already-saved responses.
- The final response carries its exact persisted assistant message ID. The
  event outbox commits the closing event, task status and open conversation
  turn together; the ID must belong to that conversation and turn. Existing
  tool traces and already-finalized API turns are preserved.
- Subscription drivers validate the selected model and reasoning level before
  inference. There is no automatic switch to another model or API credential.
- Copilot and Codex parents use Nexa's worker scheduler after authentication.
  On eligible tasks the host dispatches assigned read-only roles before the
  first prompt. Workers use the validated binding for that role. The parent
  receives the launch acknowledgements and waits for results before completing.
  Planning, explicit opt-outs and child sessions skip automatic delegation.
  The host never converts a subscription login into an API key.
- Manual `/compact` is unavailable for subscription conversations. Its API
  summarizer cannot consume an official subscription login; the action is hidden
  and direct requests fail before constructing an HTTP provider. The native
  runtime continues to manage context inside each active turn.
  This also excludes Nexa's history-mode context Fork for every external-agent
  route. A copied Nexa conversation is not a fork of hidden native runtime state;
  ACP only reuses a completed session when its conversation-history fingerprint
  still matches. A changed history starts a fresh native connection.

## Reconciliation and microphone behavior

Dictation and next-turn orchestration controls remain available while the
current response streams. Changing Nexus, quality or MoA updates the next-turn
selection; it does not mutate the already-running executor. The recording dock
expands above the controls and remains mounted through its exit animation,
respecting reduced-motion preferences.

The heartbeat carries the committed event high-water mark. Receiving a heartbeat
does not postpone the recovery watchdog, so an alive backend cannot indefinitely
hide missing messages. Expanded browser controls are positioned inside the app's
content area. Native webview getters run outside the shared browser mutex, and
trusted native input checks execute on the UI thread to avoid cross-thread waits.

Official legacy Qwen microphone presets migrate once to
`dashscope_realtime_asr` / `qwen3-asr-flash-realtime`. The live WebSocket uses
server VAD, publishes interim text while recording, and finishes with
`session.finish`. Ordered utterance finalization retains earlier sentences and
flushes the last sentence. User composer corrections retain ownership. Custom
HTTP endpoints stay final-only and remain labelled as such; they are not silently
converted into a guessed WebSocket service. After migration, explicitly choosing
a batch preset is preserved across settings saves and reloads.

## Verification

Automated contracts cover native event projection, async question persistence,
tool idempotency/schema failures/budget/cancellation, provider enrollment and
model/reasoning selection, recording composer behavior, browser control bounds
and event reconciliation. Ignored desktop tests named `native_*` explicitly opt
into the user's official login and one read-only tool inference. They assert a
fresh tool nonce reaches the streamed answer, executes once, persists once, and
emits one terminal event through the real forwarder/outbox, and closes the turn
with the exact final assistant ID before delivery. They are not run by ordinary CI.

Additional opt-in native edit tests use the full tool catalog and real read/edit
implementations against one disposable temporary file. Deterministic ACP peers
exercise config replacement, provider/model dependency, Unicode filesystem edits,
terminal polling beyond 512 requests, released output, native choices, cancellation
and context compaction. Passing these contracts is not a claim that every external
CLI version or account has passed live inference; Check connection reports this
boundary explicitly.

Implementation: [subscription drivers](../../apps/desktop/src-tauri/src/agent_runtime),
[account enrollment](../../apps/desktop/src-tauri/src/commands/subscription_accounts.rs),
and [external tool session](../../crates/core/src/agent/external_tools.rs).
The latter owns callback idempotency and the subscription callback budget;
it is distinct from the direct API executor's tool-batch accounting.

Phone chat reuses these desktop drivers. Live capture uses the separate
[Voice and Live](LIVE.md) connection rules; an official subscription login is
not handed to a guessed realtime API endpoint.
