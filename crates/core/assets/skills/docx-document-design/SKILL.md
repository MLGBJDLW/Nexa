---
name: docx-document-design
description: Create, edit, review, and validate Microsoft Word DOCX/DOCM/DOTX/DOTM documents with Python-backed workflows. Activate for Word files, reports, proposals, memos, contracts, tables, comments, tracked-change-aware edits, template-preserving document work, polished document generation, conversion involving Word output, 文档, 报告, 合同, 批注, 修订, 目录, or 内容控件; use with `doc-script-editor`, python-docx, and OOXML unpack/pack.
---

## Workflow
1. Prefer the `office_artifact` requestVersion 2 lifecycle for DOCX create/modify/verify work: assess guarantees, execute to a candidate, inspect evidence, then publish/discard and retain the receipt. Use `doc-script-editor` direct commands for focused compatibility operations, OOXML surgery, rendering, and conversion.
2. Run `scripts/docx_audit.py --path <file> --pretty` before editing existing DOCX files or after generating layout-sensitive documents.
3. Pass a DOCX Spec v2 blueprint directly as the create operation's inline `spec` object. The renderer provides `executive`, `technical`, `proposal`, and `memo` presets, numeric page/style tokens, fixed table geometry, repeated table headers, sections, headers/footers, PAGE fields, links, images with required alt text, captions, and callouts. For simple content use one of `body` or `inputMd` instead.
4. Publish only the requested files. If custom layout needs Python, pass the program through `run_shell.stdin` with `python -B -`. Keep any disposable files in a unique workspace `.nexa/tmp/<job>/`. Preserve user inputs, explicitly requested source and Nexa's validation receipts.
5. For an existing document, use the Office artifact candidate lifecycle so risky edits are staged and validated before publication; pair strict preservation with sensitive-part hash evidence, and preserve the original template, margins, headers, footers, styles, and tables.
6. Use typed `add_comment`, `reply_comment`, `resolve_comment`, `strip_comments`, `tracked_replace`, `accept_changes`, and `reject_changes` operations for the review lifecycle. Comment threads carry Word 2013+ `commentsExtended`, `commentsIds`, and `commentsExtensible` metadata and remain candidate-gated. `accept_changes`/`reject_changes` handle insertion/deletion revisions across Word story parts; they fail closed when moves, property changes, table revisions, conflicts, or custom-XML revisions require native Word semantics. Never claim that a fail-closed document was partially resolved.
7. Put required text/structure rules in `validation`; they execute before publication. Validate DOCX relationships, Content Types, XML, and backend open. For `quality: publish`, require rendered evidence and inspect every page. If the render backend is unavailable, report the blocker rather than claiming visual QA passed.
8. `redact` is visible-story replacement and must never be described as secure erasure. Use `secure_redact` for package-wide textual removal; it verifies UTF-8/UTF-16 absence and fails closed when media or embedded objects make proof impossible. Use `privacyScrub` when author/custom metadata must also be removed.

## Quality Rules
1. Use clear hierarchy: cover/title block, heading levels, short sections, tables for comparable data, and callouts for decisions, risks, or recommendations.
2. Keep body text editable, not flattened into images.
3. Use tables when there are three or more comparable rows. Include header rows and explicit widths when possible.
4. Keep bullet lists short and grouped under meaningful subheadings.
5. Use topic-appropriate theme colors, but let an existing template override generic styling.
6. Do not save or rebuild a template document from scratch unless the user asks for a redesign.
7. Define typography once for body, headings/title, captions, lists, tables and headers/footers. Set Western, East Asian and complex-script font slots and matching `sz`/`szCs` sizes; use the renderer's font tokens for Spec v2. Keep intentional heading hierarchy and emphasis. For custom scripts or typography repairs, follow the Typography section of `references/docx-playbook.md` and verify the saved OOXML before rendering.

## Reference
Read `references/docx-playbook.md` for detailed layout, OOXML, and validation guidance.
Use `references/docx-spec-v2.schema.json` as the versioned creation contract; unknown root/block fields fail instead of being ignored.

## Script
Use `scripts/docx_audit.py` for a deterministic DOCX JSON inventory: paragraphs, tables, sections, images, headers, footers, comments, tracked changes, styles, relationships, and warnings. It uses only Python stdlib and reads OOXML directly.

Use `scripts/docx_renderer.py` for DOCX Spec v2 creation and `scripts/docx_review_editor.py` for typed comments, threaded replies/resolution, template binding, safe fields/content controls, and tracked-change operations. These are internal format adapters behind `office_artifact`; direct CLI use is a compatibility/debug path.
