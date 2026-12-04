import { createLakeField } from './lakeField';
import { lakeContours, type TerrainPoint } from './lakeContours';
import { blendLakeTheme, lakePalette, type LakeTheme } from './lakePalette';

const TAU = 2 * Math.PI;
interface Wave { at:number; x:number; y:number; power:number; phase:number; warm:boolean; turns:number; samples:number }
interface Spray { at: number; life: number; x: number; y: number; dx: number; dy: number; size: number; warm: boolean }
interface Impulse { time: number; x: number; y: number; radius: number; strength: number }

function spark(color: string, sprite = document.createElement('canvas')) {
  if (sprite.width !== 32 || sprite.height !== 32) sprite.width = sprite.height = 32;
  const ctx = sprite.getContext('2d')!;
  ctx.clearRect(0,0,32,32);
  const light = ctx.createRadialGradient(16, 16, 0, 16, 16, 16);
  light.addColorStop(0, color); light.addColorStop(.25, color + 'b2');
  light.addColorStop(.58, color + '34'); light.addColorStop(1, color + '00');
  ctx.fillStyle = light; ctx.fillRect(0, 0, 32, 32);
  return sprite;
}

function underwaterLight(width: number, height: number, terrain: TerrainPoint[]) {
  const plane = document.createElement('canvas');
  const scale = Math.min(1, Math.sqrt(440000 / (width * height)));
  plane.width = Math.max(1, Math.round(width * scale)); plane.height = Math.max(1, Math.round(height * scale));
  const ctx = plane.getContext('2d')!;
  ctx.scale(scale,scale);
  // Paired specks under the larger isobaths give the water depth. Their light
  // is baked once on resize, so the floor stays stable under passing waves.
  for (const p of terrain) {
    if (p.ink < 2) continue;
    ctx.fillStyle = '#0c142530'; ctx.fillRect(p.x + 1.1, p.y + 2.1, 1.8, 1.15);
    ctx.fillStyle = '#e2ebe418'; ctx.fillRect(p.x - 1.3, p.y - 1.2, 1.15, .9);
  }
  ctx.fillStyle = '#abc7c31a';
  for (let i = 0, n = Math.min(16000, width * height / 70); i < n; i++) {
    ctx.fillRect(Math.random() * width, Math.random() * height, .85, .65);
  }
  return plane;
}

