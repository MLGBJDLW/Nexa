import { expect, test } from '@playwright/test';

test.use({ launchOptions: { args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream'] } });
test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    const open = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async constraints => {
      document.body.dataset.opens = String(Number(document.body.dataset.opens ?? 0) + 1);
      const stream = await open(constraints);
      (window as any).meetingTest.track = stream.getAudioTracks()[0];
      return stream;
    };
  });
  await page.goto('/e2e/fixtures/meeting-audio.html');
});

test('one microphone, opt-in archive, local capture across a route gap, mute, seek and delete', async ({ page }) => {
  const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
  const sends = () => page.evaluate(() => Number(document.body.dataset.sends || 0));
  const progress = async () => JSON.parse(await page.getByTestId('audio-progress').innerText());
  await click('No archive');
  await expect.poll(sends).toBeGreaterThan(0);
  await click('Stop');
  await expect(page.getByTestId('phase')).toHaveText('stopped');
  await expect(page.getByTestId('meeting-audio-library')).toHaveCount(0);
  await click('Archive');
  await expect.poll(sends).toBeGreaterThan(2);
  expect(await page.locator('body').getAttribute('data-opens')).toBe('2');
  await click('Offline');
  const offline = await sends();
  await expect.poll(async () => (await progress()).seconds).toBeGreaterThan(0);
  expect(await sends()).toBe(offline);
  await click('Online');
  await expect.poll(sends).toBeGreaterThan(offline);
  await click('Mute');
  await expect.poll(async () => (await progress()).gaps).toBe(1);
  const muted = await sends();
  await click('Unmute');
  await expect.poll(sends).toBeGreaterThan(muted + 2);
  await click('Stop');
  await expect(page.getByTestId('phase')).toHaveText('stopped');
  expect(await progress()).toMatchObject({ enabled: true, gaps: 1, captionGaps: 1, error: null, saving: false });
  await click('Seek');
  await expect(page.getByRole('button', { name: 'Pause playback' })).toBeVisible();
  await click('Pause playback');
  await page.reload();
  await expect(page.getByRole('button', { name: 'Play recording', exact: true })).toBeVisible();
  await click('Delete recording');
  await click('Delete');
  await expect(page.getByTestId('meeting-audio-library')).toHaveCount(0);
  await page.reload();
  await expect(page.getByRole('button', { name: 'Archive', exact: true })).toBeVisible();
  await expect(page.getByTestId('meeting-audio-library')).toHaveCount(0);
});

async function installWorklet(page: import('@playwright/test').Page) {
  await page.evaluate(() => {
    const fixture = (window as any).meetingTest;
    fixture.sent = [];
    fixture.onAudio = async (data: Uint8Array) => fixture.sent.push(data[0]);
    class TestWorklet extends GainNode {
      port = {
        onmessage: null as null | ((event: MessageEvent) => void),
        close() {},
        postMessage: (request: { type: string; requestId: number }) => {
          if (request.type === 'flush') this.port.onmessage?.(new MessageEvent('message',
            { data: { type: 'flushed', requestId: request.requestId } }));
        },
      };
      constructor(context: AudioContext) {
        super(context);
        fixture.emit = (value: number, packets: number) => {
          for (let i = 0; i < packets; i++) this.port.onmessage?.(new MessageEvent('message',
            { data: { type: 'pcm', buffer: new Uint8Array(3200).fill(value).buffer } }));
        };
      }
    }
    Object.assign(window, { AudioWorkletNode: TestWorklet });
  });
}

