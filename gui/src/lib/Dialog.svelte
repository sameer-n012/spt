<script lang="ts">
  import { onMount, type Snippet } from "svelte";

  interface Props {
    title: string;
    onclose: () => void;
    /** Escape was pressed. preventDefault keeps the dialog open. */
    oncancel?: (event: Event) => void;
    wide?: boolean;
    children: Snippet;
  }
  let { title, onclose, oncancel, wide = false, children }: Props = $props();

  let dialog: HTMLDialogElement;
  onMount(() => dialog.showModal());
</script>

<!-- the browser keeps the focus inside, and closes it with Escape -->
<dialog bind:this={dialog} class={{ wide }} aria-label={title} {onclose} {oncancel}>
  <h2>{title}</h2>
  {@render children()}
</dialog>

<style>
  dialog {
    width: min(460px, calc(100vw - 32px));
    max-height: calc(100vh - 32px);
    padding: 24px;
    overflow-y: auto;
    border: 2px solid var(--text);
    border-radius: 10px;
    background: var(--background);
    color: var(--text);
  }
  .wide {
    width: min(640px, calc(100vw - 32px));
  }
  dialog::backdrop {
    background: rgb(0 0 0 / 0.45);
  }
  h2 {
    overflow-wrap: anywhere;
    margin: 0 0 16px;
    font-size: 24px;
    line-height: 1.2;
  }
</style>
