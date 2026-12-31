import { defineConfig, normalizePath, type Plugin } from "vite";
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { fontsourceAssets } from './scripts/fontsource-assets.mjs';

const host = process.env.TAURI_DEV_HOST;

// Chat discovery only checks IDs and aliases. Loading the complete video,
// image and decision contracts here would pull them into both startup bundles.
// Use a query on the physical file so Vite also reloads it on catalog edits.
function chatModelIds(): Plugin {
  const classifier = normalizePath(fileURLToPath(new URL('../../shared/chat-model-ids.mjs', import.meta.url)));
  const directory = classifier.slice(0, classifier.lastIndexOf('/') + 1);
  const inventory = /^(image|embedding|system-one|video)-provider-presets\.json$/;
  const suffix = '?nexa-chat-ids';
  return {
    name: 'nexa:chat-model-ids',
    enforce: 'pre',
    resolveId(source, importer) {
      // Both app shells already use the speech catalogs for playback and dictation.
      if (importer !== classifier || !source.startsWith('./') || !inventory.test(source.slice(2))) return;
      return directory + source.slice(2) + suffix;
    },
    async load(id) {
      if (!id.endsWith(suffix)) return;
      const file = normalizePath(id.slice(0, -suffix.length));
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

function manualChunks(id: string) {
  if (!id.includes("node_modules")) return undefined;
  if (/[\\/]node_modules[\\/](react|react-dom|scheduler)[\\/]/.test(id)) {
    return "vendor-react";
  }
  if (id.includes("framer-motion")) {
    return "vendor-motion";
  }
  if (id.includes("lucide-react") || id.includes("react-icons")) {
    return "vendor-icons";
  }
  if (id.includes("@tauri-apps")) {
    return "vendor-tauri";
  }
  // Let Rollup split Markdown by its actual consumers. Startup speech metadata
  // uses the small AST parser; grouping all Markdown dependencies together also
  // loads React rendering, HTML sanitization and math before a chat is opened.
  if (id.includes("@dnd-kit") || id.includes("cmdk")) {
    return "vendor-interactions";
  }
  return undefined;
}

export default defineConfig(async ({ command }) => ({
  plugins: [chatModelIds(), fontsourceAssets(), react(), tailwindcss()],

  // Let the production minifier emit object literals without a second
  // layer of JSON escaping. Dev keeps Vite's fast JSON/HMR transform.
  json: { stringify: command === 'build' ? false : 'auto' },

  clearScreen: false,

  build: {
    chunkSizeWarningLimit: 650,
    rollupOptions: {
      input: { main: 'index.html', remote: 'phone.html' },
      output: {
        manualChunks,
      },
    },
  },

  server: {
    port: 5173,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
}));
