import type { PlaybackPosition } from './liveTransport';
import { PlaybackEchoFilter } from './playbackEchoFilter';

const OUTPUT_RATE = 24_000;
const START_LEAD_SECONDS = 0.06;
const SCHEDULE_AHEAD = 0.45;
const BLOCK_SAMPLES = OUTPUT_RATE / 10;
// Keep bursts as packed PCM16. This bounds both the audio and the metadata
// even for tiny deltas, without imposing a duration limit on a conversation.
const MAX_BLOCKS = Math.floor(16 * 1024 * 1024 / (BLOCK_SAMPLES * 2));

interface AudioPart {
  itemId: string;
  contentIndex: number;
  firstSample: number;
}

interface PcmBlock extends AudioPart {
  pcm: Int16Array;
  length: number;
}

interface ScheduledChunk extends AudioPart {
  source: AudioBufferSourceNode;
  start: number;
}

/** Native WebSocket adapters negotiate mono, little-endian PCM16 at 24 kHz. */
export class LivePlayback {
  private readonly echo = new PlaybackEchoFilter();
  private readonly chunks = new Set<ScheduledChunk>();
  private readonly pending: PcmBlock[] = [];
  private nextStart = 0;
  private itemId = '';
  private contentIndex = 0;
  private samples = 0;
  private interruptedItems = new Set<string>();
  private reportedOverrunItem = '';
  private draining = false;
  private closed = false;
  private resumeTimer?: ReturnType<typeof setTimeout>;

  readonly analyser: AnalyserNode;
  constructor(private context: AudioContext, private onSpeaking: (active: boolean) => void, private continuous = false,
    private onError?: (error: unknown) => void) {
    this.analyser = context.createAnalyser();
    this.analyser.fftSize = 256;
    this.analyser.connect(context.destination);
    context.onstatechange = () => {
      if (context.state === 'running') {
        clearTimeout(this.resumeTimer);
        this.resumeTimer = undefined;
      } else if (this.playing) this.resumeOutput();
    };
  }

  get playing() { return this.chunks.size > 0; }

  // A temporary route change can suspend a phone WebView. Preserve the
  // audio clock and queue while the OS returns the output device.
  private resumeOutput() {
    if (this.closed || this.resumeTimer !== undefined) return;
    const failed = () => {
      if (!this.closed && this.context.state !== 'running') {
        this.onError?.(new Error('Audio output was suspended. Restart Live to resume the conversation.'));
      }
    };
    this.resumeTimer = setTimeout(failed, 10_000);
    void this.context.resume().catch(failed);
  }

  play(itemId: string, contentIndex: number, encoded: string): PlaybackPosition[] | undefined {
    if (this.closed || this.draining || this.interruptedItems.has(itemId)) return;
    if (this.context.state !== 'running') this.resumeOutput();
    const binary = atob(encoded);
    if (!binary.length || binary.length % 2) throw new Error('Invalid PCM16 audio from the Live provider');
    const count = binary.length / 2;
    let cutoffs: PlaybackPosition[] | undefined;
    if (this.pending.length + Math.ceil(count / BLOCK_SAMPLES) > MAX_BLOCKS) {
      const positions = this.interrupt(!this.continuous);
      const dropCurrent = !this.continuous || count > MAX_BLOCKS * BLOCK_SAMPLES;
      if (dropCurrent && !positions.some(position => position.itemId === itemId && position.contentIndex === contentIndex)) {
        const heard = this.itemId === itemId && this.contentIndex === contentIndex ? this.samples : 0;
        positions.push({ itemId, contentIndex, audioEndMs: Math.floor(heard * 1000 / OUTPUT_RATE) });
      }
      if (!this.continuous) this.interruptedItems = new Set(positions.map(position => position.itemId));
      const interruptedId = positions[0]?.itemId ?? itemId;
      if (!this.continuous || interruptedId !== this.reportedOverrunItem) cutoffs = positions;
      this.reportedOverrunItem = interruptedId;
      if (dropCurrent) return cutoffs;
    }
    if (itemId !== this.itemId || contentIndex !== this.contentIndex) {
      this.itemId = itemId;
      this.contentIndex = contentIndex;
      this.samples = 0;
    }
    let offset = 0;
    while (offset < count) {
      let block = this.pending[this.pending.length - 1];
      if (!block || block.itemId !== itemId || block.contentIndex !== contentIndex || block.length === BLOCK_SAMPLES) {
        block = { itemId, contentIndex, firstSample: this.samples, pcm: new Int16Array(BLOCK_SAMPLES), length: 0 };
        this.pending.push(block);
      }
      const end = Math.min(count, offset + BLOCK_SAMPLES - block.length);
      this.samples += end - offset;
      for (; offset < end; offset++) {
        block.pcm[block.length++] = binary.charCodeAt(2 * offset) | (binary.charCodeAt(2 * offset + 1) << 8);
      }
    }
    const starting = !this.chunks.size;
    this.schedule();
    if (starting) this.onSpeaking(true);
    return cutoffs;
  }

