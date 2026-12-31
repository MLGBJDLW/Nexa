import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const target = join(root, 'target');

function run(args) {
  const result = spawnSync(process.execPath, args, {
    cwd: root,
    stdio: 'inherit',
    shell: false,
    windowsHide: true,
  });
  if (result.error) throw result.error;
  process.exitCode = result.status ?? 1;
  return result.status === 0;
}

// Keep concurrent local runs independent and remove only this run's output.
mkdirSync(target, { recursive: true });
const outDir = mkdtempSync(join(target, 'streaming-contracts-'));
try {
  // The 6.x compiler bridge checks and emits the contracts. The production
  // type-check uses the native 7.x compiler.
  if (run(['node_modules/typescript/bin/tsc6', '-p', 'tsconfig.streaming-tests.json', '--outDir', outDir])) {
    writeFileSync(join(outDir, 'package.json'), '{"type":"commonjs"}\n');
    // The native ESM catalog reader imports additional JSON outside tsc's graph.
    const shared = join(root, '..', '..', 'shared');
    for (const name of readdirSync(shared)) {
      if (!name.endsWith('provider-presets.json') && !['chat-model-ids.mjs', 'dedicated-model-ids.mjs', 'duplex-models.mjs', 'dedicated-model-id-patterns.json'].includes(name)) continue;
      const output = join(outDir, 'shared', name);
      if (!existsSync(output)) copyFileSync(join(shared, name), output);
    }
    // Enumerate source files so missing compiler output fails the run. Each
    // test gets a fresh Node process, including those that change browser globals.
    const compiled = readdirSync(join(root, 'tests'), { recursive: true })
      .filter(name => name.endsWith('.test.ts')).sort()
      .map(name => join(outDir, 'apps', 'desktop', 'tests', name.replace(/\.ts$/, '.js')));
    if (!compiled.length) throw new Error('No desktop contract tests found');
    const workers = Math.min(4, availableParallelism());
    run(['--test', `--test-concurrency=${workers}`, ...compiled, ...process.argv.slice(2)]);
  }
} finally {
  rmSync(outDir, { recursive: true, force: true, maxRetries: 2 });
}
