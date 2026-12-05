import assert from 'node:assert/strict';
import test from 'node:test';
import { PlaybackEchoFilter } from '../src/features/live/playbackEchoFilter.ts';

// Independent time-varying harmonics provide repeatable far-end and near-end speech.
const speaker = t => 0.17 * Math.sin(2 * Math.PI * (172 * t + 367 * t * t))
  + 0.12 * Math.sin(2 * Math.PI * (357 * t + 651 * t * t)) + 0.08 * Math.sin(1361 * 2 * Math.PI * t);
const user = t => 0.16 * Math.sin(2 * Math.PI * (293 * t + 701 * t * t)) + 0.1 * Math.sin(857 * 2 * Math.PI * t);

function microphone(rate, start, duration, signal) {
  const samples = Math.round(rate * duration);
  const bytes = new Uint8Array(samples * 2);
  const view = new DataView(bytes.buffer);
  for (let i = 0; i < samples; i++) view.setInt16(i * 2, Math.round(signal(start + i / rate) * 32767), true);
  return bytes;
}

function schedule(filter, start, duration, signal) {
  const count = Math.round(24_000 * duration);
  filter.record(start, Float32Array.from({ length: count }, (_, i) => signal(start + i / 24_000)), 24_000, 0);
}

for (const rate of [16_000, 24_000]) {
  test(`speaker-only frames stay silent at ${rate} Hz while an overlapping user can interrupt`, () => {
    const filter = new PlaybackEchoFilter();
    schedule(filter, 0, 0.25, speaker);
    schedule(filter, 0.25, 0.25, speaker);
    const delay = 0.08738;
    const echo = t => -0.48 * speaker(t - delay) + 0.024 * speaker(t - delay - 0.003);
    const heard = microphone(rate, 0.30, 0.1, echo);
    const filtered = filter.filter(heard, rate, 0.40);
    assert.equal(filtered.length, heard.length);
    assert.ok(heard.some(b => b));
    assert.ok(filtered.every(b => !b));
    const overlap = microphone(rate, 0.30, 0.1, t => echo(t) + user(t));
    assert.equal(filter.filter(overlap, rate, 0.40), overlap);
    const consonant = microphone(rate, 0.30, 0.1, t => echo(t) + 0.15 * Math.sin(2 * Math.PI * 4000 * t));
    assert.equal(filter.filter(consonant, rate, 0.40), consonant);
    const mixed = microphone(rate, 0.30, 0.1, t => echo(t) + (t >= 0.34 ? user(t) : 0));
    const separate = filter.filter(mixed, rate, 0.40);
    const boundary = Math.round(rate * 0.04) * 2;
    assert.ok(separate.subarray(0, boundary).every(b => !b));
    assert.deepEqual(separate.subarray(boundary), mixed.subarray(boundary));
  });
}

test('only audio already played contributes, including its tail after an interruption', () => {
  const rate = 16_000;
  const filter = new PlaybackEchoFilter();
  schedule(filter, 0.50, 0.4, speaker);
  const future = microphone(rate, 0.1, 0.02, t => speaker(t + 0.40));
  assert.equal(filter.filter(future, rate, 0.12), future);
  filter.interrupt(0.60);
  const tail = microphone(rate, 0.60, 0.02, t => speaker(t - 0.04));
  assert.ok(filter.filter(tail, rate, 0.62).every(b => !b));
  const cancelled = microphone(rate, 0.75, 0.02, t => speaker(t - 0.04));
  assert.equal(filter.filter(cancelled, rate, 0.77), cancelled);
  const repeated = microphone(rate, 1.4, 0.02, t => speaker(t - 0.85));
  assert.equal(filter.filter(repeated, rate, 1.42), repeated);
  assert.equal(new PlaybackEchoFilter().filter(tail, rate, 0.62), tail);
});
