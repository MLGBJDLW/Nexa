import type { DuplexDelegate, LiveDelegation } from './liveTransport';

/** Keep chat execution separate from acknowledgement. A reconnect can retry the
 * result without launching the user's task a second time. */
export class DuplexDelegations {
  private work: {
    id: string; controller: AbortController; busy: boolean; delivered: boolean; result?: string;
  } | null = null;
  private closed = false;

  constructor(
    private delegate: DuplexDelegate,
    private deliver: (id: string, result: string) => Promise<void>,
    private transient: (error: unknown) => boolean,
    private onError: (error: unknown) => void,
  ) {}

  reconcile(pending: LiveDelegation[], connected: boolean) {
    if (this.closed) return;
    if (this.work && !pending.some(call => call.id === this.work!.id)) {
      this.work.controller.abort();
      this.work = null;
    }
    const next = pending[0];
    if (!next || !connected) return;
    const work = this.work ??= { id: next.id, controller: new AbortController(), busy: false, delivered: false };
    if (work.busy || work.delivered) return;
    work.busy = true;
    void (async () => {
      if (work.result === undefined) {
        try {
          const result = await this.delegate(next.prompt, work.controller.signal);
          work.result = Array.from(result).slice(0, 8000).join('');
        } catch (error) {
          if (work.controller.signal.aborted) return;
          this.onError(error);
          work.result = 'The chat agent could not complete this request. Check the chat for details.';
        }
      }
      if (work.controller.signal.aborted) return;
      try {
        await this.deliver(work.id, work.result);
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
    this.work?.controller.abort();
  }
}
