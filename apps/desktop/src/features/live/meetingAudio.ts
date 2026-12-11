/** Local, opt-in mono PCM16. A host and its paired devices never exchange this store. */
export interface MeetingRecording {
  scope: string;
  sessionId: string;
  startedAt: string;
  sampleRate: number;
  samples: number;
  gaps: number;
  captionGaps: number;
  /** Half-open sample ranges on the saved audio timeline, without muted time. */
  captionIntervals?: [number, number][];
  finished: boolean;
}

interface AudioChunk {
  scope: string;
  sessionId: string;
  /** Position in the recording, excluding pauses. */
  offset: number;
  /** Approximate position on the Live session clock, including pauses. */
  atMs: number;
  pcm: Uint8Array;
}

const recordings = 'recordings';
const chunks = 'chunks';
export const meetingAudioChanged = new EventTarget();

let opening: Promise<IDBDatabase> | undefined;
function database() {
  if (!opening) {
    opening = new Promise<IDBDatabase>((resolve, reject) => {
      const request = indexedDB.open('nexa.meetingAudio', 1);
      request.onupgradeneeded = () => {
        const db = request.result;
        db.createObjectStore(recordings, { keyPath: ['scope', 'sessionId'] });
        const audio = db.createObjectStore(chunks, { keyPath: ['scope', 'sessionId', 'offset'] });
        audio.createIndex('time', ['scope', 'sessionId', 'atMs']);
      };
      request.onsuccess = () => {
        const db = request.result;
        db.onversionchange = db.onclose = () => { opening = undefined; db.close(); };
        resolve(db);
      };
      request.onerror = () => reject(request.error);
    }).catch(error => { opening = undefined; throw error; });
  }
  return opening;
}

/** Compound keys under a prefix end in a string or number, both sort before arrays. */
function under(...prefix: string[]) {
  return IDBKeyRange.bound(prefix, [...prefix, []]);
}

async function write(change: (headers: IDBObjectStore, audio: IDBObjectStore) => void) {
  const db = await database();
  await new Promise<void>((resolve, reject) => {
    const tx = db.transaction([recordings, chunks], 'readwrite');
    tx.oncomplete = () => resolve();
    tx.onabort = () => reject(tx.error ?? new Error('Recording removed'));
    try { change(tx.objectStore(recordings), tx.objectStore(chunks)); }
    catch (error) { tx.abort(); reject(error); }
  });
}

function read<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onerror = () => reject(request.error);
    request.onsuccess = () => resolve(request.result);
  });
}

export async function listMeetingAudio(scope: string): Promise<MeetingRecording[]> {
  const db = await database();
  const records: MeetingRecording[] = await read(db.transaction(recordings).objectStore(recordings).getAll(under(scope)));
  return records.filter(item => item.samples > 0).sort((a, b) => b.startedAt.localeCompare(a.startedAt));
}

export async function deleteMeetingAudio(scope: string, sessionId: string) {
  await write((headers, audio) => {
    headers.delete([scope, sessionId]);
    audio.delete(under(scope, sessionId));
  });
  meetingAudioChanged.dispatchEvent(new Event('change'));
}

// Fetch one chunk at a time, even when seeking through hours of audio.
export async function readMeetingChunk(record: MeetingRecording, sample: number): Promise<AudioChunk> {
  const db = await database();
  const store = db.transaction(chunks).objectStore(chunks);
  const key = [record.scope, record.sessionId];
  const cursor = await read(store.openCursor(IDBKeyRange.bound(key, [...key, sample]), 'prev'));
  const chunk: AudioChunk | undefined = cursor?.value;
  if (!chunk || sample >= chunk.offset + chunk.pcm.byteLength / 2) throw new Error('Missing audio chunk');
  return chunk;
}

/** A seek into a pause lands on the first sample after it. */
export async function meetingAudioSample(record: MeetingRecording, atMs: number) {
  const db = await database();
  const index = db.transaction(chunks).objectStore(chunks).index('time');
  const key = [record.scope, record.sessionId];
  const cursor = await read(index.openCursor(IDBKeyRange.bound(key, [...key, Math.max(0, atMs)]), 'prev'));
  if (!cursor) return 0;
  const chunk: AudioChunk = cursor.value;
  const within = Math.floor((atMs - chunk.atMs) * record.sampleRate / 1000);
  return chunk.offset + Math.min(chunk.pcm.byteLength / 2, within);
}

export interface RecordingProgress {
  seconds: number;
  gaps: number;
  captionGaps: number;
  failed: boolean;
  saving: boolean;
}

/**
 * The callback hands us immutable worklet buffers. Packing and IndexedDB writes
 * run later, serialized per meeting. Only committed samples count as saved.
 */
export class MeetingAudioRecorder {
  private record: MeetingRecording;
  private pending: Promise<void>;
  private closing?: Promise<void>;
  private frames: Uint8Array[] = [];
  private samples = 0;
  private startMs = 0;
  private nextMs = 0;
  private queued = 0;
  private failed = false;
  private storageFailed = false;
  private muted = false;
  private interrupted = false;
  private sending = true;
  private gaps = 0;
  private captured = 0;
  private captionIntervals: [number, number][] = [];
  private newInterval = true;
  private origin: number;
  private notify: (progress: RecordingProgress) => void;

