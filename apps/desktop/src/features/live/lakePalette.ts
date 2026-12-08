// Read the palette at the call, since Android may scope its native or paired
// appearance below the document root. Only read CSS when the theme changes.
export type LakeTheme = [number, number, number, number];

export function lakeThemeReader(node: HTMLElement) {
  const probe = document.createElement('canvas');
  probe.width = probe.height = 1;
  const ctx = probe.getContext('2d', {willReadFrequently:true});
  let previous = '';
  let cached: LakeTheme;
  const color = (value: string, fallback: string) => {
    if (!ctx) return Number.parseInt(fallback.slice(1), 16);
    ctx.clearRect(0,0,1,1);
    ctx.fillStyle = fallback;
    if (value && CSS.supports('color', value)) ctx.fillStyle = value;
    ctx.fillRect(0,0,1,1);
    const [r,g,b] = ctx.getImageData(0,0,1,1).data;
    return (r << 16) | (g << 8) | b;
  };
  return (): LakeTheme => {
    const style = getComputedStyle(node);
    const values = ['--lake-floor','--color-text-primary','--color-accent','--color-warning'].map(token => style.getPropertyValue(token).trim());
    const signature = values.join('|');
    if (signature !== previous) {
      previous = signature;
      cached = [color(values[0],'#101d28'),color(values[1],'#e7efee'),color(values[2],'#559e9b'),color(values[3],'#b4a387')];
    }
    return cached;
  };
}

export function mixLakeColor(a: number, b: number, fraction: number) {
  const w = 1 - fraction;
  return (Math.round((a >> 16) * w + (b >> 16) * fraction) << 16)
    | (Math.round(((a >> 8) & 255) * w + ((b >> 8) & 255) * fraction) << 8)
    | Math.round((a & 255) * w + (b & 255) * fraction);
}
const mix = mixLakeColor;

export function blendLakeTheme(from: LakeTheme, to: LakeTheme, t: number): LakeTheme {
  return [mix(from[0],to[0],t),mix(from[1],to[1],t),mix(from[2],to[2],t),mix(from[3],to[3],t)];
}

export function lakePalette([surface,text,accent,warning]: LakeTheme) {
  const hex = (value: number) => '#' + value.toString(16).padStart(6,'0');
  const base = mix(surface,text,.065);
  const shallow = mix(base,accent,.17), echo = mix(accent,warning,.48);
  const ink = mix(text,accent,.50), mineral = mix(text,echo,.54);
  const water = (tint: number, amount: number) => hex(mix(shallow, tint, amount));
  const crests = (lead: number) => [water(lead,.54),water(lead,.84)];
  return {
    mid:hex(mix(base,accent,.095)),
    inks:[water(ink,.68),water(mineral,.64)],
    voice:crests(ink), reply:crests(mineral),
    glints:[water(ink,.84),water(mineral,.80)],
  };
}
