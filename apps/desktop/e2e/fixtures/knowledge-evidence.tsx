import { StrictMode, useContext, useMemo, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { MemoryRouter, useLocation } from 'react-router';
import { mockIPC } from '@tauri-apps/api/mocks';
import { RuleTrial } from '../../src/features/knowledge/RuleTrial';
import { DecisionComparison } from '../../src/features/knowledge/DecisionComparison';
import { StreamingMarkdown } from '../../src/components/chat/StreamingMarkdown';
import { CitationChip } from '../../src/components/chat/EvidenceCard';
import { FilePreviewContext } from '../../src/features/preview/filePreviewContext';
import { I18nProvider } from '../../src/i18n';
import '../../src/index.css';
import { EvidenceReader } from '../../src/features/preview/EvidenceReader';
import { ResearchWorkspace } from '../../src/features/knowledge/ResearchWorkspace';
import { StructuredPreviewRenderer, createPreviewLabels } from '../../src/features/preview/StructuredPreview';
import { useTranslation } from '../../src/i18n';
import type { EvidenceRef } from '../../src/types/evidence';
import type { DocumentStructuredPreview } from '../../src/lib/api';
import { RemotePreviewProvider } from '../../src/features/remote/RemotePreviewProvider';
import type { RemoteChatClient } from '../../src/features/remote/remoteClient';

const extracted = new URLSearchParams(location.search).has('extracted');
const historical: EvidenceRef = {sourceId:'fixture-source',documentId:'fixture-doc',revision:'revision-2026-09',documentHash:'raw-hash-500',blockId:'old',contentHash:'old-500',locator:extracted ? {kind:'extracted',section:'Pages 1, 2'} : {kind:'pdf',page:2,extractedLineStart:7,extractedLineEnd:9},extractionMethod:extracted ? 'docling_layout_ocr' : 'native',status:extracted ? 'current' : 'historical'};
const ref = (id: string): EvidenceRef => ({...historical,blockId:id,contentHash:`hash-${id}`});
function ReaderFixture() {
  const [opened,setOpened] = useState(false);
  const [position,setPosition] = useState<unknown>(null);
  const context = useMemo(() => ({
    openFilePreview: (_path: string, location: unknown) => setPosition(location ?? 'current-file-without-historical-anchor'),
    openWebLink: () => undefined,
    loadEvidenceContext: async (reference: EvidenceRef) => {
      const body = {reference,cards:[{...fixture,chunkId:reference.blockId,sourceId:reference.sourceId,documentId:reference.documentId,content:reference.blockId === 'old' ? 'Original limit: 500 yuan.' : reference.blockId === 'paper' ? 'New users only.' : `Evidence section ${reference.blockId}`,evidenceRef:reference}],truncated:false};
      if ((window as any).__failEvidence) throw new Error('Context temporarily unavailable');
      if(reference.blockId === 'slow') return await new Promise<any>(resolve => { (window as any).__resolveSlow = () => resolve(body); });
      return body;
    },
    loadDocumentOutline: async (_reference: EvidenceRef, after?: number|null) => ({sections:after == null ? [{reference:historical,chunkIndex:0,heading:'Original version'},{reference:ref('slow'),chunkIndex:1,heading:'Slow section'},{reference:ref('fast'),chunkIndex:2,heading:'Fast section'}] : [{reference:ref('appendix'),chunkIndex:3,heading:'Appendix'}],hasMore:after == null,nextIndex:after == null ? 2 : null}),
  }),[]);
  return <FilePreviewContext.Provider value={context}><button onClick={() => setOpened(true)}>Open historical evidence</button><output data-testid="opened-position">{JSON.stringify(position)}</output>{opened && <EvidenceReader reference={historical} onClose={() => setOpened(false)} />}</FilePreviewContext.Provider>;
}
function FileLinkFixture() {
  const [opened, setOpened] = useState('');
  const hash = 'b'.repeat(64);
  const page = new URLSearchParams({ loc: JSON.stringify({ kind: 'pdf', page: 3 }), rev: hash });
  return <FilePreviewContext.Provider value={{
    pocketOriginals: new URLSearchParams(location.search).has('pocket'),
    openFilePreview: (path, position) => setOpened(JSON.stringify({ path, position })),
    openWebLink: () => undefined,
  }}>
    <StreamingMarkdown content={`[Budget · L2–4](<file:///C:/notes/cost%20%23%25.md#L2-L4@${hash}>) and [file:/tmp/old.md:2-4|old.md] and [PDF p. 3](<file:///tmp/report.pdf#${page}>)`} isStreaming={false} reduceMotion />
    <output data-testid="file-link-target">{opened}</output>
    <StreamingMarkdown content="[Offline field report](<pocket://9ca477bd-8cc8-42b9-b345-cd8cb7145a96/Field%20Report.txt>)" isStreaming={false} reduceMotion />
  </FilePreviewContext.Provider>;
}
const pdfRun = (text: string) => ({ text, bold: false, italic: false, underline: false });
const pdfPreview: DocumentStructuredPreview = { type: 'document', assets: [], blocks: [
  { type: 'paragraph', extractedLineStart: 1, extractedLineEnd: 512, runs: [pdfRun(Array.from({ length: 512 }, (_, i) => `row ${i + 1}`).join('\n'))] },
  { type: 'pageBreak' },
  { type: 'paragraph', extractedLineStart: 6, extractedLineEnd: 8, runs: [pdfRun('before\nselected\nafter')] },
  { type: 'pageBreak' },
  { type: 'unsupported', message: 'No extractable text layer was found on this page.' },
  { type: 'pageBreak' },
  { type: 'paragraph', extractedLineStart: 1, extractedLineEnd: 2, runs: [pdfRun('first line\nclipped line\n[truncated]')] },
] };
const pdfClient = { rpc: async (method: string) => {
  if (method === 'files.preview') return { path: 'report.pdf', displayName: 'Report', extension: '.pdf', kind: 'document', hash: 'same-revision', structuredPreview: pdfPreview };
  if (method === 'files.data') return 'data:application/pdf;base64,JVBERi0=';
  throw new Error(`Unexpected request: ${method}`);
} } as unknown as RemoteChatClient;
function PdfLinks() {
  const { openFilePreview } = useContext(FilePreviewContext);
  const open = (page: number, line: number) => openFilePreview('report.pdf', {
    expectedHash: 'same-revision', locator: { kind: 'pdf', page, extractedLineStart: line, extractedLineEnd: line },
  });
  return <>{[[2, 7], [3, 1], [4, 2], [81, 1]].map(([page, line]) =>
    <button key={page} onClick={() => open(page, line)}>Open page {page}</button>)}</>;
}
function PdfLinesFixture() {
  const { t } = useTranslation();
  const [cited, setCited] = useState(true);
  if (new URLSearchParams(location.search).has('remote')) return <RemotePreviewProvider client={pdfClient}><PdfLinks /></RemotePreviewProvider>;
  return <><button onClick={() => setCited(false)}>Clear citation</button>
    <StructuredPreviewRenderer preview={pdfPreview} locator={cited ? { kind:'pdf', page:2, extractedLineStart:7, extractedLineEnd:8 } : undefined}
      labels={createPreviewLabels(t)} onMouseUp={() => undefined} onOpenWebLink={() => undefined} /></>;
}
function SlideFixture() {
  const { t } = useTranslation();
  return <StructuredPreviewRenderer preview={{ type:'document', assets:[], blocks:[
    { type:'slide', number:91, text:'Quarterly totals', notes:'Revenue excludes tax' },
  ] }} locator={{ kind:'slide', slide:91 }} labels={createPreviewLabels(t)}
    onMouseUp={() => undefined} onOpenWebLink={() => undefined} />;
}
function WorkbookFixture() {
  const {t}=useTranslation();
  return <StructuredPreviewRenderer preview={{type:'workbook',truncated:false,limits:{maxSheets:20,maxRows:500,maxColumns:60},sheets:[{name:'预算',index:0,startRow:2,startColumn:1,rowCount:2,columnCount:2,previewRowCount:2,previewColumnCount:2,truncated:false,mergedRanges:[],cells:[{row:0,column:0,value:'金额(元)',dataType:'text',formula:null},{row:0,column:1,value:'500',dataType:'number',formula:null},{row:1,column:0,value:'Total',dataType:'text',formula:null},{row:1,column:1,value:'17',dataType:'number',formula:'SUM(C3)'}]}]}} locator={{kind:'sheet',sheet:'预算',range:'C4',contextRange:'B3:C3'}} labels={createPreviewLabels(t)} onMouseUp={() => undefined} onOpenWebLink={() => undefined} />;
}
function ResearchFixture() {
  const [mounted,setMounted]=useState(true);
  const [opened,setOpened]=useState('');
  return <FilePreviewContext.Provider value={{openFilePreview:()=>undefined,openWebLink:()=>undefined,openEvidence:reference=>setOpened(reference.revision)}}><button onClick={()=>setMounted(value=>!value)}>Toggle workspace</button><output data-testid="research-opened">{opened}</output>{mounted && <ResearchWorkspace cards={[{...fixture,evidenceRef:{...historical,status:'current'}}]} sourceIds={[]} />}</FilePreviewContext.Provider>;
}
function DocxFixture() {
  const {t}=useTranslation();
  const run=(text:string)=>({text,bold:false,italic:false,underline:false});
  const table=new URLSearchParams(location.search).has('table');
  return <StructuredPreviewRenderer preview={{type:'document',assets:[],blocks:table
    ? [{type:'table',sourceTable:2,rows:[{sourceRow:1,cells:[{blocks:[{type:'paragraph',sourceParagraph:2,runs:[run('Header')]}]}]},{sourceRow:2,cells:[{blocks:[{type:'paragraph',sourceParagraph:3,runs:[run('Value')]}]}]}]}]
    : [{type:'paragraph',sourceParagraph:2,runs:[run('Approved')]},{type:'paragraph',sourceParagraph:3,runs:[run('Approved')]}]
  }} locator={table ? {kind:'document',part:'word/document.xml',paragraph:3,table:2,row:2,contextRow:1} : {kind:'document',part:'word/document.xml',paragraph:2}} focusText={table?'Value':'Approved'} labels={createPreviewLabels(t)} onMouseUp={()=>undefined} onOpenWebLink={()=>undefined} />;
}
const mode = new URLSearchParams(location.search).get('mode');
if (mode === 'practice') {
  mockIPC((command, args) => {
    const other = {...ref('paper'),documentId:'thesis',sourceId:'paper-source'};
    if (command === 'list_evidence_collections') return [{id:'collection',title:'Thesis and slides'}];
    if (command === 'get_evidence_collection') return {summary:{id:'collection',title:'Thesis and slides'},items:[
      {reference:other,title:'Trial population',path:'thesis.pdf',content:'New users only.',assessment:'supports'},
    ]};
    if (command === 'list_practice_connections_cmd') return [{id:'model',name:'Local test model',model:'fixture'}];
    if (command === 'list_rule_samples_cmd') return [{id:'sample',conversationTitle:'Weekly report',text:'Summarize July.'}];
    if (command === 'compare_project_rule_cmd') return {baseline:'Long answer',candidate:'Short answer'};
    if (command === 'rehearse_evidence_cmd') return ['Amount?', 'Which period?', 'What remains unknown?'].map(question=>({question,quote:'500 yuan',comparisonQuote:(args as any).comparison ? 'New users only.' : null}));
    if (command === 'review_rehearsal_answer_cmd') return {evidence:'Amount verified',scope:'Only one period',uncertainty:'Later limits are unknown'};
    return 0;
  });
}

function PracticeFixture() {
  const [search,setSearch] = useState('');
  const current = useLocation();
  return <><DecisionComparison onSearch={setSearch}/><output data-testid="targeted-search">{search}</output>
    <output data-testid="practice-chat">{JSON.stringify(current.state)}</output>
    <RuleTrial rule="Use three lines" projectId="p"/><ReaderFixture/></>;
}


let attempts = 0;
const fixture = {
  chunkId: 'fixture-block', documentId: 'fixture-doc', sourceId: 'fixture-source',
  documentPath: 'C:/notes/report.md', documentTitle: 'Evidence restored', sourceName: 'Reports',
  content: 'A traceable statement from the source.', score: 0.8, headingPath: ['Results'], highlights: [],
};
createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <I18nProvider><MemoryRouter>
    {mode === 'practice' ? <PracticeFixture /> : mode === 'slide' ? <SlideFixture /> : mode === 'file-links' ? <FileLinkFixture /> : mode === 'pdf-lines' ? <PdfLinesFixture /> : mode === 'docx' ? <DocxFixture /> : mode === 'reader' ? <ReaderFixture /> : mode === 'workbook' ? <WorkbookFixture /> : mode === 'research' ? <ResearchFixture /> : <FilePreviewContext.Provider value={{
      openFilePreview: () => undefined,
      openWebLink: () => undefined,
      loadEvidence: async () => {
        attempts += 1;
        if (attempts === 1) throw new Error('Temporary evidence read failure');
        return { ...fixture, evidenceRef: { ...historical, blockId: fixture.chunkId } };
      },
    }}>
      <CitationChip chunkId="fixture-block" displayText="Read citation" card={undefined} />
    </FilePreviewContext.Provider>}
    </MemoryRouter></I18nProvider>
  </StrictMode>,
);
