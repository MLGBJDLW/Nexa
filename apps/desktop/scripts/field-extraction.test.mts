import assert from 'node:assert/strict';
import test from 'node:test';
import JSZip from 'jszip';
import {
  cellKey,
  extractCell,
  normalizeValue,
  signature,
  heldOut,
  type Field,
  type InputDocument,
  type Batch,
} from '../src/features/knowledge/fieldExtraction.ts';
import { workbook } from '../src/features/knowledge/extractionWorkbook.ts';
import type { EvidenceLocator } from '../src/types/evidence.ts';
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

test('neighboring pricing terms hold the qualified cell and retain both quoted lines', () => {
  const cases = [
    ['amount', '含税总额', 'Total', 'USD 810', 'Tax: Excluded; sales tax is added on invoicing.'],
    ['amount', 'Gross total', '总价', 'USD 200', '税费：另行收取增值税'],
    ['amount', 'Net price', 'Price', 'USD 215', 'VAT: Included'],
    ['boolean', '无条件免费退订', 'Free cancellation', 'Yes', 'Cancellation terms: Free only up to 30 days before the event.'],
    ['boolean', 'Free cancellation', '取消', '是', '退订条款：必须提前30天取消，逾期收取全款。'],
    ['boolean', '设备费全免', 'Equipment included', 'Yes', 'Equipment terms: Projector included; a mandatory separate audio rental is payable.'],
    ['boolean', 'Equipment included', '设备已含', '是', '设备条款：投影已含，但音响须另外收费。'],
  ] as const;
  for (const [kind, label, alias, raw, condition] of cases) {
    const taught = { ...field, kind, label, examples: [{ document: 'teach', line: alias + ': ' + raw, positive: true, revision: '1' }] };
    const line = alias + ': ' + raw;
    const item = extractCell(doc([line + '\n' + condition]), taught);
    assert.equal(item.state, 'ambiguous', condition);
    assert.equal(item.value, '');
    assert.deepEqual(item.candidates.map((c) => [c.raw, c.reference.blockId]), [[line, 'b0'], [condition, 'b0']]);
  }
});

test('quote currency detects foreign, unknown and mixed declarations with separate page evidence', () => {
  for (const declaration of ['Currency: CAD; all prices in Canadian dollars.', '结算币种：加元', 'All prices are in MXN.', 'Currency: CAD/USD', 'Currency: USD / unidentified', '报价币种：见未附的价格表']) {
    const item = extractCell(doc(['Gross total: $2,310', declaration]), field);
    assert.equal(item.state, 'ambiguous', declaration);
    assert.deepEqual(item.candidates.map((c) => [c.raw, c.reference.locator]), [
      ['Gross total: $2,310', { kind: 'pdf', page: 1 }], [declaration, { kind: 'pdf', page: 2 }],
    ]);
  }
  assert.equal(extractCell(doc(['Gross total: $400', 'Pricing currency: USD']), field).value, '400');
  assert.equal(extractCell(doc(['Gross total: USD 22\nCurrency: USD', 'Equipment rental: CAD 30\nCurrency: CAD']), field).value, '22');
  assert.equal(extractCell(doc(['Gross total: $22\nCurrency: USD', 'Equipment rental: CAD 30\nCurrency: CAD']), field).value, '22');
  assert.equal(extractCell(doc(['Gross total: $22', 'Currency: USD', 'Currency: CAD']), field).state, 'ambiguous');
});

test('ordinary prices and unrelated clauses remain eligible; only positive examples convey basis', () => {
  const gross = { ...field, label: '含税总额' };
  assert.equal(extractCell(doc(['含税总额：USD 100\n未税小计：USD 90']), gross).value, '100');
  assert.equal(extractCell(doc(['含税总额：USD 100\nTax: Included']), gross).value, '100');
  assert.equal(extractCell(doc(['含税总额：USD 100', 'Tax: Excluded']), gross).value, '100');
  assert.equal(extractCell(doc(['含税总额：USD 100\n另一个供应商\nTax: Excluded']), gross).value, '100');
  const equipment = { ...field, kind: 'boolean' as const, label: '设备费全免' };
  assert.equal(extractCell(doc(['设备费全免：是\n设备条款：无需另付音响费。']), equipment).value, 'true');
  assert.equal(extractCell(doc(['设备费全免：是\nCancellation terms: Only if cancelled in advance']), equipment).value, 'true');
  const cancellation = { ...equipment, label: 'Free cancellation' };
  assert.equal(extractCell(doc(['Free cancellation: Yes\nCancellation terms: Available at any time.']), cancellation).value, 'true');
  const generic = { ...field, label: 'Total', examples: [{ document: 't', revision: '1', line: '含税总额: USD 10', positive: false }] };
  assert.equal(extractCell(doc(['Total: USD 300\nTax: Excluded']), generic).value, '300');
  generic.examples[0].positive = true;
  assert.equal(extractCell(doc(['Total: USD 300\nTax: Excluded']), generic).state, 'ambiguous');
});

