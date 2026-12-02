import type { DuplexDelegate, LiveDelegation } from './liveTransport';

/** Keep chat execution separate from acknowledgement. A reconnect can retry the
 * result without launching the user's task a second time. */
export class DuplexDelegations {
  private work = new Map<string, {
    controller: AbortController; busy: boolean; delivered: boolean; result?: string;
  }>();
  private closed = false;

  constructor(
    private delegate: DuplexDelegate,
    private deliver: (id: string, result: string) => Promise<void>,
    private transient: (error: unknown) => boolean,
    private onError: (error: unknown) => void,
  ) {}

  reconcile(pending: LiveDelegation[], connected: boolean) {
    if (this.closed) return;
    const pendingIds = new Set(pending.map(call => call.id));
    for (const [id, work] of this.work) {
      if (!pendingIds.has(id)) {
        work.controller.abort();
        this.work.delete(id);
      }
    }
    if (connected) for (const next of pending) this.dispatch(next);
  }

  private dispatch(next: LiveDelegation) {
    let work = this.work.get(next.id);
    if (!work) {
      work = { controller: new AbortController(), busy: false, delivered: false };
      this.work.set(next.id, work);
    }
    if (work.busy || work.delivered) return;
    work.busy = true;
    void (async () => {
      if (work.result === undefined) {
        try {
          const result = await this.delegate(next.prompt, work.controller.signal, next.id);
          work.result = Array.from(result.slice(0, 16_000)).slice(0, 8000).join('');
        } catch (error) {
          if (work.controller.signal.aborted) return;
          this.onError(error);
          work.result = 'The chat agent could not complete this request. Check the chat for details.';
        }
      }
      if (work.controller.signal.aborted) return;
      try {
        await this.deliver(next.id, work.result);
        work.delivered = true;
      } catch (error) {
        if (!work.controller.signal.aborted && !this.transient(error)) this.onError(error);
      } finally {
        work.busy = false;
      }
    })();
  }

  close() {
    this.closed = true;
    for (const work of this.work.values()) work.controller.abort();
    this.work.clear();
  }
}