test('opening audio and network gaps stay on the device and remain seekable after reload', async ({page}) => {
  const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
  await installWorklet(page);
  await page.evaluate(() => {
    const fixture = (window as any).meetingTest;
    fixture.holdReady = true;
    fixture.onStart = () => new Promise(resolve => { fixture.identify = resolve; });
  });
  const sent = () => page.evaluate(() => (window as any).meetingTest.sent);
  const emit = (value: number, packets: number) => page.evaluate(([v,n]) => (window as any).meetingTest.emit(v,n), [value,packets]);
  await click('Archive');
  await page.waitForFunction(() => !!(window as any).meetingTest.identify);
  expect(await page.locator('body').getAttribute('data-opens')).toBeNull();
  await page.evaluate(() => (window as any).meetingTest.identify());
  await expect(page.getByTestId('phase')).toHaveText('connecting');
  await page.waitForFunction(() => !!(window as any).meetingTest.emit);
  await emit(1, 24);
  await expect.poll(async () => JSON.parse(await page.getByTestId('audio-progress').innerText()).seconds).toBe(2);
  expect(await sent()).toEqual([]);
  await page.evaluate(() => { (window as any).meetingTest.holdReady = false; });
  await expect(page.getByTestId('phase')).toHaveText('listening');
  await emit(2, 2);
  await expect.poll(sent).toEqual([2,2]);
  await click('Offline');
  await emit(3, 10);
  await click('Online');
  await emit(4, 1);
  await click('Stop');
  await expect(page.getByTestId('phase')).toHaveText('stopped');
  expect(await sent()).toEqual([2,2,4]);
  await expect(page.locator('body')).toHaveAttribute('data-opens','1');
  await page.reload();
  const spans = page.getByTestId('meeting-caption-gaps').getByRole('button');
  await expect(spans).toHaveCount(2);
  const record = await page.evaluate(async () => {
    const {listMeetingAudio} = await import('/src/features/live/meetingAudio.ts');
    return (await listMeetingAudio('remote:test'))[0];
  });
  expect(record).toMatchObject({ samples: 59200, captionGaps: 2, captionIntervals: [[0,38400],[41600,57600]] });
  await spans.nth(1).click();
  await expect(page.getByRole('button', {name:'Pause playback'})).toBeVisible();
  await expect.poll(async () => Number(await page.getByRole('slider').inputValue())).toBeGreaterThanOrEqual(41600);
});

test('muted previews are limited to five seconds and cancelled by unmute or stop', async ({page}) => {
  const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
  const pause = page.getByRole('button', { name: 'Pause playback' });
  await installWorklet(page);
  await click('Archive');
  await page.waitForFunction(() => !!(window as any).meetingTest.emit);
  await click('Offline');
  await page.evaluate(() => {
    const fixture = (window as any).meetingTest;
    fixture.emit(1, 60);
    fixture.played = 0;
    const start = AudioBufferSourceNode.prototype.start;
    AudioBufferSourceNode.prototype.start = function (...args) {
      fixture.played += this.buffer?.length ?? 0;
      return start.apply(this, args);
    };
  });
  const played = () => page.evaluate(() => (window as any).meetingTest.played);
  await expect.poll(async () => JSON.parse(await page.getByTestId('audio-progress').innerText()).seconds).toBe(6);
  await click('Online');
  await click('Seek');
  await click('Mute');
  await expect(pause).toHaveCount(0);
  await click('Seek');
  await expect(pause).toBeVisible();
  await expect(page.getByRole('slider')).toHaveCount(0);
  await expect(page.getByRole('button', {name:'Delete recording'})).toHaveCount(0);
  await expect(pause).toHaveCount(0);
  expect(await played()).toBe(5 * 16000);
  // Hold a new preview before it can read any samples, then revoke the mute.
  await page.evaluate(() => {
    const resume = AudioContext.prototype.resume;
    AudioContext.prototype.resume = async function () {
      AudioContext.prototype.resume = resume;
      await new Promise(resolve => { (window as any).meetingTest.release = resolve; });
      return resume.call(this);
    };
  });
  await click('Seek');
  await page.waitForFunction(() => !!(window as any).meetingTest.release);
  await click('Unmute');
  await expect(pause).toHaveCount(0);
  await page.evaluate(() => (window as any).meetingTest.release());
  await click('Mute');
  await expect(pause).toHaveCount(0);
  expect(await played()).toBe(5 * 16000);
  await click('Seek');
  await expect.poll(played).toBeGreaterThan(5 * 16000);
  await click('Stop');
  await expect(page.getByTestId('phase')).toHaveText('stopped');
  await expect(page.getByRole('button', {name:'Play recording', exact:true})).toBeVisible();
  await expect(pause).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).meetingTest.sent)).toEqual([]);
});

