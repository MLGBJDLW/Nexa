import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';

export default async function startVite() {
  const explicitPort = process.env.NEXA_PLAYWRIGHT_PORT ?? process.env.PORT;
  const port = explicitPort === undefined ? 4173 : Number(explicitPort);
  if (!Number.isInteger(port) || port < 1 || port > 65535) throw new Error('Choose a test server port from 1 to 65535.');
  const server = await createServer({
    root: fileURLToPath(new URL('..', import.meta.url)),
    mode: 'e2e',
    logLevel: 'warn',
    cacheDir: 'node_modules/.vite-e2e',
    optimizeDeps: { entries: ['index.html', 'phone.html', 'e2e/fixtures/*.html'] },
    server: { host: '127.0.0.1', port, strictPort: explicitPort !== undefined, hmr: false },
  });
  await server.listen();
  // Each run owns its server until its workers finish, even when another suite is running.
  process.env.PLAYWRIGHT_TEST_BASE_URL = server.resolvedUrls!.local[0];
  return () => server.close();
}
