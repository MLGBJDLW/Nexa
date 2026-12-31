import { useEffect, useMemo, useRef, useState } from 'react';
import { Minus, Plus } from 'lucide-react';
import { PageNavigation } from './PageNavigation';
import { useTranslation } from '../../i18n';
import type { DocumentPreviewBlock, DocumentStructuredPreview, FilePreview, PreviewAsset } from '../../lib/api';
import { useFilePreview, type PreviewLocation } from './filePreviewContext';
import type { PreviewLabels } from './StructuredPreview';

type Slide = Extract<DocumentPreviewBlock, { type: 'slide' }>;
type Run = { text: string; size: number; bold: boolean; italic: boolean; underline: boolean; family?: string; color: string };
type Cell = { text: string; fill?: string; color?: string; height: number; width: number };
type Table = { columns: number[]; rows: Cell[][]; heights: number[]; header: boolean; striped: boolean; accent: string };
type Chart = {
  grid: boolean; labels: boolean; legend: boolean; gap: number;
  title: string; kind: string; categories: string[];
  series: { name: string; color: string; categories?: string[]; values: (number | null)[] }[];
};
type Shape = {
  id?: number; insets?: [number,number,number,number];
  bounds: [number, number, number, number]; rotation: number; geometry: string; fill?: string;
  stroke?: string; weight: number; image?: string; alt?: string; anchor?: string;
  paragraphs?: { align: string; runs: Run[] }[]; table?: Table; chart?: Chart;
};
export type SlideLayout = { width: number; height: number; background: string; shapes: Shape[]; partial: boolean };
const palette = ['#386cb0', '#ed8845', '#3b977b', '#9866ba', '#c44862', '#c29a36'];
const paint = (color?: string, fallback = 'transparent') => color && /^#[0-9a-f]{6}$/i.test(color) ? color : fallback;