test('only contiguous native lines join split quote clauses; each keeps its original bookmark', async () => {
  const gross = { ...field, label: '含税总额' };
  const amount = '含税总额：USD 810', clause = 'Tax: Excluded';
  function splitQuote(left: EvidenceLocator, right: EvidenceLocator, second = clause) {
    const quote = doc([amount, second]);
    quote.cards.forEach((card, i) => {
      card.chunkIndex = 4 + i;
      card.headingPath = ['同一报价'];
      card.evidenceRef!.extractionMethod = 'native';
      card.evidenceRef!.locator = i ? right : left;
    });
    return quote;
  }
  const pdf = (page: number, start?: number, end?: number): EvidenceLocator =>
    ({ kind: 'pdf', page, extractedLineStart: start, extractedLineEnd: end });
  const text = (start: number, end: number, first: number, last: number): EvidenceLocator =>
    ({ kind: 'text', byteStart: start, byteEnd: end, lineStart: first, lineEnd: last });
  const left = pdf(2, 11, 11);
  // Like the real parser, the right locator still starts at the preceding
  // search prefix even though read_extraction_document stripped that prefix.
  const right = pdf(2, 11, 12);
  const joined = splitQuote(left, right);
  assert.deepEqual(extractCell(joined, gross).candidates.map(c => [c.raw, c.reference.blockId]),
    [[amount, 'b0'], [clause, 'b1']]);
  assert.equal(extractCell(joined, gross).state, 'ambiguous');
  const reverse = splitQuote(left, right);
  reverse.cards[0].content = clause;
  reverse.cards[1].content = amount;
  assert.equal(extractCell(reverse, gross).state, 'ambiguous');
  const base = 60, end = base + Buffer.byteLength(amount);
  const textLeft = text(base, end, 11, 11);
  for (const newlineBytes of [1, 2]) {
    const textRight = text(end - 3, end + newlineBytes + Buffer.byteLength(clause), 11, 12);
    assert.equal(extractCell(splitQuote(textLeft, textRight), gross).state, 'ambiguous');
  }
  const gaps = [
    splitQuote(left, pdf(3, 11, 12)),
    splitQuote(left, pdf(2)),
    splitQuote(left, pdf(2, 11, 13)),
    splitQuote(left, pdf(2, 11, 11)),
    splitQuote(left, pdf(2, 11, 13), 'Deposit: $70\n' + clause),
    splitQuote(textLeft, text(end - 3, end + 20 + Buffer.byteLength(clause), 11, 12)),
    splitQuote(textLeft, text(end - 3, end + 2 + Buffer.byteLength(clause), 11, 13)),
  ];
  for (const mutate of [
    (q: InputDocument) => { q.cards[1].chunkIndex = 7; },
    (q: InputDocument) => { q.cards[1].headingPath = ['其他报价']; },
    (q: InputDocument) => { q.cards[1].evidenceRef!.revision = 'different'; },
    (q: InputDocument) => { q.cards[1].evidenceRef!.documentId = 'other'; },
    (q: InputDocument) => { q.cards[1].evidenceRef!.documentHash = 'other'; },
    (q: InputDocument) => { q.cards[1].evidenceRef!.extractionMethod = 'page_ocr'; },
  ]) {
    const q = splitQuote(left, right);
    mutate(q);
    gaps.push(q);
  }
  for (const q of gaps) assert.equal(extractCell(q, gross).state, 'matched');
  const bytes = await workbook({ ...batch, state: { ...batch.state, fields: [gross] } }, [joined], {
    document: 'Document', field: 'Field', value: 'Value', status: 'Status', evidence: 'Evidence', state: s => s,
  });
  const zip = await JSZip.loadAsync(bytes);
  assert.doesNotMatch(await zip.file('xl/worksheets/sheet1.xml')!.async('text'), /<v>810<\/v>/);
  const evidence = await zip.file('xl/worksheets/sheet2.xml')!.async('text');
  assert.match(evidence, /含税总额：USD 810.*?>b0<\/t>/u);
  assert.match(evidence, /Tax: Excluded.*?>b1<\/t>/u);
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

test('a reviewed numeric amount retains its configured unit without a currency in the selected passage', async () => {
  const source = doc(['Approved by purchasing']);
  const decision = {
    value: '101',
    raw: source.cards[0].content,
    acceptedBlank: false,
    reference: source.cards[0].evidenceRef!,
    rule: signature(field),
    revision: source.revision,
  };
  const reviewedBatch = {
    ...batch,
    state: { ...batch.state, decisions: { [cellKey(source.id, field.id)]: decision } },
  };
  const bytes = await workbook(reviewedBatch, [source], {
    document: 'Document', field: 'Field', value: 'Value', status: 'Status', evidence: 'Evidence', state: (s) => s,
  });
  const zip = await JSZip.loadAsync(bytes);
  const values = await zip.file('xl/worksheets/sheet1.xml')!.async('text');
  const evidence = await zip.file('xl/worksheets/sheet2.xml')!.async('text');
  assert.match(values, /r="B1"[^<]*><is><t[^>]*>Price \(USD\)<\/t>/);
  assert.match(values, /<c r="B2"><v>101<\/v><\/c>/);
  assert.match(evidence, /r="M1"[^<]*><is><t[^>]*>Unit<\/t>/);
  assert.match(evidence, /r="M2"[^<]*><is><t[^>]*>USD<\/t>/);
  assert.match(evidence, /Approved by purchasing/);
});
