// Offline scoring of synthetic UI grounding. No API, screenshots or desktop input.
import { readFileSync } from 'node:fs';
import { strict as assert } from 'node:assert';

const data = JSON.parse(readFileSync(process.argv[2] ??
  new URL('../testdata/computer-use/deepseek-flash.json', import.meta.url), 'utf8'));
const summary = new Map();
function score(row, points, names, label, pixels) {
  const { w, h, band } = row;
  const [rx, ry] = data.buttonHalfExtents;
  assert.equal(points.length, names.length);
  const errors = summary.get(label) ?? [];
  for (const [index, pair] of points.entries()) {
    const [fx, fy] = data.centerFractions[data.targets.indexOf(names[index])];
    assert.ok(pair.length === 2 && pair.every(Number.isFinite));
    // Grid coordinates cover the whole image. The reference positions
    // are fractions of the screen below the optional frame-number strip.
    const x = pixels ? pair[0] : pair[0] * (w - 1) / 1000;
    const y = pixels ? pair[1] : pair[1] * (h + band - 1) / 1000;
    const dx = x - Math.round(fx * (w - 1));
    const dy = y - band - Math.round(fy * (h - 1));
    errors.push({hit:Math.abs(dx) <= rx && Math.abs(dy) <= ry, distance:Math.hypot(dx,dy)});
  }
  summary.set(label, errors);
}
for (const row of data.multiPointTrials) {
  score(row, row.points, data.targets, row.mode, row.mode === 'pixels');
  if (row.mode === 'pixels') score(row, row.points, data.targets, 'pixels replayed as grid', false);
}
for (const row of data.dragTrials) {
  assert.ok(row.space === 'normalized_0_1000' || row.space === 'captured_image_pixels' ||
    (row.mode === 'fast' && row.space === null));
  score(row, [row.start, row.end], ['Review','Save'], 'drag '+row.mode, row.space === 'captured_image_pixels');
}
console.table([...summary].map(([mode, rows]) => {
  const d = rows.map(r => r.distance).sort((a,b)=>a-b);
  const median = (d[Math.floor((d.length - 1) / 2)] + d[Math.floor(d.length / 2)]) / 2;
  return {mode, hits:rows.filter(r=>r.hit).length, total:d.length,
    medianPx:median.toFixed(2), maxPx:d.at(-1).toFixed(2)};
}));
