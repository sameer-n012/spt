<script lang="ts">
  import type { CommandError } from "./api";

  interface Props {
    serverUrl: string;
    busy: boolean;
    error: CommandError | null;
    onconnect: (url: string) => void;
  }
  let { serverUrl = $bindable(), busy, error, onconnect }: Props = $props();

  // same shape as the threads in the pipeline: two reach the server, one stops
  const threads = [
    { d: "M0 40 H25 C50 40 50 50 75 50 H100", color: "var(--calmest)" },
    { d: "M0 50 H25 C50 50 50 40 75 40 H100", color: "var(--calm)" },
    { d: "M0 60 H62", color: "var(--energetic)" },
  ];

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    onconnect(serverUrl);
  }
</script>

<main>
  <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
    {#each threads as thread (thread.d)}
      <path d={thread.d} style:stroke={thread.color} />
    {/each}
  </svg>
  <form onsubmit={submit}>
    {#if error?.kind === "serverDown"}
      <h1>The spt server isn’t running</h1>
      <p>Start it in a terminal and leave it running, then try again:</p>
      <code>spt-server</code>
    {:else if error}
      <h1>spt can’t connect</h1>
    {:else}
      <h1>Connecting to the spt server</h1>
    {/if}
    {#if error}
      <p role="alert">Details: {error.message}.</p>
    {/if}
    <label for="server-url">Server address</label>
    <input id="server-url" bind:value={serverUrl} spellcheck="false" autocomplete="off" />
    <button class="primary" disabled={busy}>{busy ? "Connecting…" : "Try again"}</button>
  </form>
</main>

<style>
  main {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(0, 3fr);
    height: 100%;
  }
  svg {
    width: 100%;
    height: 100%;
    background: var(--library);
  }
  path {
    fill: none;
    stroke-width: 14px;
    stroke-linecap: round;
    vector-effect: non-scaling-stroke; /* the drawing is stretched to the window */
  }
  form {
    align-self: center;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 14px;
    max-width: 520px;
    padding: 40px;
  }
  h1 {
    margin: 0;
    font-size: 34px;
    line-height: 1.1;
  }
  p {
    margin: 0;
    overflow-wrap: anywhere;
  }
  code {
    padding: 10px 14px;
    border-radius: 6px;
    background: var(--library);
    font: 500 17px var(--mono);
    user-select: all;
  }
  label {
    margin-top: 10px;
    font-weight: 600;
  }
  input {
    width: 100%;
    height: 44px;
    padding: 0 12px;
    border: 2px solid var(--text);
    border-radius: 6px;
    background: var(--background);
  }
</style>
