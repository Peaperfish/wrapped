<script lang="ts">
  // macOS general app preferences (menu bar icon visibility).
  import { sendCtl } from "../api";
  import CtlNote from "../CtlNote.svelte";
  import Toggle from "../Toggle.svelte";
  import type { Meta } from "../types";

  interface Props {
    meta: Meta;
    onchanged: () => Promise<void>;
  }
  let { meta, onchanged }: Props = $props();

  let busy = $state(false);
  let error = $state<unknown>(null);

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
</script>

<h3>General</h3>
<p class="muted lead">How Wrapped runs on your Mac. Changes apply at once.</p>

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
  .text p {
    margin: 2px 0 0;
    font-size: 13px;
  }
</style>
