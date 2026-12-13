import type { ImageAttachment } from "../types/conversation";

// Only the owning document holds the nonextractable key. A Web Lock distinguishes
// abandoned records from attachments still in use by another tab on this origin.
const dbName = "nexa-draft-attachments-v1";
const chunkSize = 1024 * 1024;
type Owner = { id: string; key: CryptoKey };
type Chunk = { iv: Uint8Array<ArrayBuffer>; cipher: ArrayBuffer };
let connection: Promise<IDBDatabase> | undefined;
let session: Promise<Owner> | undefined;
let writes = Promise.resolve();
const encoder = new TextEncoder();

function database() {
  return connection ??= new Promise<IDBDatabase>((resolve, reject) => {
    const request = indexedDB.open(dbName, 1);
    request.onupgradeneeded = () => {
      request.result.createObjectStore("sessions");
      request.result.createObjectStore("chunks");
    };
    request.onsuccess = () => {
      const db = request.result;
      db.onclose = db.onversionchange = () => { db.close(); connection = undefined; };
      resolve(db);
    };
    request.onerror = () => { connection = undefined; reject(request.error); };
  });
}

// Await the transaction commit, including deferred quota errors, before releasing a Blob.
async function records<T>(store: string, mode: IDBTransactionMode, run: (records: IDBObjectStore) => IDBRequest<T>) {
  const db = await database();
  return new Promise<T>((resolve, reject) => {
    const tx = db.transaction(store, mode);
    const request = run(tx.objectStore(store));
    tx.oncomplete = () => resolve(request.result);
    tx.onabort = () => reject(tx.error ?? request.error);
  });
}

function chunksOf(...prefix: string[]) {
  return IDBKeyRange.bound(prefix, [...prefix, []]);
}

async function collectClosedSessions() {
  const owners = await records("sessions", "readonly", store => store.getAllKeys());
  for (const owner of owners) {
    if (typeof owner !== "string") continue;
    await navigator.locks.request(dbName + owner, { ifAvailable: true }, async lock => {
      if (!lock) return;
      await records("chunks", "readwrite", store => store.delete(chunksOf(owner)));
      await records("sessions", "readwrite", store => store.delete(owner));
    }).catch(() => {});
  }
}

async function openSession() {
  const id = crypto.randomUUID();
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  return new Promise<Owner>((resolve, reject) => {
    void navigator.locks.request(dbName + id, async () => {
      await records("sessions", "readwrite", store => store.put(true, id));
      resolve({ id, key });
      // The browser releases the lock when this document is destroyed.
      await new Promise<void>(() => {});
    }).catch(reject);
  });
}

function storageAvailable() {
  return typeof indexedDB !== "undefined" && typeof navigator !== "undefined" && navigator.locks && globalThis.crypto?.subtle;
}

// Reclaim ciphertext after a reload, even when no further attachments are added.
if (storageAvailable()) void collectClosedSessions().catch(() => {});

let nextDraftFileId = 0;
export class DraftAttachment {
  readonly id = ++nextDraftFileId;
  readonly size: number;
  private original: Blob | null;
  private saved?: { owner: Owner; id: string };
  private disposed = false;

  constructor(blob: Blob, readonly originalName: string, readonly mediaType: string, readonly optimized = false) {
    this.size = blob.size;
    this.original = blob;
    // Serial writes keep background encryption to one working chunk across all drafts.
    writes = writes.then(() => this.park()).catch(() => {});
  }

  private async park() {
    if (this.disposed || !storageAvailable()) return;
    const owner = await (session ??= openSession().catch(error => { session = undefined; throw error; }));
    const source = this.original;
    if (!source) return;
    const id = crypto.randomUUID();
    try {
      for (let index = 0; index < Math.max(1, Math.ceil(source.size / chunkSize)); index++) {
        if (this.disposed) return;
        const plain = await source.slice(index * chunkSize, (index + 1) * chunkSize).arrayBuffer();
        const iv = crypto.getRandomValues(new Uint8Array(12));
        const cipher = await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: encoder.encode(id + "/" + index) }, owner.key, plain);
        await records("chunks", "readwrite", store => store.put({iv, cipher}, [owner.id, id, index]));
      }
      if (!this.disposed) {
        this.saved = {owner, id};
        this.original = null;
      }
    } finally {
      // A partial write or a full store leaves the original upload available.
      if (!this.saved) await records("chunks", "readwrite", store => store.delete(chunksOf(owner.id, id))).catch(() => {});
    }
  }

  async read(): Promise<Blob> {
    if (this.original) return this.original;
    if (!this.saved) throw new Error("The draft attachment was removed.");
    const { owner, id } = this.saved;
    const parts: Blob[] = [];
    for (let index = 0; index < Math.max(1, Math.ceil(this.size / chunkSize)); index++) {
      const chunk: Chunk | undefined = await records("chunks", "readonly", store => store.get([owner.id, id, index]));
      if (!chunk) throw new Error("The draft attachment is incomplete.");
      const plain = await crypto.subtle.decrypt({ name: "AES-GCM", iv: chunk.iv, additionalData: encoder.encode(id + "/" + index) }, owner.key, chunk.cipher);
      parts.push(new Blob([plain]));
    }
    return new Blob(parts, { type: this.mediaType });
  }

  async dataUrl(): Promise<string> {
    const blob = await this.read();
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result));
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(blob);
    });
  }

  dispose() {
    this.disposed = true;
    this.original = null;
    const saved = this.saved;
    this.saved = undefined;
    if (saved) void records("chunks", "readwrite", store => store.delete(chunksOf(saved.owner.id, saved.id))).catch(() => {});
  }
}

export function blobFromBase64(data: string, type: string) {
  const parts: Uint8Array<ArrayBuffer>[] = [];
  for (let offset = 0; offset < data.length; offset += 32768) {
    const binary = atob(data.slice(offset, offset + 32768));
    parts.push(Uint8Array.from(binary, char => char.charCodeAt(0)));
  }
  return new Blob(parts, { type });
}

export async function encodeDraftAttachments(attachments: readonly DraftAttachment[]) {
  const result: ImageAttachment[] = [];
  for (const attachment of attachments) {
    const url = await attachment.dataUrl();
    result.push({ originalName: attachment.originalName, mediaType: attachment.mediaType,
      base64Data: url.slice(url.indexOf(",") + 1) });
  }
  return result;
}
