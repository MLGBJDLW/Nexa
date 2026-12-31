import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { ChevronDown, ChevronLeft, ChevronRight, ChevronUp, Eye, EyeOff, FileSpreadsheet, Loader2 } from 'lucide-react';
import { useTranslation } from '../../i18n';
import type { FilePreview, WorkbookCellStyle, WorkbookPreviewCell, WorkbookPreviewSheet, WorkbookStructuredPreview, WorkbookWindow } from '../../lib/api';
import type { PreviewLocation } from './filePreviewContext';
import type { PreviewLabels } from './StructuredPreview';

type Point = {row: number; col: number};
type Range = {start: Point; end: Point};
const key = (row: number, col: number) => row * 16_384 + col;
const paint = (value?: string | null) => value && /^#[0-9a-f]{6}$/i.test(value) ? value : undefined;
const position = (sheet: WorkbookPreviewSheet): Point => ({row: sheet.startRow ?? 0, col: sheet.startColumn ?? 0});
const origin = (sheet: WorkbookPreviewSheet): Point => ({row: sheet.originRow ?? sheet.startRow ?? 0, col: sheet.originColumn ?? sheet.startColumn ?? 0});
const contains = (sheet: WorkbookPreviewSheet, point: Point) => {
  const p = position(sheet);
  return point.row >= p.row && point.col >= p.col && point.row < p.row + sheet.previewRowCount && point.col < p.col + sheet.previewColumnCount;
};

function columnName(col: number) {
  if (!Number.isSafeInteger(col) || col < 0 || col >= 16_384) return '';
  let result = '';
  for (let n = col + 1; n > 0; n = Math.floor((n - 1) / 26)) result = String.fromCharCode(65 + (n - 1) % 26) + result;
  return result;
}
function address(point: Point) { return columnName(point.col) + (point.row + 1); }
function coordinate(text: string): Point | null {
  const match = /^\$?([A-Z]{1,3})\$?([1-9]\d{0,6})$/.exec(text.trim().toUpperCase());
  if (!match) return null;
  const col = [...match[1]].reduce((v,c) => 26*v + c.charCodeAt(0) - 64, 0) - 1;
  const row = Number(match[2])-1;
  return col < 16_384 && row < 1_048_576 ? {row, col} : null;
}
function readRange(range?: string | null): Range | undefined {
  if (!range) return;
  const [first, last = first] = range.split(':');
  const start = coordinate(first), end = coordinate(last);
  if (start && end) return {start, end};
}

