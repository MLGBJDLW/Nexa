// Shallow-water height field. The diagonal samples make propagation nearly
// isotropic; the damped boundary lets a wave leave the viewport without a rim.
const clamp = (n: number, hi: number) => Math.max(0, Math.min(hi, n));

function slope(map: Float32Array, axis: number, a: number, b: number, c: number, d: number, u: number, v: number) {
  const top = (1 - u) * (map[a + axis] - map[a - axis]) + u * (map[b + axis] - map[b - axis]);
  const bottom = (1 - u) * (map[c + axis] - map[c - axis]) + u * (map[d + axis] - map[d - axis]);
  return (1 - v) * top + v * bottom;
}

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
    const u = clamp(x / width * (cols - 2), cols - 3), v = clamp(y / height * (rows - 2), rows - 3);
    const ix = Math.floor(u), iy = Math.floor(v), fx = u - ix, fy = v - iy;
    const i = (iy + 1) * cols + ix + 1;
    // Interpolate the two slopes so a moving particle crosses cell boundaries
    // continuously. The last interior row and column repeat at the surface edge.
    const right = ix < cols - 3 ? 1 : 0, down = iy < rows - 3 ? cols : 0;
    result.x = slope(current, 1, i, i + right, i + down, i + down + right, fx, fy);
    result.y = slope(current, cols, i, i + right, i + down, i + down + right, fx, fy);
  }
  return { disturb, step, displacement, waveSpeed: 60 * Math.sqrt(.148 + 2 * .037) * cell };
}
