<script lang="ts">
  import { actions, tracks } from "./actions.svelte";
  import type { Row } from "./api";
  import Dialog from "./Dialog.svelte";

  interface Props {
    /** The tracks when the dialog opened. */
    rows: Row[];
    onclose: () => void;
  }
  let { rows, onclose }: Props = $props();

  let name = $state("");
  let local = $state(false);
  let isPublic = $state(false);

  async function submit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (await actions.save(rows, name.trim(), isPublic, local)) onclose();
  }
</script>

<Dialog title="Save {tracks(rows.length)} as a playlist" {onclose}>
  <form onsubmit={submit}>
    <label class="name">
      Name
      <input bind:value={name} required pattern=".*\S.*" maxlength="100" autocomplete="off" />
    </label>
    <fieldset>
      <legend>Where</legend>
      <label class="choice">
        <input type="radio" name="where" value={false} bind:group={local} />
        <span>On Spotify</span>
      </label>
      <label class="choice">
        <input type="radio" name="where" value={true} bind:group={local} />
        <span>Only in spt, until you send it to Spotify</span>
      </label>
    </fieldset>
    <label class="choice">
      <input type="checkbox" bind:checked={isPublic} />
      <span>Show it on your public Spotify profile</span>
    </label>
    {#if actions.error}<p role="alert">Not saved: {actions.error}.</p>{/if}
    <div class="buttons">
      <button class="primary" disabled={actions.busy}>
        {actions.busy ? "Saving…" : "Save playlist"}
      </button>
      <button type="button" onclick={onclose}>Cancel</button>
    </div>
  </form>
</Dialog>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .name {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-weight: 600;
  }
  .name input {
    height: 44px;
    padding: 0 12px;
    border: 2px solid var(--text);
    border-radius: 6px;
    background: var(--background);
    font-weight: 400;
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
  }
  legend {
    padding: 0;
    font-weight: 600;
  }
  .choice {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 36px;
  }
  .choice input {
    flex: none;
    width: 20px;
    height: 20px;
    margin: 0;
    accent-color: var(--text);
  }
  p {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .buttons {
    display: flex;
    gap: 8px;
  }
</style>