// Cached chart values come from the package. Never follow a linked workbook.
// Keep the full numerical transcript accessible even for a dense series.
function SlideChart({ chart }: { chart: Chart }) {
  const { series, categories, kind } = chart;
  const values = series.flatMap(s => s.values).filter((v): v is number => v != null && Number.isFinite(v));
  const n = Math.max(1, ...series.map(s => s.values.length));
  const hi = Math.max(0, ...values), lo = Math.min(0, ...values);
  const order = Math.pow(10, Math.floor(Math.log10((hi - lo || 1) / 4)));
  const increment = ([1, 2, 5, 10].find(v => v * order >= (hi - lo) / 5) ?? 10) * order || 1;
  const minimum = Math.floor(lo / increment) * increment;
  const maximum = Math.ceil(hi / increment) * increment;
  const steps = Math.round((maximum - minimum) / increment);
  const top = chart.title ? 52 : 14, bottom = chart.legend ? 215 : 230;
  const y = (v: number) => bottom - ((v - minimum) / (maximum - minimum || 1)) * (bottom - top);
  const step = 444 / n;
  const pie = /^(pie|doughnut)Chart$/.test(kind);
  const total = pie ? series[0]?.values.reduce<number>((a, b) => a + Math.max(b ?? 0, 0), 0) ?? 0 : 0;
  // Large caches use the same text table as unsupported graph types.
  if (!Number.isFinite(steps) || steps > 12 || values.length > 512 || !/^(bar|pie|line|doughnut)Chart$/.test(kind)) {
    return <div className="h-full overflow-auto bg-white text-black" style={{ fontSize: '1.2cqw' }}>
      <strong>{chart.title}</strong>
      {series.map((s, i) => <p key={i}>{s.name} {s.values.map((v, j) => ((s.categories ?? categories)[j] || String(j + 1)) + ' ' + (v ?? '—')).join(' · ')}</p>)}
    </div>;
  }
  let offset = 0;
  return <svg viewBox="0 0 500 270" className="h-full w-full" role="img" aria-label={chart.title || categories.join(', ')}>
    <g fill="#172134" fontFamily="Calibri,Arial,sans-serif" fontSize="18">
      <text x="250" y="30" textAnchor="middle" fontWeight="600" fontSize="20">{chart.title}</text>
      {pie ? series[0]?.values.map((v, i) => {
        const percentage = total ? Math.max(v ?? 0, 0) * 100 / total : 0;
        const start = offset;
        offset += percentage;
        const color = palette[i % palette.length];
        return <g key={i}><circle cx="145" cy="145" r={kind === 'pieChart' ? 50 : 72} pathLength={100}
          fill="none" stroke={color} strokeWidth={kind === 'pieChart' ? 100 : 50} transform="rotate(-90 145 145)"
          strokeDasharray={[percentage, 100 - percentage].join(' ')} strokeDashoffset={-start} />
          <text x="275" y={58 + i * 20} fill={color}>{categories[i]} {v}</text></g>;
      }) : <>
        {Array.from({length:steps + 1}, (_, i) => {
          const value = minimum + i * increment;
          return <g key={i}>
            {(value === 0 || chart.grid) && <line x1={42} x2={486} y1={y(value)} y2={y(value)} stroke="#34404b" strokeWidth={0.65}/>}
            <text x="31" y={y(value) + 5} textAnchor="end" fontSize={Math.abs(value) >= 1000 ? 10 : 16}>{Number(value.toPrecision(6))}</text>
          </g>;
        })}
        <line x1="42" x2="42" y1={top} y2={bottom} stroke="#34404b" strokeWidth={0.65}/>
        {categories.map((c, i) => i % Math.ceil(n / 8) === 0 && <text key={i} x={42 + step * (i + 0.5)} y={bottom+28} textAnchor="middle">{c}</text>)}
        {series.map((s, j) => {
          const color = paint(s.color, palette[j % palette.length]);
          const bar = step / (chart.gap + series.length);
          return <g key={j} fill={color}>
            {chart.legend && <text x={40 + j * 442 / series.length} y={264} fontSize={14}>{s.name}</text>}
            {s.values.map((v, i) => {
              if (v == null) return null;
              const x = 42 + step * i;
              const center = x + step / 2;
              const prev = s.values[i - 1];
              const line = kind === 'lineChart';
              const barX = center + bar * (j - series.length / 2);
              return <g key={i}>
                <title>{categories[i]} {s.name} {v}</title>
                {line ? <>{prev != null && <line x1={center - step} y1={y(prev)} x2={center} y2={y(v)} stroke={color} strokeWidth="2"/>}
                  <circle cx={center} cy={y(v)} r="3"/></>
                  : <rect x={barX} width={bar} y={Math.min(y(v), y(0))} height={Math.abs(y(v) - y(0))} />}
                {chart.labels && values.length <= 16 && <text textAnchor="middle" x={line ? center : barX + bar / 2} y={y(v) + (v < 0 ? 12 : -6)}>{v}</text>}
              </g>;
            })}
          </g>;
        })}
      </>}
    </g>
  </svg>;
}

