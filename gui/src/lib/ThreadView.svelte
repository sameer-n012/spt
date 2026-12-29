<script lang="ts">
  // One scroll area: the step cards stay at the top, the tracks stay at the right.
  import type { Snippet } from "svelte";
  import { actions } from "./actions.svelte";
  import AddStep from "./AddStep.svelte";
  import type { Row } from "./api";
  import { energyColor, neutralColor } from "./colors";
  import { info } from "./info.svelte";
  import InfoButton from "./InfoButton.svelte";
  import { clock } from "./keys";
  import { features } from "./features.svelte";
  import { pipeline } from "./pipeline.svelte";
  import { player } from "./player.svelte";
  import { playingIn } from "./playing";
  import PlayingMark from "./PlayingMark.svelte";
  import Steps from "./Steps.svelte";
  import { themes } from "./themes.svelte";
  import { fanLine, fanStart, layOut, matchItems, ROW, shapeOf, wayOf, type Link } from "./threads";
  import { titleOf } from "./titles";

  interface Props {
    /** Shown in place of the tracks, null if there are tracks. */
    message: Snippet | null;
    /** What the pointer or the keyboard is on, "" if nothing. */
    caption: string;
  }
  let { message, caption = $bindable() }: Props = $props();

  const CARD = 152; // px, narrowest step card
  const EXTRA = 8; // rows above and below the view

  let area: HTMLElement;
  let areaWidth = $state(0);
  let areaHeight = $state(0);
  let headHeight = $state(0);
  let position = $state(0); // of the last scroll event

  let cards = $derived(pipeline.steps.length);
  let listWidth = $derived(Math.min(440, Math.max(296, areaWidth * 0.34)));
  let threadsWidth = $derived(Math.max(areaWidth - listWidth, cards * CARD));
  let view = $derived(Math.max(240, areaHeight - headHeight));

  let result = $derived(pipeline.result);
  let items = $derived(matchItems(result?.steps ?? []));
  let layout = $derived(layOut(items.steps, view));
  let pinned = $derived(layout.bundled || message !== null);
  let edges = $derived.by(() => {
    const count = items.steps.length;
    const all = Array.from(
      { length: count + 1 },
      (_, i) => (i * threadsWidth) / Math.max(cards, count),
    );
    // while a new step loads, the old threads still reach the tracks
    if (!result?.error && count > 0) all[count] = threadsWidth;
    return all;
  });
  let hasFan = $derived(layout.bundled && message === null);
  let bandEdges = $derived(hasFan ? [...edges.slice(0, -1), fanStart(edges)] : edges);
  let shapes = $derived(
    layout.links.map((link) => ({ link, color: colorOf(link.items), ...shapeOf(link, bandEdges) })),
  );

  let rows = $derived(pipeline.rows);
  // the position can be past the end of a list that just got shorter. rows drawn there would keep
  // the area so high that it never scrolls back
  let lowest = $derived(Math.max(0, rows.length * ROW - (areaHeight - headHeight)));
  let scrolled = $derived(Math.min(position, lowest));
  let isPlaying = $derived(playingIn(rows, player.now?.item ?? null));
  let rowItems = $derived(items.steps.at(-1) ?? []);
  let first = $derived(Math.max(0, Math.floor(scrolled / ROW) - EXTRA));
  let shownRows = $derived(rows.slice(first, Math.ceil((scrolled + view) / ROW) + EXTRA));

  // the rows move under the threads, so the fan follows the scroll position
  let fan = $derived.by(() => {
    if (!hasFan) return [];
    const [x0 = 0, x1 = 0] = [bandEdges.at(-1), edges.at(-1)];
    const top = Math.floor(scrolled / ROW);
    return rowItems.slice(top, Math.ceil((scrolled + view) / ROW)).map((item, i) => {
      const y = (top + i + 0.5) * ROW - scrolled;
      return {
        item,
        color: colorOf([item]),
        d: fanLine(x0, layout.middleOf(top + i), x1, y),
      };
    });
  });

  /** The item or the band that is followed. */
  let hot = $state.raw<{ item: number } | { link: Link } | null>(null);
  let hotItem = $derived(hot && "item" in hot ? hot.item : -1);
  let hotMembers = $derived(new Set(hot && "link" in hot ? hot.link.items : []));
  let hotShapes = $derived(shapes.filter((s) => s.link.items.some((i) => hotMembers.has(i))));
  /** Where the followed item leaves its band, undefined if there is no fan. */
  let hotEnd = $derived.by(() => {
    const at = hasFan ? rowItems.indexOf(hotItem) : -1;
    return at < 0 ? undefined : layout.middleOf(at);
  });

  // a new step can be outside the view
  let cardsBefore = 0;
  $effect(() => {
    if (cards > cardsBefore && cardsBefore > 0) area.scrollLeft = area.scrollWidth;
    cardsBefore = cards;
  });
  // Safari's engine does not always move the area back itself, or tell that it did
  $effect(() => {
    void [rows, layout];
    if (area.scrollTop > lowest) area.scrollTop = lowest;
    position = area.scrollTop;
  });
  // item numbers are only good for one result
  $effect(() => {
    void items;
    hot = null;
  });
  $effect(() => {
    caption = describe();
  });

  function colorOf(members: number[]): string {
    const theme = themes.shown;
    if (!theme) return "transparent";
    let [sum, count] = [0, 0];
    for (const item of members) {
      const row = result?.tracks[items.trackOf[item] ?? -1];
      const energy = row && features.of(row)?.energy;
      if (typeof energy === "number") {
        sum += energy;
        count++;
      }
    }
    return count > 0 ? energyColor(theme, sum / count) : neutralColor(theme);
  }

  /** The step that drops an item, "" if none does. */
  function stoppedBy(item: number): string {
    const last = items.steps.map((list) => list.includes(item)).lastIndexOf(true);
    const step = pipeline.steps[last + 1];
    return last < items.steps.length - 1 && step ? titleOf(step) : "";
  }

  function describe(): string {
    if (!hot) return "";
    if ("link" in hot) {
      const step = pipeline.steps[hot.link.step + 1];
      const count = `${hot.link.items.length} tracks`;
      return hot.link.stops && step ? `${count}, stopped at ${titleOf(step)}` : count;
    }
    const row = result?.tracks[items.trackOf[hot.item] ?? -1];
    if (!row) return "";
    const tempo = features.of(row)?.tempo;
    const facts = [
      row.by ? `${row.name} by ${row.by}` : row.name,
      typeof tempo === "number" ? `${Math.round(tempo)} bpm` : "",
      stoppedBy(hot.item) ? `stopped at ${stoppedBy(hot.item)}` : "",
    ];
    return facts.filter(Boolean).join(", ");
  }

  function follow(link: Link): void {
    const [item] = link.items;
    hot = link.items.length === 1 && item !== undefined ? { item } : { link };
  }

  /** The up and down keys follow the next item of a list. Returns its place. */
  function step(event: KeyboardEvent, list: number[]): number | null {
    const move = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (move === undefined || list.length === 0) return null;
    event.preventDefault();
    const now = list.indexOf(hotItem);
    const next = now < 0 ? 0 : Math.min(list.length - 1, Math.max(0, now + move));
    const item = list[next];
    if (item !== undefined) hot = { item };
    return next;
  }

  /** The numbers of the shown rows are only right for the current text. */
  function playFrom(at: number): void {
    if (pipeline.current && at >= 0) void actions.play(rows, at);
  }

  function stepRows(event: KeyboardEvent): void {
    const followed = rows[rowItems.indexOf(hotItem)];
    if (event.key === "i" && followed) {
      event.preventDefault();
      info.open(followed.uri, followed.name);
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      playFrom(rowItems.indexOf(hotItem));
      return;
    }
    const at = step(event, rowItems);
    if (at === null) return;
    if (at * ROW < area.scrollTop) area.scrollTop = at * ROW;
    if ((at + 1) * ROW > area.scrollTop + view) area.scrollTop = (at + 1) * ROW - view;
  }
