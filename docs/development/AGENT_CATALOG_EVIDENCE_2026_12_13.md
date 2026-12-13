# Runtime model and ACP distribution review, December 13, 2026

[External agent setup](../guides/SUBSCRIPTION_AGENTS.md)

## Bundled adapters

The [official ACP directory](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json)
contained 47 IDs. The reviewed response had SHA-256
`d381916cb1875ca3f7617f2f24a549914f9c16a30bd64018ab9db77368098481`.
Nexa bundles all 46 active entries, including [GitLab Duo](https://docs.gitlab.com/user/gitlab_duo_cli/use/#use-the-gitlab-duo-cli-in-an-acp-client).
The retired legacy `kimi` adapter stays excluded. `kimi-code` remains available.
The two OpenCode IDs share one picker entry. Hermes and the custom ACP
profile are local launch options outside the directory.

The comparison updated 26 release pins. Public metadata for all 23 npm and
two PyPI pins matched the exact versions, included integrity data and carried
no deprecation or withdrawal flag. Three entries offer both a package and
platform binaries. All 146 bundled binary descriptors have a SHA-256 digest.
For hashes omitted upstream, the import retained reviewed pins only when the
archive URL and executable were unchanged. The updated pins also use these
publisher records.

| Adapter | Verification |
| --- | --- |
| Claude ACP | [Release v0.117.1](https://github.com/agentclientprotocol/claude-agent-acp/releases/tag/v0.117.1) includes the additional x64 and ARM64 Windows ZIPs. |
| Cursor | Checked all six per-archive `.sha256` files from the publisher, including [Windows x64](https://downloads.cursor.com/lab/2026.12.10-bbb5732/windows/x64/agent-cli-package.zip.sha256). |
| Devin | Matched all six archive URLs against the [3000.17.16 manifest](https://static.devin.ai/cli/3000.17.16/manifest.json). |
| Junie | Matched all six archives against the [4289.3 release assets](https://github.com/JetBrains/junie-acp-release/releases/tag/4289.3). |

## Models discovered at runtime

Account access and local installations determine the final picker contents.
[Codex](https://github.com/openai/codex/blob/main/codex-rs/app-server/README.md)
uses paged `model/list` results. [Copilot](https://github.com/github/copilot-sdk/blob/main/nodejs/src/client.ts)
uses the SDK model list. ACP profiles consume model choices from session
configuration or the session model list. [Hermes](https://github.com/NousResearch/hermes-agent/blob/f4affc580d2df8a28cb18286d6f5abf7e00dcec9/acp_adapter/model_catalog.py)
also filters choices according to provider configuration and account discovery.
The [GLM adapter](https://github.com/stefandevo/glm-acp-agent/blob/v1.21.0/src/llm/glm-client.ts)
now carries native GLM-5.4 metadata.

All 17 prior Ollama suggestions and eight additional local tags returned
public manifests with model or tensor layers. The [Ollama library](https://ollama.com/library?sort=newest)
also lists cloud-only tags. [Installed tags](https://docs.ollama.com/api/tags),
[LM Studio](https://lmstudio.ai/docs/developer/openai-compat/models) and Strata
remain host-specific.

This audit covered public metadata, launch arguments, account-cache behavior
and settings flows with simulated model discovery. It did not download
adapters, access user credentials, run paid inference or verify entitlements.
