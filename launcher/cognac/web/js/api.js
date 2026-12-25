// Cognac Launcher — talking to the local server (owner: FOUNDATION).
// Pages get `api` as ctx.api and never call fetch themselves: every request goes to this page's own origin with the
// token the server wrote into the page for this run.
//
//     const data = await api.get("/api/config/options");              -> the "data" of {"ok": true, "data": ...}
//     const data = await api.get("/api/library/saves", { sort: "new" });   (the query: null and undefined are left out)
//     const data = await api.post("/api/runner/start", { profile: "balanced" });
//     api.media("/media/library/screenshot", { i: 3 })                -> a URL for <img src> (the cookie carries the token)
//
// A request that fails throws ApiError: .message is the server's own Russian text ({"ok": false, "message": ...}),
// .status the HTTP status (0 when the launcher did not answer at all), .details what the handler added.

import { t } from "./i18n.js";

const meta = document.querySelector('meta[name="cognac-token"]');
const TOKEN = meta ? meta.getAttribute("content") || "" : "";

export class ApiError extends Error {
  constructor(message, status = 0, details = null) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.details = details || {};
  }
}

function resolve(path, query) {
  const text = String(path);
  const url = new URL(text.startsWith("/") ? text : `/api/${text}`, window.location.origin);
  if (url.origin !== window.location.origin) {
    throw new ApiError(t("Request not sent: the launcher only talks to itself."));
  }
  for (const [key, value] of Object.entries(query || {})) {
    if (value !== null && value !== undefined) {
      url.searchParams.set(key, String(value));
    }
  }
  return url;
}

async function request(method, path, payload, options = {}) {
  const url = resolve(path, method === "GET" ? payload : null);
  const init = {
    method,
    headers: { "X-Cognac-Token": TOKEN },
    cache: "no-store",
    credentials: "same-origin",
    redirect: "error",
    signal: options.signal,
  };
  if (method !== "GET") {
    init.headers["Content-Type"] = "application/json";
    init.body = JSON.stringify(payload === null || payload === undefined ? {} : payload);
  }
  let response;
  try {
    response = await fetch(url, init);
  } catch (err) {
    if (err && err.name === "AbortError") {
      const aborted = new ApiError(t("Request cancelled."));
      aborted.aborted = true;
      throw aborted;
    }
    throw new ApiError(t("The launcher is not responding. If its console window was closed, run CognacLauncher.bat again."));
  }
  let envelope = null;
  try {
    envelope = await response.json();
  } catch {
    envelope = null;
  }
  if (!envelope || typeof envelope !== "object" || typeof envelope.ok !== "boolean") {
    throw new ApiError(t`The launcher answered in an unexpected way (HTTP ${response.status}).`, response.status);
  }
  if (!envelope.ok) {
    throw new ApiError(envelope.message || t`Request failed (HTTP ${response.status}).`, response.status,
      envelope.details);
  }
  return envelope.data;
}

export const api = {
  /** GET: `query` becomes the query string; the handler gets it as a dict of text. Returns the answer's data. */
  get(path, query, options) {
    return request("GET", path, query, options);
  },

  /** POST: `body` is sent as JSON (an object, 64 KiB at the most). Returns the answer's data. */
  post(path, body, options) {
    return request("POST", path, body, options);
  },

  /** The address of something a module serves under /media/<module>/ (a picture, a file to save): for <img src>
   *  and <a href download>. The cookie set with the page carries the token there. */
  media(path, query) {
    const url = resolve(path, query);
    return url.pathname + url.search;
  },

  /** Whether a launcher answers at this address at all (asked without the token: after a restart it is another). */
  async alive() {
    try {
      const response = await fetch("/hello", { cache: "no-store", credentials: "same-origin" });
      const envelope = await response.json();
      return Boolean(envelope && envelope.ok && envelope.data && envelope.data.app === "cognac-launcher");
    } catch {
      return false;
    }
  },
};

/**
 * The one stream of server-sent events of this page. handlers: event({topic, data, seq}) for each event,
 * open() when the stream is (again) connected, down() when it broke. The browser reconnects by itself; when the
 * server refuses the stream for good (the cookie is of another run) down("refused") is called once.
 */
export function connectEvents(handlers) {
  if(window.cognacDesktop){
    const unsubscribe=window.cognacDesktop.subscribe(event=>handlers.event?.(event));
    queueMicrotask(()=>handlers.open?.());
    return {close:unsubscribe,reopen:()=>handlers.open?.()};
  }
  let source = null;
  let closed = false;

  function open() {
    if (closed) {
      return;
    }
    source = new EventSource("/api/events");
    source.onopen = () => handlers.open && handlers.open();
    source.onmessage = (message) => {
      let event;
      try {
        event = JSON.parse(message.data);
      } catch {
        return;
      }
      if (event && typeof event.topic === "string" && handlers.event) {
        handlers.event(event);
      }
    };
    source.onerror = () => {
      const refused = source.readyState === EventSource.CLOSED;
      if (handlers.down) {
        handlers.down(refused ? "refused" : "lost");
      }
    };
  }

  open();
  return {
    /** Opens the stream anew (after down("refused"), once the launcher answers again). */
    reopen() {
      if (source) {
        source.close();
      }
      open();
    },
    close() {
      closed = true;
      if (source) {
        source.close();
      }
    },
  };
}

export default api;
