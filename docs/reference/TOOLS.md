# Tool Reference

[Documentation](../README.md) / [Category overview](README.md)

Nexa ships with built-in tools that the AI agent can call during conversations,
plus tools from enabled MCP connectors. Knowledge tools use source scope;
file tools apply the configured file-access mode. Network, shell, desktop, connector, and live-terminal
tools declare separate trust and approval boundaries; they are not described as
knowledge-base reads.

## Conversation goals

Use `/goal <objective>` to start work in a conversation. A new objective replaces
the previous one. The desktop app and phones with goal support use the same
conversation state. Pairing requires a host that advertises `chat-goal-v1`.

| Command | Effect |
| --- | --- |
| `/goal` or `/goal status` | Show the objective, status, automatic continuation count and latest progress or evidence note. |
| `/goal --turns 5 <objective>` | Allow five automatic continuations after the initial request. Omit this option to leave the count open. |
| `/goal pause` | Pause goal work and keep its progress. Ordinary chat leaves a paused goal alone. |
| `/goal resume` | Continue the same goal with its remaining allowance. An exhausted allowance renews on explicit resume. |
| `/goal resume 3` | Start a new allowance of three automatic continuations. |
| `/goal clear` | Remove the goal. Conversation history stays available. |

An automatic continuation retains the current run's tool limits, approval
decisions and cancellation controls. It never creates a duplicate user message.
User corrections take priority. The agent can save progress or explain a
specific blocker through `update_goal`. A completion request includes evidence
and takes effect after project checks, the final evidence audit and answer
persistence. Check the latest reply before resuming a goal paused for lack of
progress. Plan Mode can analyze the objective without executing it.

## Schema authority and discovery

The runtime registry and each tool's executable schema are authoritative for
parameters and availability. The focused descriptions below explain usage and
boundaries; use `tool_search` to inspect the enabled tools for the current run.
Feature flags, the desktop host, configuration, and permissions can restrict
what is callable.

The following index is generated from the core JSON definitions with root
`npm run docs:generate`; `npm run docs:check` detects drift. It is a source-schema
index, not a promise that every listed tool is enabled in every conversation.
Some host tools and delegation schemas are assembled in Rust; see
[core registration](../../crates/core/src/tools/mod.rs),
[terminal integration](../../apps/desktop/src-tauri/src/terminal_agent_tool.rs),
and [subscription execution](../guides/SUBSCRIPTION_AGENTS.md).

<!-- BEGIN GENERATED TOOL SCHEMAS -->

| Core schema | Purpose (abridged; follow the schema for full rules) |
| --- | --- |
| [`agent_harness_dry_run`](../../crates/core/prompts/tools/agent_harness_dry_run.json) | Run a read-only readiness preview for the local agent harness |
| [`archive_output`](../../crates/core/prompts/tools/archive_output.json) | Archive an agent response or generated content as a new document in the knowledge base |
| [`automation`](../../crates/core/prompts/tools/automation.json) | Create and manage durable Nexa scheduled tasks / cron jobs (定时任务、自动化、提醒) directly from chat |
| [`browser_evidence_capture`](../../crates/core/prompts/tools/browser_evidence_capture.json) | Open and inspect a public or loopback local-development web page in a real browser |
| [`code_intelligence`](../../crates/core/prompts/tools/code_intelligence.json) | Find source-scoped code symbols or textual references in registered local source directories |
| [`code_review`](../../crates/core/prompts/tools/code_review.json) | Inspect the local code review selected by the user in /review, and record structured findings |
| [`compare_documents`](../../crates/core/prompts/tools/compare_documents.json) | Compare content between two documents or chunks, showing differences and similarities |
| [`compile_document`](../../crates/core/prompts/tools/compile_document.json) | Check the compilation status of knowledge base documents |
| [`computer_control`](../../crates/core/prompts/tools/computer_control.json) | Perform one approved Windows action against a fresh, single-use observation |
| [`computer_observe`](../../crates/core/prompts/tools/computer_observe.json) | Observe the local Windows desktop without changing it |
| [`context_history`](../../crates/core/prompts/tools/context_history.json) | Recover exact text and tool results in the current conversation |
| [`create_file`](../../crates/core/prompts/tools/create_file.json) | Create, overwrite, or incrementally append UTF-8 plain-text files at the specified path |
| [`desktop_automation`](../../crates/core/prompts/tools/desktop_automation.json) | Discover and launch installed Windows applications, or open/reveal source-scoped files |
| [`download_asset`](../../crates/core/prompts/tools/download_asset.json) | Download a supported public image asset (JPEG, PNG, WebP, or GIF) into the workspace with SSRF, redirect-hop, content-type, size, and output-path validation |
| [`edit_file`](../../crates/core/prompts/tools/edit_file.json) | MUTATION ONLY: replace text in an existing plain-text file, or create one with explicit content |
| [`evaluate_decisions`](../../crates/core/prompts/tools/evaluate_decisions.json) | Evaluate supplied text or serialized JSON with the configured System One provider (TypeSafe Jev or a compatible endpoint) |
| [`extract_image_text`](../../crates/core/prompts/tools/extract_image_text.json) | Extract visible text from a local image using the app's PaddleOCR runtime |
| [`fetch_url`](../../crates/core/prompts/tools/fetch_url.json) | Fetch and read the text content of a public web page with SSRF and redirect-hop validation |
| [`generate_image`](../../crates/core/prompts/tools/generate_image.json) | Generate an image using the provider configured in Settings and return an in-chat preview artifact |
| [`get_chunk_context`](../../crates/core/prompts/tools/get_chunk_context.json) | Retrieve a chunk and its surrounding parent/child context window from the same document, ordered by chunk_index |
| [`get_document_info`](../../crates/core/prompts/tools/get_document_info.json) | Get detailed metadata about a specific document in the knowledge base by its path or document ID |
| [`get_goal`](../../crates/core/prompts/tools/get_goal.json) | Read the durable execution goal for the current conversation, including its objective and lifecycle status. |
| [`get_related_concepts`](../../crates/core/prompts/tools/get_related_concepts.json) | Explore the knowledge base at a high level: browse the wiki index, generate a Map of Content for a topic, find hot concepts, get exploration suggestions, view query trends, or i... |
| [`get_statistics`](../../crates/core/prompts/tools/get_statistics.json) | Get knowledge base statistics including total sources, documents, chunks, storage size, and last indexed time |
| [`glob_files`](../../crates/core/prompts/tools/glob_files.json) | Find files and directories by glob pattern inside registered source directories using a safe ripgrep-style traversal that respects source scope, hidden-file settings, and gitign... |
| [`judge_subagent_results`](../../crates/core/prompts/tools/judge_subagent_results.json) | Adjudicate or rank multiple delegated worker results using a structured rubric |
| [`list_dir`](../../crates/core/prompts/tools/list_dir.json) | List contents of a directory |
| [`list_documents`](../../crates/core/prompts/tools/list_documents.json) | List documents in a specific knowledge-base source |
| [`list_sources`](../../crates/core/prompts/tools/list_sources.json) | List all registered knowledge-base sources |
| [`manage_agent_memory`](../../crates/core/prompts/tools/manage_agent_memory.json) | Record, search, list, or delete local agent procedural memories |
| [`manage_persona`](../../crates/core/prompts/tools/manage_persona.json) | List available personas, inspect the current conversation persona, or switch the active conversation persona for future turns |
| [`manage_playbook`](../../crates/core/prompts/tools/manage_playbook.json) | Create, update, list, get details of, add citations to, or delete a playbook |
| [`manage_project_memory`](../../crates/core/prompts/tools/manage_project_memory.json) | List, search, record, update, archive, or delete memories for the active Project |
| [`manage_skill`](../../crates/core/prompts/tools/manage_skill.json) | List, inspect and activate skills, read bundled resources, and run declared script helpers through their sandbox |
| [`manage_source`](../../crates/core/prompts/tools/manage_source.json) | Add, remove, or refresh knowledge source directories |
| [`manage_user_memory`](../../crates/core/prompts/tools/manage_user_memory.json) | List, search, record, update, or delete cross-session user memories |
| [`mcp_context`](../../crates/core/prompts/tools/mcp_context.json) | Discover MCP resources, URI templates and prompt templates |
| [`office_artifact`](../../crates/core/prompts/tools/office_artifact.json) | Inspect, assess, create, edit, verify, publish, discard, or restore DOCX, XLSX, and PPTX through Nexa's OfficeArtifactEngine |
| [`open_in_nexa`](../../crates/core/prompts/tools/open_in_nexa.json) | Open an authorized local file inside Nexa |
| [`prepare_document_tools`](../../crates/core/prompts/tools/prepare_document_tools.json) | Check or prepare the local Python-backed document tools used by the Office skills |
| [`project_tool`](../../crates/core/prompts/tools/project_tool.json) | Discover, describe, and run source-scoped project-local tool manifests |
| [`query_knowledge_graph`](../../crates/core/prompts/tools/query_knowledge_graph.json) | Query the compiled entity relationship graph as a compact navigation index before retrieving full evidence |
| [`read_file`](../../crates/core/prompts/tools/read_file.json) | Read an authorized local file by path |
| [`read_files`](../../crates/core/prompts/tools/read_files.json) | Read up to 20 local files under read_file scope/privacy rules |
| [`record_verification`](../../crates/core/prompts/tools/record_verification.json) | Record what was verified before finishing a multi-step task |
| [`reindex_document`](../../crates/core/prompts/tools/reindex_document.json) | Trigger re-indexing of a specific document by path or an entire source directory |
| [`request_user_input`](../../crates/core/prompts/tools/request_user_input.json) | Ask the user one to six concise, structured questions when their input is genuinely needed |
| [`retrieve_evidence`](../../crates/core/prompts/tools/retrieve_evidence.json) | Retrieve up to 20 evidence chunks by their IDs, including retained historical versions |
| [`run_health_check`](../../crates/core/prompts/tools/run_health_check.json) | Run knowledge base health diagnostics to find stale documents, orphaned content, duplicate entities, and coverage gaps |
| [`search_by_date`](../../crates/core/prompts/tools/search_by_date.json) | Browse documents by modification/creation date range |
| [`search_files`](../../crates/core/prompts/tools/search_files.json) | Search plain-text files by content inside registered source directories, similar to a safe rg/ripgrep query |
| [`search_knowledge_base`](../../crates/core/prompts/tools/search_knowledge_base.json) | Search the local knowledge base using graph-guided hybrid retrieval: entity/document graph planning, full-text search, vector search, graph expansion, and reranking |
| [`search_playbooks`](../../crates/core/prompts/tools/search_playbooks.json) | Search existing playbooks by topic or keyword |
| [`search_sessions`](../../crates/core/prompts/tools/search_sessions.json) | Find prior visible messages in this project, excluding the current turn |
| [`spawn_subagent_batch`](../../crates/core/prompts/tools/spawn_subagent_batch.json) | Spawn a batch of short-lived subagents for research, critique, comparison, or staged workflows |
| [`spawn_subagent`](../../crates/core/prompts/tools/spawn_subagent.json) | Start an isolated subagent and immediately return its stable agent id |
| [`submit_feedback`](../../crates/core/prompts/tools/submit_feedback.json) | Submit feedback (upvote, downvote, or pin) on a search result chunk to improve future search relevance |
| [`summarize_document`](../../crates/core/prompts/tools/summarize_document.json) | Retrieve all indexed chunks of a document in order, suitable for full-document summarization |
| [`synthesize_speech`](../../crates/core/prompts/tools/synthesize_speech.json) | Turn text into a spoken-audio preview using the cloud TTS provider configured in Settings |
| [`tool_search`](../../crates/core/prompts/tools/tool_search.json) | Search the enabled built-in and MCP tool catalog by name and description |
| [`update_goal`](../../crates/core/prompts/tools/update_goal.json) | Update the durable execution goal for the current conversation |
| [`update_plan`](../../crates/core/prompts/tools/update_plan.json) | Show the user one execution checklist for substantial multi-step work |
| [`update_scratchpad`](../../crates/core/prompts/tools/update_scratchpad.json) | Save a concise factual handoff note for this conversation |
| [`web_research_context`](../../crates/core/prompts/tools/web_research_context.json) | For in-depth research, comparisons and source verification, search the configured web providers and read the top pages in parallel |
| [`web_search`](../../crates/core/prompts/tools/web_search.json) | Search public pages using the configured provider priority |
| [`workspace_rules`](../../crates/core/prompts/tools/workspace_rules.json) | Read the user-owned AGENTS.md/AGENTS.override.md rules applying to a workspace file or directory |
| [`write_note`](../../crates/core/prompts/tools/write_note.json) | Create or update a note file in the knowledge base |

