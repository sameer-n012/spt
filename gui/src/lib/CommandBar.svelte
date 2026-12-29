<script lang="ts">
  import { pipeline } from "./pipeline.svelte";
  import { view } from "./view.svelte";

  let field: HTMLTextAreaElement;

  // as high as its text
  $effect(() => {
    void pipeline.text;
    field.style.height = "auto";
    field.style.height = `${field.scrollHeight}px`;
  });

  function onkeydown(event: KeyboardEvent): void {
    // while an input method is open, Return picks its suggestion
    if (event.key !== "Enter" || event.isComposing) return;
    event.preventDefault();
    void submit();
  }

  async function submit(): Promise<void> {
    await pipeline.type(field.value);
    if (!pipeline.textError) await pipeline.run();
  }
</script>

<div class="bar">
  <div class="top">
    <label for="command">Command</label>
    <!-- says what it changes to -->
    <button
      title={view.threads ? "Show only a table of the tracks" : "Show the threads of the tracks"}
      onclick={() => view.setThreads(!view.threads)}
    >
      {view.threads ? "Tracks" : "Threads"}
    </button>
  </div>
  <textarea
    id="command"
    bind:this={field}
    rows="1"
    spellcheck="false"
    autocapitalize="off"
    placeholder="recent 50 > unique > head -n 20"
    aria-invalid={pipeline.textError !== ""}
    aria-describedby="command-note"
    value={pipeline.text}
    oninput={(e) => void pipeline.type(e.currentTarget.value.replaceAll("\n", " "))}
    {onkeydown}></textarea>
  <p id="command-note" role="status">
    {#if pipeline.textError}
      {pipeline.textError}.
    {:else if !pipeline.current && !pipeline.loading}
      Press Return to update the tracks.
    {:else if pipeline.steps.some((s) => s.skipped)}
      Steps that play or save something don’t run here. Use the buttons below the tracks.
    {:else if view.error}
      The view was not saved: {view.error}.
    {/if}
  </p>
</div>

<style>
  .bar {
    padding: 10px 24px 8px;
    border-bottom: 2px solid var(--text);
  }
  .top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 6px;
  }
  label {
    font-weight: 600;
  }
  button {
    min-height: 32px;
    padding: 0 12px;
  }
  textarea {
    display: block;
    width: 100%;
    max-height: 160px;
    padding: 8px 12px;
    border: 2px solid var(--text);
    border-radius: 6px;
    background: var(--background);
    font: 500 16px/1.5 var(--mono);
    overflow-wrap: anywhere;
    resize: none;
  }
  p {
    min-height: 1.35em;
    margin: 6px 0 0;
    overflow-wrap: anywhere;
  }
</style>
