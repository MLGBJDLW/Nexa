import { createRoot } from 'react-dom/client';
import { MemoryRouter } from 'react-router';
import { mockIPC } from '@tauri-apps/api/mocks';
import { I18nProvider } from '../../src/i18n';
import { CollectionsPage } from '../../src/pages/CollectionsPage';
import { FilePreviewContext } from '../../src/features/preview/filePreviewContext';
import type { CollectionClaim } from '../../src/features/knowledge/collectionReview';
import '../../src/index.css';

const summary = { id: 'a23d95c2-82d7-463a-935c-343029a3da01', title: 'Delivery study' };
const original = 'We interviewed participants for NCT12345678.';
const items = [original, 'This brief cites NCT12345678.'].map((content, i) => ({
  reference: {
    sourceId: 'source',
    documentId: 'document' + i,
    blockId: 'block' + i,
    revision: 'v1',
    documentHash: 'raw',
    contentHash: 'hash' + i,
    locator: { kind: 'pdf' as const, page: 1 },
    extractionMethod: 'pdf',
    status: 'current' as const,
  },
  title: ['Survey', 'Brief'][i],
  path: 'notes/' + i,
  content,
  assessment: 'unreviewed',
}));
const claims: CollectionClaim[] = [];
mockIPC(
  (cmd, payload: any = {}) => {
    if (cmd === 'list_evidence_collections') return [summary];
    if (cmd === 'get_evidence_collection') return { summary, items };
    if (cmd === 'get_collection_review')
      return {
        claims,
        reports: (window as any).reportBytes ? [{ id: 'report', path: 'C:/reports/Delivery.docx' }] : [],
      };
    if (cmd === 'check_collection_report')
      return {
        identityMatches: true,
        documentHash: 'checked-hash',
        unavailable: 0,
        claims: [
          {
            sentence: claims[0].sentence,
            actual: claims[0].sentence + ' Pending review.',
            paragraph: 4,
            anchorStatus: 'edited',
            sources: [
              {
                old: items[0].reference,
                oldQuote: '7 days',
                current: items[1].reference,
                candidateText: 'The revised quote says 14 days.',
                status: 'compare',
              },
            ],
          },
        ],
      };
    if (cmd === 'add_collection_claim') {
      const p = payload.input;
      claims.push({
        id: '931bd98dafc8429b9f636591e7806319',
        revision: 1,
        sentence: p.sentence,
        passages: p.passages.map((x: any) => {
          const item = items.find((v) => v.reference.blockId === x.blockId)!;
          return {
            reference: item.reference,
            title: item.title,
            quote: x.quote,
            origin: null,
            reason: null,
            comparison: null,
            comparisonMissing: false,
          };
        }),
      });
      return claims[0].id;
    }
    if (cmd === 'set_observation_origin') {
      const p = payload.input,
        claim = claims[0];
      claim.revision++;
      claim.passages[p.position] = { ...claim.passages[p.position], origin: p.origin, reason: p.reason };
      return;
    }
    if (cmd === 'save_evidence_report') {
      (window as any).reportBytes = Array.from(payload);
      return;
    }
    return null;
  },
  { shouldMockEvents: true },
);
createRoot(document.getElementById('root')!).render(
  <I18nProvider>
    <MemoryRouter>
      <FilePreviewContext.Provider
        value={{
          openFilePreview: (path, position) => {
            (window as any).opened = { path, position };
          },
          openWebLink: () => {},
        }}
      >
        <CollectionsPage />
      </FilePreviewContext.Provider>
    </MemoryRouter>
  </I18nProvider>,
);