function Drawing({ item, layout, assets }: { item: Shape; layout: SlideLayout; assets: Map<string, PreviewAsset> }) {
  const [x, y, width, height] = item.bounds;
  const percent = (v: number, size: number) => String(100 * v / size) + '%';
  const scale = (v: number) => String(100 * v / layout.width) + 'cqw';
  const src = item.image && assets.get(item.image)?.path;
  const line = /^(line|straightConnector1)$/.test(item.geometry);
  const table = item.table;
  const columns = table?.columns.reduce((sum, v) => sum + v, 0) || 1;
  const accent = paint(table?.accent, '#4f81bd');
  return <div data-slide-shape={item.id} style={{
    position: 'absolute', left: percent(x, layout.width), top: percent(y, layout.height),
    width: percent(width, layout.width), height: percent(height, layout.height),
    transform: item.rotation ? 'rotate(' + item.rotation + 'deg)' : undefined,
    background: paint(item.fill), overflow: 'hidden', boxSizing: 'border-box',
    borderRadius: item.geometry === 'ellipse' ? '50%' : item.geometry === 'roundRect' ? scale(Math.min(width, height) / 6) : undefined,
    clipPath: item.geometry === 'triangle' ? 'polygon(50% 0,100% 100%,0 100%)' : undefined,
    border: !line && item.stroke ? scale(item.weight) + ' solid ' + paint(item.stroke) : undefined,
  }}>
    {line && <svg width="100%" height="100%"><line x1="0" x2="100%" y1="0" y2="100%" stroke={paint(item.stroke, '#273147')} strokeWidth={scale(item.weight)} /></svg>}
    {src && /^data:image\/(png|jpeg|webp|gif);base64,/i.test(src) && <img src={src} alt={item.alt || ''} decoding="async" className="absolute inset-0 h-full w-full" />}
    {item.chart && <SlideChart chart={item.chart}/>}
    {table && <table className="h-full w-full table-fixed border-collapse bg-white text-black"
      style={{ fontFamily:'Calibri,Arial,sans-serif', fontSize: scale(Math.min(16, height / Math.max(1, table.rows.length) * 0.55)), lineHeight: 1.14 }}>
      <colgroup>{table.columns.map((v, i) => <col key={i} style={{ width: percent(v, columns) }}/>)}</colgroup>
      <tbody>{table.rows.map((row, i) => {
        const header = table.header && i === 0;
        const tint = 'color-mix(in srgb, ' + accent + ' ' + (i%2 === 1 ? 27 : 12) + '%, white)';
        return <tr key={i} style={{height:percent(table.heights[i],height)}}>
          {row.map((cell, j) => <td key={j} colSpan={cell.width} rowSpan={cell.height}
            style={{padding: scale(7.2), verticalAlign: 'top', overflowWrap:'anywhere', whiteSpace:'pre-wrap',
              fontWeight: header ? 600 : 400, color:paint(cell.color, header ? 'white' : '#12151a'),
              border:scale(1)+' solid '+(table.striped ? 'white' : '#b8c2d0'),
              backgroundColor:paint(cell.fill, header ? accent : table.striped ? tint : 'white')}}>{cell.text}</td>)}
        </tr>;
      })}</tbody>
    </table>}
    {item.paragraphs && <div className="absolute inset-0 flex flex-col" style={{ justifyContent: item.anchor === 'ctr' ? 'center' : item.anchor === 'b' ? 'end' : 'start',
        lineHeight: 1.16, fontSize: scale(12), overflowWrap: 'anywhere', padding: (item.insets || [3.6,7.2,3.6,7.2]).map(scale).join(" ") }}>
      {item.paragraphs.map((p, i) => <div key={i} style={{whiteSpace:'pre-wrap', textAlign: p.align === 'ctr' ? 'center' : p.align === 'r' ? 'right' : p.align === 'just' ? 'justify' : 'left'}}>
        {p.runs.length ? p.runs.map((r,j) => <span key={j} style={{fontSize:scale(r.size), color:paint(r.color, '#172134'), fontFamily:r.family || undefined, fontWeight:r.bold ? 700 : 400, fontStyle:r.italic ? 'italic' : 'normal', textDecoration:r.underline ? 'underline' : 'none'}}>{r.text}</span>) : <br/>}
      </div>)}
    </div>}
  </div>;
}

