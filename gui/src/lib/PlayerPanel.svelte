<script lang="ts">
  import { onMount } from "svelte";
  import AddToPlaylist from "./AddToPlaylist.svelte";
  import { COIL_SIZE, coilOf } from "./coil";
  import { onPlayerColor } from "./colors";
  import { features } from "./features.svelte";
  import InfoButton from "./InfoButton.svelte";
  import { clock } from "./keys";
  import { player } from "./player.svelte";
  import { themes } from "./themes.svelte";

  const TABS = [
    ["next", "Up next"],
    ["recent", "Recent"],
  ] as const;
  const REPEAT = { off: "Repeat", all: "Repeat all", one: "Repeat one" } as const;

  let tabs = $state<HTMLElement>();
  let list = $derived(player.lists[player.tab]);
  let now = $derived(player.now);
  let item = $derived(now?.item ?? null);
  let part = $derived(player.duration > 0 ? player.progress / player.duration : 0);
  let coil = $derived(coilOf(player.duration));
  let color = $derived.by(() => {
    const energy = item && features.of(item)?.energy;
    return themes.shown && typeof energy === "number"
      ? onPlayerColor(themes.shown, energy)
      : "var(--text)";
  });

  // the active device is not always in the list
  let devices = $derived.by(() => {
    const active = now?.device;
    const listed = player.devices.some((d) => d.id === active?.id);
    return active && !listed ? [active, ...player.devices] : player.devices;
  });

  const MESSAGE_MS = 8_000;
  let added = $state("");
  let timer: ReturnType<typeof setTimeout> | undefined;
  function showAdded(message: string): void {
    clearTimeout(timer);
    added = message;
    timer = setTimeout(() => (added = ""), MESSAGE_MS);
  }

  function pick(event: Event & { currentTarget: HTMLSelectElement }): void {
    const device = devices[event.currentTarget.selectedIndex - (now ? 0 : 1)];
    if (device) void player.pick(device);
  }

  // there are two tabs, so both keys go to the other one
  function switchTab(event: KeyboardEvent): void {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    const other = player.tab === "next" ? "recent" : "next";
    player.open(other);
    tabs?.querySelector<HTMLElement>(`#tab-${other}`)?.focus();
  }

  onMount(() => {
    const update = (): void => player.show(!document.hidden);
    document.addEventListener("visibilitychange", update);
    update();
    void player.loadDevices();
    return () => {
      document.removeEventListener("visibilitychange", update);
      player.show(false);
    };
  });
</script>

