import type { EvidenceCard, EvidenceRef } from '../../types/evidence';
import { conflictingClause, knownCurrency, quoteBasis, quoteCurrency, type CurrencyDeclaration } from './quoteConditions.ts';

export type FieldKind = 'amount' | 'date' | 'boolean';
export interface Example {
  document: string;
  line: string;
  positive: boolean;
  revision: string;
}
export interface Field {
  id: string;
  label: string;
  kind: FieldKind;
  unit: string;
  missing: 'review' | 'blank';
  examples: Example[];
}
export interface InputDocument {
  id: string;
  title: string;
  path: string;
  revision: string;
  incomplete: boolean;
  cards: EvidenceCard[];
}
export interface Decision {
  value: string;
  acceptedBlank: boolean;
  revision: string;
  rule: string;
  reference: EvidenceRef | null;
  raw: string;
}
export interface BatchState {
  documents: string[];
  fields: Field[];
  decisions: Record<string, Decision>;
  previewed: string;
  released: string;
  versions?: Record<string, string>;
}
export interface Batch {
  id: string;
  sourceId: string;
  title: string;
  revision: number;
  state: BatchState;
}
export interface Candidate {
  raw: string;
  value: string | null;
  reference: EvidenceRef;
}
export type CellStatus =
  | 'matched'
  | 'reviewed'
  | 'missing'
  | 'ambiguous'
  | 'invalid'
  | 'stale'
  | 'incomplete'
  | 'blank';
export interface Cell {
  state: CellStatus;
  value: string;
  candidates: Candidate[];
  reference: EvidenceRef | null;
  raw: string;
}
export const cellKey = (doc: string, field: string) => doc + '/' + field;
const norm = (text: string) => text.normalize('NFKC').trim().toLowerCase();
const split = (line: string) =>
  line
    .normalize('NFKC')
    .trim()
    .match(/^(.{1,100}?)\s*(?:[:=]|\s+\|\s+|\t+)\s*(.{1,510})$/u);
export function anchor(line: string) {
  return split(line)?.[1].trim() ?? line.trim();
}
export const signature = (field: Field) =>
  JSON.stringify([
    field.label,
    field.kind,
    field.unit,
    field.missing,
    field.examples.map((e) => [e.document, e.revision, e.line, e.positive]),
  ]);
export const planKey = (state: BatchState) =>
  JSON.stringify([state.documents, state.fields.map(signature)]);
interface Passage {
  line: string;
  reference: EvidenceRef;
}
interface QuoteText {
  lines: Array<Passage & { neighbors: string[] }>;
  currencies: Array<Passage & CurrencyDeclaration>;
  multipleCurrencies: boolean;
}
const documentText = new WeakMap<InputDocument, QuoteText>();
function quoteText(doc: InputDocument): QuoteText {
  const cached = documentText.get(doc);
  if (cached) return cached;
  const result: QuoteText = { lines: [], currencies: [], multipleCurrencies: false };
  for (const card of doc.cards) {
    const reference = card.evidenceRef;
    if (!reference) continue;
    const lines = card.content.split(/\r?\n/).map((line) => line.trim());
    lines.forEach((line, i) => {
      const declaration = quoteCurrency(line);
      if (declaration) result.currencies.push({ line, reference, ...declaration });
      if (split(line)) {
        const neighbors = [lines[i - 1], lines[i + 1]].filter(Boolean);
        result.lines.push({ line, reference, neighbors });
      }
    });
  }
  result.multipleCurrencies = new Set(result.currencies.map((item) => item.unit)).size > 1;
  documentText.set(doc, result);
  return result;
}
export const relevantLines = (doc: InputDocument) => quoteText(doc).lines;
const currencies: Record<string, string> = {
  $: 'USD',
  '¥': 'CNY',
  '￥': 'CNY',
  '€': 'EUR',
  '£': 'GBP',
  元: 'CNY',
  人民币: 'CNY',
  美元: 'USD',
  欧元: 'EUR',
  円: 'JPY',
};
export function normalizeValue(
  raw: string,
  field: Field,
  origin: 'source' | 'review' = 'source',
): string | null {
  const text = norm(raw);
  if (field.kind === 'boolean') {
    if (/^(yes|true|included|是|含|包含|含设备|含設備|免费|免費|oui|ja|sí|sim|はい|예|да)$/u.test(text))
      return 'true';
    if (
      /^(no|false|excluded|否|不含|不包含|不含设备|不含設備|non|nein|não|いいえ|아니오|нет)$/u.test(text)
    )
      return 'false';
    return null;
  }
  if (field.kind === 'date') {
    const m = text.match(/^(\d{4})[-/.年](\d{1,2})[-/.月](\d{1,2})日?$/u);
    if (!m) return null;
    const [, y, mo, d] = m;
    const date = new Date(Date.UTC(+y, +mo - 1, +d));
    return date.getUTCFullYear() === +y && date.getUTCMonth() + 1 === +mo && date.getUTCDate() === +d
      ? [y, mo.padStart(2, '0'), d.padStart(2, '0')].join('-')
      : null;
  }
  const match = text.match(
    /^([^\d+.,()\-]*?)\s*([+-]?(?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d+)?)\s*([^\d+.,()\-]*)$/u,
  );
  if (!match) return null;
  const marks = [match[1].trim(), match[3].trim()]
    .filter(Boolean)
    .map((x) => currencies[x] ?? x.toUpperCase());
  const expected = unitCode(field.unit);
  if (marks.length) {
    if (marks.length !== 1 || marks[0] !== expected) return null;
  } else if (expected && origin === 'source') {
    // Only a reviewer can supply a bare number in the field's displayed unit.
    return null;
  }
  const value = match[2].replace(/,/g, '');
  return Number.isFinite(Number(value)) && value.replace(/[^0-9]/g, '').length <= 15 ? value : null;
}
const unitCode = (unit: string) => currencies[unit.trim()] ?? unit.trim().toUpperCase();

