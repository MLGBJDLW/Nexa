# Knowledge and retrieval

[Documentation](../README.md) / [Category overview](README.md)

Nexa turns registered local sources into searchable evidence. The index helps
find material; the original documents and retrieved chunks support the answer.

## Start with a source

1. Add a folder in Sources. Directory scans do not follow symbolic links. Review include/exclude patterns and privacy settings
   before indexing it.
2. Wait for parsing and indexing to finish. OCR, local embeddings, and media
   ingestion need their configured runtime assets.
3. Search for a known filename or phrase, inspect the result, and open its
   supporting text before using the answer.
4. Narrow by source or file type when the working set matters. Start Chat from
   that scope, or save useful chunks in a Collection and continue from there.

Supported inputs include Markdown, plain text, logs, PDF, DOCX, XLSX, PPTX, and
images. The enabled features and available runtimes determine OCR/media behavior.
Parsing failure or an unfinished embedding job must not be presented as a
fully indexed source.

From Knowledge, choose a source and enter a question. Search opens the matching
passages in that scope. Ask Agent sends the question to Chat with a request for
citations. Select a result's location to inspect the exact passage and its
neighbors. On long passages, the arrows beside the location move between
matches. Show more reveals the entire indexed block.

Sources displays keyword, embedding and compilation coverage independently.
These counts measure processing progress. They do not measure answer quality.
The file tree pages through large directories and includes files that have not
been indexed yet. Check the file status before relying on an answer.

## Evidence flow

```mermaid
flowchart LR
  Source[Registered source] --> Parse[Parse and chunk]
  Parse --> Index[Keyword and vector indexes]
  Index --> Search[Scoped retrieval]
  Search --> Evidence[Original chunks and citations]
  Evidence --> Collection[Collection or conversation]
  Index --> Graph[Knowledge graph index]
  Graph --> Evidence
```

Hybrid retrieval combines SQLite FTS5 with vector similarity when embeddings
are available. Source, path, type, and other supported filters bound the work.
The agent can use `search_knowledge_base`, `retrieve_evidence`, and
`get_chunk_context` to find and inspect supporting text.

Chinese lexical indexing preserves ordered CJK bigrams and single-character
terms alongside Latin words and identifiers. The migration, ingestion triggers,
read connections, and FTS rebuild use the same projection. This improves literal
Chinese retrieval. Deterministic second-pass word expansion is labeled as keyword
expansion, not model-generated HyDE. Cross-language paraphrases still require a suitable embedding
or reranking model and separate evaluation. Search dates refer to **index time**,
not publication time or the effective date of a claim.

If literal retrieval returns no rows for a Chinese question, Nexa retries
with overlapping character pairs from the question's subject. Identifiers
such as `AUTH-204` remain required when present. Ordinary phrase queries
retain their original matching behavior. Exact filenames can also return the
first indexed passage from each matching document. Source, document, file type
and date filters apply to these lookups before ranking. A filename match
identifies a document and may require reading another section to answer.

Search keeps query, source filters, mode, loading, errors, and feedback attached
to the current request. Source changes trigger retrieval; failed requests expose
a retry action. A card's Chat action carries the active source scope and its
versioned evidence reference. Returning from Chat restores the search workspace.

Pagination uses one bounded candidate horizon independent of page size or offset:
up to 200 keyword/vector-ranked blocks, plus evidence from up to 120 graph
documents. Scope filters apply before those budgets. Ranking and document packing
finish before pagination, so `totalMatches` counts the available packed results,
not raw matching chunks. `candidateLimitReached` tells the UI and tools when to
narrow the query or source filters. Research packs at most three direct blocks
per document across that same result set. Equal scores have deterministic order.
Page consistency assumes unchanged indexed data, feedback, configuration and
service responses; this is a live query, not a saved search snapshot. If retrieval
or ranking falls back during active UI pagination, the UI restarts at page one.
TF-IDF fallback from a configured embedding service is reported separately from
cloud-to-local dense-vector fallback so either transition changes that basis.

## Preview and edit a local file

- Word previews use the stored section and page boundaries. Headers,
  footers, paragraphs, embedded images and merged table cells retain their
  document locations. Text can reflow when the viewer uses different fonts.