// Explicit Excel number masks only. Unknown formats keep their raw value.
// Formulas are text and must never be evaluated or interpreted as links.
function numberFormatter(code: string, locale: string) {
  // Protect quoted and escaped characters before interpreting separators,
  // scale factors and percent signs. Unsupported masks keep the source value.
  const raw = (value: string) => value;
  if (/[\uE000-\uF8FF]/.test(code)) return raw;
  const literals: string[] = [];
  const mask = code.replace(/"([^"]*)"|\\(.)|\[\$([^-]*?)(?:-[a-f0-9]*)?\]|[_*]./gi,
    (match, quoted, escaped, currency) => {
      if (match[0] === '_' || match[0] === '*') return '';
      const id = literals.push(quoted ?? escaped ?? currency) - 1;
      return String.fromCharCode(0xe000 + id);
    }).replace(/\[(?:black|blue|cyan|green|magenta|red|white|yellow|color\d+)\]/gi, '');
  if (/["\\[\]]/.test(mask)) return raw;
  const literal = (part: string) => part.replace(/[\uE000-\uF8FF]/g, c => literals[c.charCodeAt(0) - 0xe000]);
  const sections = mask.split(';').slice(0, 3).map((section, position) => {
    if (position === 2 && /^[\uE000-\uF8FF ]+$/.test(section)) {
      const zero = literal(section);
      return () => zero;
    }
    const parts = /^([^0#?,.\/@]*)([0#]+(?:,[0#]+)*)(,*)(?:\.([0#]+)(,*))?(?:E([+-])(0+))?([^0#?,.\/@]*)$/i.exec(section);
    if (!parts) return null;
    const [, left, integer, scaleInt, fraction = '', scaleFraction = '', exponent, digits, right] = parts;
    const commas = scaleInt.length + scaleFraction.length;
    const percentages = (left + right).split('%').length - 1;
    const zeros = integer.match(/0/g)?.length ?? 0;
    if (commas > 10 || percentages > 5 || zeros > 21 || fraction.length > 20 ||
        (exponent && (digits.length > 12 || integer !== '0'))) return null;
    const prefix = literal(left), suffix = literal(right);
    const format = new Intl.NumberFormat(locale, {
      useGrouping: integer.includes(','),
      minimumIntegerDigits: Math.max(1, zeros),
      minimumFractionDigits: (fraction.match(/0/g) ?? []).length,
      maximumFractionDigits: fraction.length,
      notation: exponent ? 'scientific' : 'standard',
    });
    return (n: number) => {
      const value = (n / 1000 ** commas) * 100 ** percentages;
      if (!Number.isFinite(value)) return null;
      const parts = exponent ? format.formatToParts(value) : undefined;
      const positive = parts && !parts.some(part => part.type === 'exponentMinusSign');
      const text = !parts ? format.format(value) : parts.map(part => {
        if (part.type === 'exponentInteger') return part.value.padStart(digits.length, '0');
        if (part.type === 'exponentSeparator' && exponent === '+' && positive) return 'E+';
        return part.value;
      }).join('');
      return prefix + text + suffix;
    };
  });
  return (value: string) => {
    const n = Number(value);
    if (!Number.isFinite(n) || !value.trim()) return value;
    const index = n < 0 && sections.length > 1 ? 1 : n === 0 && sections.length > 2 ? 2 : 0;
    const formatted = sections[index]?.(Math.abs(n));
    if (formatted == null) return value;
    return n < 0 && index === 0 ? '-' + formatted : formatted;
  };
}

function cellCss(style: WorkbookCellStyle | undefined, numeric: boolean): CSSProperties {
  const mask = style?.borders ?? 0;
  const edge = '1px solid #536170';
  return {
    backgroundColor: paint(style?.background) ?? '#fff',
    color: paint(style?.color) ?? '#17202b',
    fontWeight: style?.bold ? 700 : undefined,
    fontStyle: style?.italic ? 'italic' : undefined,
    textDecoration: [style?.underline && 'underline', style?.strike && 'line-through'].filter(Boolean).join(' '),
    fontSize: style?.fontSize ? Math.max(6,Math.min(96,style.fontSize)) + 'pt' : undefined,
    textAlign: style?.horizontal === 'center' || style?.horizontal === 'centerContinuous' ? 'center'
      : style?.horizontal === 'right' || (numeric && !style?.horizontal) ? 'right' : 'left',
    justifyContent: style?.vertical === 'top' ? 'flex-start' : style?.vertical === 'bottom' ? 'flex-end' : 'center',
    whiteSpace: style?.wrap ? 'pre-wrap' : 'pre',
    overflowWrap: 'anywhere',
    borderTop: mask & 1 ? edge : undefined,
    borderRight: mask & 2 ? edge : undefined,
    borderBottom: mask & 4 ? edge : undefined,
    borderLeft: mask & 8 ? edge : undefined,
  };
}

function sheetGrid(sheet: WorkbookPreviewSheet, reveal: boolean) {
  const rows = Math.min(500, Math.max(1,sheet.previewRowCount));
  const columns = Math.min(60, Math.max(1,sheet.previewColumnCount));
  const widths = Array.from({length: columns}, (_,i) => {
    const width = sheet.columnWidths?.[i];
    return width === 0 && !reveal ? 4 : width ? Math.max(16, Math.min(2048, Math.round(width*7+5))) : 102;
  });
  const heights = Array.from({length: rows}, (_,i) => {
    const height = sheet.rowHeights?.[i];
    return height === 0 && !reveal ? 4 : height ? Math.max(8,Math.min(640, Math.round(height*4/3))) : 28;
  });
  const cells = new Map<number, WorkbookPreviewCell>();
  // Bound the map by the returned window even for an extremely sparse file.
  const covered = new Map<number, number>();
  const merges = new Map<number, {row: number; col: number; height: number; width: number}>();
  let mergeBudget = rows * columns;
  for (const range of sheet.mergedRanges) {
    const {startRow:r, startColumn:c} = range;
    if (r < 0 || c < 0 || r >= rows || c >= columns || covered.has(key(r,c))) continue;
    const endRow = Math.min(rows-1,range.endRow), endCol = Math.min(columns-1,range.endColumn);
    if (endRow < r || endCol < c) continue;
    // Legal regions never overlap. Malformed overlaps must not cause
    // more work than visiting the whole visible window once.
    const area = (endRow-r+1)*(endCol-c+1);
    if (area > mergeBudget) continue;
    mergeBudget -= area;
    const root = key(r,c);
    merges.set(root,{row:r, col:c, height:endRow-r+1, width:endCol-c+1});
    for (let y=r; y<=endRow; y++) for (let x=c; x<=endCol; x++) covered.set(key(y,x),root);
  }
  for (const cell of sheet.cells) {
    const k = key(cell.row,cell.column);
    cells.set(k,cell);
    const style = sheet.styles?.[cell.style ?? 0];
    if (sheet.rowHeights?.[cell.row] != null || heights[cell.row] == null) continue;
    const lineHeight = Math.min(130, (style?.fontSize ?? 10)*1.6);
    const span = merges.get(k)?.width ?? 1;
    const chars = Math.max(1, Math.floor((widths[cell.column]*span-9)/(lineHeight*0.48)));
    const lines = style?.wrap ? Math.ceil(cell.value.length/chars) : 1;
    const requested = Math.ceil(Math.max(1,lines)*lineHeight)+8;
    heights[cell.row] = Math.max(heights[cell.row], Math.min(360,requested));
  }
  return { cells, covered, merges, widths, heights };
}

function Grid({sheet, target, primary, context, labels, reveal, onPick, onMouseUp}: {
  sheet: WorkbookPreviewSheet; target: Point; primary?: Range; context?: Range; labels: PreviewLabels;
  reveal: boolean; onPick: (point:Point) => void; onMouseUp: () => void;
}) {
  const {locale} = useTranslation();
  const scroller = useRef<HTMLDivElement>(null);
  const grid = useMemo(()=>sheetGrid(sheet,reveal),[sheet,reveal]);
  const formats = useMemo(() => new Map<string, (value: string)=>string>(), [sheet,locale]);
  const start = position(sheet);
  const rows = useVirtualizer({count:grid.heights.length, getScrollElement:()=>scroller.current,
    estimateSize:i=>grid.heights[i], overscan:3, paddingStart:30});
  const cols = useVirtualizer({horizontal:true,count:grid.widths.length,getScrollElement:()=>scroller.current,
    estimateSize:i=>grid.widths[i],overscan:2,paddingStart:56});
  useLayoutEffect(()=>{rows.measure();cols.measure();},[rows,cols,grid]);
  useLayoutEffect(()=>{
    const y = target.row-start.row, x=target.col-start.col;
    if (scroller.current && y>=0 && x>=0) {
      scroller.current.scrollTo({top: Math.max(0,grid.heights.slice(0,y).reduce((a,b)=>a+b,0) - scroller.current.clientHeight / 3),
        left:Math.max(0,grid.widths.slice(0,x).reduce((a,b)=>a+b,0) - scroller.current.clientWidth / 3)});
    }
  },[target,grid,start.row,start.col]);
  const visibleRows=rows.getVirtualItems(), visibleCols=cols.getVirtualItems();
  const rendered=new Set<number>();
  const coordinates = (row: number, col: number) => ({row:row+start.row, col:col+start.col});
  return <div ref={scroller} className="min-h-0 flex-1 overflow-auto overscroll-contain" data-testid="workbook-scroll" data-sheet-name={sheet.name} onMouseUp={onMouseUp}>
    <div className="grid w-max select-text bg-white text-[13px] leading-tight text-slate-900"
      style={{gridTemplateColumns:'56px '+grid.widths.map(n=>n+'px').join(' '),gridTemplateRows:'30px '+grid.heights.map(n=>n+'px').join(' ')}}>
      <div className="sticky left-0 top-0 z-30 col-start-1 row-start-1 border-b border-r border-border bg-surface-2" />
      {visibleCols.map(({index:i})=><div key={'c'+i} className="sticky top-0 z-20 flex select-none items-center justify-center overflow-hidden border-b border-r border-border bg-surface-2 text-xs font-medium text-text-secondary"
        style={{gridColumn:i+2,gridRow:1}}>{columnName(start.col+i)}</div>)}
      {visibleRows.map(({index:i})=><div key={'r'+i} className="sticky left-0 z-10 flex select-none items-center justify-end overflow-hidden border-b border-r border-border bg-surface-2 pr-2 text-xs tabular-nums text-text-secondary"
        style={{gridColumn:1,gridRow:i+2}}>{start.row+i+1}</div>)}
      {visibleRows.flatMap(({index:y})=>visibleCols.map(({index:x})=>{
        const k=grid.covered.get(key(y,x)) ?? key(y,x);
        if (rendered.has(k)) return null;
        rendered.add(k);
        const merge=grid.merges.get(k);
        const r=merge?.row ?? y,c=merge?.col ?? x;
        const cell=grid.cells.get(k), style=sheet.styles?.[cell?.style ?? 0];
        const hidden=!reveal && (sheet.rowHeights?.[r]===0 || sheet.columnWidths?.[c]===0);
        const p=coordinates(r,c);
        const intersects = (range?:Range) => !!range && p.row<=range.end.row && p.col<=range.end.col
          && p.row+(merge?.height ?? 1)>range.start.row && p.col+(merge?.width ?? 1)>range.start.col;
        const selected = intersects(primary), related = !selected && intersects(context);
        const code = style?.numberFormat;
        let text = cell?.display ?? cell?.value ?? '';
        if (cell?.dataType==='number' && text && code && code.length<=1024) {
          if (!formats.has(code)) formats.set(code,numberFormatter(code,locale));
          text = formats.get(code)!(text);
        }
        const formula=cell?.formula?.replace(/^=/,'');
        if (!text && formula) text='='+formula;
        return <div key={k} data-cell-address={address(p)} data-evidence-anchor={selected || undefined}
          data-evidence-context-anchor={related || undefined}
          className="relative flex min-w-0 cursor-cell flex-col overflow-hidden border-b border-r border-[#dbe0e5] px-1.5"
          style={{...cellCss(style,cell?.dataType==='number'||cell?.dataType==='date'),
            gridRow:(r+2)+' / span '+(merge?.height??1),gridColumn:(c+2)+' / span '+(merge?.width??1),
            boxShadow:selected?'inset 0 0 0 2px #15836c': related?'inset 0 0 0 1px #3bb79a':undefined}}
          title={hidden ? undefined : formula ? labels.formula+': ='+formula : cell?.value}
          onClick={()=>{if (!hidden && !window.getSelection()?.toString()) onPick(p);}}>
          {!hidden && <span className="block min-w-0">{formula && <span className="mr-1 inline-block select-none rounded bg-emerald-100 px-1 text-[10px] italic text-emerald-900">fx</span>}{text}</span>}
        </div>;
      }))}
    </div>
  </div>;
}

export default function WorkbookPreview({preview,labels,onMouseUp,locator,source,loadSheetWindow}: {
  preview: WorkbookStructuredPreview; labels: PreviewLabels; onMouseUp: () => void;
  locator?: PreviewLocation['locator']; source?: Pick<FilePreview,'path'|'hash'>;
  loadSheetWindow?: (window:WorkbookWindow)=>Promise<FilePreview>;
}) {
  const {t} = useTranslation();
  const [sheet,setSheet]=useState<WorkbookPreviewSheet|undefined>(preview.sheets[0]);
  const [target,setTarget]=useState<Point>({row:0,col:0});
  const [selected,setSelected]=useState<Point>();
  const [draft,setDraft]=useState('');
  const [pending,setPending]=useState(false);
  const [error,setError]=useState('');
  const [reveal,setReveal]=useState(false);
  const generation=useRef(0);
  const anchor=locator?.kind==='sheet' ? locator : undefined;
  const primary=readRange(anchor?.range), context=readRange(anchor?.contextRange);
  const activeAnchor=anchor && anchor.sheet===sheet?.name;
  const canLoad=!!source?.hash && !!loadSheetWindow && preview.sheets.some(s=>s.loaded!==undefined);
  const pick=(point:Point)=>{
    setSelected(point);
    setDraft(address(point));
  };
  const navigate=async (base:WorkbookPreviewSheet, point?:Point, desired?:Point)=>{
    const mine=++generation.current;
    setError('');
    setPending(false);
    const initial=point ?? origin(base);
    let next=base;
    if (base.loaded===false || (point && !contains(base,point))) {
      if (!canLoad || !source || !loadSheetWindow) {setError(t('citation.previewLocationMissing'));return;}
      const from=desired ?? initial;
      setPending(true);
      try {
        const response=await loadSheetWindow([base.index,from.row,from.col]);
        if (mine!==generation.current) return;
        if (response.path!==source.path || response.hash!==source.hash) {setError(t('citation.fileChanged'));return;}
        const page=response.structuredPreview;
        const loaded=page?.type==='workbook' ? page.sheets.find(s=>s.index===base.index && s.name===base.name) : undefined;
        if (!loaded?.loaded || (point && !contains(loaded,point))) {
          setError(t('citation.previewLocationMissing'));
          return;
        }
        next=loaded;
      } catch {
        if (generation.current===mine) setError(labels.loadFailed);
        return;
      } finally { if (generation.current===mine) setPending(false); }
    }
    const focus=point ?? position(next);
    setSheet(next);
    setTarget({...focus});
    pick(focus);
  };
  useEffect(()=>{
    const base=anchor ? preview.sheets.find(s=>s.name===anchor.sheet) : preview.sheets[0];
    if (!base) {
      setSheet(preview.sheets[0]);
      setError(t('citation.previewLocationMissing'));
      return;
    }
    const focus=primary?.start;
    // Include an adjacent header when the citation crosses a window boundary.
    const start=focus && context && focus.row>=context.start.row && focus.row-context.start.row<preview.limits.maxRows
      && focus.col>=context.start.col && focus.col-context.start.col<preview.limits.maxColumns ? context.start : focus;
    void navigate(base,focus,start);
    return ()=>{generation.current++;};
  },[preview,anchor?.sheet,anchor?.range,anchor?.contextRange]);
  const cell=useMemo(() => {
    if (!sheet || !selected) return;
    const start=position(sheet);
    return sheet.cells.find(c=>c.row===selected.row-start.row && c.column===selected.col-start.col);
  }, [sheet,selected]);
  if (!sheet) return <div className="p-4 text-sm">{labels.empty}</div>;
  const start=position(sheet), first=origin(sheet);
  const lastRow=first.row+sheet.rowCount, lastCol=first.col+sheet.columnCount;
  const rowAfter=start.row+sheet.previewRowCount, colAfter=start.col+sheet.previewColumnCount;
  const hasHidden=Object.values(sheet.rowHeights ?? {}).includes(0) || Object.values(sheet.columnWidths ?? {}).includes(0);
  const hidden=selected && !reveal && (sheet.rowHeights?.[selected.row-start.row]===0 || sheet.columnWidths?.[selected.col-start.col]===0);
  const button='flex h-8 w-8 shrink-0 items-center justify-center rounded-md text-text-secondary hover:bg-surface-2 disabled:opacity-35';
  return <div data-testid="file-preview-workbook" className="flex h-full min-h-0 min-w-0 flex-col bg-surface-0 text-xs">
    <div className="flex shrink-0 items-center gap-2 border-b border-border bg-surface-1 p-2">
      <FileSpreadsheet size={16} className="shrink-0 text-accent" />
      <span className="hidden shrink-0 sm:inline">{preview.sheets.length} {labels.sheets}</span>
      <div className="flex min-w-0 flex-1 gap-1 overflow-auto">
        {preview.sheets.map(s=><button type="button" key={s.index} aria-pressed={s.index===sheet.index}
          className="flex h-8 shrink-0 items-center gap-1 rounded-md px-2.5 hover:bg-surface-2 aria-pressed:bg-accent aria-pressed:text-white"
          onClick={()=>void navigate(s)}>{s.hidden && <EyeOff size={12}/>}{s.name}</button>)}
      </div>
      {(preview.truncated || sheet.truncated) && !canLoad &&
        <span className="text-[10px] text-warning">{labels.truncatedPreview}</span>}
      <span className="hidden shrink-0 tabular-nums text-text-tertiary sm:inline">
        {sheet.rowCount} {labels.rows} · {sheet.columnCount} {labels.columns}
      </span>
    </div>
    <div className="flex min-w-0 items-center gap-2 border-b border-border bg-surface-1 px-2 py-1.5">
      <input aria-label={labels.columns+' / '+labels.rows+' (A1)'} data-testid="workbook-address"
        autoCapitalize="characters" spellCheck={false} maxLength={13} value={draft}
        className="h-7 w-[6.5rem] shrink-0 rounded border border-border bg-surface-0 px-2 font-mono text-xs uppercase"
        onChange={event=>setDraft(event.target.value)}
        onKeyDown={event=>{
          if (event.key==='Escape') {event.stopPropagation();setDraft(address(selected ?? start));}
          if (event.key!=='Enter') return;
          event.preventDefault();event.stopPropagation();
          const point=coordinate(draft);
          if (!point || point.row<first.row || point.col<first.col || point.row>=lastRow || point.col>=lastCol) {
            setError(t('citation.previewLocationMissing'));return;
          }
          void navigate(sheet,point);
        }} />
      <span aria-label={labels.formula} className="shrink-0 select-none font-serif text-base italic text-accent">fx</span>
      <div data-testid="workbook-formula" className="max-h-20 min-w-0 flex-1 select-text overflow-auto whitespace-pre-wrap break-words font-mono text-text-primary">
        {!hidden && (cell?.formula ? '='+cell.formula.replace(/^=/,'') : cell?.value)}
      </div>
      {pending && <Loader2 role="status" aria-label={labels.loading} className="animate-spin" size={14}/>}
      {hasHidden && <button type="button" className={button} aria-pressed={reveal}
        aria-label={t(reveal ? 'common.collapse':'common.expand')} onClick={()=>setReveal(v=>!v)}>
        {reveal ? <EyeOff size={15}/> : <Eye size={15}/>}
      </button>}
    </div>
    {(error || (activeAnchor && (!primary || (anchor.contextRange && !context)))) &&
      <p role="status" className="px-3 py-2 text-warning">{error || t('citation.previewLocationMissing')}</p>}
    {sheet.previewRowCount && sheet.previewColumnCount ?
      <Grid sheet={sheet} target={target} labels={labels} reveal={reveal} onMouseUp={onMouseUp} onPick={pick}
        primary={activeAnchor ? primary : undefined} context={activeAnchor ? context : undefined}/>
      : <div className="flex-1 p-4 text-text-tertiary">{labels.empty}</div>}
    {canLoad && sheet.truncated &&
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-t border-border bg-surface-1 px-2 py-1 text-text-secondary">
        {sheet.rowCount>sheet.previewRowCount && <div className="flex items-center gap-1">
          <button type="button" className={button} disabled={pending || start.row<=first.row} aria-label={'↑ '+labels.rows}
            onClick={()=>void navigate(sheet,{row:Math.max(first.row,start.row-preview.limits.maxRows),col:start.col})}><ChevronUp size={16}/></button>
          <span className="tabular-nums">{start.row+1}–{rowAfter} / {lastRow}</span>
          <button type="button" className={button} disabled={pending || rowAfter>=lastRow} aria-label={'↓ '+labels.rows}
            onClick={()=>void navigate(sheet,{row:rowAfter,col:start.col})}><ChevronDown size={16}/></button>
        </div>}
        {sheet.columnCount>sheet.previewColumnCount && <div className="flex items-center gap-1">
          <button type="button" className={button} disabled={pending || start.col<=first.col} aria-label={'← '+labels.columns}
            onClick={()=>void navigate(sheet,{row:start.row,col:Math.max(first.col,start.col-preview.limits.maxColumns)})}><ChevronLeft size={16}/></button>
          <span>{columnName(start.col)}–{columnName(colAfter-1)} / {columnName(lastCol-1)}</span>
          <button type="button" className={button} disabled={pending || colAfter>=lastCol} aria-label={'→ '+labels.columns}
            onClick={()=>void navigate(sheet,{row:start.row,col:colAfter})}><ChevronRight size={16}/></button>
        </div>}
      </div>}
  </div>;
}
