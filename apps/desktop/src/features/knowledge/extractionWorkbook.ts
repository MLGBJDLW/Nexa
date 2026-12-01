import JSZip from 'jszip';
import { cellKey, extractCell, type Batch, type Field, type InputDocument } from './fieldExtraction.ts';
const xml = (text: string) =>
  text
    .replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\ufffe\uffff]/g, '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
const ns = 'http://schemas.openxmlformats.org/spreadsheetml/2006/main';
const rel = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
type Value = string | number | boolean;
function amountUnit(field: Field): string {
  return field.kind === 'amount' ? field.unit.trim() : '';
}
function sheet(rows: Value[][], links: Array<{ cell: string; row: number }> = []) {
  return (
    '<worksheet xmlns="' +
    ns +
    '"><sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" state="frozen"/></sheetView></sheetViews><cols><col min="1" max="1" width="32" customWidth="1"/><col min="2" max="18" width="26" customWidth="1"/></cols><sheetData>' +
    rows
      .map(
        (cells, i) =>
          '<row r="' +
          (i + 1) +
          '">' +
          cells
            .map((v, j) => {
              const ref = String.fromCharCode(65 + j) + (i + 1);
              if (typeof v === 'boolean')
                return '<c r="' + ref + '" t="b"><v>' + (v ? 1 : 0) + '</v></c>';
              return typeof v === 'number'
                ? '<c r="' + ref + '"><v>' + v + '</v></c>'
                : '<c r="' +
                    ref +
                    '" t="inlineStr"><is><t xml:space="preserve">' +
                    xml(v) +
                    '</t></is></c>';
            })
            .join('') +
          '</row>',
      )
      .join('') +
    '</sheetData>' +
    (links.length
      ? '<hyperlinks>' +
        links
          .map((l) => '<hyperlink ref="' + l.cell + '" location="Evidence!A' + l.row + '"/>')
          .join('') +
        '</hyperlinks>'
      : '') +
    '</worksheet>'
  );
}
export async function workbook(
  batch: Batch,
  docs: InputDocument[],
  labels: {
    document: string;
    field: string;
    value: string;
    status: string;
    evidence: string;
    state: (s: string) => string;
  },
) {
  const headings = batch.state.fields.map((field) => {
    const unit = amountUnit(field);
    return unit && !field.label.trimEnd().toLowerCase().endsWith('(' + unit.toLowerCase() + ')')
      ? field.label + ' (' + unit + ')'
      : field.label;
  });
  const rows: Value[][] = [[labels.document, ...headings]];
  const links: Array<{ cell: string; row: number }> = [];
  const refs: Value[][] = [
    [
      labels.document,
      labels.field,
      labels.value,
      labels.status,
      labels.evidence,
      'Path',
      'Locator',
      'Source ID',
      'Document ID',
      'Revision',
      'Block ID',
      'Content hash',
      'Unit',
    ],
  ];
  for (const doc of docs) {
    const row: Value[] = [doc.title];
    for (const field of batch.state.fields) {
      const cell = extractCell(doc, field, batch.state.decisions[cellKey(doc.id, field.id)]);
      links.push({
        cell: String.fromCharCode(65 + row.length) + (rows.length + 1),
        row: refs.length + 1,
      });
      row.push(
        field.kind === 'amount' && cell.value !== '' && Number.isFinite(Number(cell.value))
          ? Number(cell.value)
          : field.kind === 'boolean' && cell.value !== ''
            ? cell.value === 'true'
            : cell.value,
      );
      const choices = cell.reference ? [{ reference: cell.reference, raw: cell.raw }] : cell.candidates;
      for (const item of choices.length ? choices : [null]) {
        const r = item?.reference;
        refs.push([
          doc.title,
          field.label,
          cell.value,
          labels.state(cell.state),
          item?.raw ?? '',
          doc.path,
          r ? JSON.stringify(r.locator) : '',
          batch.sourceId,
          doc.id,
          doc.revision,
          r?.blockId ?? '',
          r?.contentHash ?? '',
          amountUnit(field),
        ]);
      }
    }
    rows.push(row);
  }
  const zip = new JSZip();
  const pkg = 'http://schemas.openxmlformats.org/package/2006/relationships';
  zip.file(
    '[Content_Types].xml',
    '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>' +
      [1, 2]
        .map(
          (i) =>
            '<Override PartName="/xl/worksheets/sheet' +
            i +
            '.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>',
        )
        .join('') +
      '</Types>',
  );
  zip.file(
    '_rels/.rels',
    '<Relationships xmlns="' +
      pkg +
      '"><Relationship Id="rId1" Type="' +
      rel +
      '/officeDocument" Target="xl/workbook.xml"/></Relationships>',
  );
  zip.file(
    'xl/workbook.xml',
    '<workbook xmlns="' +
      ns +
      '" xmlns:r="' +
      rel +
      '"><sheets><sheet name="Values" sheetId="1" r:id="rId1"/><sheet name="Evidence" sheetId="2" r:id="rId2"/></sheets></workbook>',
  );
  zip.file(
    'xl/_rels/workbook.xml.rels',
    '<Relationships xmlns="' +
      pkg +
      '">' +
      [1, 2]
        .map(
          (i) =>
            '<Relationship Id="rId' +
            i +
            '" Type="' +
            rel +
            '/worksheet" Target="worksheets/sheet' +
            i +
            '.xml"/>',
        )
        .join('') +
      '</Relationships>',
  );
  zip.file('xl/worksheets/sheet1.xml', sheet(rows, links));
  zip.file('xl/worksheets/sheet2.xml', sheet(refs));
  return zip.generateAsync({ type: 'uint8array', compression: 'DEFLATE' });
}
