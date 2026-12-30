/**
 * Fetches a pinned third-party file and checks its SHA-256 before anything uses it. Checked files are kept in the
 * browser's cache storage under their pinned URL, so a second visit downloads nothing. Only GET requests are made,
 * and none carries anything but the URL.
 */

const CACHE_NAME = "symlab-shruti-lab-v1";

/** @param {ArrayBuffer} bytes */
async function sha256Hex(bytes) {
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

async function openCache() {
  try {
    return await caches.open(CACHE_NAME);
  } catch {
    return undefined; // Cache storage can be switched off; then every visit downloads again.
  }
}

/** Reads a response body, reporting progress as bytes arrive. */
async function readWithProgress(response, file, onProgress) {
  const total = Number(response.headers.get("content-length")) || file.size || 0;
  if (!response.body) return response.arrayBuffer();
  const reader = response.body.getReader();
  const chunks = [];
  let loaded = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    chunks.push(value);
    loaded += value.byteLength;
    onProgress?.(loaded, total);
  }
  const bytes = new Uint8Array(loaded);
  let at = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, at);
    at += chunk.byteLength;
  }
  return bytes.buffer;
}

/**
 * The file's bytes, checked.
 * @param {{url: string, sha256: string, size?: number}} file
 * @param {(loaded: number, total: number) => void} [onProgress]
 * @returns {Promise<ArrayBuffer>}
 */
export async function fetchPinned(file, onProgress) {
  const cache = await openCache();
  const kept = await cache?.match(file.url);
  if (kept) {
    const bytes = await kept.arrayBuffer();
    if ((await sha256Hex(bytes)) === file.sha256) {
      onProgress?.(bytes.byteLength, bytes.byteLength);
      return bytes;
    }
    await cache?.delete(file.url);
  }
  const name = file.url.split("/").at(-1);
  let response;
  try {
    response = await fetch(file.url, { credentials: "omit", referrerPolicy: "no-referrer" });
  } catch {
    throw new Error(`The file ${name} could not be downloaded: the connection failed or was blocked.`);
  }
  if (!response.ok) throw new Error(`The file ${name} could not be downloaded: its server answered ${response.status}.`);
  const bytes = await readWithProgress(response, file, onProgress);
  const found = await sha256Hex(bytes);
  if (found !== file.sha256) {
    throw new Error(`The file ${name} is not the pinned one (SHA-256 ${found.slice(0, 12)}…), so it was not used.`);
  }
  await cache?.put(file.url, new Response(bytes)).catch(() => undefined);
  return bytes;
}

/** Forgets every kept file. */
export async function forgetPinned() {
  try {
    await caches.delete(CACHE_NAME);
  } catch {
    // Nothing kept.
  }
}
