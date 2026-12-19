// Session-scoped state for manual software update checks.
// Survives switching Settings tabs or closing and reopening Settings during
// the current dashboard session, and never triggers automatic polling.
import { checkForUpdates, errorText } from "../api";
import type { UpdateCheckResult } from "../types";
import { createUpdateSessionController, isRateLimitActive } from "./updateCheck";

class UpdateSession {
  checking = $state(false);
  result = $state.raw<UpdateCheckResult | null>(null);
  rateLimitResetAtMs = $state<number | null>(null);

  #controller = createUpdateSessionController(checkForUpdates);

  isRateLimited(nowMs: number): boolean {
    return isRateLimitActive(this.rateLimitResetAtMs, nowMs);
  }

  async check(): Promise<void> {
    if (this.checking) return;
    if (isRateLimitActive(this.rateLimitResetAtMs, Date.now())) {
      const snap = await this.#controller.check(errorText);
      this.result = snap.result;
      this.rateLimitResetAtMs = snap.rateLimitResetAtMs;
      return;
    }
    this.checking = true;
    try {
      const snap = await this.#controller.check(errorText);
      this.result = snap.result;
      this.rateLimitResetAtMs = snap.rateLimitResetAtMs;
    } finally {
      this.checking = this.#controller.isChecking();
    }
  }
}

export const updateSession = new UpdateSession();
