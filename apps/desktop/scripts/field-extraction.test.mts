import assert from 'node:assert/strict';
import test from 'node:test';
import JSZip from 'jszip';
import {
  extractCell,
  normalizeValue,
  signature,
  heldOut,
  type Field,
  type InputDocument,
  type Batch,
} from '../src/features/knowledge/fieldExtraction.ts';
import { workbook } from '../src/features/knowledge/extractionWorkbook.ts';
const field: Field = {
  id: 'total',
  label: 'Price',
  kind: 'amount',
  unit: 'USD',
  missing: 'review',
  examples: [
    { document: 'sample', revision: '1', line: 'Gross total: $50', positive: true },
    { document: 'sample', revision: '1', line: 'Price: $15', positive: false },
  ],
};
function doc(lines: string[], rev = 'r1'): InputDocument {
  return {
    id: 'new',
    title: '=1+1',
    path: 'C:/quotes/b.pdf',
    revision: rev,
    incomplete: false,
    cards: lines.map((s, i) => ({
      chunkId: 'c' + i,
      documentId: 'new',
      sourceId: 'source',
      sourceName: 'Test',
      documentTitle: 'Quote',
      documentPath: 'quote.pdf',
      headingPath: [],
      score: 1,
      highlights: [],
      content: s,
      evidenceRef: {
        sourceId: 'source',
        documentId: 'new',
        revision: rev,
        documentHash: 'hash',
        blockId: 'b' + i,
        contentHash: 'bhash' + i,
        locator: { kind: 'pdf', page: i + 1 },
        extractionMethod: 'text',
        status: 'current',
      },
    })),
  };
}
const batch: Batch = {
  id: 'batch',
  sourceId: 'source',
  title: 'Quotes',
  revision: 1,
  state: { documents: ['sample', 'new'], fields: [field], decisions: {}, previewed: '', released: '' },
};
test('unconfigured units never discard currency or pricing qualifiers', () => {
  const bare = { ...field, unit: '' };
  for (const text of ['100 excluding tax', '100 另收设备费', 'USD 100', 'EUR 100']) {
    assert.equal(normalizeValue(text, bare), null);
    assert.equal(extractCell(doc(['Gross total: ' + text]), bare).state, 'invalid');
  }
  assert.equal(normalizeValue('100', bare), '100');
  assert.equal(normalizeValue('USD 100', field), '100');
  assert.equal(normalizeValue('100 excluding tax', field), null);
});

test('reviewed amounts use the field unit while extracted amounts require their own currency', () => {
  const matched = extractCell(doc(['Gross total: USD 100']), field);
  assert.equal(normalizeValue(matched.value, field, 'review'), '100');
  assert.equal(normalizeValue('1,001.75', field, 'review'), '1001.75');
  assert.equal(normalizeValue('$101', field, 'review'), '101');
  for (const text of ['EUR 101', 'USD 101 USD', '101 excluding tax']) {
    assert.equal(normalizeValue(text, field, 'review'), null);
  }
  assert.equal(normalizeValue('USD 101', { ...field, unit: '' }, 'review'), null);
  assert.equal(extractCell(doc(['Gross total: 101']), field).state, 'invalid');
});

test('a taught alias extracts a typed value at its page; an excluded label, mixed units, incomplete reads or conflicting pages require attention', () => {
  assert.deepEqual(heldOut(batch.state), ['new']);
  const good = extractCell(doc(['Price: $15', 'Gross total: $1,234.50']), field);
  assert.equal(good.state, 'matched');
  assert.equal(good.value, '1234.50');
  assert.deepEqual(good.reference?.locator, { kind: 'pdf', page: 2 });
  assert.equal(extractCell(doc(['Price: $17']), field).state, 'missing');
  assert.equal(extractCell(doc(['Gross total: EUR 200']), field).state, 'invalid');
  assert.equal(extractCell(doc(['Gross total: $45', 'Gross total: $60']), field).state, 'ambiguous');
  assert.equal(
    extractCell({ ...doc(['Gross total: $45']), incomplete: true }, field).state,
    'incomplete',
  );
  assert.equal(normalizeValue('2025-02-29', { ...field, kind: 'date' }), null);
  assert.equal(normalizeValue('2024年2月29日', { ...field, kind: 'date' }), '2024-02-29');
  assert.equal(normalizeValue('included if paid', { ...field, kind: 'boolean' }), null);
});
test('a cell decision survives a saved-state round trip and expires when either rule or document changes', () => {
  const d = doc(['Gross total: $99']);
  const ref = d.cards[0].evidenceRef!;
  const saved = JSON.parse(
    JSON.stringify({
      value: '99',
      raw: 'Gross total: $99',
      acceptedBlank: false,
      reference: ref,
      rule: signature(field),
      revision: d.revision,
    }),
  );
  assert.equal(extractCell(d, field, saved).state, 'reviewed');
  assert.equal(extractCell(doc(['Gross total: $99'], 'r2'), field, saved).state, 'stale');
  assert.equal(extractCell(d, { ...field, unit: 'EUR' }, saved).state, 'stale');
});
test('xlsx holds numeric cells, literal document names, rejected amount blanks and page/revision provenance', async () => {
  const bytes = await workbook(batch, [doc(['Gross total: $99']), doc(['Gross total: EUR 99'])], {
    document: 'Document',
    field: 'Field',
    value: 'Value',
    status: 'Status',
    evidence: 'Evidence',
    state: (s) => s,
  });
  const zip = await JSZip.loadAsync(bytes);
  const values = await zip.file('xl/worksheets/sheet1.xml')!.async('text');
  const evidence = await zip.file('xl/worksheets/sheet2.xml')!.async('text');
  assert.match(values, /<c r="B2"><v>99<\/v>/);
  assert.match(values, /t="inlineStr".*?=1\+1/);
  assert.doesNotMatch(values, /<f>/);
  assert.doesNotMatch(values, /<c r="B3"><v>/);
  assert.match(evidence, /&quot;page&quot;:1/);
  assert.match(evidence, /r1/);
  assert.match(evidence, /bhash0/);
  assert.match(evidence, /invalid/);
});