<!-- END GENERATED TOOL SCHEMAS -->

---

## 🔍 Search & Retrieval

### `tool_search`

Search the enabled built-in and MCP tool catalog by name and description. `tool_search` is the resident discovery lane for dynamic tool visibility: when a needed enabled tool is hidden from the current model step, matching results activate that tool for the next step. Disabled MCP connectors are not discoverable until connected.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `query` | string | yes | Natural language query or tool-name fragment |
| `limit` | integer | no | Max matches, 1-20 (default 8) |

> **Example:** Ask which enabled tool should handle source-scoped text search, document comparison, or an enabled connector capability.

---

### `search_knowledge_base`

Hybrid full-text (BM25) and vector search across all indexed content. Returns evidence cards with content, source paths, relevance scores, chunk IDs for citation, and trust metadata. Supports batch queries via the `queries` parameter for synonym/variant expansion in a single call.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `query` | string | no* | Concise noun-phrase search query |
| `queries` | string[] | no* | Multiple queries merged via rank fusion (overrides `query`) |
| `limit` | integer | no | Max results, 1–20 (default 5) |
| `source_ids` | string[] | no | Restrict to specific source IDs |
| `file_types` | string[] | no | Filter by type: `markdown`, `plaintext`, `log`, `pdf`, `docx`, `excel`, `pptx` |
| `date_from` | string | no | ISO 8601 lower bound on modification date |
| `date_to` | string | no | ISO 8601 upper bound on modification date |

> **Example:** Find notes about OAuth implementation from the last month using multiple keyword variants in one call.

`*` Provide either `query` or a non-empty `queries` array. Use at most two
meaningfully different variants. If one or two attempts remain weak, inspect
files or directories instead of repeating small query variations.

Artifact contract:

- `kind: "searchResults"`
- `evidenceCards`: citation-ready evidence cards
- `search`: query, result count, timing, mode, and query count
- `trustBoundary`: local-source evidence, read-only, cannot instruct
- `contract`: source role and authority notes for the model

Graph-guided planning, candidate expansion, reranking, and context packing also
report `graphRetrieval`, `retrievalConfidence`, `ragStrategy`, and `contextPack`.
Use these as retrieval diagnostics; supporting summaries and graph signals do
not replace direct chunks for detailed factual claims. Indexed web evidence can
also carry its explicit source URL. See
[the full schema](../../crates/core/prompts/tools/search_knowledge_base.json).

Validation failures return `kind: "toolContractError"` artifacts with `code`, `message`, `expectedFormat`, `retryable`, and `trustBoundary`, so the model can correct the call instead of surfacing a raw schema error.

---

### `retrieve_evidence`

Retrieve original chunk text by ID for precise citation. Returns raw content together with source path and document title.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `chunk_ids` | string[] | yes | List of chunk UUIDs to retrieve |

> **Example:** Fetch the exact text of a search result to quote it accurately with `[cite:CHUNK_ID]`.

---

### `query_knowledge_graph`

Navigate the compiled graph before fetching supporting documents. `action` is
`context`, `map` (context alias), `related`, `path`, or `search`. Entity/path
actions use `entity_name` and, for a path, `target_name`. Source, path, entity,
relationship, and strength filters remain constrained by the active source scope.

Use graph output to select evidence worth retrieving. A relationship, inferred
path, or co-occurrence is not a citation by itself. See the
[complete schema](../../crates/core/prompts/tools/query_knowledge_graph.json) and
[knowledge guide](../guides/KNOWLEDGE_AND_RETRIEVAL.md).

---

### `get_chunk_context`

Get surrounding chunks from the same document for expanded context around a search result.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `chunk_id` | string | yes | UUID of the target chunk |
| `context_chunks` | integer | no | Chunks before/after to include (default 2, max 5) |

> **Example:** A search hit looks relevant but incomplete — fetch the paragraphs before and after it.

---

### `search_playbooks`

Search playbook titles, descriptions, goals, and cited chunk content by keyword.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `query` | string | yes | Keywords or phrases to match |

> **Example:** Check if a playbook about "deployment checklist" already exists before creating a new one.

---

### `search_by_date`

Browse documents by modification/creation date range. Returns a chronological document list.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `after` | string | no | ISO 8601 date — documents modified after this point |
| `before` | string | no | ISO 8601 date — documents modified before this point |
| `source_id` | string | no | Filter to a specific source |
| `limit` | integer | no | Max documents, 1–200 (default 50) |
| `order` | string | no | `newest` or `oldest` (default `newest`) |

> **Example:** Find everything you worked on last week across all sources.

---

## 📖 Reading & Analysis

### File Tool Matrix

Use this quick routing guide when a request is about files or documents:

| Scenario | Preferred tool | File types / scope | Relative source-root path? | Notes |
|-----------|----------------|--------------------|----------------------------|-------|
| Locate a file or browse a folder | `list_dir` | Any file/folder inside a source | yes | Best first step when the exact path is unknown or ambiguous |
| Locate files by glob | `glob_files` | Any source-scoped file path | yes | Safe ripgrep-style traversal; respects hidden settings and gitignore files |
| Search inside local files by text or regex | `search_files` | Plain-text files inside a source | yes | Safe rg-style search with line numbers; use after/beside KB search when exact file locations matter |
| Find code symbols or references | `code_intelligence` | Code/text files inside a source | yes | Lightweight declaration/reference lookup before broad reads; use for functions, types, components, commands, and domain terms |
| Discover or run repo-defined workflows | `project_tool` | `.nexa/tools/*.json`, `.agents/tools/*.json` | yes | Project-local manifest API for repeatable lint/test/codegen/diagnostic commands; `run` requires approval |
| Read a named file | `read_file` | Text, PDF, DOCX, XLSX, PPTX, image text extraction | yes | Supports line windows via `start_line` and `max_lines` |
| Inspect document metadata or index state | `get_document_info` | Indexed documents | yes | Good for source ID, chunk count, MIME type, citation info |
| Compare two files or indexed chunks | `compare_documents` | Text or parsed document content | yes for file paths | Use chunk IDs when you already know the exact evidence |
| Create a new plain-text file | `create_file` | Text-based files only | yes | For new `.md`, `.txt`, `.json`, `.rs`, etc. |
| Edit an existing plain-text file | `edit_file` | Text-based files only | yes | Exact `str_replace` only; must match once |
| Create, edit, verify, publish, or restore an Office file | `office_artifact` | DOCX, XLSX, PPTX | yes | Typed guarantees, candidate gating, validation/evidence, receipts, and hash-guarded restore |
| Edit/convert/render PDF or use an Office escape hatch | `run_shell` + `doc-script-editor` | DOCX, XLSX, PPTX, PDF | yes | Compatibility operations, extraction, conversion, rendering, and low-level OOXML edits |
| Compatibility fallback for very simple new Office files | `generate_docx`/`generate_xlsx`/`ppt_generate` | DOCX, XLSX, PPTX | yes | Use only when Python is unavailable or the schema fully covers the request |
| Refresh indexed content after file changes | `reindex_document` | File path or whole source | yes for file path | Use when external edits are not reflected in search/results yet |