// A document object represents a single immutable index revision. Keep one result
// per field so correcting one exception does not re-extract its siblings.
const cellCache = new WeakMap<
  InputDocument,
  Map<string, { rule: string; decision: string; cell: Cell }>
>();
export function extractCell(doc: InputDocument, field: Field, decision?: Decision): Cell {
  const rule = signature(field);
  const review = JSON.stringify(decision ?? null);
  let fields = cellCache.get(doc);
  if (!fields) {
    fields = new Map();
    cellCache.set(doc, fields);
  }
  const cached = fields.get(field.id);
  if (cached && cached.rule === rule && cached.decision === review) return cached.cell;
  const cell = readCell(doc, field, decision);
  fields.set(field.id, { rule, decision: review, cell });
  return cell;
}
function readCell(doc: InputDocument, field: Field, decision?: Decision): Cell {
  const positives = new Set(
    [field.label, ...field.examples.filter((e) => e.positive).map((e) => anchor(e.line))].map(norm),
  );
  const negatives = field.examples.filter((e) => !e.positive);
  const text = quoteText(doc);
  const taughtBases = new Set([...positives].map((name) => quoteBasis(field.kind, name)).filter((b) => b !== null));
  const labelBasis = quoteBasis(field.kind, field.label) ??
    (taughtBases.size === 1 ? [...taughtBases][0] : null);
  const expectedUnit = unitCode(field.unit);
  const candidates: Candidate[] = [];
  const conditions = new Map<string, Candidate>();
  function flag(passage: Passage) {
    const key = JSON.stringify([passage.reference.blockId, passage.line]);
    conditions.set(key, { raw: passage.line, reference: passage.reference, value: null });
  }
  for (const { line, reference, neighbors } of text.lines) {
    const match = split(line)!;
    const key = norm(match[1]);
    if (
      !positives.has(key) ||
      negatives.some(
        (e) =>
          norm(e.line) === norm(line) ||
          (norm(anchor(e.line)) === key &&
            !field.examples.some((p) => p.positive && norm(anchor(p.line)) === key)),
      )
    )
      continue;
    const value = normalizeValue(match[2], field);
    candidates.push({ raw: line, value, reference });
    if (value === null) continue;
    const basis = labelBasis ?? quoteBasis(field.kind, key);
    if (basis) {
      for (const neighbor of neighbors) {
        if (conflictingClause(basis, value, neighbor)) flag({ line: neighbor, reference });
      }
    }
    if (field.kind === 'amount' && knownCurrency(expectedUnit)) {
      const local = text.currencies.filter((item) => item.reference.blockId === reference.blockId && neighbors.includes(item.line));
      const unscopedSymbol = /[$¥￥]/u.test(match[2]) && !local.length;
      for (const declaration of text.currencies) {
        const applies = declaration.global || !text.multipleCurrencies || local.includes(declaration) || unscopedSymbol;
        if (applies && declaration.unit !== expectedUnit) flag(declaration);
      }
    }
  }
  candidates.push(...conditions.values());
  let state: CellStatus = doc.incomplete
    ? 'incomplete'
    : !candidates.length
      ? field.missing === 'blank'
        ? 'blank'
        : 'missing'
      : candidates.length > 1
        ? 'ambiguous'
        : candidates[0].value === null
          ? 'invalid'
          : 'matched';
  const primary = candidates.length === 1 ? candidates[0] : null;
  if (decision) {
    const current = decision.reference
      ? doc.cards.some(
          (c) =>
            c.evidenceRef?.blockId === decision.reference!.blockId &&
            c.evidenceRef.contentHash === decision.reference!.contentHash,
        )
      : decision.acceptedBlank;
    if (decision.rule === signature(field) && decision.revision === doc.revision && current)
      return {
        state: 'reviewed',
        value: decision.value,
        raw: decision.raw,
        candidates,
        reference: decision.reference,
      };
    state = 'stale';
  }
  return {
    state,
    value: state === 'matched' ? primary!.value! : '',
    candidates,
    reference: primary?.reference ?? null,
    raw: primary?.raw ?? '',
  };
}
export const isException = (cell: Cell) => !['matched', 'reviewed', 'blank'].includes(cell.state);
export function heldOut(state: BatchState) {
  const taught = new Set(state.fields.flatMap((f) => f.examples.map((e) => e.document)));
  return state.documents.filter((id) => !taught.has(id)).slice(0, 3);
}
