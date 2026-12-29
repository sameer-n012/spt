<script lang="ts">
  import FilterControl from "./FilterControl.svelte";
  import KeySelect from "./KeySelect.svelte";
  import { pipeline } from "./pipeline.svelte";
  import { playlists } from "./playlists.svelte";
  import type { Condition, Control, Step } from "./steps";
  import { titleOf } from "./titles";

  interface Props {
    step: Step;
    index: number;
    /** Tracks after this step, undefined if not known. */
    count: number | undefined;
    /** Why this step failed, "" if it did not. */
    error: string;
  }
  let { step, index, count, error }: Props = $props();

  const SHUFFLES = [
    ["balanced", "Spread out artists"],
    ["uniform", "Fully random"],
    ["familiar", "Often played first"],
    ["fresh", "Rarely played first"],
  ] as const;

  let control = $derived(step.control);
  let title = $derived(titleOf(step));

  /** Changes some fields of the control. They must belong to its kind. */
  function update(changes: object): void {
    pipeline.set(index, { ...control, ...changes } as Control);
  }

  function setCondition(at: number, condition: Condition): void {
    if (control.kind !== "filter") return;
    update({ conditions: control.conditions.map((c, i) => (i === at ? condition : c)) });
  }

  function setCount(input: HTMLInputElement): void {
    if (control.kind !== "head" && control.kind !== "tail") return;
    if (/^\d{1,6}$/.test(input.value)) update({ n: Number(input.value) });
    else input.value = String(control.n);
  }
</script>

<section aria-label="Step {index + 1}: {title}" class={{ source: index === 0 }}>
  <header>
    <h2>{title}</h2>
    {#if index > 0}
      <div class="tools">
        <button
          class="small"
          aria-label="Move earlier"
          title="Move earlier"
          disabled={index === 1}
          onclick={() => pipeline.move(index, index - 1)}
        >
          ‹
        </button>
        <button
          class="small"
          aria-label="Move later"
          title="Move later"
          disabled={index === pipeline.steps.length - 1}
          onclick={() => pipeline.move(index, index + 1)}
        >
          ›
        </button>
        <button
          class="small"
          aria-label="Remove step"
          title="Remove step"
          onclick={() => pipeline.remove(index)}
        >
          ×
        </button>
      </div>
    {/if}
  </header>

  {#if control.kind === "filter"}
    {#each control.conditions as condition, i (i)}
      <FilterControl {condition} onchange={(c) => setCondition(i, c)} />
    {/each}
  {:else if control.kind === "sort"}
    <KeySelect label="Sort by" value={control.by} onchange={(by) => update({ by })} />
    <label class="check">
      <input
        type="checkbox"
        checked={control.desc}
        onchange={(e) => update({ desc: e.currentTarget.checked })}
      />
      Reverse order
    </label>
  {:else if control.kind === "shuffle"}
    <select
      aria-label="How to shuffle"
      value={control.by}
      onchange={(e) => update({ by: e.currentTarget.value })}
    >
      {#each SHUFFLES as [value, label] (value)}<option {value}>{label}</option>{/each}
    </select>
  {:else if control.kind === "closest"}
    <select
      aria-label="Playlist to compare with"
      value={control.to}
      onchange={(e) => update({ to: e.currentTarget.value })}
    >
      {#if !playlists.list.some((p) => control.kind === "closest" && p.uri === control.to)}
        <option value={control.to}>{control.to}</option>
      {/if}
      {#each playlists.list as p (p.uri)}<option value={p.uri}>{p.name}</option>{/each}
    </select>
    <label class="check">
      <input
        type="checkbox"
        checked={control.skipMissing}
        onchange={(e) => update({ skipMissing: e.currentTarget.checked })}
      />
      Drop tracks without audio data
    </label>
  {:else if control.kind === "head" || control.kind === "tail"}
    <input
      class="count"
      inputmode="numeric"
      aria-label="Number of tracks"
      value={control.n}
      onchange={(e) => setCount(e.currentTarget)}
    />
  {:else if control.kind === "other"}
    <code>{step.text}</code>
  {/if}

  <p class="result">
    {#if error}
      <span role="alert">{error}.</span>
    {:else if step.skipped}
      Not run
    {:else if count !== undefined}
      {count}
      {count === 1 ? "track" : "tracks"}
    {/if}
  </p>
</section>

<style>
  section {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 14px 12px;
    border-left: 2px solid var(--text);
  }
  .source {
    border-left: 0;
    padding-left: 24px;
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    justify-content: space-between;
    gap: 4px;
  }
  h2 {
    margin: 0;
    font-size: 18px;
    line-height: 1.2;
    overflow-wrap: anywhere;
  }
  .source h2 {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
  }
  .tools {
    display: flex;
    flex: none;
  }
  .small {
    width: 24px;
    min-height: 28px;
    padding: 0;
    border: 0;
    font-size: 20px;
    line-height: 1;
  }
  .small:hover:not(:disabled) {
    background: var(--soft);
  }
  select {
    width: 100%;
  }
  .count {
    width: 100%;
    height: 44px;
    padding: 0 10px;
    border: 2px solid var(--text);
    border-radius: 6px;
    background: var(--background);
    font-weight: 700;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 28px;
    line-height: 1.2;
  }
  .check input {
    flex: none;
    width: 20px;
    height: 20px;
    margin: 0;
    accent-color: var(--text);
  }
  code {
    font: 500 14px/1.4 var(--mono);
    overflow-wrap: anywhere;
  }
  .result {
    margin: auto 0 0;
    overflow-wrap: anywhere;
  }
</style>
