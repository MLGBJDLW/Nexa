import { createLakeField } from './lakeField';
import { lakeContours, type TerrainPoint } from './lakeContours';

const TAU = 2 * Math.PI;
interface Wave { at:number; x:number; y:number; power:number; phase:number; warm:boolean }
interface Spray { at: number; life: number; x: number; y: number; dx: number; dy: number; size: number; warm: boolean }
interface Impulse { time: number; x: number; y: number; radius: number; strength: number }

function spark(color: string) {
  const sprite = document.createElement('canvas'); sprite.width = sprite.height = 32;
  const ctx = sprite.getContext('2d')!;
  const light = ctx.createRadialGradient(16, 16, 0, 16, 16, 16);
  light.addColorStop(0, '#ffffef'); light.addColorStop(.12, '#f1fffb'); light.addColorStop(.28, color + 'ef');
  light.addColorStop(.48, color + '59'); light.addColorStop(1, color + '00');
  ctx.fillStyle = light; ctx.fillRect(0, 0, 32, 32);
  return sprite;
}

export function createLakeSurface(canvas: HTMLCanvasElement) {
  const ctx = canvas.getContext('2d', {alpha:false});
  if (!ctx) return null;
  const droplets = [spark('#8bfff5'), spark('#ffce94')];
  let width = 0, height = 0, extent = 1, ratio = 1;
  let field: ReturnType<typeof createLakeField>;
  let terrain: TerrainPoint[] = [];
  const waves: Wave[] = [];
  const dust = Array.from({length:110}, () => ({x:Math.random(),y:Math.random(),phase:Math.random() * TAU,size:Math.random()}));
  const spray: Spray[] = Array.from({length:160}, () => ({at:-10,life:0,x:0,y:0,dx:0,dy:0,size:0,warm:false}));
  let sprayIndex = 0;
  const echoes: Impulse[] = [];
  const normal = {x:0, y:0};
  let lastTime = 0, remainder = 0, lastImpact = 0, recent = 0, ordinal = 0;

  function resize(w: number, h: number) {
    w = Math.max(1, Math.round(w)); h = Math.max(1, Math.round(h));
    if (w === width && h === height) return;
    width = w; height = h; extent = Math.min(width, height, 900);
    ratio = Math.min(devicePixelRatio || 1, 1.5, Math.sqrt(1_300_000 / (w * h)));
    canvas.width = Math.max(1, Math.round(w * ratio)); canvas.height = Math.max(1, Math.round(h * ratio));
    field = createLakeField(w, h);
    terrain = lakeContours(w, h); waves.length = 0;
    echoes.length = 0; ordinal = 0;
    for (const s of spray) s.life = 0;
  }

  function drop(time: number, power: number, playback: boolean) {
    const angle = ordinal++ * 2.40;
    const x = width * .5 + (ordinal === 1 ? 0 : Math.cos(angle) * extent * (.025 + .065 * power));
    const y = height * .485 + (ordinal === 1 ? 0 : Math.sin(angle) * extent * (.025 + .065 * power));
    const radius = extent * (.008 + power * .010);
    const strength = .75 + 3.45 * power;
    field.disturb(x, y, radius, strength);
    echoes.push({time:time + .12, x, y, radius:radius * .72, strength:-strength * .78},
      {time:time + .26, x, y, radius:radius * .67, strength:strength * .35});
    const reach = extent * (.12 + power * .26);
    waves.push({at:time,x,y,power,phase:angle,warm:playback});
    for (const p of terrain) {
      const dx = p.x + p.dx - x, dy = p.y + p.dy - y, d = Math.hypot(dx,dy);
      if (d < 1 || d >= reach) continue;
      const kick = (1 - d / reach) ** 2 * extent * (.13 + .79 * power) / d;
      const flicker = .71 + .28 * Math.sin(p.phase * 5.2);
      p.vx += (dx + .23 * dy * Math.cos(p.phase)) * kick * flicker;
      p.vy += (dy - .23 * dx * Math.cos(p.phase)) * kick * flicker;
    }
    for (let i = 0, n = Math.round(10 + power * 46); i < n; i++) {
      const s = spray[sprayIndex++ % spray.length];
      const a = TAU * (i + Math.random()) / n, r = (.045 + Math.random() * .23) * extent * (.48 + .52 * power);
      s.at = time; s.life = .42 + Math.random() * .78;
      s.x = x; s.y = y; s.dx = Math.cos(a) * r; s.dy = Math.sin(a) * r;
      s.size = 2 + Math.random() ** 1.6 * (2.6 + power * 5.2); s.warm = Math.random() < (playback ? .48 : .17);
      if (i < 3 && power > .38) echoes.push({ time:time + s.life * .79, x:x + s.dx, y:y + s.dy,
        radius:Math.max(2, radius * .43), strength:strength * .20 });
    }
    lastImpact = time;
  }

  function drawWave(brush: CanvasRenderingContext2D, wave: Wave, age: number, wake: boolean) {
    const radius = Math.max(0, field.waveSpeed * age), life = Math.max(0, 1 - age / 4.9);
    if (radius < 2 || !life) return;
    const steps = Math.min(820, Math.max(16, Math.ceil(TAU * radius / (wake ? 4.8 : 2.5))));
    const turns = Math.max(2, Math.round(TAU * radius / Math.max(39, extent * .094)));
    const width = Math.min(radius * .17, (wake ? 1.6 : 3.8 + wave.power * 4.3) * life);
    const strand = Array.from({length:5}, () => new Path2D());
    for (let i = 0; i < steps; i++) {
      const a = TAU * i / steps, dx = Math.cos(a), dy = Math.sin(a);
      const x = wave.x + dx * radius, y = wave.y + dy * radius;
      field.displacement(x, y, normal);
      const slope = (normal.x * dx + normal.y * dy);
      const r = radius + Math.min(radius * .016, extent * .003) * Math.sin(a * 5 + wave.phase + age)
        + Math.max(-1, Math.min(1, slope)) * extent * .010;
      const twist = a * turns + age * 2.2 + wave.phase;
      const spread = Math.sin(twist) * width, front = Math.cos(twist) > 0;
      const cx = wave.x + dx * r, cy = wave.y + dy * r;
      const light = .75 + .38 * Math.max(0, -.75 * dx - .56 * dy) + .34 * Math.min(1, Math.abs(slope));
      for (let side = 0; side < 2; side++) {
        const near = side === Number(front), s = (near ? 1.7 : 1.05) * light * (wake ? .75 : 1);
        const offset = side === 0 ? spread : -spread;
        strand[side * 2 + Number(near)].rect(cx + dx * offset - s / 2, cy + dy * offset - s / 2, s, s);
      }
      // A few individual particles bridge each twist. Their spacing opens as
      // the pressure front expands, keeping the two strands distinguishable.
      if (!wake && i % 3 === 0 && Math.abs(spread) > 2) {
        for (let j = -1; j <= 1; j++) strand[4].rect(cx + dx * spread * j * .47, cy + dy * spread * j * .47, .9, .9);
      }
    }
    brush.globalAlpha = Math.min(1, life ** .72 * (.56 + wave.power * .58)) * (wake ? .53 : 1);
    const colors = wave.warm ? ['#a88869','#ffedce','#7096a3','#b5dde0','#96adb1']
      : ['#63a8b2','#d6fff5','#888c93','#f1d9b3','#79adb8'];
    for (let i = 0; i < strand.length; i++) { brush.fillStyle = colors[i]; brush.fill(strand[i]); }
  }

  function draw(time: number, mic: number, output: number, still: boolean) {
    if (!field) return;
    const brush = ctx!;
    const dt = Math.max(0, Math.min(.13, time - lastTime));
    lastTime = time;
    const energy = Math.max(mic, output);
    if (!ordinal && (time >= .48 || still)) {
      drop(time, .92, false);
      if (still) {
        waves[0].at -= .86;
        for (let i = 0; i < 45; i++) field.step();
      }
    } else if (!still && ordinal && (time - lastImpact > 2.65 - 2.13 * energy
      || (energy - recent > .10 && time - lastImpact > .32))) drop(time, .16 + .84 * energy, output > mic);
    recent += (energy - recent) * .42;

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
    brush.globalAlpha = 1; brush.fillStyle = '#06121d'; brush.fillRect(0,0,width,height);
    const drag = Math.exp(-dt * 4.8);
    const inks = ['#3e7a89','#579fa7','#a5d4ce','#c3ad8a','#def7ed'];
    const land = inks.map(() => new Path2D());
    for (const p of terrain) {
      p.vx = (p.vx - p.dx * 12 * dt) * drag; p.vy = (p.vy - p.dy * 12 * dt) * drag;
      p.dx += p.vx * dt; p.dy += p.vy * dt;
      const x = p.x + p.dx + 1.9 * Math.sin(time * .3 + p.phase * .22);
      const y = p.y + p.dy + 1.5 * Math.cos(time * .25 + p.phase * .16);
      field.displacement(x, y, normal);
      const light = Math.min(1, (Math.abs(normal.x) + Math.abs(normal.y)) * 1.8);
      const size = p.size + .94 * light;
      land[light > .43 ? 4 : p.ink].rect(x + normal.x * extent * .043 - size / 2,
        y + normal.y * extent * .043 - size / 2, size, size);
    }
    for (let i = 0; i < land.length; i++) { brush.fillStyle = inks[i]; brush.fill(land[i]); }
    for (const mote of dust) {
      const x = (mote.x * width + time * (.7 + mote.size)) % width;
      const y = mote.y * height + 4 * Math.sin(time * .21 + mote.phase);
      const size = 2 + mote.size ** 3 * 4.3;
      brush.globalAlpha = .25 + .45 * mote.size;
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
      brush.globalAlpha = Math.min(1, (1 - progress) * 1.9);
      brush.drawImage(droplets[Number(s.warm)], x - size / 2, y - size / 2, size, size);
    }
    if (!ordinal) {
      const fall = Math.min(1, time / .48);
      const radius = extent * (.047 - .040 * fall * fall);
      brush.globalAlpha = .45 + fall * .55;
      for (let i = 0; i < 60; i++) {
        const z = 1 - 2 * (i + .5) / 60, r = radius * Math.sqrt(1 - z * z);
        const a = i * 2.39996 + fall, size = 2.3 + 2.4 * (1 + z);
        brush.drawImage(droplets[Number(i % 9 === 0)], width * .5 + r * Math.cos(a) - size / 2,
          height * .485 + r * Math.sin(a) - size / 2, size, size);
      }
    }
    brush.globalAlpha = 1;
  }
  return {resize, draw};
}
