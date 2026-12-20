import { useLayoutEffect, useRef, useState, type PointerEvent, type ReactNode, type RefObject } from 'react';
import { Scan, Minus, Plus } from 'lucide-react';
import { useTranslation } from '../../i18n';

type Point = { x: number; y: number };
type Bounds = Point & { width: number; height: number };
const initial = { x: 0, y: 0, zoom: 1 };

/** Only the SVG viewBox changes during pan or pinch. React keeps the existing scene. */
export function GraphViewport({ children, svgRef, bounds, onMove, onFinish }: {
  children: ReactNode;
  svgRef: RefObject<SVGSVGElement | null>;
  bounds: Bounds;
  onMove: (event: PointerEvent<SVGSVGElement>) => void;
  onFinish: (event: PointerEvent<SVGSVGElement>) => void;
}) {
  const { t } = useTranslation();
  const [view, setView] = useState(initial);
  const [aspect, setAspect] = useState(1.5);
  const pointers = useRef(new Map<number, Point>());
  const [panning, setPanning] = useState(false);
  useLayoutEffect(() => {
    const svg = svgRef.current;
    if (!svg) return;
    const measure = () => { if (svg.clientWidth && svg.clientHeight) setAspect(svg.clientWidth / svg.clientHeight); };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(svg);
    return () => observer.disconnect();
  }, [svgRef]);
  const fitWidth = Math.max(bounds.width, bounds.height * aspect);
  const fitHeight = fitWidth / aspect;
  const width = fitWidth / view.zoom;
  const height = fitHeight / view.zoom;
  const x = bounds.x + bounds.width / 2 + view.x - width / 2;
  const y = bounds.y + bounds.height / 2 + view.y - height / 2;
  const pan = (dx: number, dy: number) => setView(current => ({
    ...current, x: current.x - dx * fitWidth / current.zoom, y: current.y - dy * fitHeight / current.zoom,
  }));
  const magnify = (factor: number, px = 0, py = 0) => setView(current => {
    const zoom = Math.max(0.55, Math.min(8, current.zoom * factor));
    const scale = 1 / current.zoom - 1 / zoom;
    return { x: current.x + px * fitWidth * scale, y: current.y + py * fitHeight * scale, zoom };
  });
  useLayoutEffect(() => {
    const svg = svgRef.current;
    if (!svg) return;
    const wheel = (event: WheelEvent) => {
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      event.preventDefault();
      const rect = svg.getBoundingClientRect();
      const delta = event.deltaY * (event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? rect.height : 1);
      magnify(Math.exp(-Math.max(-160, Math.min(160, delta)) / 500),
        (event.clientX - rect.left) / rect.width - 0.5, (event.clientY - rect.top) / rect.height - 0.5);
    };
    svg.addEventListener('wheel', wheel, { passive: false });
    return () => svg.removeEventListener('wheel', wheel);
  }, [svgRef, fitWidth, fitHeight]);

  const start = (event: PointerEvent<SVGSVGElement>) => {
    if (event.button !== 0 || (event.target as Element).closest('[role=button],[data-kg-label]')) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    pointers.current.set(event.pointerId, { x:event.clientX, y:event.clientY });
    setPanning(true);
  };
  const move = (event: PointerEvent<SVGSVGElement>) => {
    const point = pointers.current.get(event.pointerId);
    if (!point) return onMove(event);
    const rect = event.currentTarget.getBoundingClientRect();
    const other = [...pointers.current.values()].find(value => value !== point);
    const weight = other ? 0.5 : 1;
    pan(weight * (event.clientX - point.x) / rect.width, weight * (event.clientY - point.y) / rect.height);
    if (other) {
      const before = Math.hypot(point.x - other.x, point.y - other.y);
      const after = Math.hypot(event.clientX - other.x, event.clientY - other.y);
      if (before && after) magnify(after / before, ((other.x + event.clientX) / 2 - rect.left) / rect.width - 0.5,
        ((other.y + event.clientY) / 2 - rect.top) / rect.height - 0.5);
    }
    point.x = event.clientX; point.y = event.clientY;
  };
  const finish = (event: PointerEvent<SVGSVGElement>) => {
    if (!pointers.current.delete(event.pointerId)) onFinish(event);
    if (!pointers.current.size) setPanning(false);
  };
  return <div className="kg-viewport">
    <svg ref={svgRef} className="kg-surface" viewBox={[x,y,width,height].join(' ')}
      tabIndex={0} role="img" aria-label={t('knowledge.relationshipGraph')} data-panning={panning}
      onPointerDown={start} onPointerMove={move} onPointerUp={finish} onPointerCancel={finish}
      onLostPointerCapture={finish}
      onKeyDown={event => {
        if (event.ctrlKey || event.metaKey || event.altKey) return;
        switch (event.key) {
          case '=': case '+': magnify(1.5); break;
          case '-': magnify(1 / 1.5); break;
          case 'Home': case '0': setView(initial); break;
          case 'ArrowLeft': pan(0.1, 0); break;
          case 'ArrowRight': pan(-0.1, 0); break;
          case 'ArrowUp': pan(0, 0.1); break;
          case 'ArrowDown': pan(0, -0.1); break;
          default: return;
        }
        event.preventDefault();
      }}>
      {children}
    </svg>
    <div className="kg-zoom">
      <button type="button" aria-label={t('preview.zoomOut')} onClick={() => magnify(1 / 1.5)} disabled={view.zoom <= 0.55}><Minus size={15}/></button>
      <button type="button" aria-label={t('preview.resetZoom')} title={t('preview.resetZoom')} onClick={() => setView(initial)}>
        <Scan size={14}/>{Math.round(view.zoom * 100)}%
      </button>
      <button type="button" aria-label={t('preview.zoomIn')} onClick={() => magnify(1.5)} disabled={view.zoom >= 8}><Plus size={15}/></button>
    </div>
  </div>;
}