export function createLakeSurface(canvas: HTMLCanvasElement, initialTheme: LakeTheme) {
  const ctx = canvas.getContext('2d', {alpha:false});
  if (!ctx) return null;
  let theme = initialTheme, from = initialTheme, target = initialTheme, transition = 1;
  let palette = lakePalette(theme);
  const droplets = palette.glints.map(color => spark(color));
  let waterColor: CanvasGradient;
  let width = 0, height = 0, extent = 1, ratio = 1;
  let field: ReturnType<typeof createLakeField>;
  let terrain: TerrainPoint[] = [];
  let floor: HTMLCanvasElement;
  const waves: Wave[] = [];
  const dust = Array.from({length:110}, () => ({x:Math.random(),y:Math.random(),phase:Math.random() * TAU,size:Math.random()}));
  const spray: Spray[] = Array.from({length:160}, () => ({at:-10,life:0,x:0,y:0,dx:0,dy:0,size:0,warm:false}));
  let sprayIndex = 0;
  const echoes: Impulse[] = [];
  const normal = {x:0, y:0};
  let lastTime = 0, remainder = 0, lastImpact = 0, energy = 0, recent = 0, ordinal = 0;
  let speaking = false;

  function shade() {
    waterColor = ctx!.createRadialGradient(width * .37,height * .42,0,width * .45,height * .47,Math.max(width,height) * .8);
    waterColor.addColorStop(0,palette.shallow); waterColor.addColorStop(.48,palette.mid); waterColor.addColorStop(1,palette.deep);
    palette.glints.forEach((color,i) => spark(color,droplets[i]));
  }
  function setTheme(next: LakeTheme, instant: boolean) {
    if (next.every((value,i) => value === target[i]) && (!instant || transition === 1)) return;
    from = theme; target = next; transition = instant ? 1 : 0;
    if (instant) { theme = next; palette = lakePalette(theme); shade(); }
  }

  function resize(w: number, h: number) {
    w = Math.max(1, Math.round(w)); h = Math.max(1, Math.round(h));
    if (w === width && h === height) return;
    width = w; height = h; extent = Math.min(width, height, 900);
    ratio = Math.min(devicePixelRatio || 1, 1.5, Math.sqrt(1_300_000 / (w * h)));
    canvas.width = Math.max(1, Math.round(w * ratio)); canvas.height = Math.max(1, Math.round(h * ratio));
    shade();
    field = createLakeField(w, h);
    terrain = lakeContours(w, h); floor = underwaterLight(w,h,terrain); waves.length = 0;
    echoes.length = 0; ordinal = 0;
    for (const s of spray) s.life = 0;
  }

  function drop(time: number, power: number, playback: boolean) {
    const angle = ordinal++ * 2.40;
    const x = width * .5 + (ordinal === 1 ? 0 : Math.cos(angle) * extent * (.025 + .065 * power));
    const y = height * .485 + (ordinal === 1 ? 0 : Math.sin(angle) * extent * (.025 + .065 * power));
    const radius = extent * (.008 + power * .010);
    const strength = .62 + 2.7 * power;
    field.disturb(x, y, radius, strength);
    echoes.push({time:time + .12, x, y, radius:radius * .72, strength:-strength * .78},
      {time:time + .26, x, y, radius:radius * .67, strength:strength * .35});
    const reach = extent * (.12 + power * .26);
    // Keep the same angular coordinates and twists throughout a wave's life.
    // Redistributing all particles as its radius changes produces visible shimmer.
    const turns = 8 + Math.round(6 * power);
    waves.push({at:time,x,y,power,phase:angle,warm:playback,turns,samples:turns * 24});
    for (const p of terrain) {
      const dx = p.x + p.dx - x, dy = p.y + p.dy - y, d = Math.hypot(dx,dy);
      if (d < 1 || d >= reach) continue;
      const kick = (1 - d / reach) ** 2 * extent * (.095 + .49 * power) / d;
      const flicker = .71 + .28 * Math.sin(p.phase * 5.2);
      p.vx += (dx + .23 * dy * Math.cos(p.phase)) * kick * flicker;
      p.vy += (dy - .23 * dx * Math.cos(p.phase)) * kick * flicker;
    }
    for (let i = 0, n = Math.round(6 + power * 23); i < n; i++) {
      const s = spray[sprayIndex++ % spray.length];
      const a = TAU * (i + Math.random()) / n, r = (.045 + Math.random() * .23) * extent * (.48 + .52 * power);
      s.at = time + Math.random() * .16; s.life = .82 + Math.random() * .78;
      s.x = x; s.y = y; s.dx = Math.cos(a) * r; s.dy = Math.sin(a) * r;
      s.size = 2.1 + Math.random() ** 1.6 * (2.3 + power * 3.6); s.warm = Math.random() < (playback ? .48 : .17);
      if (i < 3 && power > .38) echoes.push({ time:time + s.life * .79, x:x + s.dx, y:y + s.dy,
        radius:Math.max(2, radius * .43), strength:strength * .20 });
    }
    lastImpact = time;
  }

  function drawWave(brush: CanvasRenderingContext2D, wave: Wave, age: number, wake: boolean) {
    const radius = Math.max(0, field.waveSpeed * age), life = Math.max(0, 1 - age / 4.9);
    if (radius < 2 || !life) return;
    const steps = wake ? wave.samples / 2 : wave.samples;
    const width = Math.min(radius * .17, (wake ? 1.6 : 3.8 + wave.power * 4.3) * life);
    const strand = Array.from({length:5}, () => new Path2D());
    for (let i = 0; i < steps; i++) {
      const a = TAU * i / steps, dx = Math.cos(a), dy = Math.sin(a);
      const x = wave.x + dx * radius, y = wave.y + dy * radius;
      field.displacement(x, y, normal);
      const slope = (normal.x * dx + normal.y * dy);
      const r = radius + Math.min(radius * .016, extent * .003) * Math.sin(a * 5 + wave.phase + age)
        + Math.max(-1, Math.min(1, slope)) * extent * .010;
      const twist = a * wave.turns + age * .65 + wave.phase;
      const spread = Math.sin(twist) * width, depth = Math.cos(twist);
      const cx = wave.x + dx * r, cy = wave.y + dy * r;
      const light = .83 + .26 * Math.max(0, -.75 * dx - .56 * dy) + .19 * Math.min(1, Math.abs(slope));
      for (let side = 0; side < 2; side++) {
        const z = side === 0 ? -depth : depth;
        const s = (1.38 + z * .27) * light * (wake ? .82 : 1);
        const offset = side === 0 ? spread : -spread;
        const px = cx + dx * offset, py = cy + dy * offset;
        strand[side * 2].rect(px - s / 2, py - s / 2, s, s);
        const highlight = s * (.5 + z * .5);
        strand[side * 2 + 1].rect(px - highlight / 2, py - highlight / 2, highlight, highlight);
      }
      // A few individual particles bridge each twist. Their spacing opens as
      // the pressure front expands, keeping the two strands distinguishable.
      if (!wake && i % 3 === 0 && Math.abs(spread) > 2) {
        for (let j = -1; j <= 1; j++) strand[4].rect(cx + dx * spread * j * .47, cy + dy * spread * j * .47, .9, .9);
      }
    }
    const rise = Math.min(1, Math.max(0, age / .72));
    brush.globalAlpha = rise * rise * (3 - 2 * rise) * life ** .84 * (.5 + wave.power * .35) * (wake ? .42 : 1);
    const colors = wave.warm ? palette.reply : palette.voice;
    for (let i = 0; i < strand.length; i++) { brush.fillStyle = colors[i]; brush.fill(strand[i]); }
  }

  function draw(time: number, mic: number, output: number, still: boolean) {
    if (!field) return;
    const brush = ctx!;
    const dt = Math.max(0, Math.min(.13, time - lastTime));
    lastTime = time;
    if (transition < 1) {
      transition = still ? 1 : Math.min(1, transition + dt / .7);
      theme = blendLakeTheme(from,target,transition * transition * (3 - 2 * transition));
      palette = lakePalette(theme); shade();
    }
    const level = Math.max(mic, output);
    energy += (level - energy) * (1 - Math.exp(-dt / (level > energy ? .18 : .55)));
    const onset = !speaking && energy > .064;
    speaking = energy > (speaking ? .032 : .064);
    if (!ordinal && (time >= .48 || still)) {
      drop(time, .66, false);
      if (still) {
        waves[0].at -= .86;
        for (let i = 0; i < 45; i++) field.step();
      }
    } else if (!still && ordinal && (time - lastImpact > (speaking ? 2.35 - 1.25 * energy : 5.8)
      || ((onset || energy - recent > .12) && time - lastImpact > .78))) drop(time, .15 + .85 * energy, output > mic);
    recent += (energy - recent) * (1 - Math.exp(-dt / .36));

    remainder += dt;
    while (remainder >= 1 / 60) {
      const stepTime = time - remainder;
      for (let i = echoes.length - 1; i >= 0; i--) {
        const e = echoes[i];
        if (e.time > stepTime) continue;
        field.disturb(e.x, e.y, e.radius, e.strength); echoes.splice(i, 1);
      }
      field.step(); remainder -= 1 / 60;
    }
    brush.setTransform(ratio,0,0,ratio,0,0);
    brush.globalAlpha = 1; brush.fillStyle = waterColor; brush.fillRect(0,0,width,height);
    brush.drawImage(floor,0,0,width,height);
    const drag = Math.exp(-dt * 4.8);
    const lightMix = 1 - Math.exp(-dt * 6);
    const inks = palette.inks;
    const land = inks.map(() => new Path2D());
    for (const p of terrain) {
      p.vx = (p.vx - p.dx * 12 * dt) * drag; p.vy = (p.vy - p.dy * 12 * dt) * drag;
      p.dx += p.vx * dt; p.dy += p.vy * dt;
      const x = p.x + p.dx + 2.1 * Math.sin(time * .19 + p.y / extent * 5 + p.x / extent * 2);
      const y = p.y + p.dy + 1.6 * Math.cos(time * .16 + p.x / extent * 4 - p.y / extent * 2);
      field.displacement(x, y, normal);
      const light = Math.min(1, (Math.abs(normal.x) + Math.abs(normal.y)) * 1.8);
      p.light += (light - p.light) * lightMix;
      const size = p.size + .65 * p.light;
      land[p.ink].rect(x + normal.x * extent * .031 - size / 2, y + normal.y * extent * .031 - size / 2, size, size);
    }
    for (let i = 0; i < land.length; i++) { brush.fillStyle = inks[i]; brush.fill(land[i]); }
    for (const mote of dust) {
      const x = (mote.x * width + time * (.7 + mote.size)) % width;
      const y = mote.y * height + 4 * Math.sin(time * .21 + mote.phase);
      const size = 2 + mote.size ** 3 * 4.3;
      brush.globalAlpha = .21 + .37 * mote.size;
      brush.drawImage(droplets[0], x - size / 2, y - size / 2, size, size);
    }
    while (waves.length && time - waves[0].at > 4.9) waves.shift();
    for (const wave of waves) {
      const age = time - wave.at;
      drawWave(brush, wave, age, false);
      if (wave.power > .30 && age > .24) drawWave(brush, wave, age - .24, true);
    }
    for (const s of spray) {
      if (!s.life) continue;
      const progress = (time - s.at) / s.life;
      if (progress < 0 || progress >= 1) continue;
      const flight = 1 - (1 - progress) ** 2;
      const x = s.x + s.dx * flight, y = s.y + s.dy * flight;
      const size = s.size * (.85 + .72 * Math.sin(Math.PI * progress));
      brush.globalAlpha = .69 * Math.sin(Math.PI * progress) ** .82;
      brush.drawImage(droplets[Number(s.warm)], x - size / 2, y - size / 2, size, size);
    }
    if (!ordinal) {
      const fall = Math.min(1, time / .48);
      const radius = extent * (.047 - .040 * fall * fall);
      brush.globalAlpha = .42 * Math.sin(Math.PI * fall) + .16 * (1 - fall);
      for (let i = 0; i < 60; i++) {
        const z = 1 - 2 * (i + .5) / 60, r = radius * Math.sqrt(1 - z * z);
        const a = i * 2.39996 + fall, size = 2.3 + 2.4 * (1 + z);
        brush.drawImage(droplets[Number(i % 9 === 0)], width * .5 + r * Math.cos(a) - size / 2,
          height * .485 + r * Math.sin(a) - size / 2, size, size);
      }
    }
    brush.globalAlpha = 1;
  }
  return {resize, draw, setTheme};
}
