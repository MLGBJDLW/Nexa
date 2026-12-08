import { mixLakeColor, type LakeTheme } from './lakePalette';

export const lakeScenes = ['shoal', 'stream', 'moonpool'] as const;
export type LakeScene = typeof lakeScenes[number];

export function savedLakeScene(): LakeScene {
  try {
    const saved = localStorage.getItem('nexa.live.water');
    return lakeScenes.find(scene => scene === saved) ?? 'shoal';
  } catch { return 'shoal'; }
}

const clamp = (v: number) => Math.max(0, Math.min(1, v));
const smooth = (v: number) => v * v * (3 - 2 * v);
const hex = (rgb: number) => '#' + rgb.toString(16).padStart(6, '0');

// A repeatable noise field keeps the same riverbed when a phone rotates.
const noiseTable = new Float32Array(4096);
let seed = 731;
for (let i = 0; i < noiseTable.length; i++) {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  noiseTable[i] = seed / 4294967296;
}
function noise(x: number, y: number) {
  const i = Math.floor(x), j = Math.floor(y);
  const u = smooth(x - i), v = smooth(y - j);
  const a = (j & 63) * 64, b = ((j + 1) & 63) * 64;
  const l = i & 63, r = (i + 1) & 63;
  return (1 - v) * (noiseTable[a + l] * (1 - u) + noiseTable[a + r] * u)
    + v * (noiseTable[b + l] * (1 - u) + noiseTable[b + r] * u);
}

// The distance between the two nearest refracted light paths vanishes on
// each caustic. Warping their coordinates bends the cells into fluid ribbons.
function caustic(x: number, y: number) {
  const col = Math.floor(x), row = Math.floor(y);
  let first = 8, second = 8;
  for (let j = row - 1; j <= row + 1; j++) for (let i = col - 1; i <= col + 1; i++) {
    const key = ((j & 63) << 6) + (i & 63);
    const dx = i + .15 + .7 * noiseTable[key] - x;
    const dy = j + .15 + .7 * noiseTable[(key + 1531) & 4095] - y;
    const d = dx * dx + dy * dy;
    if (d < first) { second = first; first = d; }
    else if (d < second) second = d;
  }
  return 1 / (1 + 1050 * (second - first) ** 2);
}

// Deep water, mineral shallows and reflected light, in night and daylight.
const colors = {
  shoal: [[0x093451,0x219d91,0xffe7a8], [0x357f99,0x9cdcbe,0xffedbe]],
  stream: [[0x142e36,0x73805b,0xf0d29c], [0x497b77,0xc8ad7c,0xffedc1]],
  moonpool: [[0x0c1536,0x324a77,0xa5f5ee], [0x607ba8,0xb1c1d8,0xf7ffff]],
} as const;

function stones(ctx: CanvasRenderingContext2D, w: number, h: number, deep: number, shallow: number) {
  const extent = Math.min(w, h);
  for (let i = 0; i < 145; i++) {
    const t = noiseTable[i * 7], bank = i % 3 === 0 ? .18 : .83;
    const x = w * (bank + .12 * Math.sin(t * 6) + .42 * (noiseTable[i * 7 + 1] - .5));
    const y = h * (t * 1.38 - .18);
    const r = (.005 + .042 * noiseTable[i * 7 + 2] ** 2) * extent;
    const hue = noiseTable[i * 7 + 3];
    ctx.save(); ctx.translate(x,y); ctx.rotate(hue * 3.2); ctx.scale(1,.58 + .38 * hue);
    ctx.fillStyle = 'rgba(12,28,30,.22)';
    ctx.beginPath(); ctx.ellipse(r * .10,r * .22,r * 1.08,r,0,0,Math.PI * 2); ctx.fill();
    const light = ctx.createLinearGradient(-r*.3,-r,r*.5,r);
    light.addColorStop(0,hex(mixLakeColor(shallow,0xc4bca5,.28 + hue * .28)));
    light.addColorStop(.55,hex(mixLakeColor(shallow,deep,.26 + .36 * hue)));
    light.addColorStop(1,hex(mixLakeColor(deep,0x172e32,.4)));
    ctx.fillStyle = light; ctx.beginPath(); ctx.moveTo(-r,-.12*r);
    ctx.bezierCurveTo(-.99*r,-1.05*r,.40*r,-1.34*r,.89*r,-.46*r);
    ctx.bezierCurveTo(1.36*r,.39*r,.35*r,1.12*r,-.48*r,.91*r);
    ctx.bezierCurveTo(-.91*r,.7*r,-1.10*r,.34*r,-r,-.12*r); ctx.fill();
    if (hue > .43) {
      ctx.clip(); ctx.beginPath(); ctx.moveTo(-r,-.2*r);
      ctx.bezierCurveTo(-.4*r,-.08*r,.50*r,-.5*r,r,-.35*r);
      ctx.lineWidth = Math.max(.5,.045*r); ctx.strokeStyle = 'rgba(208,215,181,.30)'; ctx.stroke();
    }
    ctx.restore();
  }
}

