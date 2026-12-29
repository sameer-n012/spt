<script lang="ts">
  // The three areas of the window.
  import ActionBar from "./ActionBar.svelte";
  import AddStep from "./AddStep.svelte";
  import CommandBar from "./CommandBar.svelte";
  import { info } from "./info.svelte";
  import InfoDialog from "./InfoDialog.svelte";
  import Library from "./Library.svelte";
  import { pipeline } from "./pipeline.svelte";
  import PlayerPanel from "./PlayerPanel.svelte";
  import SettingsDialog from "./SettingsDialog.svelte";
  import Steps from "./Steps.svelte";
  import ThreadView from "./ThreadView.svelte";
  import TrackTable from "./TrackTable.svelte";
  import { view } from "./view.svelte";

  let settingsOpen = $state(false);
  let caption = $state("");
  let rows = $derived(pipeline.rows);
  let failed = $derived(pipeline.error || pipeline.result?.error);
</script>

<div class="workbench">
  <Library onsettings={() => (settingsOpen = true)} />
  <main aria-busy={pipeline.loading}>
    <CommandBar />
    {#if pipeline.steps.length === 0}
      <div class="message">
        <h1>Pick a playlist to start</h1>
        <p>Or search Spotify, or type a command, and work with the tracks.</p>
      </div>
    {:else}
      {#if view.threads}
        <div class={["tracks", !pipeline.current && "old"]}>
          <ThreadView message={rows.length > 0 && !failed ? null : message} bind:caption />
        </div>
      {:else}
        <div class="steps">
          <div class="cards" style:min-width="{pipeline.steps.length * 152}px"><Steps /></div>
          <div class="add"><AddStep /></div>
        </div>
        {#if rows.length > 0 && !failed}
          <div class={["tracks", !pipeline.current && "old"]}><TrackTable {rows} /></div>
        {:else}
          {@render message()}
        {/if}
      {/if}
      <ActionBar caption={view.threads ? caption : ""} />
    {/if}
  </main>
  <PlayerPanel />
</div>
{#if settingsOpen}<SettingsDialog onclose={() => (settingsOpen = false)} />{/if}
{#if info.item}<InfoDialog name={info.item.name} />{/if}

{#snippet message()}
  <div class="message">
    {#if pipeline.loading}
      <p role="status">Loading tracks…</p>
    {:else if pipeline.error}
      <p role="alert">Can’t load the tracks: {pipeline.error}.</p>
    {:else if pipeline.result?.error}
      <p>Step {pipeline.result.steps.length + 1} didn’t work, so there are no tracks.</p>
    {:else if pipeline.result?.steps[0]?.length}
      <p>The steps leave no tracks. Change a filter to let more through.</p>
    {:else if pipeline.result}
      <p>No tracks here. Pick another playlist or try other words.</p>
    {/if}
    {#if failed && !pipeline.loading}
      <button onclick={() => pipeline.run()}>Try again</button>
    {/if}
  </div>
{/snippet}

<style>
  .workbench {
    display: grid;
    grid-template-columns: 240px minmax(0, 1fr) 268px;
    grid-template-rows: minmax(0, 1fr);
    height: 100%;
  }
  main {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  h1 {
    margin: 0 0 8px;
    font-size: 28px;
    line-height: 1.1;
  }
  p {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .message {
    padding: 24px;
  }
  .message button {
    margin-top: 14px;
  }
  .tracks {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .old {
    opacity: 0.6;
  }
  .steps {
    flex: none;
    display: flex;
    overflow-x: auto;
    border-bottom: 2px solid var(--text);
  }
  .cards {
    flex: 1;
    max-width: calc(100% - 160px);
  }
  .add {
    flex: 0 0 160px;
    padding: 14px 12px;
    border-left: 2px solid var(--text);
  }
</style>