test('stopping while connecting seals only the opt-in recording and sends no opening frames', async ({page}) => {
  const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
  await page.evaluate(() => { (window as any).meetingTest.holdReady = true; });
  await click('No archive');
  await expect(page.getByTestId('phase')).toHaveText('connecting');
  await page.waitForFunction(() => (window as any).meetingTest.cloudCalls.includes('snapshot'));
  expect(await page.locator('body').getAttribute('data-opens')).toBeNull();
  await click('Stop');
  await expect(page.getByTestId('phase')).toHaveText('stopped');
  await click('Archive');
  await expect(page.getByTestId('phase')).toHaveText('connecting');
  await expect.poll(async () => JSON.parse(await page.getByTestId('audio-progress').innerText()).captionGaps).toBe(1);
  await click('Stop');
  await expect(page.getByTestId('phase')).toHaveText('stopped');
  await expect(page.getByTestId('meeting-caption-gaps').getByRole('button')).toHaveCount(1);
  expect(await page.evaluate(() => (window as any).meetingTest.track.readyState)).toBe('ended');
  expect(await page.evaluate(() => (window as any).meetingTest.operations)).toEqual(['stop','stop']);
});

test('opening a transcript without audio never exposes playback or deletion of another meeting', async ({ page }) => {
  const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
  await click('Archive');
  await expect.poll(() => page.evaluate(() => Number(document.body.dataset.sends ?? 0))).toBeGreaterThan(2);
  await click('Stop');
  await expect(page.getByRole('button', { name: 'Play recording' })).toBeVisible();
  await click('Other record');
  await expect(page.getByText('No recording for this meeting on this device.')).toBeVisible();
  await click('Seek');
  await expect(page.getByTestId('meeting-audio-library')).toHaveCount(0);
  await expect(page.getByRole('button', { name: /Play recording|Pause playback|Delete recording/ })).toHaveCount(0);
  await page.reload();
  await expect(page.getByRole('button', { name: 'Play recording' })).toBeVisible();
});

test('PCM chunks retain exact samples across mute and reject tampered ciphertext on playback', async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { MeetingAudioRecorder, listMeetingAudio, meetingAudioSample, readMeetingChunk, deleteMeetingAudio } =
      await import('/src/features/live/meetingAudio.ts');
    const session = { id: 'one', startedAt: new Date().toISOString(), sampleRate: 16000 };
    for (const host of ['a', 'remote:test']) {
      const recorder = new MeetingAudioRecorder(host, session, 0, () => {});
      for (let n = 1; n <= 20; n++) recorder.append(new Uint8Array(3200).fill(n), n * 100);
      recorder.pause('muted', true);
      recorder.append(new Uint8Array(100).fill(77), 3000);
      recorder.pause('muted', false);
      recorder.append(new Uint8Array(3200).fill(88), 5100);
      recorder.append(new Uint8Array(2).fill(99), 5101);
      await recorder.finish();
    }
    await deleteMeetingAudio('a', 'one');
    const [item] = await listMeetingAudio('remote:test');
    const tail = (await readMeetingChunk(item, 33600)).pcm;
    return {
      removed: await listMeetingAudio('a'), samples: item.samples, gaps: item.gaps, finished: item.finished,
      pause: await meetingAudioSample(item, 3500), resumed: await meetingAudioSample(item, 5050),
      first: (await readMeetingChunk(item, 0)).pcm[0], tail: tail[tail.length - 1], keyVisible: 'key' in item,
    };
  });
  expect(result).toEqual({ removed: [], samples: 33601, gaps: 1, finished: true, pause: 32000, resumed: 32800,
    first: 1, tail: 99, keyVisible: false });

  const storage = await page.evaluate(async () => {
    function read<T>(request: IDBRequest<T>): Promise<T> {
      return new Promise((resolve, reject) => {
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
      });
    }
    const db = await read(indexedDB.open('nexa.meetingAudio'));
    try {
      const tx = db.transaction(['recordings', 'chunks']);
      const [header, chunks] = await Promise.all([
        read(tx.objectStore('recordings').get(['remote:test', 'one'])),
        read(tx.objectStore('chunks').getAll()),
      ]);
      const exported = await crypto.subtle.exportKey('raw', header.key).then(() => true, () => false);
      new Uint8Array(chunks[0].sealed)[0] ^= 1;
      await new Promise<void>((resolve, reject) => {
        const change = db.transaction('chunks', 'readwrite');
        change.oncomplete = () => resolve();
        change.onabort = () => reject(change.error);
        change.objectStore('chunks').put(chunks[0]);
      });
      return {
        algorithm: header.key.algorithm.name, extractable: header.key.extractable, exported,
        plaintext: chunks.some(chunk => 'pcm' in chunk), lengths: chunks.map(chunk => chunk.sealed.byteLength),
      };
    } finally { db.close(); }
  });
  expect(storage).toEqual({ algorithm: 'AES-GCM', extractable: false, exported: false,
    plaintext: false, lengths: [64000 + 16, 3202 + 16] });
  await page.reload();
  await page.getByRole('button', { name: 'Play recording', exact: true }).click();
  await expect(page.getByRole('alert')).toHaveText('Could not open the local recording.');
  await expect(page.getByRole('button', { name: 'Pause playback' })).toHaveCount(0);
});