<aside aria-label="Player">
  {#if now}
    <svg viewBox="{-COIL_SIZE / 2} {-COIL_SIZE / 2} {COIL_SIZE} {COIL_SIZE}" aria-hidden="true">
      {#if player.duration > 0}
        <path class="rest" d={coil.path(1)} stroke-width={coil.width} />
        <path d={coil.path(part)} stroke={color} stroke-width={coil.width} />
        <text text-anchor="middle" y="6">{clock(player.progress)}</text>
      {/if}
    </svg>
    <div class="title">
      <h2>{item?.name ?? "Something without a name"}</h2>
      {#if item?.by}<p>{item.by}</p>{/if}
      {#if item}
        <div class="tools">
          <AddToPlaylist row={item} onresult={showAdded} />
          <InfoButton uri={item.uri} name={item.name} />
        </div>
      {/if}
    </div>
    {#if added}<p role="status">{added}.</p>{/if}
    {#if player.duration > 0}
      <div>
        <input
          type="range"
          aria-label="Position"
          aria-valuetext={clock(player.progress)}
          min="0"
          max={player.duration}
          step="1000"
          value={player.progress}
          oninput={(e) => player.dragSeek(e.currentTarget.valueAsNumber)}
          onchange={(e) => player.seek(e.currentTarget.valueAsNumber)}
        />
        <p class="times">
          <span>{clock(player.progress)}</span><span>{clock(player.duration)}</span>
        </p>
      </div>
    {/if}
    <div class="buttons">
      <button aria-label="Previous" title="Previous" onclick={() => player.skip("previous")}>
        <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M3 3h3v14H3zM18 3v14L7 10z" /></svg>
      </button>
      <button class="main" onclick={() => player.toggle()}>
        {now.isPlaying ? "Pause" : "Play"}
      </button>
      <button aria-label="Next" title="Next" onclick={() => player.skip("next")}>
        <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M14 3h3v14h-3zM2 3v14l11-7z" /></svg>
      </button>
    </div>
    <div class="buttons modes">
      <button aria-pressed={now.shuffle} onclick={() => player.toggleShuffle()}>Shuffle</button>
      <button
        aria-pressed={now.repeat !== "off"}
        title="Repeat: off, all, one"
        onclick={() => player.cycleRepeat()}
      >
        {REPEAT[now.repeat]}
      </button>
    </div>
  {:else if player.known}
    <div class="title">
      <h2>Nothing is playing</h2>
      <p>
        {#if player.devices.length > 0}
          Pick a device to play on.
        {:else}
          Open Spotify on a phone, computer or speaker. It then shows up here.
        {/if}
      </p>
    </div>
  {/if}

  {#if player.error}<p role="alert">{player.error}.</p>{/if}

  {#if now && player.volume !== null}
    <label>
      <span class="times"><span>Volume</span><span>{player.volume}%</span></span>
      <input
        type="range"
        min="0"
        max="100"
        value={player.volume}
        oninput={(e) => player.dragVolume(e.currentTarget.valueAsNumber)}
        onchange={(e) => player.setVolume(e.currentTarget.valueAsNumber)}
      />
    </label>
  {/if}

  {#if devices.length > 0}
    <!-- devices come and go, so the list is read again before it opens -->
    <select
      aria-label="Device"
      value={now?.device?.id ?? ""}
      onfocus={() => player.loadDevices()}
      onchange={pick}
    >
      {#if !now}<option value="" disabled>Pick a device</option>{/if}
      {#each devices as device, i (i)}
        <option value={device.id ?? ""}>{device.name}</option>
      {/each}
    </select>
  {:else if player.known && !now}
    <button onclick={() => player.refresh()}>Look again</button>
  {/if}

  {#if player.known}
    <section>
      <div
        class="tabs"
        role="tablist"
        tabindex="-1"
        aria-label="Tracks before and after"
        bind:this={tabs}
        onkeydown={switchTab}
      >
        {#each TABS as [id, label] (id)}
          <button
            role="tab"
            id="tab-{id}"
            aria-selected={player.tab === id}
            aria-controls="tab-list"
            tabindex={player.tab === id ? 0 : -1}
            onclick={() => player.open(id)}
          >
            {label}
          </button>
        {/each}
      </div>
      <!-- can be focused, so that the keys scroll it -->
      <div id="tab-list" role="tabpanel" tabindex="0" aria-labelledby="tab-{player.tab}">
        {#if list?.length}
          <ol>
            {#each list as row, i (i)}
              <li>
                <div><span class="name">{row.name}</span><span>{row.by ?? ""}</span></div>
                <InfoButton uri={row.uri} name={row.name} />
              </li>
            {/each}
          </ol>
        {:else if player.listError}
          <p>Can’t load this list: {player.listError}.</p>
        {:else if !list}
          <p>Loading…</p>
        {:else}
          <p>{player.tab === "next" ? "Nothing comes next." : "Nothing was played yet."}</p>
        {/if}
      </div>
    </section>
  {/if}
</aside>

<style>
  /* the shared styles of buttons and inputs use these colors */
  aside {
    --text: var(--on-player);
    --background: var(--player);
    color-scheme: var(--player-scheme);
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-height: 0;
    padding: 20px 20px 0;
    overflow-y: auto;
    background: var(--player);
    color: var(--text);
  }
  aside > :global(*) {
    flex: none;
  }
  aside > svg {
    width: 100%;
    max-height: 212px;
  }
  svg path {
    fill: none;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .rest {
    stroke: var(--text);
    opacity: 0.2;
  }
  text {
    fill: var(--text);
    font-size: 19px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  h2,
  p {
    margin: 0;
    overflow-wrap: anywhere;
  }
  h2 {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    font-size: 24px;
    line-height: 1.25;
  }
  .title {
    position: relative; /* for the menu of the playlists */
  }
  .title p {
    margin-top: 6px;
  }
  .tools {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 10px;
  }
  .times {
    display: flex;
    justify-content: space-between;
    font-variant-numeric: tabular-nums;
  }
  .buttons {
    display: flex;
    gap: 8px;
  }
  .buttons button {
    display: grid;
    place-items: center;
    padding: 0 14px;
  }
  .buttons .main {
    flex: 1;
    border-color: var(--text);
    background: var(--text);
    color: var(--background);
  }
  .buttons svg {
    width: 18px;
    height: 18px;
  }
  .buttons path {
    fill: currentcolor;
  }
  .modes button {
    flex: 1;
    min-height: 36px;
    padding: 0 8px;
  }
  .modes button[aria-pressed="true"] {
    background: var(--text);
    color: var(--background);
  }
  .tabs {
    display: flex;
    gap: 18px;
  }
  .tabs button {
    min-height: 32px;
    padding: 0;
    border: 0;
    border-bottom: 3px solid transparent;
    border-radius: 0;
  }
  .tabs button[aria-selected="true"] {
    border-color: var(--text);
  }
  section {
    flex: 1 1 120px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-height: 120px;
  }
  [role="tabpanel"] {
    flex: 1;
    min-height: 0;
    padding-bottom: 16px;
    overflow-y: auto;
  }
  ol {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 5px 0;
    font-size: 14px;
    line-height: 1.25;
  }
  li div {
    flex: 1;
    min-width: 0;
  }
  li span {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name {
    font-size: 16px;
    font-weight: 600;
  }
</style>
