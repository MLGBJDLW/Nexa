---
name: office-document-design
description: Route polished Microsoft Office work to the correct transactional workflow. Activate for DOCX/DOCM/DOTX/DOTM, Word, reports, XLSX/XLSM/XLTX/XLTM, Excel, spreadsheets, workbooks, PPTX/PPTM/POTX/POTM, PowerPoint, slides, decks, presentations, attachment-only Office filenames, or multi-format Office deliverables; pair this with the format-specific Office skill and `doc-script-editor`.
---

## Role
Use this skill as the Office router. It should keep routing concise, then rely on the specific format skill for design rules and `doc-script-editor` for disk operations.

## Routing
1. DOCX or Word report/memo/proposal: use `docx-document-design` plus `doc-script-editor`.
2. PPTX, slides, presentation, deck, speaker notes, template deck: use `pptx-presentation-design` plus `doc-script-editor`.
3. XLSX, Excel, spreadsheet, workbook, dashboard, financial model, formulas: use `xlsx-workbook-design` plus `doc-script-editor`.
4. Mixed deliverables: make a short artifact plan, then execute each file with the relevant format skill.
5. For an existing Office file, inspect the source and request the preservation guarantee needed for the edit. Use the OOXML tools for operations outside the typed format adapters.

## Common Rules
Publish only files the user requested. Pass a generated blueprint as the inline JSON object `operations[0].spec` with `op: "create"`. Keep automatic manifests, QA and rollback evidence in Nexa's managed state. Use `run_shell.stdin` for disposable programs. If a tool requires intermediate files, isolate them in a new `.nexa/tmp/<job>/` under the active workspace and remove only that job's own files. Preserve original inputs and explicitly requested scripts.

1. Produce real editable Office files through Python-backed libraries or `doc-script-editor`; do not route Office work through deleted native generator tools.
2. Keep file bytes on disk. Never paste binary content or base64 Office blobs into tool arguments.
3. Use `office_artifact` requestVersion 2 to create, modify, or verify Office files. Review the candidate's validation evidence before publishing with `decide`. For citations from an existing file, `doc-script-editor` supports read-only `extract --locations`.
4. Render or convert layout-sensitive outputs for visual QA only when the required system tools are already available.
5. For XLSX formulas, lint first; when real cached values are required, use guarded LibreOffice recalculation or an explicitly selected Windows COM finalizer, then scan formula errors before completion.
6. Preserve existing templates unless the user explicitly asks for a redesign.
7. Keep the Nexa OpenXML backend as the local default. OfficeCLI is a separately installed optional binary whose public repository does not contain the full implementation; use it only for explicit create jobs with network consent, never as an implicit local editing backend.

## Planning Resource
Read `scripts/outline-blueprint.md` when the request needs multiple Office files, a deck/report/workbook structure, or a quick content-to-format plan.