  constructor(
    scope: string, session: { id: string; startedAt: string; sampleRate: number },
    origin: number, notify: (progress: RecordingProgress) => void,
  ) {
    this.origin = origin;
    this.notify = notify;
    this.record = {
      scope, sessionId: session.id, startedAt: session.startedAt, sampleRate: session.sampleRate,
      samples: 0, gaps: 0, captionGaps: 0, finished: false,
    };
    this.pending = write(headers => { headers.add(this.record); }).catch(() => this.fail());
    this.publish();
  }

  get available() { return !this.failed; }

  private publish() {
    this.notify({
      seconds: this.record.samples / this.record.sampleRate, gaps: this.gaps, captionGaps: this.captionIntervals.length,
      failed: this.failed, saving: Boolean(this.closing) && !this.failed,
    });
  }

  private fail(storageFailed = true) {
    this.failed = true;
    this.storageFailed ||= storageFailed;
    this.frames = [];
    this.samples = 0;
    this.publish();
  }

  setSending(sending: boolean) {
    this.sending = sending;
  }

  pause(reason: 'muted' | 'interrupted', paused: boolean) {
    const previous = this.muted || this.interrupted;
    this[reason] = paused;
    if (!previous && paused) {
      this.flush();
      this.newInterval = true;
      this.gaps++;
      this.publish();
    }
  }

  append(frame: Uint8Array, now = performance.now()) {
    if (this.closing || this.failed || this.muted || this.interrupted || !frame.length) return;
    const rate = this.record.sampleRate;
    const count = frame.byteLength / 2;
    if (!Number.isInteger(count) || count > rate) { this.fail(false); return; }
    if (!this.sending) {
      const last = this.captionIntervals[this.captionIntervals.length - 1];
      if (last && last[1] === this.captured) last[1] += count;
      else {
        this.captionIntervals.push([this.captured, this.captured + count]);
        this.publish();
      }
    }
    this.captured += count;
    if (!this.frames.length) {
      this.startMs = this.newInterval ? Math.max(this.nextMs, now - this.origin - count * 1000 / rate) : this.nextMs;
      this.newInterval = false;
    }
    this.frames.push(frame);
    this.samples += count;
    if (this.samples >= rate * 2) this.flush();
  }

  private flush() {
    if (!this.samples || this.failed) return;
    // Bound a stalled disk queue even when mute/unmute emits many short chunks.
    if (this.queued >= 5) { this.fail(false); return; }
    const frames = this.frames;
    const count = this.samples;
    const atMs = this.startMs;
    const gaps = this.gaps;
    const captionGaps = this.captionIntervals.length;
    this.nextMs = atMs + count * 1000 / this.record.sampleRate;
    this.frames = [];
    this.samples = 0;
    this.queued++;
    this.pending = this.pending.then(async () => {
      if (this.storageFailed) return;
      const pcm = new Uint8Array(count * 2);
      let index = 0;
      for (const frame of frames) { pcm.set(frame, index); index += frame.byteLength; }
      const { scope, sessionId, samples } = this.record;
      // The next chunk may already be extending the same gap. Keep a recovered
      // prefix seekable even after an interrupted write.
      const captionIntervals = this.captionIntervals.slice(0, captionGaps);
      const last = captionIntervals[captionGaps - 1];
      if (last) captionIntervals[captionGaps - 1] = [last[0], Math.min(last[1], samples + count)];
      await this.commit({ ...this.record, samples: samples + count, gaps, captionGaps, captionIntervals },
        { scope, sessionId, offset: samples, atMs, pcm });
      this.publish();
    }).catch(() => this.fail()).finally(() => { this.queued--; });
  }

  private async commit(next: MeetingRecording, chunk?: AudioChunk) {
    await write((headers, audio) => {
      const check = headers.get([next.scope, next.sessionId]);
      check.onsuccess = () => {
        // A delete racing a delayed writer must never recreate audio.
        if (check.result?.samples !== this.record.samples) { headers.transaction.abort(); return; }
        if (chunk) audio.add(chunk);
        if (next.samples) headers.put(next);
        else headers.delete([next.scope, next.sessionId]);
      };
    });
    this.record = next;
  }

  finish(interrupted = false) {
    if (this.closing) return this.closing;
    this.flush();
    this.closing = this.pending.then(async () => {
      if (!this.failed) {
        await this.commit({ ...this.record, gaps: this.gaps, finished: !interrupted });
      }
    }).catch(() => this.fail()).finally(() => {
      this.notify({ seconds: this.record.samples / this.record.sampleRate, gaps: this.gaps,
        captionGaps: this.record.captionGaps, failed: this.failed, saving: false });
      meetingAudioChanged.dispatchEvent(new Event('change'));
    });
    this.publish();
    return this.closing;
  }
}