export default function SlideDeck({ preview, source, labels, locator, loadSlide, onMouseUp }: {
  loadSlide?: (page: number) => Promise<FilePreview>;
  preview: DocumentStructuredPreview; source?: Pick<FilePreview,'path'|'hash'>;
  labels: PreviewLabels; locator?: PreviewLocation['locator']; onMouseUp: () => void;
}) {
  const { t } = useTranslation();
  const { openFilePreview } = useFilePreview();
  const slides = useMemo(() => preview.blocks.filter((b): b is Slide => b.type === 'slide'), [preview.blocks]);
  const generation = useRef(0);
  const [pending, setPending] = useState(false);
  const [extra, setExtra] = useState<{ slide: Slide; view: DocumentStructuredPreview }>();
  const [error, setError] = useState('');
  const view = extra?.view ?? preview;
  const assets = useMemo(() => new Map(view.assets.map(a => [a.id, a])), [view.assets]);
  const start = locator?.kind === 'slide' ? locator.slide : slides[0].number;
  const [page, setPage] = useState(start);
  const [zoom, setZoom] = useState(1);
  useEffect(() => {
    setPage(start); setExtra(undefined); setPending(false); setError('');
    return () => { generation.current++; };
  }, [start, preview]);
  const slide = extra?.slide ?? slides.find(s => s.number === page);
  const count = slides[0].slideCount ?? slides.length;
  const partialOverview = preview.blocks.some(block => block.type === 'unsupported');
  const go = async (n: number) => {
    if (!Number.isInteger(n) || n < 1 || n > count) return;
    const mine = ++generation.current;
    setPending(false); setError('');
    const item = slides.find(s => s.number === n);
    // The overview shares media and XML budgets. Reopen a partial slide
    // alone, with the original hash, to give it its own parsing budget.
    const needsFocus = !item?.layout || item.layout.partial || (partialOverview && item === slides[slides.length - 1]);
    if (source && (!item || (needsFocus && slides.length > 1))) {
      if (!loadSlide) {
        openFilePreview(source.path, { expectedHash: source.hash, locator: {kind: 'slide', slide:n} });
        return;
      }
      setPending(true);
      try {
        const response = await loadSlide(n);
        if (mine !== generation.current) return;
        if (response.path !== source.path || response.hash !== source.hash) {
          setError(t('citation.fileChanged')); return;
        }
        const result = response.structuredPreview;
        const focused = result?.type === 'document' && result.blocks[0];
        if (!focused || focused.type !== 'slide' || focused.number !== n || result?.type !== 'document') {
          setError(t('citation.previewLocationMissing')); return;
        }
        setExtra({slide: focused, view: result}); setPage(n);
      } catch {
        if (mine === generation.current) setError(labels.loadFailed);
      } finally { if (mine === generation.current) setPending(false); }
    } else if (item) {setExtra(undefined); setPage(n);}
  };
  const layout = slide?.layout;
  const control = 'rounded p-1.5 hover:bg-surface-2 disabled:opacity-35';
  return <div data-testid="file-preview-structured-document" className="flex h-full min-h-0 flex-col bg-surface-0" onMouseUp={onMouseUp}>
    <div className="flex flex-wrap items-center gap-1 border-b border-border bg-surface-1 p-2 text-xs text-text-secondary">
      <PageNavigation page={page} count={count} go={go} label={labels.page}/>
      <span className="flex-1"/>
      <button className={control} onClick={() => setZoom(z=>Math.max(0.5,z-0.25))} aria-label={labels.zoomOut}><Minus size={15}/></button>
      <button className={control} onClick={() => setZoom(1)} aria-label={labels.resetZoom}>{Math.round(zoom*100)}%</button>
      <button className={control} onClick={() => setZoom(z=>Math.min(4,z+0.25))} aria-label={labels.zoomIn}><Plus size={15}/></button>
    </div>
    {(pending || error) && <p role="status" className="p-2 text-xs text-text-secondary">{error || labels.loading}</p>}
    {!slide ? <p role="status" className="p-3 text-warning">{t('citation.previewLocationMissing')}</p> :
      <article key={page} data-slide-number={page} data-preview-page={page} className="min-h-0 flex-1 space-y-3 overflow-auto p-3 text-text-primary">
        <h3 className="text-sm font-medium">{labels.slide(page)}</h3>
        {layout && <div className="mx-auto overflow-hidden shadow-md" data-testid="slide-canvas" style={{width:String(zoom*100)+'%', containerType:'inline-size'}}>
          <div className="relative overflow-hidden" style={{background:paint(layout.background,'#ffffff'), aspectRatio: layout.width + '/' + layout.height }}>
            {layout.shapes.map((item,i)=><Drawing key={i} item={item} assets={assets} layout={layout}/>)}
          </div>
        </div>}
        {slide.text && (layout ? <details open={layout.partial || undefined}>
          <summary className="cursor-pointer text-xs text-text-secondary">{labels.extracted}</summary>
          <p className="my-2 whitespace-pre-wrap break-words text-sm">{slide.text}</p>
        </details> : <p className="whitespace-pre-wrap break-words text-sm">{slide.text}</p>)}
        {(layout?.partial || ((partialOverview && slide === slides[slides.length - 1]) || (extra && view.blocks.length > 1))) && <p role="status" className="text-xs text-warning">
          {labels.truncatedPreview}
          {source && !extra && slides.length > 1 && <button type="button" className="mx-2 underline" onClick={() => go(page)}>{labels.reload}</button>}
        </p>}
        {slide.notes && <aside data-slide-notes className="border-l-2 border-border px-3"><h4 className="text-xs font-medium text-text-secondary">{labels.speakerNotes}</h4><p className="whitespace-pre-wrap break-words text-sm">{slide.notes}</p></aside>}
      </article>}
  </div>;
}
