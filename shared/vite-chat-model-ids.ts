import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import dedicatedIds from './dedicated-model-ids.mjs';

// Run the same ID classifier used by the audit at build time. A static import
// also lets Vite invalidate the config on changes to its source catalogs.
export function chatModelIds() {
  const classifier = fileURLToPath(new URL('./chat-model-ids.mjs', import.meta.url)).replace(/\\/g, '/');
  const catalog = fileURLToPath(new URL('./provider-presets.json', import.meta.url));
  const index = '\0nexa:dedicated-model-ids';
  const lazyCatalog = '\0nexa:provider-presets';
  let packaged = false;
  return {
    name: 'nexa:chat-model-ids',
    enforce: 'pre' as const,
    configResolved(config: { command: string }) {
      packaged = config.command === 'build';
    },
    resolveId(source: string, importer?: string) {
      if (source === './dedicated-model-ids.mjs' && importer?.replace(/\\/g, '/') === classifier) return index;
      if (packaged && source.endsWith('/provider-presets.json') && importer?.replace(/\\/g, '/').endsWith('/src/lib/providerPresets.ts')) {
        return lazyCatalog;
      }
    },
    async load(this: { addWatchFile(file: string): void }, id: string) {
      if (id === index) return 'export default new Set(' + JSON.stringify([...dedicatedIds]) + ');';
      if (id === lazyCatalog) {
        this.addWatchFile(catalog);
        const presets: { models: unknown[] }[] = JSON.parse(await readFile(catalog, 'utf8'));
        // The browser can defer parsing each function body until its provider
        // is selected. Keep one synchronous, stable array per endpoint.
        const entries = presets.map(preset =>
          'preset(' + JSON.stringify({ ...preset, models: null }) + ', () => ' + JSON.stringify(preset.models) + ')');
        return 'function preset(meta, read) { let rows; return { ...meta, get models() { return rows ??= read() } } }\n'
          + 'export default [' + entries.join(',\n') + '];';
      }
    },
  };
}