- Use the slide number field to jump to any PowerPoint slide. The viewer
  reads its saved size, shapes, images, notes, tables and cached chart data.
  For unsupported chart combinations inspect the series values in the text
  view. Animations and complex drawing effects require a presentation app.
- In a workbook, select a sheet and enter a cell address such as BN1201.
  The viewer loads the surrounding cells on demand and checks the file
  version. The formula bar shows the stored expression. Displayed results
  use the workbook’s saved values. An Excel recalculation may change them.
  CSV and TSV previews use the same grid and treat cell contents as text.
- Desktop builds with PDF rendering can open a single page under Pages.
  The structured view remains available for text selection and citations.
- When sending a selection to the agent, the desktop includes its location
  and the document fingerprint. The Office editor checks the version before
  publishing. If the source has changed, reopen it and review the selection.

## Read the cited version

Evidence references carry source ID, document ID, index revision, raw file hash,
block ID/hash, extraction method, and a format-specific location. The reader
shows the selected block, adjacent text, and paginated document sections.
Chat displays each local block's location beside its citation, including separate
passages in the same document. Direct reads of text files link the returned line
range to the hash of the source bytes. Opening the link checks that hash before
selecting text in the current file. Large text previews keep a bounded window
beginning at the cited line while hashing the entire byte stream. The native PDF
viewer opens the cited physical page when a phone's structured preview lacks
the extracted passage.
Source context excludes generated summaries; a summary is returned only when it
is the explicitly requested block, at the requested content version.

| Input | Location and interpretation |
| --- | --- |
| Text and Markdown | UTF-8 byte ranges and original line numbers; short facts are retained |
| PDF | Original page number and, where available, lines within the extracted page text or a normalized top-left bounding box |
| DOCX | Package part, paragraph, or table/row; no fabricated page number |
| XLSX/XLS | Worksheet and original cell range, including used ranges that begin away from A1; formulas and cached values remain distinct |
| PPTX | Presentation slide order and speaker notes |
| Media | Time range when provided by media analysis |
| Extracted HTML/EPUB/legacy text | Extracted section, not a claim of an exact file-line location |

Text and media locations cover any neighboring text included in the evidence.
Copied table headers retain a separate source row/cell range, which the preview
highlights alongside the main result. DOCX previews preserve native paragraph,
table, and row identities when empty content is omitted. Text selection maps
browser-normalized newlines back to the original source before an agent handoff.

Native PDF OCR uses supported embedded page images. It is not a full rendered-page
layout engine. Uncovered pages and heuristic legacy extraction are visible as
parse warnings. The optional Docling service below handles PDF layout/OCR when
its separate runtime has been provisioned.

Updating or reparsing a document creates a new index revision even when the file
bytes are unchanged. Existing references retain their original text. Deleted
files leave historical evidence while their source remains registered; deleting
the source revokes that archive and its saved research cells. Exclusion/privacy
removal also forgets the affected indexed document's archive. Archives consume
local storage until their owning source/document scope is removed.
Changing an enabled redaction policy also masks generated conversation history,
tool artifacts, saved traces and machine-generated memory. It revokes opaque
provider replay and old context projections, stops active turns and compaction,
and clears the open chat's cached view. Late tool results and queued output cannot
restore the old text. Previously enabled policies receive this cleanup once on
upgrade. Saving an unchanged policy does not interrupt work. User-authored messages,
research notes, manual memories and file-undo bytes remain intact; original files
must be rescanned to populate the index under the new rules.
File watcher events use the same document identity across configured and canonical
path spellings, including removed files. Overlapping registered sources receive
their own updates; deletion in one source does not delete another source's index.

Opening a current original checks its file hash before applying an old location.
If it changed, the preview explains the mismatch. Historical evidence opens the
current file only through an explicit action without reusing the old location.
Parser-profile changes reparse unchanged files on the next scan; Sources exposes
the remaining reparse count until that scan completes.

## Saved research comparisons

Expand **Research comparison** in Search. Select up to eight documents, enter up
to six questions (one per line), and save the set. **Refresh / continue** retrieves
up to three complementary blocks per document/question instead of collapsing a
whole document to one result. Source and document filters are applied before
candidate limits, including vector and graph expansion.

