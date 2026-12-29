<script lang="ts">
  import { pipeline } from "./pipeline.svelte";
  import StepCard from "./StepCard.svelte";

  function count(index: number): number | undefined {
    return pipeline.current ? pipeline.result?.steps[index]?.length : undefined;
  }

  function error(index: number): string {
    const { result, current } = pipeline;
    return current && result?.error && index === result.steps.length ? result.error : "";
  }
</script>

<!-- typed text that can't be parsed would be lost if a control changed the steps -->
<fieldset disabled={pipeline.textError !== ""} aria-label="Steps">
  {#each pipeline.steps as step, i (i)}
    <StepCard {step} index={i} count={count(i)} error={error(i)} />
  {/each}
</fieldset>

<style>
  /* all cards have the same width, because the threads below them do */
  fieldset {
    display: grid;
    grid-auto-columns: minmax(0, 1fr);
    grid-auto-flow: column;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }
  fieldset:disabled {
    opacity: 0.6;
  }
</style>