</script>

<div
  class="area"
  bind:this={area}
  bind:clientWidth={areaWidth}
  bind:clientHeight={areaHeight}
  onscroll={(e) => (position = e.currentTarget.scrollTop)}
>
  <div class="grid" style:grid-template-columns="{threadsWidth}px {listWidth}px">
    <div class="cards" bind:offsetHeight={headHeight}><Steps /></div>
    <div class="side">
      <AddStep />
      <div class="scale">
        Calm <span aria-hidden="true"></span> Energetic
      </div>
    </div>

    <!-- the keys follow a thread here, as the pointer does -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
    <div
      class="threads"
      role="group"
      aria-label="Threads of the tracks. Use the up and down keys to follow one."
      tabindex="0"
      style:position={pinned ? "sticky" : "static"}
      style:top="{headHeight}px"
      style:height="{layout.height}px"
      onkeydown={(e) => step(e, items.steps[0] ?? [])}
      onblur={() => (hot = null)}
      onpointerleave={() => (hot = null)}
    >
      <svg width={threadsWidth} height={layout.height} aria-hidden="true">
        {#each edges.slice(1, -1) as x, i (i)}
          <line class="gate" x1={x + 1} x2={x + 1} y1="0" y2={layout.height} />
        {/each}
        <g class={{ dim: hot !== null }}>
          {#each shapes as { link, color, d, line }, i (i)}
            {#if line === null}
              <path
                {d}
                fill={color}
                class={{ stops: link.stops }}
                role="presentation"
                onpointerenter={() => follow(link)}
              />
            {:else}
              <path
                {d}
                stroke={color}
                stroke-width={line}
                class={["line", link.stops && "stops"]}
              />
              <path class="target" {d} role="presentation" onpointerenter={() => follow(link)} />
            {/if}
          {/each}
          {#each fan as { item, color, d } (item)}
            <path class="line" {d} stroke={color} stroke-width="3" />
            <path class="target" {d} role="presentation" onpointerenter={() => (hot = { item })} />
          {/each}
        </g>
        <g class="hot">
          {#each hotShapes as { color, d, line }, i (i)}
            {#if line === null}<path {d} fill={color} />{:else}
              <path class="line" {d} stroke={color} stroke-width={line} />
            {/if}
          {/each}
          {#each fan as { item, color, d } (item)}
            {#if hotMembers.has(item) || item === hotItem}
              <path class="line" {d} stroke={color} stroke-width={item === hotItem ? 10 : 3} />
            {/if}
          {/each}
          {#if hotItem >= 0}
            <path
              class="line"
              d={wayOf(hotItem, layout.links, bandEdges, hotEnd)}
              stroke={colorOf([hotItem])}
              stroke-width="10"
            />
          {/if}
        </g>
      </svg>
    </div>

    <div class="list">
      {#if message}
        {@render message()}
      {:else}
        <div
          role="listbox"
          aria-label="Tracks"
          tabindex="0"
          aria-activedescendant={rowItems.includes(hotItem) ? `item-${hotItem}` : undefined}
          style:height="{rows.length * ROW}px"
          onkeydown={stepRows}
          onblur={() => (hot = null)}
          onpointerleave={() => (hot = null)}
        >
          <div role="presentation" style:transform="translateY({first * ROW}px)">
            {#each shownRows as row, i (first + i)}
              {@render line(row, rowItems[first + i] ?? -1, first + i)}
            {/each}
          </div>
        </div>
      {/if}
    </div>
  </div>
</div>

{#snippet line(row: Row, item: number, at: number)}
  <div
    class={["row", isPlaying(row) && "playing"]}
    role="option"
    id="item-{item}"
    tabindex="-1"
    aria-selected={item === hotItem}
    aria-posinset={at + 1}
    aria-setsize={rows.length}
    title="Double-click to play from here"
    ondblclick={() => playFrom(at)}
    onpointerenter={() => (hot = { item })}
  >
    <span class="text">
      <span class="name">
        {#if isPlaying(row)}<PlayingMark />{/if}{row.name}
      </span>
      <span class="by">{row.by ?? ""}</span>
    </span>
    <span class="length">{row.durationMs === null ? "" : clock(row.durationMs)}</span>
    <!-- the i key does the same, because the focus stays on the list -->
    <InfoButton uri={row.uri} name={row.name} tabindex={-1} />
  </div>
{/snippet}

<style>
  .area {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
  .grid {
    display: grid;
    align-items: start;
  }
  .cards,
  .side {
    position: sticky;
    top: 0;
    z-index: 2;
    height: 100%;
    border-bottom: 2px solid var(--text);
    background: var(--background);
  }
  .cards > :global(fieldset) {
    height: 100%;
  }
  .side {
    right: 0;
    z-index: 3;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px 16px;
  }
  .scale {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .scale span {
    flex: 1;
    max-width: 140px;
    height: 8px;
    border-radius: 4px;
    background: linear-gradient(
      90deg,
      var(--calmest),
      var(--calm),
      var(--lively),
      var(--energetic)
    );
  }
  .threads:focus-visible {
    outline-offset: -3px;
  }
  svg {
    display: block;
  }
  .gate {
    stroke: var(--text);
    stroke-width: 2;
  }
  .line,
  .target {
    fill: none;
    stroke-linecap: round;
  }
  .target {
    stroke: transparent;
    stroke-width: 16;
  }
  .stops {
    opacity: 0.45;
  }
  g {
    transition: opacity 120ms;
  }
  .dim {
    opacity: 0.25;
  }
  .hot {
    pointer-events: none;
  }
  .list {
    position: sticky;
    right: 0;
    z-index: 1;
    min-height: 100%;
    background: var(--background);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    height: 44px;
    padding: 0 8px 0 12px;
    border-radius: 0 6px 6px 0;
  }
  .row[aria-selected="true"] {
    background: var(--soft);
  }
  .row.playing {
    background: var(--player);
    color: var(--on-player);
  }
  .row.playing[aria-selected="true"] {
    box-shadow: inset 0 0 0 3px var(--calm);
  }
  .text {
    flex: 1;
    min-width: 0;
    line-height: 1.2;
  }
  .name,
  .by {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name {
    font-weight: 600;
  }
  .by {
    font-size: 14px;
  }
  .length {
    font-size: 15px;
    font-variant-numeric: tabular-nums;
  }
  @media (prefers-reduced-motion: reduce) {
    g {
      transition: none;
    }
  }
</style>
