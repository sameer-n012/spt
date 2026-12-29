<script lang="ts">
  import KeySelect from "./KeySelect.svelte";
  import { anyValue, describeRange, findKey, parseRange, printRange } from "./keys";
  import { withoutQuotes, type Condition } from "./steps";

  interface Props {
    condition: Condition;
    onchange: (condition: Condition) => void;
  }
  let { condition, onchange }: Props = $props();

  let key = $derived(findKey(condition.key));
  // the slider positions. an open end of the range is at the end of its slider
  let range = $derived.by(() => {
    if (key?.type !== "number") return null;
    const [low, high] = parseRange(condition.value);
    return { key, low: low ?? key.min, high: high ?? key.max };
  });

  function pickKey(name: string): void {
    const next = findKey(name);
    if (next) onchange({ key: next.name, value: anyValue(next) });
  }

  function setRange(low: number, high: number): void {
    if (range) onchange({ key: range.key.name, value: printRange(range.key, low, high) });
  }

  function setValue(value: string): void {
    onchange({ key: condition.key, value });
  }
</script>

<KeySelect label="Filter by" value={condition.key} onchange={pickKey} />
{#if range}
  <div>{describeRange(range.key, condition.value)}</div>
  <input
    type="range"
    aria-label="Lowest {range.key.label.toLowerCase()}"
    aria-valuetext={range.key.show(range.low)}
    min={range.key.min}
    max={range.key.max}
    step={range.key.step}
    value={range.low}
    oninput={(e) => {
      if (range) setRange(Math.min(e.currentTarget.valueAsNumber, range.high), range.high);
    }}
  />
  <input
    type="range"
    aria-label="Highest {range.key.label.toLowerCase()}"
    aria-valuetext={range.key.show(range.high)}
    min={range.key.min}
    max={range.key.max}
    step={range.key.step}
    value={range.high}
    oninput={(e) => {
      if (range) setRange(range.low, Math.max(e.currentTarget.valueAsNumber, range.low));
    }}
  />
{:else if key?.type === "bool"}
  <select
    aria-label={key.label}
    value={condition.value}
    onchange={(e) => setValue(e.currentTarget.value)}
  >
    <option value="true">Yes</option>
    <option value="false">No</option>
  </select>
{:else}
  <input
    class="text"
    aria-label="Text to look for"
    placeholder="Contains"
    autocomplete="off"
    value={condition.value}
    oninput={(e) => setValue(withoutQuotes(e.currentTarget.value))}
  />
{/if}

<style>
  .text,
  select {
    width: 100%;
  }
  .text {
    height: 44px;
    padding: 0 10px;
    border: 2px solid var(--text);
    border-radius: 6px;
    background: var(--background);
  }
</style>
