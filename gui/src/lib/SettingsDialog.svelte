<script lang="ts">
  import ChangesPanel from "./ChangesPanel.svelte";
  import { changes } from "./changes.svelte";
  import Dialog from "./Dialog.svelte";
  import ThemePanel from "./ThemePanel.svelte";
  import { themes } from "./themes.svelte";

  let { onclose }: { onclose: () => void } = $props();

  const TABS = [
    ["theme", "Theme"],
    ["playlists", "Playlists"],
  ] as const;
  let tab = $state<(typeof TABS)[number][0]>("theme");
  let tabs: HTMLElement;

  function pick(id: typeof tab): void {
    themes.cancel(); // colors that were not saved
    tab = id;
  }

  // there are two tabs, so both keys go to the other one
  function onkeydown(event: KeyboardEvent): void {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    pick(tab === "theme" ? "playlists" : "theme");
    tabs.querySelector<HTMLElement>(`#tab-${tab}`)?.focus();
  }

  /** Escape first leaves the theme editor. */
  function oncancel(event: Event): void {
    if (!themes.draft) return;
    event.preventDefault();
    themes.cancel();
  }

  function close(): void {
    themes.cancel();
    onclose();
  }
</script>

<Dialog title="Settings" wide onclose={close} {oncancel}>
  <div class="settings">
    <div
      class="tabs"
      role="tablist"
      tabindex="-1"
      aria-label="Settings"
      aria-orientation="vertical"
      bind:this={tabs}
      {onkeydown}
    >
      {#each TABS as [id, label] (id)}
        <button
          role="tab"
          id="tab-{id}"
          aria-selected={tab === id}
          aria-controls="settings-panel"
          tabindex={tab === id ? 0 : -1}
          onclick={() => pick(id)}
        >
          {label}
          {#if id === "playlists" && changes.list.length > 0}
            <span class="badge" title="Playlists with changes that are not on Spotify yet">
              {changes.list.length}
            </span>
          {/if}
        </button>
      {/each}
    </div>
    <div id="settings-panel" class="panel" role="tabpanel" aria-labelledby="tab-{tab}">
      {#if tab === "theme"}<ThemePanel />{:else}<ChangesPanel />{/if}
    </div>
  </div>
  <button class="close" onclick={close}>Close</button>
</Dialog>

<style>
  .settings {
    display: grid;
    grid-template-columns: 148px minmax(0, 1fr);
    gap: 24px;
    height: min(480px, calc(100vh - 210px));
  }
  .tabs {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding-right: 16px;
    border-right: 2px solid var(--text);
  }
  .tabs button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0 12px;
    border: 0;
    text-align: left;
  }
  .tabs button:hover {
    background: var(--soft);
  }
  .tabs button[aria-selected="true"] {
    background: var(--library);
  }
  .panel {
    min-height: 0;
    padding: 4px; /* room for the focus rings */
    overflow-y: auto;
  }
  .close {
    margin-top: 20px;
  }
</style>
