import { api } from "./api";

// Paths that never count as public content views.
const SKIP = /^\/(dashboard|compte|mon-espace|notifications|recherche|api|404)/;

let sessionId = null;
const getSessionId = () => {
  if (sessionId) return sessionId;
  try {
    sessionId =
      localStorage.getItem("fa-sid") ||
      crypto.randomUUID();
    localStorage.setItem("fa-sid", sessionId);
  } catch {
    sessionId = crypto.randomUUID();
  }
  return sessionId;
};

/**
 * Log a page view. Fire-and-forget — silently ignores failures.
 */
// Only count real visits on the production domain — localhost, preview
// deploys and automation must not pollute the stats.
const isProdHost = () => {
  const host = window.location.hostname;
  return host === "footautopsie.com" || host === "www.footautopsie.com";
};

const isBot = () =>
  navigator.webdriver ||
  /bot|crawl|spider|slurp|headless|pingdom|uptime|lighthouse/i.test(
    navigator.userAgent || "",
  );

const referrerHost = () => {
  try {
    if (!document.referrer) return null;
    const host = new URL(document.referrer).hostname;
    // Internal navigation shows up as our own domain — count as Direct
    if (host === window.location.hostname) return null;
    return host;
  } catch {
    return null;
  }
};

export const trackPageView = path => {
  if (!path || SKIP.test(path)) return;
  if (!isProdHost() || isBot()) return;
  try {
    // Dedupe rapid repeats (React StrictMode, back/forward within seconds)
    const key = `fa-pv-${path}`;
    const last = Number(sessionStorage.getItem(key) || 0);
    if (Date.now() - last < 10_000) return;
    sessionStorage.setItem(key, String(Date.now()));

    api
      .post("/api/page-view", {
        path,
        referrer: referrerHost(),
        sessionId: getSessionId(),
        userAgent: navigator.userAgent?.slice(0, 300) ?? null,
      })
      .catch(() => {});
  } catch {
    /* analytics must never break the app */
  }
};

/** Aggregated stats for the admin dashboard (staff only). */
export const getAnalyticsStats = async () => {
  return api.get("/api/admin/analytics");
};
