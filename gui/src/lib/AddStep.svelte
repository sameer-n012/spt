<script lang="ts">
  import { anyValue, findKey } from "./keys";
  import { pipeline } from "./pipeline.svelte";
  import { playlists } from "./playlists.svelte";
  import type { Control } from "./steps";

  // new steps change as little as possible until the user sets them
  const tempo = findKey("tempo");
  let choices = $derived.by(() => {
    const source = pipeline.steps[0]?.control;
    const other = playlists.list.find((p) => source?.kind !== "list" || p.uri !== source.item);
    const list: [string, Control][] = [
      [
        "Filter",
        {
          kind: "filter",
          conditions: [{ key: "tempo", value: tempo ? anyValue(tempo) : "0.." }],
        },
      ],
      ["Sort", { kind: "sort", by: "name", desc: false }],
      ["Shuffle", { kind: "shuffle", by: "balanced" }],
      ["Keep first", { kind: "head", n: 25 }],
      ["Keep last", { kind: "tail", n: 25 }],
      ["Remove repeats", { kind: "unique" }],
    ];
    if (other) {
      list.splice(2, 0, [
        "Most similar to a playlist",
        { kind: "closest", to: other.uri, skipMissing: false },
      ]);
    }
    return list;
  });

  function add(event: Event & { currentTarget: HTMLSelectElement }): void {
    const choice = choices[Number(event.currentTarget.value)];
    event.currentTarget.value = "";
    if (choice) pipeline.add(choice[1]);
  }
</script>

<select aria-label="Add a step" value="" disabled={pipeline.textError !== ""} onchange={add}>
  <option value="" disabled>Add a step</option>
  {#each choices as [label], i (label)}<option value={i}>{label}</option>{/each}
</select>

<style>
  select {
    width: 100%;
    font-weight: 600;
  }
</style>
