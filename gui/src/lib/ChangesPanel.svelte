<script lang="ts">
  import type { Pending } from "./api";
  import { changes } from "./changes.svelte";
  import { playlists } from "./playlists.svelte";
  import { reload } from "./reload";

  /** What the user has to confirm. */
  let asked = $state.raw<{ uri: string; what: "push" | "discard" } | null>(null);

  function question(playlist: Pending, what: "push" | "discard"): string {
    const isNew = playlist.uri.startsWith("spt:");
    if (what === "push") {
      return isNew
        ? "This makes a new playlist on Spotify."
        : "This changes the playlist on Spotify.";
    }
    return isNew
      ? "The playlist is only in spt, so this deletes it. This can’t be undone."
      : "The playlist goes back to how it is on Spotify. This can’t be undone.";
  }

  function confirm(playlist: Pending): void {
    if (asked?.what === "push") void changes.push(playlist);
    else void changes.discard(playlist);
    asked = null;
  }
</script>

<div class="reload">
  <p>Changes that you made in Spotify show up here after a reload.</p>
  <button disabled={playlists.loading} onclick={reload}>
    {playlists.loading ? "Loading…" : "Reload playlists"}
  </button>
  {#if playlists.error}<p role="alert">Can’t load your playlists: {playlists.error}.</p>{/if}
</div>
<h3 class="heading">Not on Spotify yet</h3>
{#each changes.list as playlist (playlist.uri)}
  <section aria-label={playlist.name}>
    <h4>{playlist.name}</h4>
    <ul>
      {#each playlist.changes as change, i (i)}<li>{change}</li>{/each}
    </ul>
    {#if asked?.uri === playlist.uri}
      <p>{question(playlist, asked.what)}</p>
      <div class="buttons">
        <button class="primary" onclick={() => confirm(playlist)}>
          {asked.what === "push" ? "Send to Spotify" : "Discard changes"}
        </button>
        <button onclick={() => (asked = null)}>Cancel</button>
      </div>
    {:else}
      <div class="buttons">
        <button
          disabled={changes.busy}
          onclick={() => (asked = { uri: playlist.uri, what: "push" })}
        >
          Send to Spotify…
        </button>
        <button
          disabled={changes.busy}
          onclick={() => (asked = { uri: playlist.uri, what: "discard" })}
        >
          Discard…
        </button>
      </div>
    {/if}
  </section>
{/each}
<div role="status">
  {#if changes.busy}
    <p>Working…</p>
  {:else if changes.error}
    <p>{changes.error}.</p>
  {:else if changes.message}
    <p>{changes.message}.</p>
  {:else if changes.list.length === 0}
    <p>Everything is on Spotify.</p>
  {/if}
</div>

<style>
  section {
    padding-bottom: 16px;
    margin-bottom: 16px;
    border-bottom: 1px solid var(--library);
  }
  .reload {
    margin-bottom: 24px;
  }
  .reload p + button + p {
    margin-top: 12px;
  }
  .heading {
    margin: 0 0 12px;
    font-size: 18px;
  }
  h4 {
    margin: 0;
    font-size: 16px;
    overflow-wrap: anywhere;
  }
  ul {
    margin: 4px 0 12px;
    padding: 0;
    list-style: none;
  }
  p {
    margin: 0 0 12px;
    overflow-wrap: anywhere;
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
</style>