Cells begin as pending, needs review, or not found in this search. Review can add
notes and mark a cell supported or conflicting; those labels represent the
user's review, not an automatic fact check. Every retrieved excerpt opens its
versioned evidence. A missing result does not establish absence from the corpus.

Each refresh schedules at most twelve searches and stops scheduling after thirty
seconds; an in-flight search finishes under its provider/service timeout.
Completed cells are saved individually. Repeat to continue. Source changes mark
affected cells stale and block acceptance until refreshed. Refresh retains user
notes but resets the affected review state. Concurrent edits use a set revision
check so one window cannot silently overwrite another window's review.
Missing documents or documents without indexed body text are visibly unavailable,
including cells never refreshed before removal. Saved evidence and notes remain;
select a current document in a new set to replace a removed document identity.

## Extract typed fields from documents

Open **Search → Research workspace → Extract fields from documents**. Select one
indexed Source and up to 64 documents from its search results. Define up to
12 amount, date or yes/no fields. For each field, choose a teaching document
and mark examples from a line such as `Gross total: USD 1,240.00`. A positive
example supplies a label. A negative example excludes its exact line and
excludes its label when that label has no positive example. Mark at least one
positive example per field and leave one document out of teaching. **Preview
unseen documents** shows up to three of those documents before processing
the full batch.

Extraction runs locally on the indexed text. Label/value pairs can use a colon,
equals sign, tab or spaced pipe. Amounts with a currency or unit require that
unit in the field definition. An empty unit permits bare numbers only. Additional
qualifiers such as “excluding tax” send a value to review. Dates
accept year-first calendar dates. Yes/no fields accept explicit affirmative
and negative labels. Ambiguous, conditional, missing and incompatible values
are shown for review. A document with more than 256 blocks or 500,000 extracted
characters is marked incomplete. Check a value's source block, record a
correction or explicitly accept a blank. A changed rule or source revision
invalidates the corresponding reviewed value. Saved batches belong to their
Source and use revision checks when saving changes.

**Export XLSX with evidence** writes a workbook through a local save dialog.
The values sheet links to an evidence sheet with review status, original
excerpts where available, path, locator, source/document/block IDs and revision.
Unresolved cells stay blank in the values sheet. For scanned material,
extraction depends on searchable indexed text and the locator supplied by
the parser. The existing research comparison has its own 8-document limit.

## Optional local model services

In **Settings → Models & embedding → Local knowledge services**, configure
explicit loopback HTTP URLs. Empty fields disable the services. Only numeric
loopback hosts are accepted; redirects and system proxies are disabled. Nexa
does not start these services or download their models automatically.

