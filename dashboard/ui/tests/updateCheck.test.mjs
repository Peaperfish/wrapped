import test from "node:test";
import assert from "node:assert/strict";
import {
  LATEST_RELEASES_URL,
  applyUpdateResult,
  createUpdateSessionController,
  formatErrorFallbackMessage,
  formatRateLimitMessage,
  isRateLimitActive,
  nextRateLimitDelayMs,
} from "../src/lib/settings/updateCheck.ts";

test("LATEST_RELEASES_URL points to the official Peaperfish/wrapped latest releases page", () => {
  assert.equal(LATEST_RELEASES_URL, "https://github.com/Peaperfish/wrapped/releases/latest");
});

test("session controller prevents repeated API requests before known rate-limit reset and allows after", async () => {
  let now = 1_700_000_000_000;
  const resetAt = now + 60_000;
  let calls = 0;

  const responses = [
    { status: "rate_limited", reset_at_ms: resetAt },
    {
      status: "update_available",
      current_version: "0.1.0",
      latest_version: "0.2.0",
      release_url: "https://github.com/Peaperfish/wrapped/releases/tag/v0.2.0",
      release_name: "Wrapped 0.2.0",
      published_at: "2026-12-18T12:00:00Z",
    },
  ];

  const controller = createUpdateSessionController(
    async () => {
      const next = responses[calls++];
      assert.ok(next, "unexpected extra update check call");
      return next;
    },
    () => now,
  );

  // First check hits API and records the known reset timestamp.
  assert.equal(controller.canCheck(now), true);
  const first = await controller.check(String);
  assert.equal(calls, 1);
  assert.deepEqual(first, {
    result: { status: "rate_limited", reset_at_ms: resetAt },
    rateLimitResetAtMs: resetAt,
  });
  assert.equal(controller.canCheck(now), false);
  assert.equal(controller.canCheck(resetAt - 1), false);

  // Repeated check before reset does NOT call the API again.
  now = resetAt - 10_000;
  const blocked = await controller.check(String);
  assert.equal(calls, 1);
  assert.deepEqual(blocked, {
    result: { status: "rate_limited", reset_at_ms: resetAt },
    rateLimitResetAtMs: resetAt,
  });

  // Once reset time is reached, checks are permitted again and clear the cooldown on success.
  now = resetAt;
  assert.equal(controller.canCheck(now), true);
  const afterReset = await controller.check(String);
  assert.equal(calls, 2);
  assert.equal(afterReset.rateLimitResetAtMs, null);
  assert.equal(afterReset.result?.status, "update_available");
  assert.equal(
    afterReset.result?.release_url,
    "https://github.com/Peaperfish/wrapped/releases/tag/v0.2.0",
  );
});

test("unknown or past rate-limit reset times do not permanently disable retries", async () => {
  const now = 1_700_000_000_000;

  assert.equal(isRateLimitActive(null, now), false);
  assert.equal(isRateLimitActive(now, now), false);
  assert.equal(isRateLimitActive(now - 1000, now), false);
  assert.equal(isRateLimitActive(now + 1000, now), true);

  assert.equal(nextRateLimitDelayMs(null, now), null);
  assert.equal(nextRateLimitDelayMs(now, now), null);
  assert.equal(nextRateLimitDelayMs(now + 5_000, now), 5_050);

  const afterNullReset = applyUpdateResult(
    { result: null, rateLimitResetAtMs: null },
    { status: "rate_limited", reset_at_ms: null },
    now,
  );
  assert.equal(afterNullReset.rateLimitResetAtMs, null);
  assert.equal(afterNullReset.result?.status, "rate_limited");
});

test("rate-limit message explains manual browser fallback via View Releases", () => {
  const now = 1_700_000_000_000;

  const activeMsg = formatRateLimitMessage(now + 120_000, now);
  assert.match(activeMsg, /rate limit/i);
  assert.match(activeMsg, /paused until/i);
  assert.match(activeMsg, /browser/i);
  assert.match(activeMsg, /View Releases/);
  assert.doesNotMatch(activeMsg, /up to date/i);

  const unknownMsg = formatRateLimitMessage(null, now);
  assert.match(unknownMsg, /rate limit/i);
  assert.match(unknownMsg, /browser/i);
  assert.match(unknownMsg, /View Releases/);
  assert.doesNotMatch(unknownMsg, /up to date/i);

  const elapsedMsg = formatRateLimitMessage(now - 1_000, now);
  assert.match(elapsedMsg, /reset time has passed/i);
  assert.match(elapsedMsg, /browser/i);
  assert.match(elapsedMsg, /View Releases/);
  assert.doesNotMatch(elapsedMsg, /up to date/i);
});

test("timeout, offline, and API errors never report up_to_date and preserve retry access", async () => {
  const now = 1_700_000_000_000;
  let step = 0;

  const controller = createUpdateSessionController(
    async () => {
      step++;
      if (step === 1) return { status: "timeout" };
      if (step === 2) return { status: "offline" };
      if (step === 3) return { status: "error", message: "GitHub returned HTTP 502." };
      throw new Error("IPC transport failed");
    },
    () => now,
  );

  for (const expectedStatus of ["timeout", "offline", "error", "error"]) {
    const snap = await controller.check((e) => (e instanceof Error ? e.message : String(e)));
    assert.equal(snap.result?.status, expectedStatus);
    assert.notEqual(snap.result?.status, "up_to_date");
    assert.equal(snap.rateLimitResetAtMs, null);
    assert.equal(controller.canCheck(now), true);
  }

  const withPeriod = formatErrorFallbackMessage("GitHub returned HTTP 500.");
  assert.equal(
    withPeriod,
    "GitHub returned HTTP 500. You can still use View Releases to check GitHub in your browser.",
  );
  const withoutPeriod = formatErrorFallbackMessage("IPC transport failed");
  assert.equal(
    withoutPeriod,
    "IPC transport failed. You can still use View Releases to check GitHub in your browser.",
  );
  assert.doesNotMatch(withPeriod, /up to date/i);
});