test('reload exposes committed prefixes and a deleted recording stays deleted after a late flush', async ({ page }) => {
  await page.evaluate(async () => {
    const { MeetingAudioRecorder, listMeetingAudio, deleteMeetingAudio } = await import('/src/features/live/meetingAudio.ts');
    const settings = { id: 'old', startedAt: new Date().toISOString(), sampleRate: 16000 };
    const late = new MeetingAudioRecorder('remote:test', settings, 0, () => {});
    await deleteMeetingAudio('remote:test', 'old');
    late.append(new Uint8Array(200));
    await late.finish();
    if (late.available || (await listMeetingAudio('remote:test')).length) throw new Error('Deleted recording reappeared');
    await new Promise<void>(resolve => {
      const writer = new MeetingAudioRecorder('remote:test', { ...settings, id: 'partial' }, 0,
        state => { if (state.seconds >= 2) resolve(); });
      for (let i = 0; i < 21; i++) writer.append(new Uint8Array(3200));
      // Simulate process loss before the last 100 ms are sealed.
    });
  });
  await page.reload();
  await expect(page.getByTestId('meeting-audio-library')).toContainText('Partial recording');
  await expect(page.getByRole('slider')).toHaveAttribute('max', '32000');
});

test('a stalled writer preserves its bounded prefix and reports an incomplete recording', async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { MeetingAudioRecorder, listMeetingAudio } = await import('/src/features/live/meetingAudio.ts');
    let failed = false;
    const writer = new MeetingAudioRecorder('stall', { id: 'one', startedAt: new Date().toISOString(), sampleRate: 16000 },
      0, progress => { failed = progress.failed; });
    // No yield to IndexedDB while sending an entire minute.
    for (let n = 0; n < 600; n++) writer.append(new Uint8Array(3200));
    await writer.finish();
    const [item] = await listMeetingAudio('stall');
    return { failed, seconds: item.samples / item.sampleRate, finished: item.finished };
  });
  expect(result).toEqual({ failed: true, seconds: 10, finished: false });
});