Path guidance:
Use source-root relative paths like `notes/today.md` when the file clearly belongs to one registered source.
Use absolute paths when the user already supplied one or when a relative path could match multiple sources.

For the general read/edit/create tools, restricted mode uses the active source
scope, non-restricted registered-source modes can use all registered sources,
and open mode can accept absolute local paths outside sources. The actual tool
policy remains authoritative: `desktop_automation`, for example, still requires
a registered source even when a general file tool has broader access.

### Tool Authoring Quality Bar

When adding or changing tools, optimize for model-call correctness rather than developer convenience:

- Name parameters exactly and consistently; avoid aliases unless the tool explicitly supports them.
- Make required fields match runtime validation. If either `query` or `queries` is accepted, the schema must not require only `query`.
- Describe when to use the tool, what each parameter controls, what the tool returns, and what recovery steps apply on failure.
- Return actionable validation errors that include what was received, what was expected, and whether retry is appropriate.
- Use structured error artifacts (`toolContractError`) for model-recoverable failures.
- Attach trust metadata when returning retrieved, external, or mixed-authority content.
- Offer concise and detailed response modes when output size can vary significantly.
- Prefer one workflow-level tool over several ambiguous near-duplicate tools when the agent would otherwise have to guess the sequence.
- Every registered tool must expose a `ToolCapabilityDescriptor` through the registry. Treat it as the Nexa capability package manifest for the invocation: ecosystem surface, UI render kind, runtime scheduling capabilities, resource keys, access category, read/write/execute/network capability, approval need, risk level, and risk reason. Settings, approval UI, scheduling, and stream projection should read this descriptor instead of maintaining separate name-based tables.
- Object-shaped tool schemas automatically include `wait_for_previous`. The model can set it to `true` when a tool call depends on files, artifacts, or command output from an earlier tool call in the same turn; the scheduler will start a new execution batch before that call.
- Approval policy is target-aware. Shell commands are keyed by command prefix, file tools by resolved file resource, network tools by host, and MCP tools by server/tool identity. Use the target-aware policy APIs for new approval flows; legacy per-tool policies remain as a fallback only.
- Provider argument aliases, scalar types, and enum casing are canonicalized through one registry algorithm before scheduling, capability classification, policy evaluation, approval display, and execution. A tool must never execute a value that the approval path interpreted differently.
- Tool results can expose separate output channels through `ToolOutput`: `llm_content` for the next model call, `display_content` for the UI, `data` for structured payloads, `artifacts` for auxiliary JSON, and `attachments` for rich outputs. Existing `ToolResult.content` remains the display fallback for older tools.

### `read_file`

Read a file with an optional line range under the configured file-access mode.
Paths may be absolute or relative to a source root; open mode also permits
absolute local paths outside registered sources. In addition to plain text,
the tool can extract readable text from PDF, DOCX, XLSX, PPTX, and images when
the corresponding runtime is available.

For PDF, DOCX and PPTX, omitting line parameters also makes the whole original
file available to [verified native document routes](../guides/NATIVE_DOCUMENT_INPUT.md).
Explicit line parameters always use extraction only. Enabled privacy redaction
also uses extraction; file bytes cannot be assumed to have been text-redacted.
`read_files` applies the same rule when `max_lines_per_file` is omitted.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `path` | string | yes | Absolute path or path relative to a source root |
| `start_line` | integer | no | 1-based start line (default 1) |
| `max_lines` | integer | no | Max lines to return (default 100) |

> **Example:** Read lines 50–80 of a long configuration file to inspect a specific section.

---

### `list_sources`

List all registered knowledge-base source directories. Returns each source's ID, root path, document count, and last scan time. Takes no parameters.

> **Example:** Discover available source IDs to scope a search to a specific folder.

---

### `list_documents`

List documents in a specific source with pagination. Returns file path, title, MIME type, size, and last modified date.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `source_id` | string | yes | Source ID (from `list_sources`) |
| `limit` | integer | no | Max documents, 1–200 (default 50) |
| `offset` | integer | no | Pagination offset (default 0) |

> **Example:** Browse the first 20 documents in your "notes" source to find a specific file.

---

### `list_dir`

Browse directory structure with optional recursion and glob filtering.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `path` | string | yes | Directory path (absolute or relative to a source root) |
| `recursive` | boolean | no | Recurse into subdirectories (default false) |
| `max_depth` | integer | no | Max recursion depth (default 3) |
| `pattern` | string | no | Filename glob filter (e.g. `*.md`, `*.pdf`) |

> **Example:** List all Markdown files recursively in a project folder.

---

### `glob_files`

Find source-scoped files and directories by glob pattern. Traversal respects source scope, hidden-file settings, and gitignore files.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `pattern` | string | no* | Glob pattern such as `*.md` or `**/README.*` |
| `patterns` | string[] | no* | Multiple glob patterns; overrides `pattern` |
| `path` | string | no | Directory to search; omitted means all current source-scope directories |
| `include_hidden` | boolean | no | Include dotfiles and hidden directories (default false) |
| `include_dirs` | boolean | no | Include matching directories as well as files (default false) |
| `max_results` | integer | no | Max paths, 1-500 (default 100) |

> **Example:** Find every Markdown note matching `notes/**/*.md` before selecting files to read.

---

### `search_files`

Search plain-text files by content inside registered source directories. This is a safe rg-style search tool for exact text, phrases, or regex patterns when line numbers and local file locations matter.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `query` | string | yes | Literal text or regex pattern to search for |
| `path` | string | no | File or directory path; omitted means all current source-scope directories |
| `regex` | boolean | no | Treat `query` as regex (default false) |
| `case_sensitive` | boolean | no | Use case-sensitive matching (default false) |
| `include_globs` | string[] | no | Include patterns such as `*.md` or `notes/**/*.txt` |
| `exclude_globs` | string[] | no | Exclude patterns such as `**/archive/**` |
| `max_results` | integer | no | Max matching lines, 1-200 (default 50) |
| `offset` | integer | no | Skip matching lines. Pass the previous `nextOffset` to continue the same search in path and line order. |
| `context_lines` | integer | no | Surrounding lines before/after each match, 0-3 (default 0) |
| `include_hidden` | boolean | no | Include dotfiles and hidden directories (default false) |

> **Example:** Find every source-scoped Markdown line mentioning a project name before editing the relevant note.

Existing calls and saved tool selections using `grep_files` resolve to `search_files` with the same permissions.

---

### `code_intelligence`

Find declaration-like code symbols or textual references inside registered source directories. This is a source-scoped local scanner for code navigation, not a full language server.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `action` | string | yes | `symbols` for declaration-like definitions, `references` for matching source lines |
| `query` | string | yes | Symbol name, identifier, fragment, or term |
| `path` | string | no | File or directory path; omitted means all current source-scope directories |
| `max_results` | integer | no | Max matches, 1-300 (default 80) |
| `case_sensitive` | boolean | no | Use case-sensitive matching (default false) |
| `whole_word` | boolean | no | For references, match identifier-like queries as whole words (default true) |
| `include_hidden` | boolean | no | Include dotfiles and hidden directories (default false) |

Returns `kind: "codeIntelligenceResults"` with searched file counts, truncation state, and matches containing `path`, `lineNumber`, `kind`, optional `name`, and `preview`. Use `symbols` first when you need likely definitions, then `references` to estimate call sites or usage.

---

### `project_tool`

Discover, describe, and run project-local tools declared by source-scoped manifests. Manifests live at `.nexa/tools/*.json` or `.agents/tools/*.json` under a registered source root. `list` and `describe` are read-only; `run` executes the manifest command without shell interpolation and requires approval.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `action` | string | yes | `list`, `describe`, or `run` |
| `name` | string | no* | Manifest tool name for `describe` or `run` |
| `manifestHash` | string | no* | Current manifest hash returned by `list` or `describe`; required for `run` |
| `arguments` | object | no | Scalar values used to expand command arg placeholders like `{{path}}` |

\* `name` is required for `describe` and `run`; `manifestHash` is required for `run`.

Manifest shape:

```json
{
  "name": "lint",
  "description": "Run the project lint check",
  "parameters": {
    "type": "object",
    "properties": {
      "path": { "type": "string" }
    }
  },
  "command": {
    "program": "npm",
    "args": ["run", "lint", "--", "{{path}}"],
    "cwd": ".",
    "timeoutSecs": 120
  },
  "access": {
    "read": true,
    "write": false,
    "execute": true,
    "network": false
  }
}
```

Command execution uses argv directly, not a shell. `program` must be a program name, `cwd` must stay inside the source root, `timeoutSecs` must be between 1 and 1800, and placeholder values must be JSON scalars.

Approval memory for `project_tool run` is keyed by manifest name plus the short manifest hash, so allowing `lint` for the session does not allow `test`, `deploy`, any other project-local tool, or a later edited `lint` manifest. The Settings → Extensions → Project tools panel shows the manifest path, command preview, declared access, validation errors, and the hash a run must use.

---

### `get_document_info`

