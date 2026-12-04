import type { Locator } from '@playwright/test';

/** Average a patch between the header and the first impact on the rendered water. */
export function waterColor(dialog: Locator) {
  return dialog.locator('canvas').evaluate(canvas => {
    const sample = document.createElement('canvas');
    sample.width = sample.height = 1;
    const ctx = sample.getContext('2d')!;
    ctx.drawImage(canvas, canvas.width * .15, canvas.height * .21, 20, 20, 0, 0, 1, 1);
    return Array.from(ctx.getImageData(0, 0, 1, 1).data).slice(0, 3);
  });
}
