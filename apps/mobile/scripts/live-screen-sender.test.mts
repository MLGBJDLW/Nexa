import assert from 'node:assert/strict';
import { test } from 'node:test';
import { foregroundScreenSender } from '../src/liveScreenSender.ts';

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((done, fail) => { resolve = done; reject = fail; });
  return { promise, resolve, reject };
}

const settle = () => new Promise<void>(done => setImmediate(done));

function fixture() {
  const track = Object.assign(new EventTarget(), { readyState: 'live', enabled: true, muted: false });
  const page = Object.assign(new EventTarget(), { hidden: false });
  const events = new EventTarget();
  const state = { frame: 'a', epoch: 0 as number | null, time: 0, reads: 0 };
  const errors: unknown[] = [];
  const sent: string[] = [];
  const upload = deferred<void>();
  let hold: Promise<string | null> | undefined;
  const pump = foregroundScreenSender({
    track: track as unknown as MediaStreamTrack,
    intervalMs: 1000,
    epoch: () => state.epoch,
    read: async () => { state.reads++; return hold ?? state.frame; },
    send: async data => {
      sent.push(data);
      if (sent.length === 1) await upload.promise;
    },
    onError: e => errors.push(e),
  }, { page: page as Document, window: events, now: () => state.time });
  const tick = async (frame: string, at: number) => {
    state.frame = frame;
    state.time = at;
    pump.tick();
    await settle();
  };
  return { state, track, page, events, upload, sent, errors, pump, tick, capture: (wait?: Promise<string | null>) => { hold = wait; } };
}

test('Android Live overlaps one display read with one send and flushes only the latest pending JPEG', async () => {
  const f = fixture();
  await f.tick('first', 0);
  await f.tick('second', 1000);
  await f.tick('third', 2000);
  assert.deepEqual(f.sent, ['first']);
  assert.equal(f.state.reads, 3);
  f.state.time = 2250;
  f.upload.resolve();
  await settle();
  assert.deepEqual(f.sent, ['first', 'third']);
  // A retry cannot manufacture an extra capture or drop a one-character change.
  await f.tick('third', 3000);
  assert.equal(f.sent.length, 2);
  await f.tick('thira', 4000);
  await f.tick('thira', 13999);
  assert.equal(f.sent.length, 3);
  await f.tick('thira', 14000);
  assert.deepEqual(f.sent, ['first', 'third', 'thira', 'thira']);
  assert.deepEqual(f.errors, []);
  f.pump.close();
});

test('Android Live never forwards a stale pending capture or parallel reads', async () => {
  const f = fixture();
  await f.tick('first', 0);
  const capture = deferred<string>();
  f.capture(capture.promise);
  await f.tick('second', 1000);
  await f.tick('third', 2000);
  assert.equal(f.state.reads, 2);
  capture.resolve('expired');
  f.upload.resolve();
  await settle();
  assert.deepEqual(f.sent, ['first']);
  f.capture();
  await f.tick('current', 3000);
  assert.deepEqual(f.sent, ['first', 'current']);
  f.pump.close();
});

test('Android Live clears pending data on hide, mute, stop, detach and reconnect', async () => {
  for (const transition of ['hide', 'mute', 'stop', 'end', 'pagehide', 'disconnect', 'reset', 'close']) {
    const f = fixture();
    await f.tick('first', 0);
    await f.tick('pending', 1000);
    switch (transition) {
      case 'hide': f.page.hidden = true; f.page.dispatchEvent(new Event('visibilitychange')); break;
      case 'mute': f.track.muted = true; f.track.dispatchEvent(new Event('mute')); break;
      case 'stop': f.events.dispatchEvent(new Event('nexa:activityStopped')); break;
      case 'end': f.track.readyState = 'ended'; f.track.dispatchEvent(new Event('ended')); break;
      case 'pagehide': f.events.dispatchEvent(new Event('pagehide')); break;
      case 'disconnect': f.state.epoch = null; break;
      case 'reset': f.pump.reset(); break;
      case 'close': f.pump.close(); break;
    }
    f.upload.resolve();
    await settle();
    assert.deepEqual(f.sent, ['first'], transition);
    if (transition !== 'reset') {
      await f.tick('hidden', 2000);
      assert.equal(f.state.reads, 2, transition);
    }
    if (['hide', 'mute', 'disconnect', 'reset'].includes(transition)) {
      f.page.hidden = false; f.track.muted = false; f.state.epoch = 1;
      await f.tick('first', 3000);
      assert.deepEqual(f.sent, ['first', 'first'], transition);
    }
    f.pump.close();
  }
});

test('Android Live retires in-flight reads across hide or a new permission epoch', async () => {
  const f = fixture();
  const stale = deferred<string>();
  f.capture(stale.promise);
  await f.tick('old', 0);
  f.page.hidden = true;
  f.page.dispatchEvent(new Event('visibilitychange'));
  f.page.hidden = false;
  f.page.dispatchEvent(new Event('visibilitychange'));
  stale.resolve('retired');
  await settle();
  assert.deepEqual(f.sent, []);
  const lateError = deferred<string>();
  f.capture(lateError.promise);
  await f.tick('old', 1000);
  f.pump.reset();
  lateError.reject(new Error('stale failure'));
  await settle();
  assert.deepEqual(f.errors, []);
  f.pump.close();
});

test('Android Live does not retry failed uploads or drain a pending frame after failure', async () => {
  const f = fixture();
  await f.tick('first', 0);
  await f.tick('pending', 1000);
  f.upload.reject(new Error('transport offline'));
  await settle();
  await f.tick('other', 2000);
  assert.deepEqual(f.sent, ['first']);
  assert.equal(f.state.reads, 2);
  assert.equal(f.errors.length, 1);
});
