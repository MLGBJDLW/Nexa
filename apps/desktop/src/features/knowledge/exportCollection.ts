import { invoke } from '@tauri-apps/api/core';
import type { TranslationKey } from '../../i18n';
import { evidenceLocationLabel } from '../../lib/evidenceLocation';
import type { EvidenceCollection } from '../../lib/evidenceCollections';
import type { CollectionClaim } from './collectionReview';

type Format = 'md' | 'docx' | 'pptx';
type Translate = (key: TranslationKey, params?: Record<string, string | number>) => string;

export async function exportTrackedCollection(
  collection: EvidenceCollection,
  claims: CollectionClaim[],
  t: Translate,
) {
  const { Document, Bookmark, EndnoteReferenceRun, Packer, Paragraph, TextRun, HeadingLevel } = await import(
    'docx'
  );
  const reportId = crypto.randomUUID().replace(/-/g, '');
  const notes: Record<number, { children: InstanceType<typeof Paragraph>[] }> = {};
  let noteId = 0;
  const paragraphs = claims.map((claim) => {
    const references = claim.passages.map((p) => {
      const number = ++noteId;
      notes[number] = {
        children: [
          new Paragraph(p.title),
          new Paragraph(evidenceLocationLabel(p.reference.locator, t)),
          new Paragraph(p.quote),
          new Paragraph(p.reference.revision),
        ],
      };
      return new EndnoteReferenceRun(number);
    });
    return new Paragraph({
      children: [
        new Bookmark({ id: 'NexaC' + claim.id, children: [new TextRun(claim.sentence)] }),
        ...references,
      ],
    });
  });
  const document = new Document({
    endnotes: notes,
    sections: [
      {
        children: [
          new Paragraph({
            heading: HeadingLevel.TITLE,
            children: [
              new Bookmark({ id: 'NexaR' + reportId, children: [new TextRun(collection.summary.title)] }),
            ],
          }),
          ...paragraphs,
        ],
      },
    ],
  });
  const blob = await Packer.toBlob(document);
  await invoke('save_evidence_report', new Uint8Array(await blob.arrayBuffer()), {
    headers: {
      'x-nexa-format': 'docx',
      'x-nexa-collection': collection.summary.id,
      'x-nexa-report': reportId,
    },
  });
}

// Count wide glyphs conservatively so evidence and long paths remain readable
// on the slide canvas. Continue on another slide instead of clipping an excerpt.
function pages(text: string) {
  const lines: string[] = [];
  for (const paragraph of text.split(/\r?\n/)) {
    let line = '',
      width = 0;
    for (const char of paragraph) {
      const advance = char.codePointAt(0)! > 0xff ? 2 : 1;
      if (width + advance > 82) {
        lines.push(line);
        line = '';
        width = 0;
      }
      line += char;
      width += advance;
    }
    lines.push(line);
  }
  const result: string[] = [];
  for (let i = 0; i < lines.length; i += 12) result.push(lines.slice(i, i + 12).join('\n'));
  return result;
}
export async function exportCollection(collection: EvidenceCollection, format: Format, t: Translate) {
  const title = collection.summary.title;
  const notes = collection.items.map(({ reference, title: source, path, content, assessment }, i) => ({
    heading: `[${i + 1}] ${t(`evidence.${assessment}`)}`,
    body: content || t('evidence.unavailable'),
    citation: `[${i + 1}] ${source}\n${path}\n${evidenceLocationLabel(reference.locator, t)}\n${reference.sourceId} / ${reference.documentId} / ${reference.blockId}\n${reference.revision}\n${reference.documentHash} / ${reference.contentHash}`,
  }));
  const references = t('evidence.references');
  let blob: Blob;
  if (format === 'docx') {
    const { Document, EndnoteReferenceRun, Packer, Paragraph, HeadingLevel, TextRun } = await import('docx');
    const document = new Document({
      title,
      endnotes: Object.fromEntries(
        notes.map((note, index) => [
          index + 1,
          {
            children: note.citation.split('\n').map((line) => new Paragraph(line)),
          },
        ]),
      ),
      sections: [
        {
          children: [
            new Paragraph({ text: title, heading: HeadingLevel.TITLE }),
            ...notes.flatMap((note, index) => [
              new Paragraph({
                children: [new TextRun(note.heading), new EndnoteReferenceRun(index + 1)],
                heading: HeadingLevel.HEADING_2,
              }),
              ...note.body.split(/\r?\n/).map((line) => new Paragraph(line)),
            ]),
            new Paragraph({
              text: references,
              heading: HeadingLevel.HEADING_1,
            }),
          ],
        },
      ],
    });
    blob = await Packer.toBlob(document);
  } else if (format === 'pptx') {
    const { default: PptxGenJS } = await import('pptxgenjs');
    const ppt = new PptxGenJS();
    ppt.layout = 'LAYOUT_WIDE';
    ppt.title = title;
    ppt.author = 'Nexa';
    const add = (heading: string, body: string) => {
      for (const page of pages(body)) {
        const slide = ppt.addSlide();
        slide.addText(heading, {
          x: 0.55,
          y: 0.35,
          w: 12.15,
          h: 0.7,
          fontSize: 24,
          bold: true,
          fit: 'shrink',
        });
        slide.addText(page, {
          x: 0.55,
          y: 1.25,
          w: 12.15,
          h: 5.75,
          fontSize: 18,
          margin: 0,
          fit: 'shrink',
          valign: 'top',
          breakLine: false,
        });
      }
    };
    add(title, '');
    notes.forEach((note) => add(note.heading, note.body));
    notes.forEach((note) => add(references, note.citation));
    blob = (await ppt.write({ outputType: 'blob' })) as Blob;
  } else {
    // Treat source text as literal evidence, including image/link syntax. A
    // Markdown reader must not fetch an image merely by opening a report.
    const literal = (value: string) =>
      value
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/([\\`*_\[\]])/g, '\\$1');
    const quote = (value: string) =>
      value
        .split(/\r?\n/)
        .map((line) => '> ' + literal(line))
        .join('\n');
    blob = new Blob(
      [
        [
          '# ' + literal(title.replace(/[\r\n]/g, ' ')),
          ...notes.map((n, i) => n.heading + ' [^' + (i + 1) + ']\n\n' + quote(n.body)),
          '## ' + references,
          ...notes.map(
            (n, i) => '[^' + (i + 1) + ']: ' + n.citation.split('\n').map(literal).join('  \n    '),
          ),
        ].join('\n\n'),
      ],
      { type: 'text/markdown;charset=utf-8' },
    );
  }
  await invoke('save_evidence_report', new Uint8Array(await blob.arrayBuffer()), {
    headers: { 'x-nexa-format': format },
  });
}
