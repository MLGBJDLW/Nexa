# Protocol Exits

[Documentation](../README.md) / [Category overview](README.md)

Protocol exits let other agents or hosts call bounded Nexa capabilities. They
are not native plugins. They are host-owned interfaces with explicit source
scope, approval policy, and exported capability lists.

The desktop app serves a read-only MCP export with candidate status. ACP and
A2A exports are in design. [Protocol definitions](../../crates/core/src/protocol_exports.rs).

## Ordering

Nexa should add protocol exits in this order:

1. MCP server mode
2. ACP agent mode
3. A2A agent mode

MCP server mode comes first because MCP is already part of Nexa as a connector
client, and top agent products commonly use MCP as the tool execution protocol.
ACP and A2A should wait until the scoped MCP server export is tested.

## Share selected knowledge sources

Open **Settings → Models & Embedding → Share knowledge via MCP**. Select
one or more indexed sources, then approve the source paths in the native dialog.
Copy the displayed configuration into your MCP client's server settings.
The generated command starts the installed desktop executable with
`--nexa-mcp-stdio`. Each grant has its own authenticated loopback listener.
Treat the configuration as a secret because anyone who has it on the same
computer can read the approved sources.

Clients can call these four tools.

- `search_knowledge_base`
- `retrieve_evidence`
- `list_sources`
- `get_document_info`

Exported searches use the local full-text and graph indexes. The desktop app's
configured cloud embedding credentials stay outside the export.

Use **Revoke access** in the same panel to invalidate the configuration.
Quitting Nexa also ends all grants. Moving or deleting an approved source
invalidates its grant. A new session requires a new approval and
configuration. Results carry local, read-only evidence metadata.

## Trust Requirements

Every protocol exit must:

- require explicit source scope
- require approval for any capability that can write, execute, access network,
  or cross a trust boundary
- expose a fixed tool/capability list by maturity stage
- keep credentials out of model-visible protocol payloads
- tag exported evidence with local or external trust metadata
- provide tests for protocol request validation and denied operations

## Non-Goals

Protocol exits should share scoped evidence and bounded workflows while
retaining the desktop assistant's trust model. The implemented
[paired phone surface](../guides/remote-access.md) uses its own authenticated typed
transport and is not an MCP, ACP, or A2A export.
