import { getReducedMotionPreference, subscribeReducedMotion } from '../../lib/motionPreference';

// The shell and React replace one another during startup. All instances use
// the document clock and the same deterministic particle positions.
const TAU = Math.PI * 2;
const PERIOD = 3_600;
const VIEW = 160;

function makeGrains() {
  const grains: { x: number; y: number; size: number; angle: number; radius: number; depth: number; delay: number }[] = [];
  let seed = 821;
  function random() {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 4294967296;
  }
  function add(x: number, y: number, size: number) {
    const depth = random() * 2 - 1;
    grains.push({
      x, y, size: size * (.7 + random() * .6), depth,
      radius: (46 + random() * 24) * Math.sqrt(1 - depth * depth),
      angle: grains.length * 2.399963, delay: random() * .32,
    });
  }
  // Sample the N, the optical ring and the iris directly. Leave a clear
  // aperture in the diagonal so the center stays legible at phone sizes.
  for (let i = 0; i < 96; i++) {
    const t = i / 95 * 2 - 1;
    for (const sign of [-1, 1]) {
      add(sign * 25 + (i % 3 - 1) * 3 + random() - .5, t * 28, 1.55);
      add(t * 43, sign * 37 * (1 - t * t) ** .82, .92);
    }
    if (Math.abs(t) > .34) {
      const width = (i % 3 - 1) * 2 + random() - .5;
      add(t * 25 + width, t * 28 - width, 1.72);
    }
    if (i % 2 === 0) add(9 * Math.cos(t * Math.PI), 9 * Math.sin(t * Math.PI), 1.25);
  }
  add(0, 0, 2.6);
  return grains;
}

const grains = makeGrains();
const LINKS = Math.ceil(grains.length / 7);
const smooth = (v: number) => v * v * (3 - 2 * v);

function paint(ctx: CanvasRenderingContext2D, time: number, x: Float32Array, y: Float32Array) {
  const phase = time % PERIOD / PERIOD * TAU;
  const wave = (1 - Math.cos(phase)) / 2;
  const spread = smooth(wave);
  const turn = phase + spread * 1.4;
  const tilt = .33 * Math.sin(phase);
  ctx.clearRect(-80, -80, VIEW, VIEW);
  ctx.beginPath();
  for (let i = 0; i < grains.length; i++) {
    const g = grains[i];
    const u = smooth(Math.max(0, (wave - g.delay) / (1 - g.delay)));
    const angle = g.angle + turn + g.depth * spread;
    const px = g.x + (Math.cos(angle) * g.radius - g.x) * u;
    const py = g.y + (Math.sin(angle) * g.radius * .86 + g.depth * tilt * 37 - g.y) * u;
    const r = g.size * (1 + u * (g.depth * .35 - .18));
    ctx.moveTo(px + r, py);
    ctx.arc(px, py, r, 0, TAU);
    if (i % 7 === 0) { x[i / 7] = px; y[i / 7] = py; }
  }
  ctx.globalAlpha = .96 - .16 * spread;
  ctx.fill();

  // Only the sparse foreground vertices make links. The changing distance
  // fades each edge before it disappears, without a per-frame graph or DOM.
  if (wave < .04) return;
  ctx.lineWidth = .75;
  const reach = 14 + 12 * spread;
  for (let i = 0; i < LINKS; i++) {
    for (let j = i + 1; j < LINKS; j++) {
      const dx = x[i] - x[j], dy = y[i] - y[j];
      const strength = 1 - (dx * dx + dy * dy) / (reach * reach);
      if (strength <= 0) continue;
      ctx.globalAlpha = strength * spread * .54;
      ctx.beginPath();
      ctx.moveTo(x[i], y[i]);
      ctx.lineTo(x[j], y[j]);
      ctx.stroke();
    }
  }
}

class NexaLoadingMark extends HTMLElement {
  private cleanup?: () => void;

  connectedCallback() {
    const canvas = document.createElement('canvas');
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const size = Math.ceil((this.clientWidth || VIEW) * Math.min(devicePixelRatio, 2));
    canvas.width = canvas.height = size;
    ctx.setTransform(size / VIEW, 0, 0, size / VIEW, size / 2, size / 2);
    const style = getComputedStyle(this);
    const light = style.getPropertyValue('--startup-text').trim() || style.color;
    const ink = ctx.createLinearGradient(-34, -54, 42, 60);
    ink.addColorStop(0, light);
    ink.addColorStop(.42, style.color);
    ink.addColorStop(.8, style.color);
    ink.addColorStop(1, light);
    ctx.fillStyle = ink;
    ctx.strokeStyle = light;
    const x = new Float32Array(LINKS), y = new Float32Array(LINKS);
    let frame = 0, previous = -Infinity;
    const draw = (now: number) => {
      if (now - previous >= 32) {
        paint(ctx, now, x, y);
        previous = now;
      }
      frame = requestAnimationFrame(draw);
    };
    const sync = () => {
      cancelAnimationFrame(frame);
      if (document.hidden || getReducedMotionPreference()) {
        canvas.remove();
        return;
      }
      this.appendChild(canvas);
      previous = -Infinity;
      draw(performance.now());
    };
    const unsubscribe = subscribeReducedMotion(sync);
    document.addEventListener('visibilitychange', sync);
    sync();
    this.cleanup = () => {
      cancelAnimationFrame(frame);
      unsubscribe();
      document.removeEventListener('visibilitychange', sync);
      canvas.remove();
    };
  }

  disconnectedCallback() {
    this.cleanup?.();
    this.cleanup = undefined;
  }
}

if (!customElements.get('nexa-loading-mark')) customElements.define('nexa-loading-mark', NexaLoadingMark);
