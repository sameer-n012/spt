<script lang="ts">
  import { onMount } from "svelte";
  import { changes } from "./changes.svelte";
  import { pipeline } from "./pipeline.svelte";
  import { playlists } from "./playlists.svelte";
  import InfoButton from "./InfoButton.svelte";
  import { reload } from "./reload";
  import { withoutQuotes } from "./steps";

  let { onsettings }: { onsettings: () => void } = $props();

  const GROUPS = [
    ["own", "Your playlists"],
    ["local", "Only in spt"],
    ["followed", "Followed"],
  ] as const;

  let searchText = $state("");

  let groups = $derived(
    GROUPS.map(([kind, title]) => ({
      kind,
      title,
      lists: playlists.list.filter((p) => p.kind === kind),
    })).filter((g) => g.lists.length > 0),
  );

  let source = $derived(pipeline.steps[0]?.control);
  let picked = $derived(source?.kind === "list" ? source.item : "");

  function search(event: SubmitEvent): void {
    event.preventDefault();
    const text = searchText.trim();
    if (text) pipeline.open({ kind: "search", text });
  }

  onMount(() => {
    void playlists.load();
    void changes.load();
  });
</script>

<nav aria-label="Library">
  <strong>spt</strong>
  <form role="search" onsubmit={search}>
    <label for="search">Search Spotify</label>
    <input
      id="search"
      type="search"
      placeholder="Track or artist"
      autocomplete="off"
      bind:value={() => searchText, (text) => (searchText = withoutQuotes(text))}
    />
  </form>

  <div class="playlists" aria-busy={playlists.loading}>
    {#each groups as group (group.kind)}
      <section aria-labelledby="group-{group.kind}">
        <h2 id="group-{group.kind}">{group.title}</h2>
        <ul>
          {#each group.lists as playlist (playlist.uri)}
            <li>
              <button
                class="playlist"
                aria-current={playlist.uri === picked}
                onclick={() => pipeline.open({ kind: "list", item: playlist.uri })}
              >
                <span class="name">{playlist.name}</span>
                {#if playlist.count !== null}<span>{playlist.count}</span>{/if}
              </button>
              <InfoButton uri={playlist.uri} name={playlist.name} />
            </li>
          {/each}
        </ul>
      </section>
    {/each}
    {#if playlists.error}
      <p role="alert">Can’t load your playlists: {playlists.error}.</p>
      <button disabled={playlists.loading} onclick={reload}>Try again</button>
    {:else if playlists.loading && playlists.list.length === 0}
      <p role="status">Loading your playlists…</p>
    {:else if playlists.list.length === 0}
      <p>You have no playlists yet. Search for a track to start.</p>
    {/if}
  </div>

  <footer>
    <button onclick={onsettings}>
      Settings
      {#if changes.list.length > 0}
        <span class="badge" title="Playlists with changes that are not on Spotify yet">
          {changes.list.length}
        </span>
      {/if}
    </button>
  </footer>
</nav>

<style>
  nav {
    display: flex;
    flex-direction: column;
    gap: 20px;
    min-height: 0;
    padding: 24px 0 16px;
    background: var(--library);
  }
  strong {
    padding: 0 24px;
    font-size: 30px;
    line-height: 1;
  }
  form,
  footer {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 0 16px;
  }
  label {
    padding: 0 8px;
    font-weight: 600;
  }
  input {
    width: 100%;
    height: 44px;
    padding: 0 12px;
    border: 0;
    border-radius: 6px;
    background: var(--background);
  }
  .playlists {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 16px;
  }
  section {
    margin-bottom: 20px;
  }
  h2 {
    margin: 0 0 4px;
    padding: 0 8px;
    font-size: 16px;
    font-weight: 600;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  p {
    margin: 0;
    padding: 0 8px;
    overflow-wrap: anywhere;
  }
  li {
    display: flex;
    align-items: center;
  }
  .playlist {
    flex: 1;
    min-width: 0;
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    padding: 0 8px;
    border: 0;
    font-weight: 400;
    text-align: left;
  }
  .playlist:hover {
    background: color-mix(in srgb, var(--picked) 50%, transparent);
  }
  .playlist[aria-current="true"] {
    background: var(--picked);
    font-weight: 600;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  footer button {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
  }
</style>
