import type { Locator } from '@playwright/test';
import type { CustomThemeDefinition } from '../src/lib/themeProfile';

export const roseWaterTheme: CustomThemeDefinition = {
  version:2, id:'rose-water', name:'Rose water', baseTheme:'dark', mode:'dark',
  colors:{surface0:'#482136',textPrimary:'#ffe9e3',accent:'#dc8c99'}, effects:{surfaceOpacity:.6},
  typography:{}, motion:{}, brand:{}, content:{}, components:{}, background:{kind:'none'},
};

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
