<script lang="ts">
  // General app preferences (macOS menu bar icon visibility) and manual
  // software update checks (macOS and Windows).
  import { checkForUpdates, errorText, openReleaseUrl, sendCtl } from "../api";
  import CtlNote from "../CtlNote.svelte";
  import Toggle from "../Toggle.svelte";
  import type { Meta, UpdateCheckResult } from "../types";

  interface Props {
    meta: Meta;
    onchanged: () => Promise<void>;
  }
  let { meta, onchanged }: Props = $props();

  const isMac = navigator.userAgent.includes("Mac") && !navigator.userAgent.includes("Windows");

  let busy = $state(false);
  let error = $state<unknown>(null);

  let checking = $state(false);
  let updateResult = $state<UpdateCheckResult | null>(null);
  let openingRelease = $state(false);
  let openError = $state<string | null>(null);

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
    if (checking) return;
    checking = true;
    openError = null;
    try {
      updateResult = await checkForUpdates();
    } catch (e) {
      updateResult = { status: "error", message: errorText(e) };
    } finally {
      checking = false;
    }
  }

  async function viewRelease(url: string) {
    if (openingRelease) return;
    openingRelease = true;
    openError = null;
    try {
      await openReleaseUrl(url);
    } catch (e) {
      openError = errorText(e);
    } finally {
      openingRelease = false;
    }
  }

  function formatReleaseDate(iso: string | null): string | null {
    if (!iso) return null;
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return null;
    return d.toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });
  }

  function formatResetHint(resetAtMs: number | null): string {
    if (resetAtMs == null || resetAtMs <= Date.now()) {
      return "Try again later.";
    }
    const d = new Date(resetAtMs);
    if (Number.isNaN(d.getTime())) return "Try again later.";
    const sameDay = d.toDateString() === new Date().toDateString();
    const hm = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    return sameDay
      ? `Try again after ${hm}.`
      : `Try again after ${d.toLocaleDateString([], { month: "short", day: "numeric" })} ${hm}.`;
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
    <button disabled={checking} onclick={runUpdateCheck}>
      {checking ? "Checking…" : "Check for Updates"}
    </button>
  </div>

  <p class="muted small">
    Queries the official Peaperfish/wrapped GitHub Releases API only when you press Check for
    Updates. No tracking data is sent, and Wrapped never downloads or installs updates automatically.
  </p>

  {#if checking}
    <p class="status" role="status" aria-live="polite">Checking GitHub Releases for updates…</p>
  {:else if updateResult?.status === "up_to_date"}
    <p class="status ok" role="status" aria-live="polite">
      <strong>Up to date.</strong> You are running Wrapped <span class="num">{updateResult.current_version}</span>.
    </p>
  {:else if updateResult?.status === "update_available"}
    {@const published = formatReleaseDate(updateResult.published_at)}
    {@const releaseUrl = updateResult.release_url}
    <div class="status available" role="status" aria-live="polite">
      <div class="available-text">
        <strong>Update available: version <span class="num">{updateResult.latest_version}</span></strong>
        <p class="muted small">
          You have <span class="num">{updateResult.current_version}</span> installed.{published
            ? ` Released ${published}.`
            : ""}
        </p>
      </div>
      <button
        class="primary"
        disabled={openingRelease}
        onclick={() => viewRelease(releaseUrl)}
      >
        {openingRelease ? "Opening…" : "View Release"}
      </button>
    </div>
  {:else if updateResult?.status === "timeout"}
    <p class="status warn" role="status" aria-live="polite">
      The update check timed out. Check your connection and try again.
    </p>
  {:else if updateResult?.status === "offline"}
    <p class="status warn" role="status" aria-live="polite">
      Could not reach GitHub. Check your internet connection and try again.
    </p>
  {:else if updateResult?.status === "rate_limited"}
    <p class="status warn" role="status" aria-live="polite">
      GitHub API rate limit reached. {formatResetHint(updateResult.reset_at_ms)}
    </p>
  {:else if updateResult?.status === "error"}
    <p class="status err" role="status" aria-live="polite">{updateResult.message}</p>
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