/** Bake the bed at a bounded resolution on scene, size or theme changes only. */
export function paintLakeBed(width: number, height: number, scene: LakeScene, [surface, text, accent]: LakeTheme,
  ready: (bed: HTMLCanvasElement) => void) {
  const bed = document.createElement('canvas');
  const scale = Math.min(1, Math.sqrt(155000 / (width * height)));
  const w = bed.width = Math.max(1, Math.round(width * scale));
  const h = bed.height = Math.max(1, Math.round(height * scale));
  const ctx = bed.getContext('2d', {alpha:false})!;
  const image = ctx.createImageData(w,h), extent = Math.min(w,h);
  const r = surface >> 16, g = (surface >> 8) & 255, b = surface & 255;
  const day = smooth(clamp(((r*.21 + g*.72 + b*.07) / 255 - .16) / .62));
  const chroma = (Math.max(r,g,b) - Math.min(r,g,b)) / 255;
  const tint = .12 + .80 * smooth(clamp((chroma - .06) / .10));
  const [night,light] = colors[scene];
  const themeColors = [surface,mixLakeColor(surface,accent,.42),mixLakeColor(surface,text,.79)];
  const [deep, shallow, sun] = night.map((c,i) => mixLakeColor(mixLakeColor(c,light[i],day),themeColors[i],tint));
  function paintRow(j: number) {
    for (let i = 0; i < w; i++) {
      const u = i / w, v = j / h, x = (i - w*.5)/extent, y = (j - h*.5)/extent;
      const swell = noise(2.8*x + 6,2.8*y + 5), fold = noise(5*x - 2,4*y + 2);
      let depth: number, glint: number;
      if (scene === 'moonpool') {
        const current = x - .19 - .12 * Math.sin(3.2*y + 2) - .07 * (swell-.5);
        const path = Math.exp(-current*current / (.006 + .022*v));
        const facet = noise(19*x + 4*swell,142*y + 2*fold);
        depth = .10 + .45*swell + .25*path;
        glint = path * Math.max(0,(facet-.46)*2.05) ** 2 + .03*fold;
      } else {
        const reef = scene === 'shoal';
        const sand = .5 + .5*Math.cos(135*y + 24*x + 12*swell + 4*fold);
        const shelf = smooth(clamp(.48 + .95*Math.sin(2.6*x + 2.9*y + 2.4*swell)));
        depth = reef ? .10 + .43*swell + .42*shelf + .05*sand
          : .10 + .52*fold + .25*swell + .10*Math.sin(5*x - 2*y + 4*swell);
        const a = 10*x + 1.4*Math.sin(6*y+3*swell) + 2.1*fold + .28*Math.sin(20*y+4*fold);
        const b = 16*y + 1.3*Math.sin(5*x+2*fold) + 2*swell + .32*Math.sin(18*x+3*swell);
        const net = caustic(a,b);
        glint = net * (reef ? .93 : .36) * (.18 + .82*shelf) * (.36 + .64*fold) + .07*sand*swell;
      }
      let rgb = mixLakeColor(mixLakeColor(deep,shallow,clamp(depth)),sun,clamp(glint));
      // A quieter top edge keeps the account and call controls legible in every theme.
      const veil = clamp(1 - v*2.1) * (.98 - .24*u);
      rgb = mixLakeColor(rgb,surface,veil);
      const n = (j*w+i)*4;
      image.data[n] = rgb >> 16; image.data[n+1] = (rgb >> 8) & 255;
      image.data[n+2] = rgb & 255; image.data[n+3] = 255;
    }
  }
  // Yield between scanlines on slow WebViews. Scene switches and rotation can
  // cancel an unfinished bed without blocking audio delivery or pointer input.
  let row = 0, frame = requestAnimationFrame(paintSlice);
  function paintSlice() {
    const deadline = performance.now() + 4;
    do { paintRow(row++); } while (row < h && performance.now() < deadline);
    if (row < h) { frame = requestAnimationFrame(paintSlice); return; }
    ctx.putImageData(image,0,0);
    if (scene === 'stream') { ctx.globalAlpha = .71; stones(ctx,w,h,deep,shallow); }
    ready(bed);
  }
  return () => cancelAnimationFrame(frame);
}
