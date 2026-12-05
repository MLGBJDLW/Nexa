// Keep a time-aligned copy of Live's own speaker output. Browser AEC does most
// of the work. Some WebViews leave enough of Web Audio playback to trigger VAD.
const REFERENCE_RATE = 4_000;
const MAX_DELAY = Math.round(0.32 * REFERENCE_RATE);
const FRAME = REFERENCE_RATE / 50;
const CORRELATION_SQUARED = 0.94;

interface ReferenceChunk {
  start: number;
  samples: Float32Array;
  halfSamples: Float32Array;
  highBand: Float32Array;
}

function centerFrame(frame: Float32Array): number {
  let mean = 0;
  for (const sample of frame) mean += sample;
  mean /= frame.length;
  let power = 0;
  for (let i = 0; i < frame.length; i++) {
    frame[i] -= mean;
    power += frame[i] * frame[i];
  }
  return power;
}

function matchesPlayback(frame: Float32Array, power: number, highBand: number, reference: Float32Array, bandPrefix: Float32Array, last: number): boolean {
  // Downsampling discards consonants above 2 kHz. Preserve a frame containing
  // more high-frequency energy than the matching speaker could account for.
  const sameSpectrum = (start: number, energy: number) => highBand <=
    1.8 * (power / energy) * (bandPrefix[start + frame.length] - bandPrefix[start]) + power * 0.08 + frame.length * 1e-7;

  let sum = 0;
  let squares = 0;
  const first = Math.max(0, last - MAX_DELAY);
  for (let i = first; i < first + frame.length; i++) {
    sum += reference[i];
    squares += reference[i] * reference[i];
  }
  for (let start = first; start <= last; start++) {
    const energy = squares - sum * sum / frame.length;
    if (energy > frame.length * 1e-7) {
      let dot = 0;
      for (let i = 0; i < frame.length; i++) dot += frame[i] * reference[start + i];
      if (dot * dot >= CORRELATION_SQUARED * power * energy && sameSpectrum(start, energy)) return true;
    }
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
    const halfSamples = new Float32Array(samples.length);
    const highBand = new Float32Array(samples.length);
    const half = Math.floor(stride / 2);
    for (let i = 0; i < samples.length; i++) {
      const end = Math.floor((i + 1) * stride);
      const begin = Math.floor(i * stride);
      let sum = 0;
      let power = 0;
      for (let j = begin; j < end; j++) {
        sum += channel[j];
        power += channel[j] * channel[j];
      }
      samples[i] = sum / (end - begin);
      // Integrate half a bin later from the actual waveform. Interpolating
      // decimated bins loses the high harmonics in speech at fractional delays.
      const shiftedEnd = Math.min(end + half, channel.length);
      let shifted = 0;
      for (let j = begin + half; j < shiftedEnd; j++) shifted += channel[j];
      halfSamples[i] = shifted / (shiftedEnd - begin - half);
      highBand[i] = Math.max(0, power / (end - begin) - samples[i] ** 2);
    }
    if (samples.length) this.chunks.push({ start: Math.round(startTime * REFERENCE_RATE), samples, halfSamples, highBand });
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
    const halfReference = new Float32Array(reference.length);
    const bandPrefix = new Float32Array(reference.length + 1);
    for (const chunk of this.chunks) {
      if (chunk.start >= end) break;
      const left = Math.max(from, chunk.start);
      const right = Math.min(end, chunk.start + chunk.samples.length);
      if (right > left) {
        reference.set(chunk.samples.subarray(left - chunk.start, right - chunk.start), left - from);
        halfReference.set(chunk.halfSamples.subarray(left - chunk.start, right - chunk.start), left - from);
        bandPrefix.set(chunk.highBand.subarray(left - chunk.start, right - chunk.start), 1 + left - from);
      }
    }
    for (let i = 1; i < bandPrefix.length; i++) bandPrefix[i] += bandPrefix[i - 1];
    const view = new DataView(pcm.buffer, pcm.byteOffset, pcm.byteLength);
    const frame = new Float32Array(FRAME);
    let result = pcm;
    for (let offset = 0; offset + FRAME <= count; offset += FRAME) {
      let highBand = 0;
      for (let i = 0; i < FRAME; i++) {
        let sum = 0;
        let power = 0;
        for (let j = 0; j < stride; j++) {
          const sample = view.getInt16(2 * ((offset + i) * stride + j), true) / 32768;
          sum += sample;
          power += sample * sample;
        }
        frame[i] = sum / stride;
        highBand += Math.max(0, power / stride - frame[i] ** 2);
      }
      const power = centerFrame(frame);
      if (power < FRAME * 1e-7) continue;
      const lastStart = MAX_DELAY + offset;
      if (matchesPlayback(frame, power, highBand, reference, bandPrefix, lastStart)
        || matchesPlayback(frame, power, highBand, halfReference, bandPrefix, lastStart)) {
        // Preserve packet duration for provider VAD. Independent speech and
        // mixed frames with appreciable near-end energy pass through intact.
        if (result === pcm) result = pcm.slice();
        result.fill(0, 2 * offset * stride, 2 * (offset + FRAME) * stride);
      }
    }
    return result;
  }
}
