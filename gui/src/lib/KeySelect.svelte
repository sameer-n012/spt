<script lang="ts">
  import { findKey, KEYS } from "./keys";

  interface Props {
    label: string;
    value: string;
    onchange: (name: string) => void;
  }
  let { label, value, onchange }: Props = $props();
</script>

<select aria-label={label} {value} onchange={(e) => onchange(e.currentTarget.value)}>
  <!-- a typed key that does not exist -->
  {#if !findKey(value)}<option {value}>{value}</option>{/if}
  {#each KEYS as key (key.name)}<option value={key.name}>{key.label}</option>{/each}
</select>

<style>
  select {
    width: 100%;
  }
</style>