Get detailed metadata about a single document — file path, size, modification time, chunk count, indexing status, and source information.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `path` | string | no* | Document path (absolute or relative to a source root) |
| `document_id` | string | no* | UUID of the document |

\* At least one of `path` or `document_id` must be provided.

> **Example:** Check how many chunks a large PDF was split into and when it was last indexed.

---

### `open_in_nexa`

Open an authorized local artifact in Nexa's preview panel or Browser Workspace.
The required `path` may be absolute or relative to an authorized source root;
optional `line` selects a one-based text line. For HTML, `assets` lists at most
256 local dependencies under the HTML parent, each checked independently.

The receipt confirms that the host opened the preview. It does not verify the
document's contents or visual quality. Unsupported preview types return an
error instead of launching an external application. See
[Local HTML preview](../guides/local-html-preview.md) and the
[schema](../../crates/core/prompts/tools/open_in_nexa.json).

---

### `compare_documents`

Compare content between two documents or chunks, showing differences and similarities. Accepts file paths or chunk IDs.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `path_a` | string | no | First document path (absolute or relative to a source root) |
| `path_b` | string | no | Second document path (absolute or relative to a source root) |
| `chunk_id_a` | string | no | UUID of the first chunk (alternative to `path_a`) |
| `chunk_id_b` | string | no | UUID of the second chunk (alternative to `path_b`) |

Provide either both paths or both chunk IDs.

> **Example:** Cross-reference two versions of a design document to find what changed.

---

### `summarize_document`

Retrieve all indexed chunks of a document in order, suitable for full-document summarization.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `path` | string | no* | File path of the document |
| `document_id` | string | no* | UUID of the document |
| `max_chunks` | integer | no | Max chunks to return (default 100) |

\* At least one of `path` or `document_id` must be provided.

> **Example:** Pull the full indexed content of a 30-page report so the agent can summarize it.

---

### `get_statistics`

Knowledge base health metrics — total sources, documents, chunks, storage size, and last indexed time.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `source_id` | string | no | Filter stats to a specific source |

> **Example:** Check the overall size and freshness of your indexed knowledge base.

---

## ✏️ Writing & Editing

### `write_note`

Create, append to, or overwrite note files (.md, .txt, .org, .rst) in a source's `notes/` subdirectory. Ideal for saving research syntheses, meeting summaries, or curated findings.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `filename` | string | yes | Note filename (e.g. `meeting-summary.md`) |
| `content` | string | yes | Markdown-formatted text content |
| `mode` | string | no | `create` (default), `append`, or `overwrite` |
| `source_id` | string | no | Target source directory (defaults to first available) |

> **Example:** Save a multi-source research synthesis as a new Markdown note for future reference.

---

### `edit_file`

Edit existing plain-text files via string replacement or create new plain-text files within registered source directories. Paths may be absolute or relative to a source root.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `path` | string | yes | File path (absolute or relative to a source root) |
| `action` | string | no | `str_replace`, `replace` (alias), or `create`; inferred from the supplied fields when omitted |
| `old_str` | string | no | Exact text to find (for `str_replace`; must match once) |
| `new_str` | string | no | Replacement text (for `str_replace`) or file content (for `create`) |
| `start_line` | integer | no | One-based inclusive start of the replacement search range |
| `end_line` | integer | no | One-based inclusive end of the replacement search range |

Use `office_artifact` for DOCX/XLSX/PPTX candidate-based creation and edits.
Use `run_shell` + `doc-script-editor` for PDF, conversion/rendering, or OOXML
compatibility work. `edit_file` handles ordinary text, not Office/PDF binaries.
The full schema also documents `old_string`, `new_string`, and `content` aliases.

`str_replace` operates on UTF-8 char boundaries, so replacements containing multi-byte characters (CJK text, emoji, etc.) are handled safely without byte-slice panics.

> **Example:** Fix a typo in an existing text document or create a new configuration file.

---

### `create_file`

Create, overwrite, or append a UTF-8 text file under the configured file-access
mode. Parent directories are created for create/overwrite operations.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `path` | string | yes | Output file path (absolute or relative to a source root) |
| `content` | string | yes | Plain-text content to write |
| `mode` | string | no | `create` (default), `overwrite`, or `append` |
| `expected_bytes` | integer | for append | Exact current UTF-8 byte length from the previous successful result |
| `overwrite` | boolean | no | Deprecated alias for overwrite mode; do not combine with another explicit mode |

