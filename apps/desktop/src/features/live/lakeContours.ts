export interface TerrainPoint { x:number; y:number; phase:number; size:number; ink:number; dx:number; dy:number; vx:number; vy:number; light:number }
interface Crossing { x:number; y:number; links:Crossing[]; visited:boolean }

// Sample the same landscape at every viewport size. Interpolating the contour
// crossings before spacing the particles prevents a visible rectangular grid.
export function lakeContours(width: number, height: number): TerrainPoint[] {
  const extent = Math.min(width, height), span = Math.min(850, Math.max(380, extent));
  const cell = Math.max(9, Math.sqrt(width * height / 11500));
  const cols = Math.ceil(width / cell) + 1, rows = Math.ceil(height / cell) + 1;
  const heights = new Float32Array(cols * rows);
  for (let y = 0; y < rows; y++) for (let x = 0; x < cols; x++) {
    const u = (cell * x - width * .5) / span, v = (cell * y - height * .485) / span;
    const a = u + .11 * Math.sin(4.6 * v + .5) + .035 * Math.cos(10 * u + 4 * v);
    const b = v + .095 * Math.cos(4.8 * u - .7) + .032 * Math.sin(8 * v - 3 * u);
    heights[y * cols + x] = .48 * Math.sin(4.6 * a + 2.8 * b + .6) + .36 * Math.cos(5.1 * b - 1.8 * a)
      + .17 * Math.sin(7.6 * a - 4.9 * b) + .09 * Math.cos(11.2 * b + 6.4 * a);
  }
  const points: TerrainPoint[] = [];
  const spacing = Math.max(3.7, Math.sqrt(width * height / 24000));
  for (let level = -11; level <= 11; level++) {
    const ridge = level % 4 === 0;
    if (!ridge && level <= 5) continue;
    const threshold = level * .092, nodes = new Map<number, Crossing>();
    function edge(key: number, x: number, y: number, dx: number, dy: number, a: number, b: number) {
      let p = nodes.get(key);
      if (!p) {
        const t = (threshold - a) / (b - a);
        p = {x:(x + t * dx) * cell, y:(y + t * dy) * cell, links:[], visited:false}; nodes.set(key, p);
      }
      return p;
    }
    const connect = (a: Crossing, b: Crossing) => { a.links.push(b); b.links.push(a); };
    for (let y = 0; y < rows - 1; y++) for (let x = 0; x < cols - 1; x++) {
      const id = y * cols + x, a = heights[id], b = heights[id + 1], c = heights[id + cols + 1], d = heights[id + cols];
      const sa = a >= threshold, sb = b >= threshold, sc = c >= threshold, sd = d >= threshold;
      if (sa === sb && sb === sc && sc === sd) continue;
      const cross: Crossing[] = [];
      if (sa !== sb) cross.push(edge(id * 2, x,y,1,0,a,b));
      if (sb !== sc) cross.push(edge((id + 1) * 2 + 1, x + 1,y,0,1,b,c));
      if (sc !== sd) cross.push(edge((id + cols) * 2, x,y + 1,1,0,d,c));
      if (sd !== sa) cross.push(edge(id * 2 + 1, x,y,0,1,a,d));
      if (cross.length === 4 && ((a + b + c + d) * .25 >= threshold) !== sa) {
        connect(cross[0],cross[3]); connect(cross[1],cross[2]);
      } else {
        connect(cross[0],cross[1]); if (cross.length === 4) connect(cross[2],cross[3]);
      }
    }
    function trace(start: Crossing) {
      let here = start, previous: Crossing | undefined, remaining = 0;
      do {
        const next = here.links.find(n => n !== previous && (!n.visited || n === start));
        here.visited = true;
        if (!next) break;
        const dx = next.x - here.x, dy = next.y - here.y, len = Math.hypot(dx,dy);
        for (; remaining < len; remaining += spacing) {
          const x = here.x + dx * remaining / len, y = here.y + dy * remaining / len;
          const phase = x * .067 + y * .043 + level * 2.38;
          const mineral = level > 5 && Math.sin(x / span * 5 - y / span * 4) > .08;
          if (!mineral && !ridge) continue;
          points.push({x,y,phase, size:(ridge ? 1.28 : .87) + .27 * Math.cos(phase * 1.84),
            ink:mineral ? 1 : 0, dx:0,dy:0,vx:0,vy:0,light:0});
        }
        remaining -= len; previous = here; here = next;
      } while (here !== start && !here.visited);
    }
    for (const p of nodes.values()) if (!p.visited && p.links.length === 1) trace(p);
    for (const p of nodes.values()) if (!p.visited) trace(p);
  }
  return points;
}
