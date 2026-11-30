import { expect, test } from '@playwright/test';
import JSZip from 'jszip';

test('reviewed evidence exports readable Markdown, Word and PowerPoint reports with source references', async ({
  page,
}) => {
  await page.addInitScript(() => {
    localStorage.setItem('nexa-locale', 'en');
    const summary = { id: 'review', title: 'November review' };
    const item = {
      reference: {
        sourceId: 'source-one',
        documentId: 'document-one',
        revision: 'revision-one',
        documentHash: 'document-hash',
        blockId: 'block-one',
        contentHash: 'content-hash',
        locator: { kind: 'pdf', page: 9 },
        status: 'current',
      },
      title: 'Field report',
      path: '/reports/field.pdf',
      content: 'Verified finding 演示\n![remote illustration](https://example.invalid/figure.png)',
      assessment: 'uncertain',
    };
    const reports: Record<string, number[]> = {};
    Object.assign(window, {
      reports,
      __TAURI_INTERNALS__: {
        transformCallback: () => 1,
        unregisterCallback: () => undefined,
        invoke: async (
          command: string,
          args: Record<string, unknown> | Uint8Array,
          options?: { headers?: Record<string, string> },
        ) => {
          if (command === 'get_wizard_state') return { completed: true };
          if (command === 'list_evidence_collections') return [summary];
          if (command === 'get_evidence_collection') return { summary, items: [item] };
          if (command === 'review_collection_evidence')
            item.assessment = String((args as Record<string, unknown>).assessment);
          if (command === 'save_evidence_report')
            reports[options!.headers!['x-nexa-format']] = Array.from(args as Uint8Array);
          if (command === 'plugin:event|listen') return 1;
          return null;
        },
      },
      __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => undefined },
    });
  });
  await page.goto('/playbooks');
  const assessment = page.getByRole('combobox', { name: 'Assessment' });
  await assessment.selectOption('supports');
  await expect(assessment).toHaveValue('supports');
  for (const format of ['md', 'docx', 'pptx']) {
    await page.getByRole('combobox', { name: 'Export report' }).selectOption(format);
    await page.getByRole('button', { name: 'Export report' }).click();
    const readReport = () =>
      page.evaluate(
        (key) => (window as Window & { reports?: Record<string, number[]> }).reports?.[key],
        format,
      );
    await expect.poll(async () => Boolean(await readReport())).toBe(true);
    const bytes = Buffer.from((await readReport())!);
    let content = bytes.toString('utf8');
    if (format === 'md') expect(content).toContain('!\\[remote illustration\\]');
    if (format !== 'md') {
      const archive = await JSZip.loadAsync(bytes);
      expect(archive.file('[Content_Types].xml')).toBeTruthy();
      const parts =
        format === 'docx'
          ? ['word/document.xml', 'word/endnotes.xml']
          : Object.keys(archive.files).filter((path) => /^ppt\/slides\/slide\d+\.xml$/.test(path));
      if (format === 'docx') {
        expect(await archive.file('word/document.xml')!.async('string')).toContain('w:endnoteReference');
      }
      content = (await Promise.all(parts.map((path) => archive.file(path)!.async('string')))).join('\n');
    }
    for (const expected of [
      'Verified finding 演示',
      'Supports',
      'References',
      'block-one',
      '/reports/field.pdf',
      'content-hash',
    ]) {
      expect(content).toContain(expected);
    }
  }
});
