export type PendingRecordView = {
  sys_id: string;
  data: Record<string, unknown>;
  sys_created_on: string;
  sys_created_by: string | null;
  sys_updated_on: string;
  sys_updated_by: string | null;
  sys_mod_count: number;
  is_pending?: boolean;
  is_local_only?: boolean;
};

export type PendingMutation = {
  id: string;
  endpoint: string;
  userId: string;
  method: "POST" | "PATCH" | "DELETE";
  path: string;
  body: string;
  contentType: string;
  createdAt: number;
  localRecord: PendingRecordView | null;
  lastError: string | null;
  attemptCount?: number;
  lastAttemptAt?: number | null;
  nextAttemptAt?: number | null;
};

type CachedResponse = {
  key: string;
  endpoint: string;
  userId: string;
  path: string;
  body: string;
  savedAt: number;
};

const DATABASE_NAME = "global-eod-incident-system-browser";
const DATABASE_VERSION = 1;
const RESPONSE_STORE = "responses";
const MUTATION_STORE = "mutations";

let databasePromise: Promise<IDBDatabase> | null = null;

function openDatabase(): Promise<IDBDatabase> {
  if (!("indexedDB" in window)) {
    return Promise.reject(new Error("This browser does not support persistent offline storage."));
  }
  if (databasePromise) return databasePromise;

  databasePromise = new Promise((resolve, reject) => {
    const request = window.indexedDB.open(DATABASE_NAME, DATABASE_VERSION);
    request.onupgradeneeded = () => {
      const database = request.result;
      if (!database.objectStoreNames.contains(RESPONSE_STORE)) {
        database.createObjectStore(RESPONSE_STORE, { keyPath: "key" });
      }
      if (!database.objectStoreNames.contains(MUTATION_STORE)) {
        const store = database.createObjectStore(MUTATION_STORE, { keyPath: "id" });
        store.createIndex("scope", ["endpoint", "userId"], { unique: false });
      }
    };
    request.onsuccess = () => {
      request.result.onversionchange = () => {
        request.result.close();
        databasePromise = null;
      };
      resolve(request.result);
    };
    request.onerror = () => {
      databasePromise = null;
      reject(request.error ?? new Error("Could not open browser offline storage."));
    };
    request.onblocked = () => {
      databasePromise = null;
      reject(new Error("Browser offline storage is blocked by another open app version."));
    };
  });
  return databasePromise;
}

function transactionComplete(transaction: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    transaction.oncomplete = () => resolve();
    transaction.onabort = () => reject(transaction.error ?? new Error("Browser storage transaction was aborted."));
    transaction.onerror = () => reject(transaction.error ?? new Error("Browser storage transaction failed."));
  });
}

function responseKey(endpoint: string, userId: string, path: string): string {
  return JSON.stringify([endpoint, userId, path]);
}

export async function cacheResponse(
  endpoint: string,
  userId: string,
  path: string,
  body: string,
): Promise<void> {
  const database = await openDatabase();
  const transaction = database.transaction(RESPONSE_STORE, "readwrite");
  const completed = transactionComplete(transaction);
  transaction.objectStore(RESPONSE_STORE).put({
    key: responseKey(endpoint, userId, path),
    endpoint,
    userId,
    path,
    body,
    savedAt: Date.now(),
  } satisfies CachedResponse);
  await completed;
}

export async function readCachedResponse<T>(
  endpoint: string,
  userId: string,
  path: string,
): Promise<T | undefined> {
  const database = await openDatabase();
  const transaction = database.transaction(RESPONSE_STORE, "readonly");
  const completed = transactionComplete(transaction);
  const request = transaction.objectStore(RESPONSE_STORE).get(responseKey(endpoint, userId, path));
  const entryResult = new Promise<CachedResponse | undefined>((resolve, reject) => {
    request.onsuccess = () => resolve(request.result as CachedResponse | undefined);
    request.onerror = () => reject(request.error ?? new Error("Could not read the saved offline snapshot."));
  });
  const [entry] = await Promise.all([entryResult, completed]);
  if (!entry) return undefined;
  try {
    return JSON.parse(entry.body) as T;
  } catch (reason) {
    throw new Error(`The saved offline snapshot is invalid: ${reason instanceof Error ? reason.message : String(reason)}`);
  }
}

export async function addPendingMutation(mutation: PendingMutation): Promise<void> {
  const database = await openDatabase();
  const transaction = database.transaction(MUTATION_STORE, "readwrite");
  const completed = transactionComplete(transaction);
  transaction.objectStore(MUTATION_STORE).add(mutation);
  await completed;
}

export async function listPendingMutations(
  endpoint: string,
  userId: string,
): Promise<PendingMutation[]> {
  const database = await openDatabase();
  const transaction = database.transaction(MUTATION_STORE, "readonly");
  const completed = transactionComplete(transaction);
  const request = transaction.objectStore(MUTATION_STORE).index("scope").getAll([endpoint, userId]);
  const mutationsResult = new Promise<PendingMutation[]>((resolve, reject) => {
    request.onsuccess = () => resolve(request.result as PendingMutation[]);
    request.onerror = () => reject(request.error ?? new Error("Could not read the pending offline writes."));
  });
  const [mutations] = await Promise.all([mutationsResult, completed]);
  return mutations.sort((left, right) => left.createdAt - right.createdAt);
}

export async function countPendingMutationsForEndpoint(endpoint: string): Promise<number> {
  const database = await openDatabase();
  const transaction = database.transaction(MUTATION_STORE, "readonly");
  const completed = transactionComplete(transaction);
  const request = transaction.objectStore(MUTATION_STORE).getAll();
  const mutationsResult = new Promise<PendingMutation[]>((resolve, reject) => {
    request.onsuccess = () => resolve(request.result as PendingMutation[]);
    request.onerror = () => reject(request.error ?? new Error("Could not read the pending offline writes."));
  });
  const [mutations] = await Promise.all([mutationsResult, completed]);
  return mutations.filter((mutation) => mutation.endpoint === endpoint).length;
}

export async function removePendingMutation(id: string): Promise<void> {
  const database = await openDatabase();
  const transaction = database.transaction(MUTATION_STORE, "readwrite");
  const completed = transactionComplete(transaction);
  transaction.objectStore(MUTATION_STORE).delete(id);
  await completed;
}

export async function updatePendingMutationError(id: string, error: string): Promise<void> {
  const database = await openDatabase();
  const transaction = database.transaction(MUTATION_STORE, "readwrite");
  const completed = transactionComplete(transaction);
  const store = transaction.objectStore(MUTATION_STORE);
  const request = store.get(id);
  request.onsuccess = () => {
    const mutation = request.result as PendingMutation | undefined;
    if (mutation) {
      const attemptCount = (mutation.attemptCount ?? 0) + 1;
      const delayMilliseconds = Math.min(30_000 * (2 ** Math.min(attemptCount - 1, 4)), 480_000);
      const now = Date.now();
      store.put({
        ...mutation,
        lastError: error,
        attemptCount,
        lastAttemptAt: now,
        nextAttemptAt: now + delayMilliseconds,
      });
    }
  };
  request.onerror = () => transaction.abort();
  await completed;
}
