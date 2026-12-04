// Shallow-water height field. The diagonal samples make propagation nearly
// isotropic; the damped boundary lets a wave leave the viewport without a rim.
const clamp = (n: number, hi: number) => Math.max(0, Math.min(hi, n));

export function createLakeField(width: number, height: number) {
  const cell = Math.max(2.2, Math.min(width, height) / 174, Math.sqrt(width * height / 68000));
  const cols = Math.ceil(width / cell) + 2, rows = Math.ceil(height / cell) + 2;
  let current = new Float32Array(cols * rows), previous = new Float32Array(cols * rows);
  const loss = new Float32Array(cols * rows);
  for (let y = 1; y < rows - 1; y++) for (let x = 1; x < cols - 1; x++) {
    const edge = Math.min(x, y, cols - 1 - x, rows - 1 - y);
    loss[y * cols + x] = .994 - .12 * Math.max(0, 1 - edge / 8) ** 2;
  }
  function disturb(x: number, y: number, radius: number, strength: number) {
    const cx = 1 + x / width * (cols - 2), cy = 1 + y / height * (rows - 2);
    const spread = Math.max(1.3, radius / cell), reach = 2.8 * spread;
    for (let row = Math.max(1, Math.floor(cy - reach)); row <= Math.min(rows - 2, Math.ceil(cy + reach)); row++) {
      for (let col = Math.max(1, Math.floor(cx - reach)); col <= Math.min(cols - 2, Math.ceil(cx + reach)); col++) {
        const r2 = ((col - cx) ** 2 + (row - cy) ** 2) / (spread * spread);
        // The depressed centre displaces the surrounding water. Inject
        // velocity, so successive crests, reflections and interference emerge
        // from the water equation, including across intersecting impacts.
        previous[row * cols + col] += strength * (1 - r2) * Math.exp(-r2);
      }
    }
  }
  function step() {
    for (let row = 1; row < rows - 1; row++) {
      const end = (row + 1) * cols - 1;
      for (let i = row * cols + 1; i < end; i++) {
        const h = current[i];
        const cross = current[i - 1] + current[i + 1] + current[i - cols] + current[i + cols];
        const diagonal = current[i - cols - 1] + current[i - cols + 1] + current[i + cols - 1] + current[i + cols + 1];
        previous[i] = h + (h - previous[i]) * loss[i] + .148 * (cross - 4 * h) + .037 * (diagonal - 4 * h);
      }
    }
    const swap = previous; previous = current; current = swap;
  }
  function displacement(x: number, y: number, result: {x:number; y:number}) {
    const i = (1 + clamp(Math.floor(y / height * (rows - 2)), rows - 3)) * cols
      + 1 + clamp(Math.floor(x / width * (cols - 2)), cols - 3);
    result.x = current[i + 1] - current[i - 1];
    result.y = current[i + cols] - current[i - cols];
  }
  return { disturb, step, displacement, waveSpeed: 60 * Math.sqrt(.148 + 2 * .037) * cell };
}
