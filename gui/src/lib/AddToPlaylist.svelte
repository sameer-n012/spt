<script lang="ts">
  // The + button of the player, with a menu of the playlists that can take the track.
  import { tick } from "svelte";
  import { toCommandError, type Row } from "./api";
  import { changes } from "./changes.svelte";
  import { playlists } from "./playlists.svelte";
  import type { Playlist } from "./api";

  interface Props {
    row: Row;
    /** Shown in the player: what happened, or why it failed. */
    onresult: (message: string) => void;
  }
  let { row, onresult }: Props = $props();

  let root: HTMLElement;
  let button: HTMLButtonElement;
  let field = $state<HTMLInputElement>();
  /** The track when the menu opened: the next one can start while it is open. */
  let picked = $state.raw<Row | null>(null);
  let busy = $state(false);
  let search = $state("");
  let shown = $derived(
    playlists.editable.filter((p) => p.name.toLowerCase().includes(search.trim().toLowerCase())),
  );

  async function toggle(): Promise<void> {
    picked = picked ? null : row;
    search = "";
    await tick();
    field?.focus();
  }

  async function add(playlist: Playlist): Promise<void> {
    if (!picked || busy) return;
    const track = picked;
    busy = true;
    onresult("");
    try {
      onresult(await changes.add(playlist, track));
    } catch (e) {
      onresult(`${track.name} was not added: ${toCommandError(e).message}`);
    } finally {
      busy = false;
      picked = null;
      button.focus();
    }
  }

  function onkeydown(event: KeyboardEvent): void {
    if (event.key !== "Escape" || !picked) return;
    picked = null;
    button.focus();
  }
</script>

<svelte:window
  {onkeydown}
  onpointerdown={(e) => {
    if (e.target instanceof Node && !root.contains(e.target)) picked = null;
  }}
/>

<div class="add" bind:this={root}>
  <button
    class="plus"
    bind:this={button}
    aria-label="Add to a playlist"
    title="Add to a playlist"
    aria-expanded={picked !== null}
    onclick={toggle}
  >
    <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M10 3v14M3 10h14" /></svg>
  </button>
  {#if picked}
    <div class="menu" role="group" aria-label="Add {picked.name} to">
      <input
        type="search"
        aria-label="Find a playlist"
        placeholder="Add to…"
        autocomplete="off"
        bind:this={field}
        bind:value={search}
      />
      <ul aria-busy={busy}>
        {#each shown as playlist (playlist.uri)}
          <li>
            <button disabled={busy} title={playlist.name} onclick={() => add(playlist)}>
              {playlist.name}
            </button>
          </li>
        {:else}
          <li class="none">
            {playlists.editable.length > 0
              ? "No playlist has this name."
              : "You have no playlists yet."}
          </li>
        {/each}
      </ul>
    </div>
  {/if}
</div>

<style>
  .plus {
    display: grid;
    place-items: center;
    width: 36px;
    min-height: 36px;
    padding: 0;
  }
  .plus[aria-expanded="true"] {
    background: var(--text);
    color: var(--background);
  }
  svg {
    width: 16px;
    height: 16px;
    fill: none;
    stroke: currentcolor;
    stroke-width: 2.6;
    stroke-linecap: round;
  }
  /* as wide as the player, see .title there */
  .menu {
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    right: 0;
    z-index: 4;
    padding: 8px;
    border: 2px solid var(--text);
    border-radius: 8px;
    background: var(--background);
    box-shadow: 0 8px 24px rgb(0 0 0 / 0.35);
  }
  input {
    width: 100%;
    height: 40px;
    padding: 0 10px;
    border: 2px solid var(--text);
    border-radius: 6px;
    background: var(--background);
  }
  ul {
    max-height: 236px;
    margin: 6px 0 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }
  li button {
    display: block;
    width: 100%;
    min-height: 38px;
    padding: 0 10px;
    border: 0;
    overflow: hidden;
    text-align: left;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  li button:hover:not(:disabled),
  li button:focus-visible {
    background: color-mix(in srgb, var(--text) 18%, var(--background));
    outline-offset: -3px;
  }
  .none {
    padding: 8px 10px;
  }
</style>
