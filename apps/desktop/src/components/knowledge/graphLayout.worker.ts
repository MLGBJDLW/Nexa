import { computeLayout } from './graphLayout';

self.onmessage = (event: MessageEvent<Parameters<typeof computeLayout>>) => {
  self.postMessage(computeLayout(...event.data));
};