test('a meeting without local audio waits for the last PCM acknowledgement before a single stop', async ({ page }) => {
  await page.evaluate(() => {
    // Supply a deterministic short frame only when the hook flushes the worklet.
    class TailWorklet extends GainNode {
      port = {
        onmessage: null as null | ((event: MessageEvent) => void),
        close() {},
        postMessage: (request: { type: string; requestId: number }) => {
          if (request.type !== 'flush') return;
          this.port.onmessage?.(new MessageEvent('message', { data: { type: 'pcm', buffer: new ArrayBuffer(222) } }));
          this.port.onmessage?.(new MessageEvent('message', { data: { type: 'flushed', requestId: request.requestId } }));
        },
      };
      constructor(context: AudioContext) { super(context); document.body.dataset.worklet = 'open'; }
    }
    Object.assign(window, { AudioWorkletNode: TailWorklet });
    const fixture = (window as any).meetingTest;
    fixture.onAudio = () => new Promise(resolve => { fixture.ack = resolve; });
  });
  await page.getByRole('button', { name: 'No archive' }).click();
  await expect(page.locator('body')).toHaveAttribute('data-worklet', 'open');
  await page.getByRole('button', { name: 'Stop' }).dblclick();
  const operations = () => page.evaluate(() => (window as any).meetingTest.operations);
  await expect.poll(operations).toEqual(['audio 222']);
  await page.evaluate(() => (window as any).meetingTest.ack());
  await expect.poll(operations).toEqual(['audio 222', 'stop']);
  await expect(page.getByTestId('phase')).toHaveText('stopped');
});

test('terminal archives recover older entries without reverting edits or replacing another record', async ({ page }) => {
  const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
  await click('No archive');
  await click('Edit notes');
  await click('Online');
  await expect(page.getByTestId('sequence')).toHaveText('1');
  await expect(page.getByTestId('revision')).toHaveText('3');
  await page.evaluate(() => (window as any).meetingTest.hostEnd());
  await expect(page.getByTestId('phase')).toHaveText('error');
  await expect(page.getByTestId('entries')).toHaveText('210');
  await expect(page.getByTestId('revision')).toHaveText('3');

  await click('No archive');
  await expect(page.getByTestId('phase')).toHaveText('listening');
  await page.evaluate(() => {
    const fixture = (window as any).meetingTest;
    fixture.onLoad = () => new Promise(resolve => { fixture.release = resolve; });
    fixture.hostEnd();
  });
  await expect(page.getByTestId('phase')).toHaveText('error');
  await click('Other record');
  await page.evaluate(() => (window as any).meetingTest.release());
  await expect.poll(() => page.evaluate(() => (window as any).meetingTest.operations.filter((op: string) => op === 'load').length)).toBe(2);
  await expect(page.getByTestId('id')).toHaveText('other');
  await expect(page.getByTestId('entries')).toHaveText('0');
});

test('stopping during a permission prompt releases a late track without cancelling the next meeting', async ({ page }) => {
  await page.evaluate(() => {
    const open = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    let first = true;
    navigator.mediaDevices.getUserMedia = async constraints => {
      if (!first) return open(constraints);
      first = false;
      const fixture = (window as any).meetingTest;
      await new Promise(resolve => { fixture.allow = resolve; });
      const stream = await open(constraints);
      fixture.lateTrack = stream.getAudioTracks()[0];
      return stream;
    };
  });
  const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
  await click('No archive');
  await page.waitForFunction(() => !!(window as any).meetingTest.allow);
  await click('Stop');
  await expect(page.getByTestId('phase')).toHaveText('stopped');
  await click('No archive');
  const sends = () => page.evaluate(() => Number(document.body.dataset.sends ?? 0));
  await expect.poll(sends).toBeGreaterThan(0);
  const before = await sends();
  await page.evaluate(() => (window as any).meetingTest.allow());
  await expect.poll(() => page.evaluate(() => (window as any).meetingTest.lateTrack?.readyState)).toBe('ended');
  await expect.poll(sends).toBeGreaterThan(before);
  await click('Stop');
  await expect(page.getByTestId('phase')).toHaveText('stopped');
  expect(await page.evaluate(() => (window as any).meetingTest.operations.filter((op: string) => op === 'stop').length)).toBe(2);
});

