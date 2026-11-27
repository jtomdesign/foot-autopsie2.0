// Thin fetch wrapper for the Rust backend (same-origin /api).
// Cookies carry the session — always send credentials.

export class ApiError extends Error {
  constructor(message, status) {
    super(message);
    this.status = status;
  }
}

async function request(path, { method = "GET", body, headers = {}, raw = false } = {}) {
  const res = await fetch(path, {
    method,
    credentials: "include",
    headers: {
      ...(body !== undefined ? { "Content-Type": "application/json" } : {}),
      ...headers,
    },
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  if (raw) return res;
  let json = null;
  try {
    json = await res.json();
  } catch {
    /* non-JSON response */
  }
  if (!res.ok) {
    throw new ApiError(json?.error || json?.message || `Erreur ${res.status}`, res.status);
  }
  return json;
}

export const api = {
  get: (path, opts) => request(path, opts),
  post: (path, body, opts) => request(path, { ...opts, method: "POST", body }),
  put: (path, body, opts) => request(path, { ...opts, method: "PUT", body }),
  patch: (path, body, opts) => request(path, { ...opts, method: "PATCH", body }),
  delete: (path, opts) => request(path, { ...opts, method: "DELETE" }),
  /** Multipart upload (staff). Returns { url, key }. */
  upload: async file => {
    const fd = new FormData();
    fd.append("file", file);
    const res = await fetch("/api/uploads", {
      method: "POST",
      credentials: "include",
      body: fd,
    });
    const json = await res.json().catch(() => null);
    if (!res.ok) throw new ApiError(json?.error || "Échec de l'envoi", res.status);
    return json;
  },
  raw: (path, opts) => request(path, { ...opts, raw: true }),
};
