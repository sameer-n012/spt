<script lang="ts">
  import Dialog from "./Dialog.svelte";
  import { info } from "./info.svelte";
  import { capitalized } from "./titles";

  let { name }: { name: string } = $props();

  const LABELS: Record<string, string> = { uri: "URI" };
</script>

<Dialog title={name} onclose={() => info.close()}>
  {#if info.facts}
    <p class="kind">{capitalized(info.facts.kind)}</p>
    <dl>
      {#each info.facts.fields as { label, parts } (label)}
        <dt>{LABELS[label] ?? capitalized(label)}</dt>
        <dd class={{ code: label === "uri" }}>
          {#each parts as { text, uri }, i (i)}
            {i > 0 ? ", " : ""}{#if uri}<button class="link" onclick={() => info.follow(uri, text)}>
                {text}
              </button>{:else}{text}{/if}
          {/each}
        </dd>
      {/each}
    </dl>
  {:else if info.error}
    <p role="alert">Can’t load this: {info.error}.</p>
  {:else}
    <p role="status">Loading…</p>
  {/if}
  <div class="buttons">
    {#if info.error}<button onclick={() => info.retry()}>Try again</button>{/if}
    {#if info.hasBack}<button onclick={() => info.back()}>Back</button>{/if}
    <button onclick={() => info.close()}>Close</button>
  </div>
</Dialog>

<style>
  p {
    margin: 0 0 16px;
    overflow-wrap: anywhere;
  }
  .kind {
    margin-top: -10px;
  }
  dl {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 8px 20px;
    margin: 0 0 20px;
  }
  dt {
    font-weight: 600;
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
    user-select: text;
  }
  .code {
    font: 500 14px/1.5 var(--mono);
  }
  .link {
    min-height: 0;
    padding: 0;
    border: 0;
    border-radius: 2px;
    text-align: left;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .buttons {
    display: flex;
    gap: 8px;
  }
</style>