test('local recording needs no provider and stays local across pause, reconnect and playback', async ({ page }) => {
  const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
  await click('Offline');
  await click('Local recording');
  await expect(page.getByTestId('local-only')).toHaveText('true');
  await click('No archive');
  await click('Local recording');
  await expect.poll(() => page.evaluate(() => (window as any).meetingTest.track?.readyState)).toBe('live');
  await click('Mute');
  await expect.poll(() => page.evaluate(() => (window as any).meetingTest.track.enabled)).toBe(false);
  await click('Online');
  expect(await page.evaluate(() => (window as any).meetingTest.track.enabled)).toBe(false);
  await click('Unmute');
  await expect.poll(() => page.evaluate(() => (window as any).meetingTest.track.enabled)).toBe(true);
  await expect.poll(async () => JSON.parse(await page.getByTestId('audio-progress').innerText()).seconds).toBeGreaterThan(0);
  await click('Stop');
  await expect(page.getByTestId('local-only')).toHaveText('false');
  expect(await page.evaluate(() => (window as any).meetingTest.track.readyState)).toBe('ended');
  await expect(page.locator('body')).toHaveAttribute('data-opens', '1');
  await click('Play recording');
  await click('Pause playback');
  expect(await page.evaluate(() => (window as any).meetingTest.operations)).toEqual([]);
  expect(await page.evaluate(() => (window as any).meetingTest.cloudCalls)).toEqual([]);
  await page.reload();
  await expect(page.getByRole('button', { name: 'Play recording' })).toBeVisible();
  await expect(page.locator('body')).not.toHaveAttribute('data-opens', '1');
});

test('local storage failure stops the microphone and exposes the last committed audio', async ({ page }) => {
  const progress = async () => JSON.parse(await page.getByTestId('audio-progress').innerText());
  await page.getByRole('button', { name: 'Local recording' }).click();
  await expect.poll(async () => (await progress()).seconds).toBeGreaterThan(0);
  await page.evaluate(() => {
    const transaction = IDBDatabase.prototype.transaction;
    IDBDatabase.prototype.transaction = function (...args) {
      if (this.name === 'nexa.meetingAudio' && args[1] === 'readwrite') throw new DOMException('Full', 'QuotaExceededError');
      return transaction.apply(this, args);
    };
  });
  await expect(page.getByTestId('local-only')).toHaveText('false');
  expect((await progress()).error).toMatch(/Check storage/);
  expect(await page.evaluate(() => (window as any).meetingTest.track.readyState)).toBe('ended');
  await expect(page.getByTestId('meeting-audio-library')).toContainText('Partial recording');
  expect(await page.evaluate(() => (window as any).meetingTest.operations)).toEqual([]);
});

test('closing the phone meeting sheet keeps the microphone active until stop is confirmed', async ({page}) => {
  await page.setViewportSize({width:360,height:740});
  await page.goto('/e2e/fixtures/meeting-audio.html?phone');
  const workspace = page.getByTestId('live-workspace');
  await workspace.getByRole('button',{name:'Meeting assistant'}).click();
  await expect.poll(() => workspace.evaluate(node => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({path:'.artifacts/meeting-mobile-sheet.png'});
  await workspace.getByRole('button',{name:'Record on this device only'}).click();
  await expect(workspace.getByText(/Recordings on this device · 0:0[1-9]/)).toBeVisible();
  await page.getByRole('button',{name:'Close',exact:true}).click();
  const confirmation = page.getByRole('dialog',{name:'Stop capture'});
  await confirmation.getByRole('button',{name:'Cancel'}).click();
  await expect(confirmation).toBeHidden();
  expect(await page.evaluate(() => (window as any).meetingTest.track.readyState)).toBe('live');
  await page.keyboard.press('Escape');
  await confirmation.getByRole('button',{name:'Stop capture'}).click();
  await expect(workspace.getByTestId('meeting-audio-library')).toBeVisible();
  expect(await page.evaluate(() => (window as any).meetingTest.track.readyState)).toBe('ended');
});
