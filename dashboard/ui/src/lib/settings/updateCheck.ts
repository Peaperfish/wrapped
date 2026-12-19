import type { UpdateCheckResult } from "../types";

/** Official GitHub Releases page opened by the always-available "View Releases" action. */
export const LATEST_RELEASES_URL = "https://github.com/Peaperfish/wrapped/releases/latest";

/** Maximum single setTimeout delay (32-bit signed integer limit in JS timers). */
const MAX_TIMER_DELAY_MS = 2_147_483_647;

export interface UpdateSessionSnapshot {
  result: UpdateCheckResult | null;
  rateLimitResetAtMs: number | null;
}

/** True while a known GitHub rate-limit reset timestamp is still in the future. */
export function isRateLimitActive(resetAtMs: number | null, nowMs: number): boolean {
  return resetAtMs !== null && Number.isFinite(resetAtMs) && resetAtMs > nowMs;
}

/** Milliseconds until the next UI wakeup for a known future reset, or null if none. */
export function nextRateLimitDelayMs(resetAtMs: number | null, nowMs: number): number | null {
  if (!isRateLimitActive(resetAtMs, nowMs)) return null;
  // Add a small cushion so Date.now() is at or past resetAtMs when the timer fires.
  const remaining = Math.max(0, (resetAtMs as number) - nowMs) + 50;
  return Math.min(remaining, MAX_TIMER_DELAY_MS);
}

/**
 * Pure transition for applying an update check result to session state.
 * Preserves known future reset times and clears them on successful checks or expiry.
 */
export function applyUpdateResult(
  prev: UpdateSessionSnapshot,
  result: UpdateCheckResult,
  nowMs: number,
): UpdateSessionSnapshot {
  if (result.status === "rate_limited") {
    const nextReset = isRateLimitActive(result.reset_at_ms, nowMs)
      ? result.reset_at_ms
      : isRateLimitActive(prev.rateLimitResetAtMs, nowMs)
        ? prev.rateLimitResetAtMs
        : null;
    return { result, rateLimitResetAtMs: nextReset };
  }
  if (result.status === "up_to_date" || result.status === "update_available") {
    return { result, rateLimitResetAtMs: null };
  }
  const activeReset = isRateLimitActive(prev.rateLimitResetAtMs, nowMs)
    ? prev.rateLimitResetAtMs
    : null;
  return { result, rateLimitResetAtMs: activeReset };
}

/** Format a release ISO timestamp as a localized date, or null if missing/invalid. */
export function formatReleaseDate(iso: string | null): string | null {
  if (!iso) return null;
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return null;
  return d.toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });
}

/** Format a future rate-limit reset timestamp for display, or null if unavailable/elapsed. */
export function formatResetTime(resetAtMs: number | null, nowMs: number): string | null {
  if (!isRateLimitActive(resetAtMs, nowMs)) return null;
  const d = new Date(resetAtMs as number);
  if (Number.isNaN(d.getTime())) return null;
  const remainingMs = (resetAtMs as number) - nowMs;
  const sameDay = d.toDateString() === new Date(nowMs).toDateString();
  const timeOpts: Intl.DateTimeFormatOptions =
    remainingMs < 60_000
      ? { hour: "2-digit", minute: "2-digit", second: "2-digit" }
      : { hour: "2-digit", minute: "2-digit" };
  const time = d.toLocaleTimeString([], timeOpts);
  return sameDay
    ? time
    : `${d.toLocaleDateString([], { month: "short", day: "numeric" })} ${time}`;
}

/**
 * User-facing message for a rate-limited update check.
 * Always explains that releases can be checked manually in the browser via View Releases.
 */
export function formatRateLimitMessage(resetAtMs: number | null, nowMs: number): string {
  const until = formatResetTime(resetAtMs, nowMs);
  if (until !== null) {
    return `GitHub API rate limit reached. Check for Updates is paused until ${until}. You can check releases manually in your browser with View Releases.`;
  }
  if (resetAtMs !== null && Number.isFinite(resetAtMs) && resetAtMs <= nowMs) {
    return "GitHub API rate limit reached earlier. The reset time has passed — you can try Check for Updates again, or use View Releases to check manually in your browser.";
  }
  return "GitHub API rate limit reached. You can check releases manually in your browser with View Releases, or try again later.";
}

/** Format a generic API failure with a reminder that View Releases remains available. */
export function formatErrorFallbackMessage(message: string): string {
  const trimmed = message.trim();
  const fallback = "You can still use View Releases to check GitHub in your browser.";
  if (!trimmed) return `Could not complete the update check. ${fallback}`;
  const punctuated = /[.!?]$/.test(trimmed) ? trimmed : `${trimmed}.`;
  return `${punctuated} ${fallback}`;
}

/**
 * Session controller that prevents repeated API requests before a known
 * GitHub rate-limit reset time without blocking manual View Releases access.
 */
export function createUpdateSessionController(
  runCheck: () => Promise<UpdateCheckResult>,
  now: () => number = () => Date.now(),
) {
  let snapshot: UpdateSessionSnapshot = { result: null, rateLimitResetAtMs: null };
  let checking = false;

  return {
    getSnapshot(): UpdateSessionSnapshot {
      const nowMs = now();
      if (snapshot.rateLimitResetAtMs !== null && !isRateLimitActive(snapshot.rateLimitResetAtMs, nowMs)) {
        snapshot = { ...snapshot, rateLimitResetAtMs: null };
      }
      return snapshot;
    },
    isChecking(): boolean {
      return checking;
    },
    canCheck(nowMs: number = now()): boolean {
      return !checking && !isRateLimitActive(snapshot.rateLimitResetAtMs, nowMs);
    },
    async check(formatError: (e: unknown) => string): Promise<UpdateSessionSnapshot> {
      const beforeMs = now();
      if (checking) return snapshot;
      if (isRateLimitActive(snapshot.rateLimitResetAtMs, beforeMs)) {
        snapshot = {
          result: { status: "rate_limited", reset_at_ms: snapshot.rateLimitResetAtMs },
          rateLimitResetAtMs: snapshot.rateLimitResetAtMs,
        };
        return snapshot;
      }
      checking = true;
      try {
        const result = await runCheck();
        snapshot = applyUpdateResult(snapshot, result, now());
      } catch (e) {
        snapshot = applyUpdateResult(
          snapshot,
          { status: "error", message: formatError(e) },
          now(),
        );
      } finally {
        checking = false;
      }
      return snapshot;
    },
  };
}
