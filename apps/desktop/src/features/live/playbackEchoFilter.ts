// Keep a time-aligned copy of Live's own speaker output. Browser AEC does most
// of the work. Some WebViews leave enough of Web Audio playback to trigger VAD.
const REFERENCE_RATE = 4_000;
const MAX_DELAY = Math.round(0.32 * REFERENCE_RATE);
const FRAME = REFERENCE_RATE / 50;
const CORRELATION_SQUARED = 0.94;

interface ReferenceChunk {
  start: number;
  samples: Float32Array;
}

function matchesPlayback(frame: Float32Array, reference: Float32Array, last: number): boolean {
  let mean = 0;
  for (const sample of frame) mean += sample;
  mean /= frame.length;
  let power = 0;
  for (let i = 0; i < frame.length; i++) {
    frame[i] -= mean;
    power += frame[i] * frame[i];
  }
  if (power < frame.length * 1e-7) return false;

  let sum = 0;
  let squares = 0;
  let previousSum = 0;
  let previousDot = 0;
  let pairSquares = 0;
  const first = Math.max(0, last - MAX_DELAY);
  for (let i = first; i < first + frame.length; i++) {
    sum += reference[i];
    squares += reference[i] * reference[i];
    if (first < last) pairSquares += (reference[i] + reference[i + 1]) ** 2;
  }
  for (let start = first; start <= last; start++) {
    const energy = squares - sum * sum / frame.length;
    let dot = 0;
    if (energy > frame.length * 1e-7) {
      for (let i = 0; i < frame.length; i++) dot += frame[i] * reference[start + i];
      if (dot * dot >= CORRELATION_SQUARED * power * energy) return true;
    }
    if (start > first) {
      // Compare halfway between adjacent lags as well. The interpolated dot
      // product is their sum, so this only needs one convolution per lag.
      const pairEnergy = pairSquares - (previousSum + sum) ** 2 / frame.length;
      if (pairEnergy > frame.length * 4e-7
        && (previousDot + dot) ** 2 >= CORRELATION_SQUARED * power * pairEnergy) return true;
      if (start < last) {
        const end = start + frame.length;
        pairSquares += (reference[end - 1] + reference[end]) ** 2 - (reference[start - 1] + reference[start]) ** 2;
      }
    }
    previousDot = dot;
    previousSum = sum;
    if (start < last) {
      const added = reference[start + frame.length];
      const removed = reference[start];
      sum += added - removed;
      squares += added * added - removed * removed;
    }
  }
  return false;
}

export class PlaybackEchoFilter {
  private chunks: ReferenceChunk[] = [];

  record(startTime: number, channel: Float32Array, sampleRate: number, now: number) {
    this.expire(now);
    const stride = sampleRate / REFERENCE_RATE;
    const samples = new Float32Array(Math.floor(channel.length / stride));
    for (let i = 0; i < samples.length; i++) {
      const end = Math.floor((i + 1) * stride);
      const begin = Math.floor(i * stride);
      let sum = 0;
      for (let j = begin; j < end; j++) sum += channel[j];
      samples[i] = sum / (end - begin);
    }
    if (samples.length) this.chunks.push({ start: Math.round(startTime * REFERENCE_RATE), samples });
  }

  interrupt(time: number) {
    const stop = Math.floor(time * REFERENCE_RATE);
    this.chunks = this.chunks.filter(chunk => chunk.start < stop);
    const last = this.chunks[this.chunks.length - 1];
    if (last && last.start + last.samples.length > stop) {
      last.samples = last.samples.subarray(0, stop - last.start);
    }
    this.expire(time);
  }

  private expire(now: number) {
    // Capture can batch 100 ms. Retain the acoustic tail after playback ends.
    const cutoff = (now - 0.5) * REFERENCE_RATE;
    while (this.chunks.length && this.chunks[0].start + this.chunks[0].samples.length <= cutoff) {
      this.chunks.shift();
    }
  }

  filter(pcm: Uint8Array, rate: number, endTime: number): Uint8Array {
    this.expire(endTime);
    const stride = rate / REFERENCE_RATE;
    if (!Number.isInteger(stride) || stride < 1 || pcm.length % 2 || !this.chunks.length) return pcm;
    const count = Math.floor(pcm.length / (2 * stride));
    if (count < FRAME) return pcm;
    const end = Math.round(endTime * REFERENCE_RATE);
    const from = end - count - MAX_DELAY;
    const first = this.chunks[0];
    const last = this.chunks[this.chunks.length - 1];
    if (first.start >= end || last.start + last.samples.length <= from) return pcm;
    const reference = new Float32Array(end - from);
    for (const chunk of this.chunks) {
      if (chunk.start >= end) break;
      const left = Math.max(from, chunk.start);
      const right = Math.min(end, chunk.start + chunk.samples.length);
      if (right > left) reference.set(chunk.samples.subarray(left - chunk.start, right - chunk.start), left - from);
    }
    const view = new DataView(pcm.buffer, pcm.byteOffset, pcm.byteLength);
    const frame = new Float32Array(FRAME);
    let result = pcm;
    for (let offset = 0; offset + FRAME <= count; offset += FRAME) {
      for (let i = 0; i < FRAME; i++) {
        let sum = 0;
        for (let j = 0; j < stride; j++) sum += view.getInt16(2 * ((offset + i) * stride + j), true);
        frame[i] = sum / (32768 * stride);
      }
      if (matchesPlayback(frame, reference, MAX_DELAY + offset)) {
        // Preserve packet duration for provider VAD. Independent speech and
        // mixed frames with appreciable near-end energy pass through intact.
        if (result === pcm) result = pcm.slice();
        result.fill(0, 2 * offset * stride, 2 * (offset + FRAME) * stride);
      }
    }
    return result;
  }
}
