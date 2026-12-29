// What this browser signs in with is sealed by the core (`Lumenna::keep_accounts_with`) with a key kept
// here: wrapped by one of the browser's own that it never hands out, not even to this page, so that a
// copy of the browser's files says nothing. In the worker, before the store opens.

const DATABASE = "lumenna-accounts";
const WRAPPED = "wrapped";

interface Kept {
  wrapper: CryptoKey;
  nonce: Uint8Array<ArrayBuffer>;
  key: ArrayBuffer;
}

const algorithm = (nonce: Uint8Array<ArrayBuffer>) => ({ name: "AES-GCM", iv: nonce });

/** Runs `work` over what is kept, whose answer is given once all of it is kept. */
async function kept<T>(mode: IDBTransactionMode, work: (store: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const db = await new Promise<IDBDatabase>((done, failed) => {
    const opening = indexedDB.open(DATABASE, 1);
    opening.onupgradeneeded = () => opening.result.createObjectStore("keys");
    opening.onsuccess = () => done(opening.result);
    opening.onerror = () => failed(opening.error);
  });
  try {
    return await new Promise((done, failed) => {
      const all = db.transaction("keys", mode);
      const asked = work(all.objectStore("keys"));
      all.oncomplete = () => done(asked.result);
      // Not `onerror`, which comes before the transaction knows why it failed.
      all.onabort = () => failed(all.error);
    });
  } finally {
    db.close();
  }
}

/** The 32 bytes, the same each time in this browser: made the first time. */
export async function accountsKey(): Promise<Uint8Array<ArrayBuffer>> {
  const held = await kept<Kept | undefined>("readonly", (store) => store.get(WRAPPED));
  if (held) {
    return new Uint8Array(await crypto.subtle.decrypt(algorithm(held.nonce), held.wrapper, held.key));
  }
  const wrapper = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const nonce = crypto.getRandomValues(new Uint8Array(12));
  const key = crypto.getRandomValues(new Uint8Array(32));
  const made: Kept = { wrapper, nonce, key: await crypto.subtle.encrypt(algorithm(nonce), wrapper, key) };
  try {
    await kept("readwrite", (store) => store.add(made, WRAPPED));
    return key;
  } catch (error) {
    // Another tab, on another profile, made it meanwhile.
    if (error instanceof DOMException && error.name === "ConstraintError") return accountsKey();
    throw error;
  }
}
