export type Tool = 'pen' | 'arrow' | 'rect' | 'highlighter';
export type Point = readonly [number, number];
export type Stroke = { tool: Tool; points: Point[]; color: string };
export type Scene = Stroke[];
export const colors = ['#ffce47', '#21e6c1', '#ff617c', '#ffffff'];

export function Mark({stroke, thickness, shade}: {stroke: Stroke; thickness: number; shade?: boolean}) {
  const [x,y] = stroke.points[0];
  const [tx,ty] = stroke.points[stroke.points.length-1];
  const style = { stroke: stroke.color, strokeWidth: thickness, fill: 'none',
    strokeLinecap: 'round', strokeLinejoin: 'round' } as const;
  if (stroke.tool === 'rect') return <rect {...style} x={Math.min(x,tx)} y={Math.min(y,ty)}
    fill={shade ? stroke.color : "none"} fillOpacity={.18} width={Math.abs(tx-x)} height={Math.abs(ty-y)} rx={thickness}/>;
  if (stroke.tool === 'highlighter') return <polyline {...style} opacity={.43} strokeWidth={thickness*4}
    points={stroke.points.map(p=>p.join(',')).join(' ')}/>;
  if (stroke.tool === 'arrow') {
    const angle = Math.atan2(ty-y,tx-x);
    const size = Math.min(5*thickness,Math.hypot(tx-x,ty-y)*0.45);
    const tip = (a:number) => [tx-size*Math.cos(a),ty-size*Math.sin(a)].join(' ');
    return <path {...style} d={`M${x} ${y} L${tx} ${ty} M${tip(angle-0.56)} L${tx} ${ty} L${tip(angle+0.56)}`}/>;
  }
  if (stroke.points.length===1) return <circle cx={x} cy={y} r={thickness} fill={stroke.color}/>;
  return <polyline {...style} points={stroke.points.map(p=>p.join(',')).join(' ')}/>;
}
