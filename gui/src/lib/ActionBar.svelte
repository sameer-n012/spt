<script lang="ts">
  // Below the tracks: what is shown, and what can be done with it.
  import { actions, MAX_QUEUE, tracks } from "./actions.svelte";
  import type { Row } from "./api";
  import { clock } from "./keys";
  import { pipeline } from "./pipeline.svelte";
  import SaveDialog from "./SaveDialog.svelte";

  /** caption: the track that is followed, "" if none is. */
  let { caption }: { caption: string } = $props();

  const ASK_ABOVE = 20; // tracks for the queue

  let rows = $derived(pipeline.rows);
  let length = $derived(clock(rows.reduce((sum, r) => sum + (r.durationMs ?? 0), 0)));
  let ready = $derived(
    pipeline.current && rows.length > 0 && !pipeline.result?.error && !actions.busy,
  );
  /** The tracks that the user has to confirm for the queue. */
  let asked = $state.raw<Row[] | null>(null);
  let saving = $state.raw<Row[] | null>(null);

  $effect(() => {
    void rows;
    asked = null;
  });

  function queue(): void {
    if (rows.length > ASK_ABOVE && rows.length <= MAX_QUEUE) asked = rows;
    else void actions.queue(rows);
  }

  function save(): void {
    actions.error = "";
    saving = rows;
  }

  function confirmed(): void {
    if (asked) void actions.queue(asked);
    asked = null;
  }
</script>

<div class="actions">
  {#if asked}
    <p role="status">
      Add {tracks(asked.length)} to the queue? Spotify can’t take them out again.
    </p>
    <button class="primary" onclick={confirmed}>Add to queue</button>
    <button onclick={() => (asked = null)}>Cancel</button>
  {:else}
    <p role="status" class={{ long: actions.error !== "" }}>
      {#if actions.error && !saving}
        {actions.error}.
      {:else if actions.busy}
        Working…
      {:else if actions.message}
        {actions.message}.
      {:else if pipeline.loading}
        Updating…
      {:else if caption}
        {caption}
      {:else}
        {tracks(rows.length)}, {length}
      {/if}
    </p>
    <button class="primary" disabled={!ready} onclick={() => actions.play(rows)}>Play</button>
    <button disabled={!ready} onclick={queue}>Add to queue</button>
    <button disabled={!ready} onclick={save}>Save as playlist…</button>
  {/if}
</div>
{#if saving}<SaveDialog rows={saving} onclose={() => (saving = null)} />{/if}

<style>
  .actions {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: auto;
    padding: 8px 16px 8px 24px;
    border-top: 2px solid var(--text);
  }
  button {
    flex: none;
  }
  p {
    flex: 1;
    min-width: 0;
    margin: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .long {
    white-space: normal;
  }
</style>
