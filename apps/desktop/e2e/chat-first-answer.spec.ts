import { expect, test } from '@playwright/test';

declare global {
  interface Window {
    replyFixture: {
      mode(mode: string): void;
      reset(): void;
      render(content: string, liveAnswer: boolean, isStreaming?: boolean, partial?: boolean): string;
    };
  }
}

test('live reply paints the first released batch synchronously and keeps later pacing and resets', async ({ page }) => {
  await page.goto('/e2e/fixtures/chat-first-answer.html');
  await page.locator('#ready').waitFor({ state: 'attached' });
  for (const mode of ['balanced', 'chunked', 'smooth']) {
    const values = await page.evaluate(mode => {
      const fixture = window.replyFixture;
      fixture.mode(mode);
      fixture.reset();
      const other = fixture.render('Non-answer stream', false);
      fixture.reset();
      const partial = fixture.render('Partial history', true, true, true);
      fixture.reset();
      const large = fixture.render('a'.repeat(16_384), true);
      fixture.reset();
      const first = fixture.render('第一段 **Markdown** 🙂', true);
      const later = fixture.render('第一段 **Markdown** 🙂 later', true);
      const corrected = fixture.render('Changed', true);
      fixture.reset();
      fixture.render('   ', true);
      const afterBlank = fixture.render('   Visible', true);
      fixture.render('   Visible pending', true);
      const final = fixture.render('Final ✅', true, false);
      return { other, partial, large, first, later, corrected, afterBlank, final };
    }, mode);
    expect(values).toEqual({ other: '', partial: '', large: '', first: '第一段 Markdown 🙂',
      later: '第一段 Markdown 🙂', corrected: 'Changed', afterBlank: 'Visible', final: 'Final ✅' });
    await page.waitForTimeout(260);
    await expect(page.getByTestId('chat-markdown-document')).toHaveText('Final ✅');
  }
});

test('first answer after whitespace notifies immediately without trimming Markdown or exposing thinking', async ({ page }) => {
  await page.goto('/e2e/fixtures/chat-first-answer.html');
  const result = await page.evaluate(async () => {
    const { streamStore } = await import('/src/lib/streamStore.ts');
    const id = 'whitespace-stream';
    streamStore.startStream(id);
    const shown: string[] = [];
    const dispose = streamStore.subscribe((changed: string) => {
      if (changed === id) shown.push(streamStore.getStream(id)?.streamText ?? '');
    });
    function delta(channel: string, delta: string, offset: number, eventSeq: number) {
      streamStore.dispatch(id, { runEvent: {
        version: 2, runId: 'r', turnId: 't', kind: 'outputDelta', eventSeq, phase: 'responding',
        label: 'Text', status: 'running', visibility: 'user', persistence: 'durable',
        displayKind: 'output', importance: 'normal', payload: { blockId: channel, channel, offset, delta },
        createdAt: new Date().toISOString(),
      } });
    }
    delta('thinking', 'Private reasoning', 0, 1);
    delta('answer', '\n\u3000    ', 0, 2);
    delta('answer', '正文', 8, 3);
    const first = shown.at(-1);
    delta('answer', ' 🙂', 14, 4);
    const beforeFrame = shown.at(-1);
    await new Promise(requestAnimationFrame);
    dispose();
    streamStore.clearStream(id);
    return { first, beforeFrame, final: shown.at(-1), leaked: shown.some(text => text.includes('Private')) };
  });
  expect(result).toEqual({ first: '\n\u3000    正文', beforeFrame: '\n\u3000    正文', final: '\n\u3000    正文 🙂', leaked: false });
});

// Explicit local benchmark. Compare identical, already released Markdown text
// through the paced path and the live answer path, alternating order per pair.
test('paired first answer display timing', async ({ page }) => {
  test.skip(process.env.NEXA_PAINT_PROBE !== '1', 'manual local timing probe');
  test.setTimeout(120_000);
  await page.goto('/e2e/fixtures/chat-first-answer.html');
  await page.locator('#ready').waitFor({ state: 'attached' });
  const rows = await page.evaluate(async () => {
    const fixture = window.replyFixture;
    const animate = () => new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
    const sample = async (eager: boolean, content: string) => {
      fixture.reset();
      await animate();
      const start = performance.now();
      fixture.render(content, eager);
      const node = document.querySelector<HTMLElement>('[data-testid="chat-markdown-document"]')!;
      while (!node.textContent?.trim() || !node.offsetHeight || !node.checkVisibility()) {
        if (performance.now() - start > 2000) throw new Error('No answer appeared');
        await animate();
      }
      await animate();
      const ms = performance.now() - start;
      if (fixture.render(content, eager, false) !== content) throw new Error('Final answer changed');
      return ms;
    };
    const results = [];
    for (const mode of ['balanced', 'chunked', 'smooth']) {
      fixture.mode(mode);
      for (const live of [false, true]) await sample(live, 'Warm up');
      for (let i = 0; i < 30; i++) {
        const content = i % 2 ? '答案是四十七。' : 'The answer is 47.';
        const first = i % 4 === 1 || i % 4 === 2;
        const a = await sample(first, content);
        const b = await sample(!first, content);
        results.push({ mode, pair: i + 1, before: first ? b : a, after: first ? a : b });
      }
    }
    return results;
  });
  console.log('NEXA_PAINT_PAIRS', JSON.stringify(rows));
  expect(rows).toHaveLength(90);
});