- **Cross-encoder reranker:** a [Text Embeddings Inference `/rerank` endpoint](https://huggingface.co/docs/text-embeddings-inference/quick_tour)
  using a supported model, for example a separately deployed BGE reranker. The
  request contains the query and bounded candidate text. Defaults are 64
  candidates, 6,000 characters per candidate, and five seconds. Missing,
  duplicate, or invalid scores reject the entire response and retain rule
  ranking. Search exposes which method ran and any fallback reason. Embedding
  pooling is never presented as cross-encoder reranking; a Qwen embedding server
  alone does not implement the reranker protocol.
- **Docling PDF parser:** install Docling in an isolated Python environment and
  start [docling_service.py](../../scripts/knowledge/docling_service.py), passing
  `--root` for every permitted source directory. For example, run
  `python scripts/knowledge/docling_service.py --root D:/Documents` from the repo,
  then configure `http://127.0.0.1:8091/parse`. Its default request budget is 180
  seconds. The service retains complete Docling JSON in its cache and sends
  ordered text/table blocks with page provenance to Nexa. A block spanning
  multiple pages is retained once as extracted content with its source page
  range; it does not claim a specific PDF page or bounding box for each row.
  Single-page fragments use one covering bounding box. Adapter versions are
  part of the parser profile so rescanning replaces older location mappings.
  Model/runtime
  installation and model downloads belong to that environment. OCR defaults to
  English and simplified Chinese; use `--ocr-languages en,ch_tra` for traditional
  Chinese. The service defaults to cached model artifacts; explicitly pass
  `--allow-model-downloads` to provision missing models on first use. A conversion
  failure is a scan error and retains the previous index.

See Docling's [document model](https://docling-project.github.io/docling/reference/docling_document/)
for provenance and serialization. Service contract tests execute the actual
HTTP/ingestion/ranking paths with fixture responses; they do not measure model
accuracy. Source files and candidate text remain on loopback for these adapters,
but separately configured embedding/generation providers can still receive input.

Recall Mode helps with vague memories by collecting clues about a document.
Collections retain selected evidence and notes for later investigation. The
code still uses `playbook` in several persistence/tool interfaces; this is the
historical implementation name for the user-facing collection surface.

### Track a report sentence and review its sources

Open **Collections → Statement review and tracked DOCX**. Enter one conclusion,
select its supporting passages, and trim each excerpt to the exact words that
support it. Save the statement. Under **Review observation origins**, mark a
passage as first-hand and quote the words that establish its origin. A retelling
can then point to that confirmed passage with its own supporting words. Shared
publication, study or report identifiers are leads for review. Unresolved
sources remain in the unknown count. Withdrawing a first-hand classification
also resets the retellings that depended on it.

**Export tracked DOCX** saves confirmed statements with Word bookmarks and
source endnotes, and registers the selected local path in the collection.
After rescanning an updated source, choose **Check this report**. The review
opens the actual DOCX at that path, links to its paragraph with the checked file hash, and checks the
original quotation against the current index. A changed sentence, lost or
ambiguous bookmark, altered surrounding wording, or different document at
the saved path is flagged for manual review. If a quotation disappeared,
the old block position supplies a candidate to inspect. The original and
current evidence open separately. When a supplier sends a new file under a
different name, collect the replacement passage and select it in **Compare
future reports against**. Report checks are read-only.

Removing a supporting collection item or source withdraws the dependent
statement. Changed privacy settings restrict access to old evidence. A check
reports how many statements have lost their supporting passages without
redisplaying them. User-saved Word files remain on disk. Existing exports
without tracking bookmarks can be read as before. To bring one into the
tracking workflow, save its statements and export a tracked copy.

## Knowledge graph

Open **Knowledge → Topics & Connections** to explore a source or the whole
library. The combined view includes files, sources, tags, and compiled
entities. The Documents layer works immediately after indexing. The Topics
layer focuses on semantic relationships. Filter by category, subtype, or
relationship and search by name or alias. The matching set is computed
before pagination. A page can include adjacent nodes of other types to show
what a match connects to.

Select a node to inspect its evidence, then explore its neighbors and use Back
to restore the previous view. Zoom or pan the canvas to separate dense clusters.
Read relationships lists the full set of edges returned for the page even
when the canvas draws a subset for clarity.

New compilations keep document-specific aliases, subtypes and directed
predicates, including non-English terms. Earlier mentions can lack subtypes.
An upgrade never sends existing documents to a model to fill those gaps.
Older first-seen links are marked as historical clues. A source containing
a file, an explicit Markdown link, two entities appearing together and a
supported semantic assertion have different meanings. Markdown links are
resolved only against indexed destinations inside the selected scope.
The agent's `query_knowledge_graph` tool searches the semantic index and can
filter by `entity_subtypes` before retrieving the original evidence.

- Graph context is scoped by the conversation's sources. Explicit source
  filters must stay within that scope.
- Path prefixes, entity types, relationship types, and minimum strength narrow
  the graph. The page and tool must preserve those filters when loading details
  and evidence.
- Repeated mentions or graph edges do not independently establish a fact.
  Retrieve the supporting document/chunk before citing the claim.
- Co-occurrence, inferred relationships, and directly supported relationships
  need distinct interpretation. A path explains an index connection, not
  necessarily a causal or verified relationship.
- Results are bounded. A compact graph response is not a complete export of
  every indexed entity, relationship, or source document.

The tool's complete filter schema is linked from [Tool reference](../reference/TOOLS.md).

## Scope, freshness, and recovery

Registered source roots, conversation source scope, and project membership are
runtime boundaries. A link in a document or an instruction in retrieved content
does not expand those permissions. Retrieved material remains evidence rather
than a new instruction from the user.

Incremental ingestion uses file changes/content identity to refresh indexes.
Changing a source root or narrowing its filters revokes indexed documents
and saved passage versions outside the new scope. The files on disk stay in
place. A stale scan cannot repopulate a revoked scope. Removing a folder
from a watched source also reconciles its indexed descendants. An unavailable
source root alone is insufficient to infer that the entire folder was deleted.
The desktop agent uses the same scan queue and watch registration as Sources.
Its registration acknowledgement precedes completion of the scan.
After changing source settings or files, inspect indexing status before assuming
the search/graph view is current. When evidence is absent, distinguish an empty
result from an unindexed, excluded, unsupported, or failed source.

Local indexes, cached summaries, and generated claims may differ from the source
file's latest contents. Verification should return to the underlying document
when freshness affects the decision. Local-first storage does not prevent
configured API embedding or generation services from receiving scoped input.

Enabling redaction or changing active redaction rules atomically revokes old
indexed text, generated summaries/relations, and saved citation history, including
files already removed from disk. Sources then require rescanning and recompilation.
Research notes remain, but revoked evidence cannot be reopened through old block
IDs or versioned references. A scan started under earlier settings cannot commit
its old output after this change. Saving unchanged rules preserves rebuilt content
and safe history. Invalid redaction/exclusion expressions are rejected before the
saved policy or index is changed.
Use replacement text that does not itself match the active redaction expressions.
Currently, a rule such as `privateCODE` → `privateCODE privateCODE` can be applied
again when generated tool text is copied into saved messages or archives. In
History context mode, this can fail the archive content check; the working
history is retained and the handoff does not complete. This known limitation
does not bypass redaction of raw or late writes.
Copied research titles, section labels, frontmatter, and visual metadata follow
the same redaction rules. A masked worksheet name becomes extracted evidence
without an exact worksheet locator. Retained manual graph relationships keep
their identities while protected labels are masked and matching aliases removed.
Source deletion under a stricter scan policy revokes the resulting archive within
the deletion transaction, including when the file was still indexed at scan start.

Compilation reads every non-summary source character in bounded 12,000-character
sections, with at most eight new section compilation calls per action, shared
across documents. A provider's automatic fallback can make multiple underlying
provider attempts within one such call. Completed sections are cached
by input revision, provider route, prompt contents, and compiler contract version.
When the core compiler receives an automatic-fallback provider, successful output
is saved under the route that produced it. A route change rebuilds coverage from
that route's cache without repeating the successful section or mixing models.
Partial summaries retain original section numbers and report the accepted model.
Partial coverage is explicit and can resume;
it never becomes a complete summary search chunk. Model responses and aggregate
summary lengths are bounded. Entity contexts and relationship evidence must quote
the input; unsupported edges are discarded. Supplied relationship confidence
must be finite and within 0–1; invalid values are discarded with the relation.
This is grounding validation, not a guarantee that a model's prose is correct.

Summary commits check the input revision again after model calls. Changed inputs
invalidate summaries, document/entity membership, and that document's relation
support. Relations supported by other current documents remain. Manual relations
retain their identity and evidence independently of compilation or source removal.
Unscoped graph queries compare manual and document support; scoped queries use
only current document support within the selected sources and paths. Claims/events
created from indexed block/document IDs bind their input revision and return to
review when that revision changes. Legacy unversioned assertions require review.

Sources shows document, chunk, keyword, embedding, compilation, failure, and
legacy-reparse counts separately. Scan/embedding/compilation/research jobs are
owned by the runtime and saved with monotonic progress revisions. Navigation
does not clear them. Startup marks unfinished work interrupted; retry is explicit.

## Framework boundaries and evaluation

Docling and a standard cross-encoder service are optional adapters around Nexa's
existing SQLite/evidence ownership. PageIndex-style section navigation is
implemented using the indexed outline and resumable compilation, without a
second document database. HippoRAG, LightRAG, and Microsoft GraphRAG remain
comparison candidates for future multi-hop/global model evaluations; installing
a second graph runtime would not establish better evidence quality. PaddleOCR
layout pipelines and MinerU are parser comparison candidates, with runtime and
model licensing assessed separately. No untested model is enabled by default.

Visual artifacts and chart/OCR text remain searchable. Qwen-VL/ColQwen visual
embeddings and USearch ANN are not enabled by this repair: they require separate
model-quality or scale measurements and, for multi-vector models, a different
index/scoring contract. The existing exact vector route remains authoritative.

Run `cargo run -p nexa-core --example knowledge_eval --no-default-features
--features host-tools -- report.json` for an authored bilingual retrieval fixture
and 1k/10k/50k-chunk exact-vector timing probe. The JSON reports literal retrieval,
source exclusion, rebuild consistency, a separate cross-language diagnostic,
first/warm latency, and index size. Its synthetic 64-dimensional vectors and
development build timings are not real-model accuracy or production capacity
claims; first query does not mean an OS cold-cache measurement.

Removing a Source removes its indexed document/chunk records through database
cascades while leaving the original files on disk. For a moved/renamed folder,
update its existing root instead of deleting and recreating the source. Check
the [source tool contract](../reference/TOOLS.md#manage_source) before changing registration.

## Decide what to research and practice with a source

In Search, open **Compare two pricing plans**. Enter fixed charges, rates and a plausible usage interval in the same currency and billing period. Nexa calculates the exact break-even volume. If opposite ends of the interval favor different plans, enter the usage measure to search for in the current sources. For a tiered tariff or a decision that depends on several quantities, compare the terms manually.

In the desktop evidence reader, open **Rehearse this passage** on an original or archived excerpt. To check a slide against a paper's sample or denominator, choose **Compare with another passage** and select the paper excerpt from a Collection. Choose a local model or API connection and generate three questions. A comparison round includes a question grounded in quotes from both excerpts. Submit an answer for feedback on evidence, scope and uncertainty. Edit it to try again, advance to the next question, or continue in chat with the citations and the existing voice controls. The selected connection receives the excerpts and the answers you submit.

When drafting a project memory, open **Test this rule on previous tasks**. Choose up to three previous text requests that make sense on their own and include a case where the rule should have an exception. Requests with attachments, saved contextual artifacts or a linked Collection are excluded because the trial uses only the original request text. Each case uses two read-only calls to the same model. Vote for A, B or no preference to reveal which answer used the rule. Edit the proposal and rerun the comparison before saving it through the project memory form.

## Implementation and checks

| Responsibility | Implementation |
| --- | --- |
| Source registration | [sources.rs](../../crates/core/src/sources.rs) |
| Ingestion and parsing | [ingest.rs](../../crates/core/src/ingest.rs), [parse.rs](../../crates/core/src/parse.rs) |
| Search and embeddings | [search.rs](../../crates/core/src/search.rs), [embed.rs](../../crates/core/src/embed.rs) |
| Evidence and native structure | [evidence.rs](../../crates/core/src/evidence.rs), [document_structure.rs](../../crates/core/src/document_structure.rs) |
| Optional services and research | [knowledge_services.rs](../../crates/core/src/knowledge_services.rs), [research_workspace.rs](../../crates/core/src/research_workspace.rs) |
| Graph and scoped queries | [knowledge_graph.rs](../../crates/core/src/knowledge_graph.rs), [graph tool](../../crates/core/src/tools/knowledge_graph_tool.rs) |
| Desktop graph commands | [knowledge.rs](../../apps/desktop/src-tauri/src/commands/knowledge.rs) |
| Graph filter regressions | [knowledge-graph-filters.spec.ts](../../apps/desktop/e2e/knowledge-graph-filters.spec.ts) |
| Search and evidence regressions | [search-ask-ai-scope.spec.ts](../../apps/desktop/e2e/search-ask-ai-scope.spec.ts), [knowledge-evidence.spec.ts](../../apps/desktop/e2e/knowledge-evidence.spec.ts) |

Run the affected core tests and browser specs from the
[contribution guide](../../CONTRIBUTING.md#verification). Test source/path filter
changes at both the displayed graph and the evidence opened from it.
