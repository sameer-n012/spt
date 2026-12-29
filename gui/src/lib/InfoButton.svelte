<script lang="ts">
  import { info } from "./info.svelte";

  interface Props {
    uri: string;
    name: string;
    tabindex?: number;
  }
  let { uri, name, tabindex = 0 }: Props = $props();
</script>

<!-- a double click on a row plays it, a double click here does not -->
<button
  {tabindex}
  aria-label="About {name}"
  title="About {name}"
  onclick={() => info.open(uri, name)}
  ondblclick={(e) => e.stopPropagation()}
>
  <svg viewBox="0 0 20 20" aria-hidden="true">
    <circle cx="10" cy="10" r="8" />
    <path d="M10 9.2v5M10 5.8v0.1" />
  </svg>
</button>

<style>
  button {
    flex: none;
    display: grid;
    place-items: center;
    width: 32px;
    min-height: 32px;
    padding: 0;
    border: 0;
    opacity: 0.65;
  }
  button:hover,
  button:focus-visible {
    opacity: 1;
  }
  svg {
    width: 18px;
    height: 18px;
    fill: none;
    stroke: currentcolor;
    stroke-width: 1.8;
    stroke-linecap: round;
  }
  path {
    stroke-width: 2.2;
  }
</style>
