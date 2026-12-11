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
  await expect(page.getByRole('button', { name: 'Play recording' })).toBeVisible();
  await click('Delete recording');
  await click('Delete');
  await expect(page.getByTestId('meeting-audio-library')).toHaveCount(0);
  await page.reload();
  await expect(page.getByRole('button', { name: 'Archive', exact: true })).toBeVisible();
  await expect(page.getByTestId('meeting-audio-library')).toHaveCount(0);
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

test('PCM chunks retain exact samples and map wall time through a muted interval', async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { MeetingAudioRecorder, listMeetingAudio, meetingAudioSample, readMeetingChunk, deleteMeetingAudio } =
      await import('/src/features/live/meetingAudio.ts');
    const session = { id: 'one', startedAt: new Date().toISOString(), sampleRate: 16000 };
    for (const host of ['a', 'b']) {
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
    const [item] = await listMeetingAudio('b');
    return {
      removed: await listMeetingAudio('a'), samples: item.samples, gaps: item.gaps, finished: item.finished,
      pause: await meetingAudioSample(item, 3500), resumed: await meetingAudioSample(item, 5050),
      first: (await readMeetingChunk(item, 0)).pcm[0], tail: (await readMeetingChunk(item, 33600)).pcm.at(-1),
    };
  });
  expect(result).toEqual({ removed: [], samples: 33601, gaps: 1, finished: true, pause: 32000, resumed: 32800, first: 1, tail: 99 });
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
