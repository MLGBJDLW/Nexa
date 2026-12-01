// Timeline records are immutable. Keep estimates weakly keyed so pagination
// reuses existing rows and eviction releases both data and accounting.
const retainedBytes = new WeakMap<object, number>();

function rowBytes(row: object): number {
  const known = retainedBytes.get(row);
  if (known !== undefined) return known;

  const pending: unknown[] = [row];
  const seen = new WeakSet<object>();
  let bytes = 0;
  while (pending.length) {
    const value = pending.pop();
    if (value && typeof value === 'object') {
      if (seen.has(value)) continue;
      seen.add(value);
    }
    if (typeof value === 'string') {
      bytes += 2 * value.length;
    } else if (Array.isArray(value)) {
      bytes += 24 + 8 * value.length;
      for (const item of value) pending.push(item);
    } else if (value && typeof value === 'object') {
      bytes += 32;
      for (const [key, item] of Object.entries(value)) {
        bytes += 8 + 2 * key.length;
        pending.push(item);
      }
    } else {
      bytes += 8;
    }
  }
  retainedBytes.set(row, bytes);
  return bytes;
}

/** Approximate retained JS memory of immutable JSON rows without encoding
 * large strings (e.g. image data URLs) or serializing the whole conversation. */
export function estimateTimelineRowsBytes(rows: readonly object[]): number {
  const known = retainedBytes.get(rows);
  if (known !== undefined) return known;
  const bytes = rows.reduce((total, row) => total + rowBytes(row), 24 + 8 * rows.length);
  retainedBytes.set(rows, bytes);
  return bytes;
}
