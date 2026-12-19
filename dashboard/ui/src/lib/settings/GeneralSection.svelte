<script lang="ts">
  // General app preferences (macOS menu bar icon visibility) and manual
  // software update checks (macOS and Windows).
  import { errorText, openReleaseUrl, sendCtl } from "../api";
  import CtlNote from "../CtlNote.svelte";
  import Toggle from "../Toggle.svelte";
  import type { Meta } from "../types";
  import {
    LATEST_RELEASES_URL,
    formatErrorFallbackMessage,
    formatRateLimitMessage,
    formatReleaseDate,
    nextRateLimitDelayMs,
  } from "./updateCheck";
  import { updateSession } from "./updateSession.svelte";

  interface Props {
    meta: Meta;
    onchanged: () => Promise<void>;
  }
  let { meta, onchanged }: Props = $props();

  const isMac = navigator.userAgent.includes("Mac") && !navigator.userAgent.includes("Windows");

  let busy = $state(false);
  let error = $state<unknown>(null);

  let openingUrl = $state<string | null>(null);
  let openError = $state<string | null>(null);
  let nowMs = $state(Date.now());

  const rateLimitedNow = $derived(updateSession.isRateLimited(nowMs));
  const checkDisabled = $derived(updateSession.checking || rateLimitedNow);

  // Re-enable the Check for Updates button once a known rate-limit reset passes
  // (UI state only; never polls or sends automatic requests).
  $effect(() => {
    const delay = nextRateLimitDelayMs(updateSession.rateLimitResetAtMs, nowMs);
    if (delay === null) return;
    const timer = setTimeout(() => {
      nowMs = Date.now();
    }, delay);
    return () => clearTimeout(timer);
  });

  async function setShowMenuBarIcon(value: boolean) {
    busy = true;
    error = null;
    try {
      await sendCtl("set_settings", { settings: { "menu_bar.show_icon": value } });
      await onchanged();
    } catch (e) {
      error = e;
    } finally {
      busy = false;
    }
  }

  async function runUpdateCheck() {
    nowMs = Date.now();
    if (updateSession.checking || updateSession.isRateLimited(nowMs)) return;
    openError = null;
    await updateSession.check();
    nowMs = Date.now();
  }

  async function viewRelease(url: string) {
    if (openingUrl !== null) return;
    openingUrl = url;
    openError = null;
    try {
      await openReleaseUrl(url);
    } catch (e) {
      openError = errorText(e);
    } finally {
      openingUrl = null;
    }
  }
</script>

<h3>General</h3>
<p class="muted lead">
  {isMac
    ? "How Wrapped runs on your Mac, and manual software updates."
    : "Installed version details and manual software updates."}
</p>

{#if isMac}
  <CtlNote {error} />

  <ul class="list">
    <li class="row">
      <div class="text">
        <strong>Show menu bar icon</strong>
        <p class="muted">
          Keep Wrapped in the menu bar for quick access. While hidden, Wrapped keeps recording in the
          background and can be reopened from Spotlight or Applications.
        </p>
      </div>
      <Toggle
        checked={meta.settings.show_menu_bar_icon}
        label="Show menu bar icon"
        disabled={busy}
        onchange={setShowMenuBarIcon}
      />
    </li>
  </ul>
{/if}

<section class="updates" aria-labelledby="software-update-heading">
  <h4 id="software-update-heading">Software Update</h4>

  <div class="version-row">
    <div class="text">
      <strong>Installed version</strong>
      <p class="muted">
        Version <span class="num">{meta.version}</span> · Build <span class="num">{meta.build}</span>
      </p>
    </div>
    <div class="actions">
      <button disabled={checkDisabled} onclick={runUpdateCheck}>
        {updateSession.checking ? "Checking…" : "Check for Updates"}
      </button>
      <button disabled={openingUrl !== null} onclick={() => viewRelease(LATEST_RELEASES_URL)}>
        {openingUrl === LATEST_RELEASES_URL ? "Opening…" : "View Releases"}
      </button>
    </div>
  </div>

  <p class="muted small">
    Queries the official Peaperfish/wrapped GitHub Releases API only when you press Check for
    Updates. No tracking data is sent, and Wrapped never downloads or installs updates automatically.
  </p>

  {#if updateSession.checking}
    <p class="status" role="status" aria-live="polite">Checking GitHub Releases for updates…</p>
  {:else if updateSession.result?.status === "up_to_date"}
    <p class="status ok" role="status" aria-live="polite">
      <strong>Up to date.</strong> You are running Wrapped <span class="num">{updateSession.result.current_version}</span>.
    </p>
  {:else if updateSession.result?.status === "update_available"}
    {@const published = formatReleaseDate(updateSession.result.published_at)}
    {@const releaseUrl = updateSession.result.release_url}
    <div class="status available" role="status" aria-live="polite">
      <div class="available-text">
        <strong>Update available: version <span class="num">{updateSession.result.latest_version}</span></strong>
        <p class="muted small">
          You have <span class="num">{updateSession.result.current_version}</span> installed.{published
            ? ` Released ${published}.`
            : ""}
        </p>
      </div>
      <button
        class="primary"
        disabled={openingUrl !== null}
        onclick={() => viewRelease(releaseUrl)}
      >
        {openingUrl === releaseUrl ? "Opening…" : "View Release"}
      </button>
    </div>
  {:else if updateSession.result?.status === "timeout"}
    <p class="status warn" role="status" aria-live="polite">
      The update check timed out. Check your connection and try again, or use View Releases to check GitHub in your browser.
    </p>
  {:else if updateSession.result?.status === "offline"}
    <p class="status warn" role="status" aria-live="polite">
      Could not reach GitHub. Check your internet connection and try again, or use View Releases in your browser.
    </p>
  {:else if updateSession.result?.status === "rate_limited"}
    <p class="status warn" role="status" aria-live="polite">
      {formatRateLimitMessage(updateSession.result.reset_at_ms, nowMs)}
    </p>
  {:else if updateSession.result?.status === "error"}
    <p class="status err" role="status" aria-live="polite">
      {formatErrorFallbackMessage(updateSession.result.message)}
    </p>
  {/if}

  {#if openError}
    <p class="error small" role="alert">{openError}</p>
  {/if}
</section>

<style>
  h3 {
    margin: 0 0 2px;
    font-size: 17px;
  }
  .lead {
    margin: 0 0 14px;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .row {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 16px;
    padding: 12px 0;
    border-top: 1px solid var(--divider);
  }
  .updates {
    border-top: 1px solid var(--divider);
    padding: 14px 0 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  h4 {
    margin: 0;
    font-size: 14px;
  }
  .version-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px;
  }
  .actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }
  .text p {
    margin: 2px 0 0;
    font-size: 13px;
  }
  .small {
    margin: 0;
    font-size: 12px;
  }
  .status {
    margin: 0;
    padding: 10px 12px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--card-border);
    background: var(--field-bg);
    font-size: 13px;
  }
  .status.ok {
    border-color: rgba(var(--accent-rgb), 0.35);
    background: rgba(var(--accent-rgb), 0.08);
  }
  .status.ok strong {
    color: var(--accent);
  }
  .status.available {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px;
    border-color: rgba(var(--accent-rgb), 0.35);
    background: rgba(var(--accent-rgb), 0.08);
  }
  .available-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .status.warn {
    color: var(--warn);
    border-color: rgba(var(--warn-rgb), 0.35);
    background: rgba(var(--warn-rgb), 0.08);
  }
  .status.err {
    color: var(--danger);
    border-color: rgba(var(--danger-rgb), 0.35);
    background: rgba(var(--danger-rgb), 0.08);
  }
</style>