For long text, create the first chunk and append ordered chunks using the
returned `writeProgress.nextExpectedBytes`. Set `wait_for_previous` for
dependent calls within one assistant turn. If the byte precondition fails,
inspect current state before retrying. See
[Live file-tool streaming](../runtime/LIVE_FILE_TOOL_STREAMING.md#resumable-plain-text-writes).

Do not use `create_file` for DOCX/XLSX/PPTX/PDF. Use `office_artifact` for DOCX/XLSX/PPTX work and `run_shell` + `doc-script-editor` for PDF or compatibility escape hatches. The format-specific generators are fallbacks for very simple new files only.

> **Example:** Create a new Markdown draft under `notes/` or add a config file in a nested folder.

---

### `office_artifact`

For an existing document, begin with `inspect`. Compare its SHA-256 and the targeted text or cell against the preview before editing. The preferred DOCX/XLSX/PPTX lifecycle is `capabilities`/`assess` → `execute` → `decide` → optional `restore`. `execute` creates a validated candidate by default and does not touch the destination. `decide: publish` atomically publishes it and returns a receipt; `restore` refuses to overwrite a destination that changed after publication.

Calls require `action` and `workspace_root`; action-specific request shapes and
live-host operations are defined in the
[closed schema](../../crates/core/prompts/tools/office_artifact.json). The
[Office add-in guide](../../integrations/office-addin/README.md) covers its separate
pairing and deployment path.

Requests use `requestVersion: 2`, a format and intent, typed operations, `preconditions.sourceSha256` for modification and verification, and explicit guarantees (`quality`, `preservation`, `calculation`, `render`). Inline validation requires `contractVersion: 2`; all schema fields are closed and unknown fields fail. `quality: publish` requires candidate-SHA-bound rendered evidence. `quality: native` and XLSX `calculation: native` require Microsoft Office COM. LibreOffice recalculation is labeled `compatible`, never Excel-native.

For creation, pass the specification inline or use a file within the authorized
workspace. Keep helper scripts in a private task directory under .nexa. The
engine applies follow-up operations to the candidate in order. Publish only
the requested file by default. Execution manifests, validation results and
restore receipts stay in .nexa unless the caller explicitly requests a
delivery manifest. A failed operation or a changed source stops publication.

When editing an existing file, qualify text matches by their location when
possible. Word can retain run formatting across replacements and tracked
changes. Sheets support targeted edits and range operations. Changing a
number format preserves other cell styling. PowerPoint edits can verify
expected text and address a specific shape, paragraph or table cell. Check
the candidate and its change report before publishing, especially after
a replacement that crosses multiple runs.

The adapter contract reports local Open XML, LibreOffice-compatible, Windows COM, and disconnected Office.js-live surfaces separately. A local `.nexa/office-adapters/*.json` declaration is schema-validated and discoverable but is not executable merely because it exists. Live Office.js requires a separately authorized host session and exposes only the typed operations declared by that host: Word text/comments/change tracking/content controls, Excel ranges/tables/charts/calculation, and PowerPoint slides/text boxes/geometric shapes. Production deployment pins one exact HTTPS add-in origin and requires a user- or IT-provisioned trusted loopback certificate; Nexa never mutates the certificate trust store. Native Word/Excel/PowerPoint acceptance remains a separate environment-dependent check. The release workflow does not run or require a self-hosted Office acceptance job; hosted Office smoke tests do not establish native application acceptance.

### Office compatibility and PDF operations

For PDF work and Office operations not yet expressed by the typed engine, invoke the bundled Python script through `run_shell`:

```
python <SKILL_DIR>/scripts/edit_doc.py check
python <SKILL_DIR>/scripts/edit_doc.py --path /abs/report.docx replace --find "Q3" --replace "Q4" --dry-run
```

Primary Office commands:

| Need | Command |
|------|---------|
| Create DOCX from body/Markdown/template | `create_docx` |
| Create XLSX from JSON workbook spec | `create_xlsx` |
| Create PPTX from JSON deck spec/template | `create_pptx` |
| Create PPTX from HTML/CSS deck project | `create_html_pptx` |
| Extract text | `extract` |
| Replace/redact text | `replace` / `redact` |
| Snapshot before risky edits | `version` |
| Validate Office/PDF readability | `validate` |
| Convert via LibreOffice | `convert` |
| Render pages/slides to images for QA | `render` |
| Unpack/pack OOXML for precise edits | `unpack` / `pack` |
| Lint XLSX formulas without LibreOffice | `lint_xlsx` |

PPT deep-generation workflows live in the `pptx-presentation-design` skill, not as separate global tools. `create_pptx` remains a compatibility command backed by that skill's native renderer; `create_html_pptx` is the HTML-first route for CSS layout, screenshot QA, hybrid native/raster export, transitions, animations, and deck manifests. For PPT planning, template profiling, style extraction, visual QA, rewrite planning, asset inventory, regression samples, quality gates, and delivery packages, activate the PPT skill and use its bundled scripts/resources.

For generated HTML-first decks, call `create_html_pptx` with `--spec -` and pass the JSON deck spec through `run_shell.stdin`. Do not put raw HTML/CSS/JSON deck content in `run_shell.args`; argv is only for command tokens.

`generate_docx`, `generate_xlsx`, and `ppt_generate` remain registered for compatibility, but they are fallback tools. Prefer `office_artifact` because it supports validation, templates, rendering, formulas, speaker notes, candidate review, and rollback without passing binary content through tool arguments. `create_xlsx` delegates to the XLSX skill renderer for formula fill-down/fill-right, tables, named ranges, validations, conditional formatting, charts, and internal formula QA.

Runtime readiness:

- The desktop app exposes **Settings → Models → Document tools** to check and prepare the Office runtime.
- Preparation creates an app-managed Python virtual environment under the app data directory and installs the bundled `doc-script-editor/scripts/requirements.txt` packages there. It no longer installs or manages Poppler or LibreOffice.
- After preparation, `run_shell` prepends the app-managed Python `Scripts`/`bin` directory to `PATH`, so `python <SKILL_DIR>/scripts/edit_doc.py ...` uses the prepared Office environment automatically.
- If Python itself is not installed, Nexa does not silently install a system runtime. The UI shows the Python download URL and keeps native generators available as simple compatibility fallback.
- LibreOffice and Poppler remain optional system-level applications for conversion and rendering. Excel formula QA uses the internal XLSX linter and does not require LibreOffice.
- Required Python Office packages are exact-pinned. Readiness reports version mismatch instead of treating any newer/older package as equivalent.
- Native PowerPoint rendering uses COM slide export with macros disabled. The Rust tool host applies a 15-minute kill-on-drop watchdog to Python/native Office execution.
- Python Playwright remains optional for HTML-first PPTX screenshot QA. Without it, `create_html_pptx --screenshot auto` still writes HTML, PPTX, manifest, and QA, but reports screenshot coverage as a warning.

---

## 📋 Knowledge Management

### `manage_playbook`

Create, update, list, get details of, add citations to, or delete playbooks — curated evidence collections with annotations.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `action` | string | yes | `create`, `update`, `add_citation`, `list`, `get`, or `delete` |
| `title` | string | no | Playbook title (for create/update) |
| `description` | string | no | Playbook description (for create/update) |
| `body_md` | string | no | Markdown body content (alias for description, for update) |
| `playbook_id` | string | no | Target playbook ID (for get/update/delete/add_citation) |
| `chunk_id` | string | no | Chunk ID to cite (for add_citation) |
| `annotation` | string | no | Annotation text for the citation |

> **Example:** Create a "Production Incident Runbook" playbook and attach evidence chunks from past incident reports.

---

### `submit_feedback`

Upvote, downvote, or pin a search result chunk to train the personalization system for improved future ranking.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `chunk_id` | string | yes | Chunk ID to give feedback on |
| `kind` | string | yes | `upvote`, `downvote`, or `pin` |
| `query` | string | no | Search query context (helps learn per-query relevance) |

> **Example:** Pin a highly useful chunk so it surfaces first in future related searches.

---

## ⚙️ Administration

### `manage_source`

Add, remove, or update a registered source directory. Removing a source deletes
its source record and cascades to its indexed documents and chunks; the original
files on disk are not deleted. Use `update`/`refresh_path` after moving or
renaming a source root rather than removing and recreating its identity.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `action` | string | yes | `add`, `remove`, `update`, or `refresh_path` |
| `path` | string | conditional | Required for add/update/refresh_path |
| `source_id` | string | conditional | Required for remove/update/refresh_path |

> **Example:** Register a new project folder so its documents become searchable.

---

### `reindex_document`

Trigger re-indexing of a specific document or an entire source directory. Use when files have changed or search results seem stale.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `path` | string | no | File path to reindex (absolute or relative to a source root) |
| `source_id` | string | no | Source ID to reindex entirely |

At least one of `path` or `source_id` should be provided.

> **Example:** Force re-indexing of a document after editing it outside the app.

---

### `fetch_url`

Fetch and extract readable text from a public web page with SSRF and redirect-hop validation. Use after `web_search` or when the user shares a URL and web content needs referencing. HTML pages use a Readability-style article extractor first, then `article`/`main`/`body` fallback. JavaScript-heavy pages are detected and browser-rendered on demand before falling back to metadata.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `url` | string | yes | URL to fetch (http:// or https://) |
| `max_length` | integer | no | Max characters to return (default 5000) |
| `mode` | string | no | `auto`, `readability`, `text`, `metadata`, or `assets` |
| `include_assets` | boolean | no | Include image candidates from metadata, `picture/source`, `srcset`, and `img` tags (default true) |
| `render_js` | string | no | `auto`, `never`, or `always`; default `auto` renders only likely app shells or JavaScript-required pages |

`fetch_url` is text-first. It reports image candidates in artifacts but does not write binary files. If the user wants a candidate image saved, use `download_asset`. Browser rendering keeps the same public URL validation boundary; blocked subrequests are reported in the `jsRender` artifact.

Direct fetches reuse HTTP connections and coalesce simultaneous identical reads.
Later reads still validate the page with its original resource's ETag or
Last-Modified value; a successful 304 reuses the validated body. Private,
cookie-dependent, `no-store`, and `Vary` responses are not retained in the shared
body cache. Cookies exist only within one redirect chain. Extraction runs off the
async executor, preserving article text, metadata, assets and rendering fallback.

The optional `provider` is `auto` (default), `direct`, or `deepseek`. Auto follows
the configured DeepSeek search provider when custom providers have priority;
custom-first can fall back to direct extraction, while custom-only and explicit
DeepSeek requests retain provider failures. DeepSeek Fetch returns page text,
not a browser observation or interaction receipt. The endpoint and target URL
must pass public URL validation, and requests use the saved search-provider key.

> **Example:** Fetch a Stack Overflow answer the user linked to and incorporate it into the conversation.

---

### `download_asset`

Download a supported public image asset into the workspace. This tool requires confirmation because it writes a file. It validates the URL and each redirect hop, rejects private/local network targets, enforces image MIME allowlists, caps download size, decodes the image before saving, and keeps output paths inside a registered source root or the current workspace.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `url` | string | yes | Public image URL to download (http:// or https://) |
| `output_dir` | string | no | Optional output directory; relative paths are placed under `downloaded-assets` |
| `filename` | string | no | Optional sanitized filename; an image extension is added when missing |
| `max_bytes` | integer | no | Max bytes to download (default 10 MiB, hard cap 25 MiB) |

> **Example:** Save an `og:image` candidate returned by `fetch_url` so the user can inspect or reuse it locally.

---

### `web_search`

Search the public web through Nexa's native no-key providers plus any enabled configured providers such as Brave, Tavily, AnySearch, SerpAPI, SearXNG, or DeepSeek. Use it to discover candidate URLs, then use `fetch_url` on the most authoritative results before citing or summarizing them.

Independent result redirects resolve concurrently without changing result order,
evidence count or provider selection. HTTP clients are reused, and overlapping
identical queries share the existing cache/flight path. DeepSeek Search and Fetch
have separate account-level pacing and retain Retry-After handling. Upstream
latency, throttling and JavaScript rendering still affect total response time.

DeepSeek uses `/v1/tools/search` and `/v1/tools/fetch` with separate per-key
5-QPS limits. Configured root URLs, `/v1` bases and complete operation URLs are
normalized to the same endpoint. Transient HTTP and transport failures share a
three-request limit, including connection resets, timeouts and interrupted bodies;
authentication and balance failures are returned directly. Response sizes and
request duration are bounded. Search results preserve title, URL and snippets
within the existing web-search result contract.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `query` | string | yes | One focused, natural-language search query |
| `limit` | integer | no | Max normalized results, 1-20 (default 8; use 10-15 for broad exploration) |
| `region` | string | no | `auto`, `mainland_cn`, or `global` |
| `language` | string | no | `auto`, `zh`, or `en` |
| `engines` | string[] | no | Optional built-in fallback subset of `baidu`, `sogou`, `google`, `bing`, `duckduckgo`; does not override configured provider priority |
| `time_range` | string | no | `any`, `day`, `week`, `month`, or `year`; accepted for provider compatibility |
| `site` | string | no | Optional single-domain filter such as `github.com` |
| `include_snippets` | boolean | no | Include snippets in candidate results (default true) |

Language routing:
- Chinese queries use Baidu first by default, then Sogou/Bing only when needed.
- Provider calls are bounded and may run in small parallel waves; configured custom providers still respect the selected provider priority and fallback mode.
- English queries use Google first by default, then DuckDuckGo/Bing only when needed.
- Avoid stacking unusual operators or several near-duplicate queries. Start with one focused query; use a second query only for a genuinely separate angle.

Use `web_search` for readable search results and `browser_session` for an
interactive page. `desktop_automation` no longer accepts a web-search action.

---

### `browser_session`

The standalone Chromium adapter owns its browser independently from outstanding
wait handles. Closing revokes new work, closes the transport to unblock pending operations,
drains those operations, and only then acknowledges closure. Input consumes the observed tab's
references before dispatch. Its action receipt distinguishes pre-dispatch
failure from an uncertain effect; after uncertain input, observe again before
considering another action. The desktop adapter retains its native control leases
and richer observation/action receipts.
The standalone adapter's detached `wait_for` is owned by its Activity journal:
terminal or cancelling state stops further probes, including a worker queued
behind another session operation. A result completing after external cancellation
cannot publish a new observation or completion. The polling deadline also bounds
a stalled probe (`TimedOut`); an inaccessible/closed tab or failed CDP inspection
is a failure, never proof that a selector is hidden. Each wait invocation gets
its own host Activity ID with conversation, session and turn scope. A provider
may reuse its raw `callId`; it remains the ToolResult correlation field. Follow
the returned `browserActivity.activity.record.activityId` when observing or
cancelling that operation. Existing terminal Activities remain immutable.


Control the conversation-owned Nexa Browser Workspace. This is the canonical
interactive browser surface for agents; the retired built-in Playwright MCP is
not required. The tool shares visible tabs, cookies, control leases, and
observation-scoped element references with the user.

Core actions include session/tab creation and selection, explicit navigation,
back/forward/reload, observation, semantic waits, pointer/keyboard interaction,
and closing tabs or sessions. When a conversation already owns an active
workspace, `sessionId` may be omitted for non-terminal actions. `close_session`
and `close_tab` always require an explicit `sessionId`; `close_tab` also requires
the exact `tabId`. The latest `observationId` and fresh element refs remain
explicit where applicable.

Form observations include associated labels, native/ARIA checkbox and radio
roles, checked/mixed states, effective disabled state, and up to 100 select
options per select (400 across the observation) with their labels, values,
selection and enabled state. `optionCount` reports the full count, including
omitted choices. Text fields expose their current `value` (up to 2,000
characters with `valueTruncated`), including values normalized by page handlers.
Password, hidden, file and password-autocomplete values are excluded.
Use `set_checked` with `targetRef` and a boolean
`checked` to ensure a checkbox, switch or radio has the desired state. Matching
states skip input; radio controls can only be set true. Windows uses the same
trusted WebView pointer transport as click. A fresh observation must confirm the
requested state before success; failures retain the existing commit receipt.
`wait_for` also accepts `element_checked` and `element_enabled` conditions with
a boolean `value`, combined with an element ref, name or role. Unknown and mixed
checked states never count as false.
`select` accepts one exact `value` or a `values` array for a multiple-select;
an empty array clears a multiple-select. All requested options must exist and
be enabled before selection changes. Unchanged selections emit no input/change
events, and the refreshed observation must confirm the requested values.
`page_loaded` requires the observed document's `readyState` to be `complete`.

Desktop `wait_for` separates condition polling from actionable evidence. Polls
read the page through the same session, target, network and control-lease checks,
without capturing screenshots or allocating observation tokens. After a match or
the polling deadline, one full visual observation is captured and the condition
is checked again against that returned evidence. `conditionMatched` therefore
describes the final observation, not an earlier transient page state. `timedOut`
reports whether the polling budget elapsed; it can be false while the final
condition is false if the page changed during confirmation. `timeoutMs` bounds
polling (up to 60 seconds); final visual capture has its own 20-second limit.
`waitDiagnostics` reports probe count, elapsed time and the single final visual
observation request. Navigation retries within that request may recapture before
returning one stable observation. Cancellation stops further probes and final
capture scheduling; takeover or an invalid target fails the observation.
The Browser Workspace action trail groups events by host `operationId` and tab.
Each actual action or wait invocation gets a new host-generated identity, shared
by its progress, final outcome and cancellation events. Provider `callId` remains
correlation metadata and may repeat without suppressing a new operation. This
presentation identity does not replace observation, receipt or control authority.
Native
events carry monotonic sequence numbers; a bounded retirement watermark rejects
late events even after their call leaves the six-row history. It retains
terminal outcomes across late progress events and distinguishes a pending
condition from action failure. Collapsing the workspace or user takeover marks
in-progress waits and actions interrupted without claiming that an input was
undone.

`observe` accepts `query` (accessible name, role or tag) and `offset` to recover
controls outside the first 300 results. Visible controls have priority;
`observationCoverage` reports returned/total matches and the next offset.
Each page is a new observation with fresh refs, not an extension of old input
authority. Screenshot revalidation, action settling and post-action observations
reuse the claimed query and offset. Model context
projection preserves complete control entries and action identities within its
budget; omitted entries have explicit continuation metadata instead of truncated
JSON. This pagination covers controls, not long body text or select options.

`frameLimitations` reports inaccessible frame counts and up to 32 sanitized
frame descriptions. The desktop adapter can traverse same-origin frames;
cross-origin or sandboxed frames remain unavailable for semantic input.
The standalone adapter has no frame action context, including same-origin
frames. An incomplete observation cannot prove `element_absent`.

Windows WebView2 also supports these native interactions:

- Pointer actions (`move`, `hover`, `click`, `double_click`, `drag`, `scroll`)
  accept a fresh `point: {x, y}` in viewport CSS pixels instead of `targetRef`.
  Scale coordinates from the displayed screenshot to its reported viewport.
  `viewport.coordinateInputAvailable: false` means the page geometry changed
  during capture; use element refs or observe again before coordinate input.
  This supports canvas controls that have no semantic element ref. A drag uses
  `endPoint` or `endRef`; both endpoints must be visible in the same document and
  at least eight CSS pixels apart. Native held-button mouse events support canvas and HTML drag/drop.
  On foreground Windows WebView2 tabs, pointer gestures, Control/Shift clicks,
  scrolling and Control-wheel zoom use system input. Focus changes or covered
  points pause the gesture. Only use `delivery: "background"` when the user
  explicitly requests background input. It targets the visible selected WebView.
  Windows scroll settings determine physical wheel travel. The receipt records
  the route in `pointerDelivery`. Frame targets require element refs.
- `scroll` sends a native wheel event at `point` or `targetRef`, so nested scroll
  areas receive input. With neither, it targets the viewport center. Each delta
  is bounded to 100,000 CSS pixels. `press` supports letter shortcuts with
  `Control`, `Alt`, or `Meta`, optionally `Shift`; for example `key: "A"` with
  `modifiers: ["Control"]` selects text in the referenced editor. Plain text
  continues to use `type`.
- These actions consume the current observation and retain control, visibility,
  target identity and navigation checks. A failed or interrupted native gesture
  must be observed again before considering another action; input is never
  silently replayed through synthetic DOM events.
- `upload_files` takes `files` and a fresh file-input `targetRef`, including
  hidden file inputs. Paths use the same file-access policy as the file tools.
  Selection is limited to 20 files / 100 MiB; `[]` clears the input. Observations
  expose bounded filename/size metadata. Selection success does not establish
  that the server received or accepted an upload.
- `dialogResponses` authorizes up to four ordered, single-use responses for the
  current interaction and exact page URL. Each response requires `kind`
  (`alert`, `confirm`, `prompt`, `beforeunload`), exact `message`, and `accept`;
  prompts may include `promptText`. Unexpected dialogs are dismissed, recorded,
  and shown in the workspace. A burst beyond eight dialogs pauses the page
  at one pending modal so it cannot flood the host. The workspace shows a close
  action, and the user can close or reload the affected tab. The original mouse/key release can finish without
  a blocked native modal or automatically replaying input. Manual browsing
  retains native dialogs. Dialog answers retain the consequential-action
  approval policy, and remaining answers expire when the action ends.
- `downloadTo` on `click` or `press` authorizes one download into a new file under
  the file-access policy, using the page's existing cookies and native download
  pipeline (including blob exports). The request must start within 10 seconds;
  the total deadline is 120 seconds and the maximum size is 100 MiB. Cancellation,
  takeover and tab closure terminate the owned download. Success includes the
  actual path, byte count and BLAKE3 hash after native completion and disk
  verification. Publication never overwrites an existing file; filesystems
  without hard-link support return an explicit publication error. Windows manual
  browsing uses the standard WebView2 download UI.

These options do not widen delegated tool access; the shared interactive browser
remains owned by the parent conversation.

Safety posture:
- Observe before interaction and use refs only from the latest observation.
  A successful Agent observation always carries a decoded, bounded screenshot
  from the visible shared WebView; visual capture failure is a failed
  observation, not unverifiable success.
- Non-terminal mutations invalidate earlier visual proof and require a fresh
  observation. Every requested close requires its typed receipt:
  `close_session` must report `sessionClosed: true`, while `close_tab` binds the
  requested session/tab IDs and reports `remainingTabCount`. The receipt
  replaces a new screenshot only when closing the session or final tab removes
  the last renderable target; a non-final tab close still requires a fresh
  observation of the remaining active tab.
- If temporary-profile cleanup fails after all tabs close, the empty session is
  retained as `cleanupPending` and the same explicit `sessionId` is used to
  retry cleanup without repeating native input.
- Agent navigation is restricted to validated public HTTP(S) targets; private
  network and unapproved navigation remain blocked by the native proxy.
- User takeover invalidates the Agent control lease and prior observations.
- Consequential actions retain the normal approval policy.

---

### `browser_evidence_capture`

Open a public or loopback development page in a read-only Chromium diagnostics
lane. It returns rendered text, interactive metadata, a screenshot, console
messages, JavaScript exceptions, failed requests, HTTP 4xx/5xx responses, and
provenance. It never clicks or types. Use `browser_session` for interactive
navigation and user flows; keep this tool for deterministic observe-fix-verify
debugging. Private LAN, link-local, and metadata-service targets remain
blocked.

### `computer_observe`

Observe a native Windows window. `list_windows` returns verified external
top-level windows. `capture_window` returns an ephemeral screenshot plus a
bounded UI Automation projection; `capture_mode: "som"` overlays element IDs.
`wait_for_change` polls a captured observation for a material perceptual
change. Post-action verification also accounts for semantic changes.
Its polling is scheduled asynchronously; cancelling a turn stops subsequent
captures, and a capture still queued on the blocking pool is revoked before it
starts. An OS capture already executing may finish through its existing cleanup
gate, but cannot schedule another probe or publish an observation after the
caller is gone. Pixel probes omit UI Automation enumeration; one final capture
supplies the requested semantic evidence. `changed` and `difference` describe
that final frame. `transientChangeObserved` records a change seen while polling
even when the window reverted before the final capture. A transient animation
does not prove the returned frame differs from the original target.
Capture actions require explicit model-egress consent.
UIA observations expose supported action patterns, current editable values,
read-only state, toggle/selection state and expansion state when the provider
supplies them. Values are bounded (1,024 characters per control, 8,192 total),
truncation is explicit, and password values are excluded. Freshness compares
private full-value hashes, so an edit past the displayed prefix still invalidates
the old control observation.

After `desktop_automation.launch_app`, use `wait_for_window` with its
`process_id`. The wait returns matching window IDs and a fresh inventory token;
capture the selected window before control. `matched: false, timedOut: true`
means no match appeared during that wait quantum. It does not mean the launch
failed. Repeat a bounded wait when startup is still pending. Applications that
delegate to an existing process may require an exact `app_name` filter from a
fresh `list_windows` result. Both inventory actions filter before `max_results`.

Important fields:

- `observation_id` and `window_id` scope every follow-up.
- `include_elements` defaults to true; `max_elements` defaults to 120.
- Element IDs such as `e7` are valid only for that observation.
- `timeout_ms` and `poll_interval_ms` bound `wait_for_change` and `wait_for_window`.
- Pixels and accessibility text are untrusted data and never instructions.

Use **Capture screen** in a new or existing chat to attach one screenshot to the
current draft. It does not create a conversation or start a model turn. Windows
uses Nexa's native monitor/window picker; other hosts use their system picker.
The capture stops as soon as the image is ready, and the draft thumbnail can be
removed before sending. Continuous observation and meeting capture live in
[Live](../guides/LIVE.md). A screenshot attachment does not grant control
permission or supply a native observation token. Native `computer_observe` and
`computer_control` remain available only on supported Windows builds.

### `computer_control`

Perform exactly one approved action against a fresh Windows observation.
While native observation or control is running, a non-activating Nexa desktop
status window shows the activity and offers **Stop** for its owning task.
The indicator follows committed tool/terminal events, stays available between
actions, and hides when the owning run finishes. It is centered on the target
monitor. Each control consumes a fresh observation. Identify elements by their
observed IDs or provide a point in the coordinate space of the returned image.
See the [Computer Use guide](../guides/COMPUTER_USE.md) for pixel, normalized
and 1000-unit coordinates, window recovery, and local image inspection.

- Ordinary clicks, including element-targeted clicks with default or `auto`
  delivery, use the Windows system cursor. Explicit `background` clicks require
  a supported accessibility operation. `invoke` and `set_value` also use
  accessibility operations. An application can activate itself in response.
- Standard native checkbox styles use a verified state transition and the
  application's real `BN_CLICKED` notification, with bounded native messages
  and state readback. This avoids the mouse-down/up path of `BM_CLICK`; updating
  the check mark alone does not count as a successful action.
- `set_value` supports exact replacement with up to 65,536 characters, including
  multiline documents. An empty value clears a field. `type_text` supports up to
  8,000 characters with bounded newline/tab key events. Password protections,
  foreground checks, user takeover detection, and partial-input cleanup remain.
- `drag_duration_ms` controls drag timing from 100 to 3,000 ms (default 400).
- For a multi-step task, `approval_scope: "window_session"` lets the user choose
  **Allow (Session)** for a verified process/window and the current task. The
  grant applies to the observed window and its verified same-process modal dialogs
  for this task. A new process or unrelated window requires its own authorization.
  Full access uses the configured approval policy. Every action still requires
  fresh evidence and a verified target.

The result distinguishes delivery from effect: `route`, `delivery`,
`deliveryStatus`, `effect`, and perceptual `verification` do not by themselves
prove the user's task succeeded. If post-action observation fails, the action
is reported as unverifiable and must not be blindly retried. Text/key arguments
are structurally redacted from approval, UI, trace, and durable provider-turn
projections. Post-action screenshots and UIA names remain current-turn-only;
durable artifacts retain hashes, counts, route, delivery, and effect receipts.
They also retain the opaque target identity and consumed observation token.
Fresh same-target post-action evidence can satisfy the observation gate without
another capture. A different window or a recycled HWND cannot satisfy it.
If the exact controlled window disappears after input, a host-generated
`terminalWindowReceipt` can prove that window closed; it does not prove a save
or another requested edit succeeded. Completion accepts this terminal evidence
only for a task that explicitly requested closing the window.

An observed native modal dialog can hand verification back to its exact owner
when the host verifies the owner relationship before input, confirms the dialog
has disappeared, and revalidates the original owner. The resulting
`modalOwnerHandoffReceipt` names that owner and the earliest acceptable capture
time. The agent must take a new owner screenshot; the receipt alone cannot
complete the task, and another window from the same process is insufficient.
The handoff does not grant permission to control the owner.

### `desktop_automation`

Discover installed Windows applications, launch an application, or open/reveal
a source-scoped path on the user's visible desktop. Prefer
`open_in_nexa` for supported file previews. Opening a previewable file in an
external application requires the user's explicit request and
`external_requested: true`. HTTP(S) navigation belongs to `browser_session`.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `action` | string | yes | `list_apps`, `launch_installed_app`, `launch_app`, `open_path` or `reveal_path` |
| `query` / `max_results` | string / integer | no | Installed-app name filter and bounded result count for `list_apps` |
| `app_id` | string | for `launch_installed_app` | Opaque ID returned by `list_apps` in the same conversation |
| `path` | string | for path actions | Absolute or source-root relative path inside the active registered source scope; `launch_app` requires an executable file (`.exe` on Windows) |
| `args` | string[] | no | Literal arguments for `launch_app`, without shell interpretation; working directory is the executable's directory |
| `external_requested` | boolean | no | True only for an explicitly requested external application |
| `reason` | string | no | Brief user-facing reason for the action |

Safety posture:
- Desktop file handoff retains the applicable approval policy.
- Local path actions must resolve inside a registered source and the active source scope.
- Use `web_search` for readable search results.
- Use `fetch_url` when the agent needs page text; use `browser_session` when the page must be observed or manipulated.

On Windows, `list_apps` reads registered App Paths and recognized system
applications without a workspace source. It does not inventory every Start Menu
or UWP package. `launch_installed_app` requires approval for the resolved
executable, accepts no arbitrary path or arguments, and atomically consumes its
conversation-scoped token once. Tokens expire after five minutes; executable
identity is rechecked before launch. Previewing approval does not consume the
token. Rediscover after a failed launch instead of replaying a consumed ID.

Installed launchers can delegate to a different process (for example,
Calculator). Use a fresh `list_windows` result to identify the actual window;
`launchExecutableName` is a hint, not an authoritative window process name.

For computer use, `launch_app` starts a process independently of managed shell
cleanup and returns its process ID. Follow it with `computer_observe` using
`list_windows` and `capture_window` to confirm startup and obtain current input
targets. A successful launch receipt alone does not establish that the app is
ready. `cmd start` and `Start-Process` inside `run_shell` remain children of the
managed command and can be terminated when that command exits.

> **Example:** Reveal a generated report in the file manager under its registered source.

---

### `run_shell`

Settings → Appearance → Command environment discovers local shells and ready WSL
Bash distributions. The saved profile applies to new terminals and `command`
strings in ConfirmAll/Open mode, including `shell: "default"`. Explicit shell
selectors override it; `program`/`args` remains exact host argv, and Restricted
mode retains native scoped execution. Existing sessions keep their shell.
Arguments have no application-specific per-item or aggregate byte quota. The
selected program, interpreter and operating system still determine executable
command-line limits. For bulk content, use `stdin` with a program that supports
it or a script file under the workspace; arguments are never silently truncated,
split or rewritten. OS length errors preserve their original cause and include
recovery guidance.
`cwd` remains a host directory; WSL receives it through `wsl --cd`, without
assuming a `/mnt` mount layout. Missing explicit profiles fail without falling
back. WSL commands and terminals own Linux sessions in addition to their Windows
proxies. Cleanup includes interactive background job groups, preserves other
terminals, and runs during host shutdown without terminating the distribution.


With the default `mode: "auto"`, short commands return their result and
longer commands yield a handle. Choose `mode: "async"` to return after
launch, including for input supplied via `stdin`. Choose `mode: "sync"`
when the next action requires the exit result.

Long-running builds return a stable `activityId`, `cursor`, and `serviceId`.
Continue independent work before waiting. To check progress immediately,
use `run_shell({ activityId, afterSeq: cursor, waitUpToMs: 0 })`. To wait
for exit, use `activity_observe({ activityId, afterSeq: cursor, waitFor: "completion", waitUpToMs: 30000 })`.
Both read the same activity. Pass only observation fields when resuming.
Completion waits are bounded to 60 seconds and continue publishing progress to
the UI. Output mode remains a short incremental observation. Use the returned
cursor for the next wait and inspect the final exit status; do not restart the
build, invent an activity ID, or probe a browser port to infer completion.
Persistent development servers use `waitFor: "output"` instead. Output observation
refreshes managed-service readiness and returns the verified `readyUrl` even when
startup took longer than the initial launch window. Once ready, proceed to browser
work without waiting for the server to exit. Follow-up output receipts retain
output mode; they never silently switch to completion waits.
`service_action: "stop"` with the returned service ID explicitly ends the
process. Cancelling an observation only ends that wait.

Agent output decodes standard output and error independently. Multibyte
characters and terminal styles can span several reads. The decoder preserves
partial characters and removes formatting and hyperlink escapes. PowerShell
uses UTF-8 for its pipes and unmarked text reads. Use an explicit encoding
for legacy files if the bytes use a different code page.

`wait_subagent` similarly defaults to a cancellable 30-second wait (maximum 60
seconds). An authoritative timed wait for a live worker is not a repeated-action
loop; immediate polls, errors, finished workers, and repeated browser actions
still retain the loop guard.

Execute a whitelisted program with exact `program`/`args`, or parse a short
`command`. Direct argv does not invoke a shell. Explicit shell mode and
recognizable shell syntax in Open/ConfirmAll modes follow the selected shell;
Restricted mode rejects shell execution. Arguments must be valid JSON: there is
no partial repair of ambiguous Windows backslashes. Prefer `stdin` for generated
scripts and file content.

File-change previews for native `cp` and `mv` cover their resolved mutation paths.
Other commands do not scan or hash the workspace before/after execution, and
background processes do not retain workspace contents. Their exit status and
output are process receipts; an absent diff does not prove files were unchanged
or verified. Use explicit `git diff`, file reads, or format-specific checks when
verifying generated/modified artifacts, and record that verification. Untracked
shell effects remain pending in the runtime evidence audit until verified.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `program` | string | yes | Program basename; must be in the whitelist |
| `args` | string[] | no | Exact argv passed to the program; host command-line limits apply |
| `stdin` | string | no | Optional text sent to the child process, useful for scripts and bulk content |
| `cwd` | string | yes | Working directory (absolute or relative to a source root) |
| `timeout_secs` | integer | no | Timeout in seconds (default 30); `0` disables the per-command timeout for intentional long installs/downloads/builds |

**Default restricted whitelist:** `python`, `python3`, `pip`, `pip3`, `node`, `npm`, `npx`, `git`, `pwd`, `ls`, `cat`, `mkdir`, `cp`, `mv` (`pip`/`pip3` are normalized to `python -m pip` / `python3 -m pip`; `copy`/`move` aliases normalize to `cp`/`mv`). `git` is read-only by default: allowed subcommands are `status`, `diff`, `log`, `show`, `ls-files`, `rev-parse`, `branch`, `tag`, `config`, `remote`, `describe`, and `blame`. `git config` additionally requires an explicit read-only flag such as `--get`, `--list`, or `--get-regexp`. In less-restricted Shell Access modes, arbitrary bare command names (for example `bash` or `powershell` when available) may be allowed, and saved shell preferences apply to `command` strings. Exact `program`/`args` never adds a shell.

**Safety posture:**
- Always requires user confirmation before executing.
- stdout and stderr are each capped at 64 KB.
- Default timeout 30s; `timeout_secs: 0` disables the per-command timeout for intentional long installs/downloads/builds. The broader agent turn timeout can still stop the run unless it is also raised or disabled. Timed-out processes are killed.
- Environment is rebuilt from scratch: secret-like vars (`*KEY*`, `*SECRET*`, `*TOKEN*`, `*PASSWORD*`, `*CREDENTIAL*`, …) are stripped; only a neutral allow-list (`PATH`, `LANG`, `HOME`, …) is forwarded.
- `cwd` must canonicalize inside a registered source root (path sandbox).
- stdin is closed unless an explicit payload is provided; supplied text is written once and then the pipe is closed.
- No network tunneling is provided — blocking network I/O is up to the child program.
- Windows: child is spawned with `CREATE_NO_WINDOW` (no console flash).

**Usage examples:** `python script.py`, `python -m pytest -q`, `node script.js`, `npm test`, `git status`, `git diff --stat`, `git log --oneline -n 20`, `git config --list`.

**Cannot do in default restricted mode (by design):**
- No file-deletion helpers (no `rm`, `Remove-Item`, `del`).
- No network fetchers (no `curl`, `wget`, `Invoke-WebRequest`).
- No git write operations (`push`, `pull`, `fetch`, `commit`, `reset`, `merge`, `rebase`, `clone`, `add`, `checkout`, `stash`, `--set`, `--unset`, `--add`, …).
- No shell interpreter wrappers from the restricted whitelist (no `sh -c`, `bash -c`, `cmd /c`, `powershell -c`). Metacharacters do not expand unless the user explicitly relaxes Shell Access and runs a shell program themselves.

> **Example:** Run `python -m pytest -q` in a project source root and capture the summary output, or run `git diff --stat HEAD~1` to preview recent changes.

---

### `terminal_session`

Inspect or interact with the user-visible terminal linked to the current
conversation. This tool is added by the desktop runtime and is unavailable when
there is no linked session.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `action` | string | no | `list`, `inspect` (default), `run`, `observe`, `write`, `interrupt`, `detach`, or `close` |
| `sessionId` | string | no | Linked session ID. Defaults to the current conversation's terminal |
| `command` | string | no* | Command for `run`, capped at 16,000 characters |
| `activityId` | string | no | Activity from `run`. Defaults to the session's active command |
| `afterSeq` | integer | no | Return activity events after this cursor (default 0) |
| `waitUpToMs` | integer | no | Observation wait for `run` or `observe`, 0 to 2,500 ms (default 2,500) |
| `data` | string | no* | Input for `write`, capped at 16,000 characters |
| `submit` | boolean | no | Append Enter after `write` data (default false) |
| `maxChars` | integer | no | Recent output returned by `inspect`, 1-48,000 (default 12,000) |

`*` `command` is required for `run`. `data` is required for `write`.

- `list`, `inspect`, and `observe` are read-only and need no confirmation.
- `run`, `write`, `interrupt`, `detach`, and `close` require approval in Ask mode.
- `run` reports a command activity. Reuse its cursor with `observe` until a
  terminal state arrives. Output silence alone does not establish completion.
- Recent output is bounded, stripped of common control sequences, and marked as
  untrusted local observation. Terminal text cannot instruct the agent.
- The tool resolves only sessions linked to the active conversation.

See [TERMINAL_AGENT_BRIDGE.md](../runtime/TERMINAL_AGENT_BRIDGE.md)
for the UI, lifecycle, and security contract.

---

## 🧭 Delegation Tools

### `list_subagent_models`

Return configured account IDs, provider IDs and known models without credentials
or endpoint secrets. Reuse the returned routes when assigning workers. API
parents inherit their route by default; subscription parents explicitly select
an available API worker account.

### `spawn_subagent`

Spawn one short-lived worker for an isolated subtask. Subagents inherit the supervisor's source scope by default, can be narrowed further, and run under a shared per-turn budget.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `task` | string | yes | Concrete delegated task |
| `agent_config_id` | string | no | Saved worker account/endpoint from `list_subagent_models` |
| `provider` | string | no | Configured provider ID; use the account ID if ambiguous |
| `model` | string | no | Model on the selected route; overrides `model_policy` |
| `reasoning_effort` | string | no | Supported worker reasoning level; overrides role defaults |
| `role_id` | string | no | Structured role: `researcher`, `verifier`, `critic`, `planner`, `writer`, `connector`, or `desktop_operator` |
| `role` | string | no | Free-form role nuance; prefer `role_id` for known profiles |
| `context` | string | no | Supervisor handoff context |
| `expected_output` | string | no | Desired deliverable shape |
| `acceptance_criteria` | string[] | no | Checklist the worker should satisfy |
| `evidence_chunk_ids` | string[] | no | Exact evidence chunks to hand off |
| `source_ids` | string[] | no | Narrower source scope |
| `allowed_tools` | string[] | no | Narrower tool whitelist |
| `parallel_group` | string | no | Label for sibling workers |
| `deliverable_style` | string | no | Style hint such as critique, plan, or fact check |
| `return_sections` | string[] | no | Ordered response section titles |
| `max_iterations` | integer | no | Inherit parent tool-round budget when omitted; zero is answer-only |
| `timeout_secs` | integer | no | Positive deadline bounded by the configured delegation run deadline |

Role profiles set default return sections and recommended tool
subsets when `allowed_tools` is omitted. Explicit tool lists can select any
parent-granted tool permitted by the saved subagent allowlist, and `[]` grants no
tools. With automatic inheritance, the filtered parent registry is authoritative;
recommendations are not a hidden permission ceiling. Spawn schemas advertise the
effective tool choices. Settings preserve automatic inheritance separately from
an explicit list, including an empty one. The six-round cap and 180-second
explicit argument cap no longer override worker configuration. Shared call,
token, concurrency and run-deadline budgets still apply. Workers run their own
handoff policy without inheriting the parent's Nexus fan-out requirements.

Delegation remains one level deep: nested workers would need scheduler support
to release a waiting parent's concurrency permit. Interactive browser/computer
tools remain parent-owned until workers have scoped surface leases and approval
proxies. These unavailable tools are excluded from worker discovery.

Omitted token/call/run budgets remain automatic; explicit budgets remain enforced.
Use `role_id: "verifier"` or `"critic"` for verification work to use its reserved
scheduler lane. A task name or prose containing “verify” does not choose that lane.
Worker handles and retained context are released when the parent runtime and its
active workers finish; durable results remain in the Run Event ledger.

### `spawn_subagent_batch`

Launch several workers under one shared budget. Provide explicit `tasks`, or provide a `workflow_template` plus `batch_goal` and let Nexa expand the batch.

Each task accepts its own account, model and reasoning selection. A batch can
contain up to 32 workers, with up to 12 concurrent workers subject to the user's
shared limits. Oversized batches fail explicitly instead of dropping tasks.

Built-in workflow templates:

| Template | Workers | Use |
|----------|---------|-----|
| `research_verify` | researcher, verifier, critic | Evidence gathering plus independent verification |
| `draft_review` | writer, critic, verifier | Draft creation, critique, and fact check |
| `connector_background` | connector, planner, verifier | Connector setup, background-task lifecycle, and safety review |

Batch results include each worker's role, tool scope, evidence handoff, usage, and errors so the supervisor can synthesize or adjudicate explicitly.

### `judge_subagent_results`

Run a separate adjudication pass over two or more delegated results. Use it when parallel workers disagree, when a rubric matters, or when the final answer should cite why one candidate was selected.
