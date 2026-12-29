// A small key-value store in IndexedDB. It can hold keys that cannot be exported, which other storage cannot.

const ready = new Promise<IDBDatabase>((resolve, reject) => {
  const open = indexedDB.open("aether", 1);
  open.onupgradeneeded = () => open.result.createObjectStore("kv");
  open.onsuccess = () => resolve(open.result);
  open.onerror = () => reject(open.error);
});

async function run<T>(mode: IDBTransactionMode, use: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const tx = (await ready).transaction("kv", mode, { durability: "strict" });
  const request = use(tx.objectStore("kv"));
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve(request.result);
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error);
  });
}

export const get = <T>(key: string) => run<T | undefined>("readonly", (s) => s.get(key));
export const put = (key: string, value: unknown) => run("readwrite", (s) => s.put(value, key));
export const remove = (key: string) => run("readwrite", (s) => s.delete(key));
