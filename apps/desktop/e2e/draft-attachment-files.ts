import type { Page } from '@playwright/test';

export async function draftFileBytes(page: Page) {
  return page.evaluate(async () => {
    const opened = indexedDB.open('nexa-draft-attachments-v1');
    const db = await new Promise<IDBDatabase>((resolve, reject) => {
      opened.onsuccess = () => resolve(opened.result);
      opened.onerror = () => reject(opened.error);
    });
    try {
      const tx = db.transaction('chunks', 'readonly');
      const chunks = tx.objectStore('chunks');
      const keys = chunks.getAllKeys();
      const data = chunks.getAll();
      await new Promise<void>((resolve, reject) => { tx.oncomplete = () => resolve(); tx.onabort = () => reject(tx.error); });
      const files = new Map<string, {name: string; size: number; containsPlaintext: boolean}>();
      keys.result.forEach((key, i) => {
        const name = (key as string[])[1];
        const file = files.get(name) ?? {name, size: 0, containsPlaintext: false};
        file.size += data.result[i].iv.byteLength + data.result[i].cipher.byteLength;
        file.containsPlaintext ||= new TextDecoder().decode(data.result[i].cipher).includes('private-draft-notes');
        files.set(name, file);
      });
      return [...files.values()];
    } finally { db.close(); }
  });
}
