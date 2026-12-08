import type { PlaybackPosition } from './liveTransport';
import { PlaybackEchoFilter } from './playbackEchoFilter';

const OUTPUT_RATE = 24_000;
// A short playout lead absorbs ordinary WebSocket and WebView scheduling jitter.
const START_LEAD_SECONDS = 0.06;
const MAX_QUEUED_SECONDS = 45;

interface ScheduledChunk {
  source: AudioBufferSourceNode;
  itemId: string;
  contentIndex: number;
  firstSample: number;
  start: number;
}

/** Native WebSocket adapters negotiate mono, little-endian PCM16 at 24 kHz. */
export class LivePlayback {
  private readonly echo = new PlaybackEchoFilter();
  private readonly chunks = new Set<ScheduledChunk>();
  private nextStart = 0;
  private itemId = '';
  private contentIndex = 0;
  private samples = 0;
  private interruptedItems = new Set<string>();
  private reportedOverrunItem = '';

  readonly analyser: AnalyserNode;
  constructor(private context: AudioContext, private onSpeaking: (active: boolean) => void, private continuous = false) {
    this.analyser = context.createAnalyser();
    this.analyser.fftSize = 256;
    this.analyser.connect(context.destination);
  }

  play(itemId: string, contentIndex: number, encoded: string): PlaybackPosition[] | undefined {
    if (this.interruptedItems.has(itemId)) return;
    if (this.context.state !== 'running') throw new Error('Audio output was suspended. Restart Live to resume the conversation.');
    const binary = atob(encoded);
    if (!binary.length || binary.length % 2) throw new Error('Invalid PCM16 audio from the Live provider');
    const count = binary.length / 2;
    const now = this.context.currentTime;
    let start = this.nextStart > now ? this.nextStart : now + START_LEAD_SECONDS;
    // The primary Live socket runs on a real-time clock. A large backlog there
    // is stale conversation, while turn-based models may generate ahead of playback.
    const maxLead = this.continuous ? 2 + START_LEAD_SECONDS : MAX_QUEUED_SECONDS;
    let cutoffs: PlaybackPosition[] | undefined;
    if (this.chunks.size >= 1024 || start - now + count / OUTPUT_RATE > maxLead + 0.000001) {
      const positions = this.interrupt(!this.continuous);
      const dropCurrent = !this.continuous || count / OUTPUT_RATE > 2;
      if (dropCurrent && !positions.some(position => position.itemId === itemId && position.contentIndex === contentIndex)) {
        const heard = this.itemId === itemId && this.contentIndex === contentIndex ? this.samples : 0;
        positions.push({ itemId, contentIndex, audioEndMs: Math.floor(heard * 1000 / OUTPUT_RATE) });
      }
      if (!this.continuous) this.interruptedItems = new Set(positions.map(position => position.itemId));
      const interruptedId = positions[0]?.itemId ?? itemId;
      if (!this.continuous || interruptedId !== this.reportedOverrunItem) cutoffs = positions;
      this.reportedOverrunItem = interruptedId;
      if (dropCurrent) return cutoffs;
      start = now + START_LEAD_SECONDS;
    }
    const buffer = this.context.createBuffer(1, count, OUTPUT_RATE);
    const channel = buffer.getChannelData(0);
    for (let i = 0; i < count; i++) {
      const sample = binary.charCodeAt(2 * i) | (binary.charCodeAt(2 * i + 1) << 8);
      channel[i] = (sample >= 0x8000 ? sample - 0x10000 : sample) / 32768;
    }
    if (itemId !== this.itemId || contentIndex !== this.contentIndex) {
      this.itemId = itemId;
      this.contentIndex = contentIndex;
      this.samples = 0;
    }
    const source = this.context.createBufferSource();
    const chunk = { source, itemId, contentIndex, firstSample: this.samples, start };
    source.buffer = buffer;
    source.connect(this.analyser);
    source.onended = () => {
      this.chunks.delete(chunk);
      source.disconnect();
      if (!this.chunks.size) this.onSpeaking(false);
    };
    this.echo.record(start, channel, OUTPUT_RATE, this.context.currentTime);
    source.start(start);
    if (!this.chunks.size) this.onSpeaking(true);
    this.chunks.add(chunk);
    this.samples += count;
    this.nextStart = start + count / OUTPUT_RATE;
    return cutoffs;
  }

  filterMicrophone(pcm: Uint8Array, sampleRate: number): Uint8Array {
    const now = this.context.getOutputTimestamp?.().contextTime ?? this.context.currentTime;
    return this.echo.filter(pcm, sampleRate, now);
  }

  interrupt(muteRemainingItem = true): PlaybackPosition[] {
    const positions: PlaybackPosition[] = [];
    const now = this.context.getOutputTimestamp?.().contextTime ?? this.context.currentTime;
    this.echo.interrupt(now);
    for (const chunk of this.chunks) {
      let position = positions[positions.length - 1];
      if (!position || position.itemId !== chunk.itemId || position.contentIndex !== chunk.contentIndex) {
        position = { itemId: chunk.itemId, contentIndex: chunk.contentIndex, audioEndMs: Math.floor(chunk.firstSample * 1000 / OUTPUT_RATE) };
        positions.push(position);
      }
      if (chunk.start <= now) {
        const played = Math.min(chunk.source.buffer!.length, (now - chunk.start) * OUTPUT_RATE);
        position.audioEndMs = Math.floor((chunk.firstSample + played) * 1000 / OUTPUT_RATE);
      }
      chunk.source.onended = null;
      chunk.source.stop();
      chunk.source.disconnect();
    }
    this.chunks.clear();
    if (muteRemainingItem) {
      if (positions.length) this.interruptedItems = new Set(positions.map(position => position.itemId));
      if (this.itemId) this.interruptedItems.add(this.itemId);
    } else this.interruptedItems.clear();
    this.nextStart = 0;
    this.onSpeaking(false);
    return positions;
  }

  close() {
    this.interrupt();
    this.analyser.disconnect();
    void this.context.close().catch(() => {});
  }
}