  // Refill from the audio clock. Timer throttling in a background WebView
  // must not determine how many samples are played or kept for echo filtering.
  private schedule() {
    while (this.pending.length && this.chunks.size < 32) {
      const now = this.context.currentTime;
      if (this.nextStart - now >= SCHEDULE_AHEAD) break;
      const start = this.nextStart > now ? this.nextStart : now + START_LEAD_SECONDS;
      const { itemId, contentIndex, firstSample, pcm, length } = this.pending.shift()!;
      const buffer = this.context.createBuffer(1, length, OUTPUT_RATE);
      const channel = buffer.getChannelData(0);
      for (let i = 0; i < length; i++) channel[i] = pcm[i] / 32768;
      const source = this.context.createBufferSource();
      const chunk = { source, itemId, contentIndex, firstSample, start };
      source.buffer = buffer;
      source.connect(this.analyser);
      source.onended = () => {
        if (!this.chunks.delete(chunk)) return;
        source.disconnect();
        try { this.schedule(); }
        catch (error) { this.interrupt(); this.onError?.(error); return; }
        if (!this.chunks.size) {
          this.nextStart = 0;
          if (this.draining) this.close();
          else this.onSpeaking(false);
        }
      };
      this.echo.record(start, channel, OUTPUT_RATE, now);
      source.start(start);
      this.chunks.add(chunk);
      this.nextStart = start + length / OUTPUT_RATE;
    }
  }

  filterMicrophone(pcm: Uint8Array, sampleRate: number): Uint8Array {
    const now = this.context.getOutputTimestamp?.().contextTime ?? this.context.currentTime;
    return this.echo.filter(pcm, sampleRate, now);
  }

  interrupt(muteRemainingItem = !this.continuous): PlaybackPosition[] {
    const positions: PlaybackPosition[] = [];
    const now = this.context.getOutputTimestamp?.().contextTime ?? this.context.currentTime;
    this.echo.interrupt(now);
    const record = (part: AudioPart, played = 0) => {
      const last = positions[positions.length - 1];
      const audioEndMs = Math.floor((part.firstSample + played) * 1000 / OUTPUT_RATE);
      if (!last || last.itemId !== part.itemId || last.contentIndex !== part.contentIndex) {
        positions.push({ itemId: part.itemId, contentIndex: part.contentIndex, audioEndMs });
      } else if (played > 0) last.audioEndMs = audioEndMs;
    };
    for (const chunk of this.chunks) {
      record(chunk, Math.max(0, Math.min(chunk.source.buffer!.length, (now - chunk.start) * OUTPUT_RATE)));
      chunk.source.onended = null;
      chunk.source.stop();
      chunk.source.disconnect();
    }
    for (const block of this.pending) record(block);
    this.pending.length = 0;
    this.chunks.clear();
    if (muteRemainingItem) {
      if (positions.length) this.interruptedItems = new Set(positions.map(position => position.itemId));
      if (this.itemId) this.interruptedItems.add(this.itemId);
    } else this.interruptedItems.clear();
    this.nextStart = 0;
    this.onSpeaking(false);
    return positions;
  }

  /** A clean provider close can precede the last audible sample. */
  finish() {
    this.draining = true;
    if (!this.playing) this.close();
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    this.context.onstatechange = null;
    clearTimeout(this.resumeTimer);
    this.interrupt();
    this.analyser.disconnect();
    void this.context.close().catch(() => {});
  }
}
