import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';

// Chat discovery only checks IDs and aliases. Loading the complete video,
// image and decision contracts here would pull them into both startup bundles.
// Use a query on the physical file so Vite also reloads it on catalog edits.
export function chatModelIds() {
  const classifier = fileURLToPath(new URL('./chat-model-ids.mjs', import.meta.url)).replace(/\\/g, '/');
  const directory = classifier.slice(0, classifier.lastIndexOf('/') + 1);
  const inventory = /^(image|embedding|system-one|video)-provider-presets\.json$/;
  const suffix = '?nexa-chat-ids';
  return {
    name: 'nexa:chat-model-ids',
    enforce: 'pre' as const,
    resolveId(source: string, importer?: string) {
      // Both app shells already use the speech catalogs for playback and dictation.
      if (!source.startsWith('./') || !inventory.test(source.slice(2)) || importer?.replace(/\\/g, '/') !== classifier) return;
      return directory + source.slice(2) + suffix;
    },
    async load(this: { addWatchFile(file: string): void }, id: string) {
      if (!id.endsWith(suffix)) return;
      const file = id.slice(0, -suffix.length);
      if (!file.startsWith(directory) || !inventory.test(file.slice(directory.length))) return;
      this.addWatchFile(file);
      type Row = { id?: string; modelId?: string; aliases?: string[] };
      const presets: { models: Row[] }[] = JSON.parse(await readFile(file, 'utf8'));
      return JSON.stringify(presets.map(preset => ({
        models: preset.models.map(row => ({ id: row.id ?? row.modelId, aliases: row.aliases })),
      })));
    },
  };
}
