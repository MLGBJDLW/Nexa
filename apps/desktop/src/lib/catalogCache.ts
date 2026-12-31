/** Release expired in-memory inventories even when every picker has closed.
 * A timer owns only this map, never a transport, component or refresh callback.
 * Pending reads retain their identity until they settle or are invalidated. */
export class CatalogCache<T extends { until: number; pending?: unknown }> extends Map<string, T> {
  private timer?: number;
  private deadline = Infinity;

  constructor(private readonly capacity: number) {
    super();
  }

  override clear() {
    super.clear();
    this.stopTimer();
  }

  private stopTimer() {
    if (this.timer !== undefined) window.clearTimeout(this.timer);
    this.timer = undefined;
    this.deadline = Infinity;
  }

  settle() {
    const now = Date.now();
    let next = Infinity;
    for (const [key, entry] of this) {
      if (entry.pending) continue;
      if (entry.until <= now || this.size > this.capacity) this.delete(key);
      else next = Math.min(next, entry.until);
    }
    if (next === Infinity) {
      this.stopTimer();
    } else if (typeof window !== 'undefined' && next < this.deadline) {
      this.stopTimer();
      this.deadline = next;
      this.timer = window.setTimeout(() => {
        this.timer = undefined;
        this.deadline = Infinity;
        this.settle();
      }, next - now);
    }
  }
}
