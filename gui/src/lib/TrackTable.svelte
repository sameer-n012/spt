<script lang="ts">
  import { actions } from "./actions.svelte";
  import type { Features, Row } from "./api";
  import { energyColor, onPlayerColor } from "./colors";
  import { features } from "./features.svelte";
  import InfoButton from "./InfoButton.svelte";
  import { clock } from "./keys";
  import { pipeline } from "./pipeline.svelte";
  import { player } from "./player.svelte";
  import { playingIn } from "./playing";
  import PlayingMark from "./PlayingMark.svelte";
  import { themes } from "./themes.svelte";

  let { rows }: { rows: Row[] } = $props();

  let isPlaying = $derived(playingIn(rows, player.now?.item ?? null));

  // only the rows in view are in the page, so long lists scroll smoothly
  const ROW = 44; // px, same as in the styles
  const EXTRA = 8; // rows above and below the view
  let body: HTMLElement;
  let position = $state(0); // of the last scroll event
  let height = $state(0);
  // the position can be past the end of a list that just got shorter
  let lowest = $derived(Math.max(0, rows.length * ROW - height));
  let top = $derived(Math.min(position, lowest));
  let first = $derived(Math.max(0, Math.floor(top / ROW) - EXTRA));
  let shown = $derived(rows.slice(first, Math.ceil((top + height) / ROW) + EXTRA));

  // Safari's engine does not always move the body back itself, or tell that it did
  $effect(() => {
    void rows;
    if (body.scrollTop > lowest) body.scrollTop = lowest;
    position = body.scrollTop;
  });
</script>

<div class="table" role="table" aria-label="Tracks" aria-rowcount={rows.length + 1}>
  <div class="row head" role="row" aria-rowindex={1}>
    <span role="columnheader">No.</span>
    <span role="columnheader">Track</span>
    <span role="columnheader">Artist</span>
    <span role="columnheader">Tempo</span>
    <span role="columnheader">Energy</span>
    <span role="columnheader" class="end">Length</span>
    <span role="columnheader" aria-label="About"></span>
  </div>
  <!-- can be focused, so that the keys scroll it -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div
    class="body"
    role="rowgroup"
    tabindex="0"
    bind:this={body}
    bind:clientHeight={height}
    onscroll={(e) => (position = e.currentTarget.scrollTop)}
  >
    <div role="presentation" style:height="{rows.length * ROW}px">
      <div role="presentation" style:transform="translateY({first * ROW}px)">
        <!-- a list can have the same track more than once -->
        {#each shown as row, i (first + i)}
          {@render line(row, first + i, features.of(row))}
        {/each}
      </div>
    </div>
  </div>
</div>

{#snippet line(row: Row, at: number, found: Features | undefined)}
  <div
    class={["row", isPlaying(row) && "playing"]}
    role="row"
    tabindex="-1"
    aria-rowindex={at + 2}
    title="Double-click to play from here"
    ondblclick={() => pipeline.current && actions.play(rows, at)}
  >
    <span role="cell">{at + 1}</span>
    <span role="cell" class="name">
      {#if isPlaying(row)}<PlayingMark />{/if}{row.name}
    </span>
    <span role="cell">{row.by ?? ""}</span>
    <span role="cell">
      {#if found && found.tempo !== null}
        {Math.round(found.tempo)} bpm
      {/if}
    </span>
    <span role="cell">
      {#if found && found.energy !== null && themes.shown}
        <span
          class="bar"
          role="img"
          aria-label="{Math.round(found.energy * 100)}%"
          style:width="{Math.max(4, found.energy * 100)}%"
          style:background={(isPlaying(row) ? onPlayerColor : energyColor)(
            themes.shown,
            found.energy,
          )}
        ></span>
      {:else if found}
        Unknown
      {/if}
    </span>
    <span role="cell" class="end">
      {row.durationMs === null ? "" : clock(row.durationMs)}
    </span>
    <span role="cell"><InfoButton uri={row.uri} name={row.name} /></span>
  </div>
{/snippet}

<style>
  .table {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow-y: scroll;
  }
  .body:focus-visible {
    outline-offset: -3px;
  }
  .row {
    display: grid;
    grid-template-columns: 44px minmax(0, 3fr) minmax(0, 2fr) 76px minmax(76px, 1fr) 60px 32px;
    gap: 12px;
    align-items: center;
    height: 44px;
    padding: 0 24px;
    border-bottom: 1px solid var(--library);
    font-variant-numeric: tabular-nums;
  }
  .row > span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .head {
    flex: none;
    overflow-y: scroll; /* same width as the rows if the scroll bar takes space */
    font-weight: 600;
  }
  .body .row:hover {
    background: var(--soft);
  }
  .body .row.playing {
    background: var(--player);
    color: var(--on-player);
  }
  .name {
    font-weight: 600;
  }
  .end {
    text-align: right;
  }
  .bar {
    display: block;
    height: 6px;
    border-radius: 3px;
  }
</style>
