import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';

export default async function startVite() {
  const server = await createServer({
    root: fileURLToPath(new URL('..', import.meta.url)),
    mode: 'e2e',
    logLevel: 'warn',
    cacheDir: 'node_modules/.vite-e2e',
    optimizeDeps: { entries: ['index.html', 'phone.html', 'e2e/fixtures/*.html'] },
    server: { host: '127.0.0.1', port: 4173, strictPort: false, hmr: false },
  });
  await server.listen();
  // Each run owns its server until its workers finish, even when another suite is running.
  process.env.PLAYWRIGHT_TEST_BASE_URL = server.resolvedUrls!.local[0];
  return () => server.close();
}
