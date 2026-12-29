<script lang="ts">
  import { onMount } from "svelte";
  import { COLOR_FIELDS, hardToRead, isColor, type ColorField } from "./colors";
  import { themes } from "./themes.svelte";

  let deleting = $state(false);
  let draft = $derived(themes.draft);
  let file = $derived(themes.current?.file);
  let hard = $derived(themes.shown ? hardToRead(themes.shown) : []);

  onMount(() => {
    void themes.load();
  });

  function setColor(field: ColorField, value: string): void {
    if (themes.draft && isColor(value)) themes.draft.theme[field] = value.toLowerCase();
  }

  function pick(name: string): void {
    deleting = false;
    void themes.choose(name);
  }

  async function remove(file: string): Promise<void> {
    await themes.remove(file);
    deleting = false;
  }

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    void themes.save();
  }
</script>

<section aria-label="Theme">
  {#if draft}
    <form onsubmit={submit}>
      <h3>{draft.file ? "Edit theme" : "New theme"}</h3>
      <label class="name">
        Name
        <input bind:value={draft.theme.name} maxlength="40" required autocomplete="off" />
      </label>
      {#each COLOR_FIELDS as [field, label] (field)}
        <div class="color">
          <input
            type="color"
            aria-label="{label} color"
            value={draft.theme[field]}
            oninput={(e) => setColor(field, e.currentTarget.value)}
          />
          <span>{label}</span>
          <input
            class="code"
            aria-label="{label} color code"
            value={draft.theme[field]}
            maxlength="7"
            spellcheck="false"
            autocomplete="off"
            oninput={(e) => setColor(field, e.currentTarget.value)}
            onblur={(e) => (e.currentTarget.value = draft.theme[field])}
          />
        </div>
      {/each}
      {#if hard.length > 0}
        <p role="status">
          Text is hard to read on the {hard.join(" and ")} color. Pick a darker or lighter text color.
        </p>
      {/if}
      {#if themes.error}<p role="alert">Not saved: {themes.error}.</p>{/if}
      <div class="buttons">
        <button class="primary">Save theme</button>
        <button type="button" onclick={() => themes.cancel()}>Cancel</button>
      </div>
    </form>
  {:else}
    <div class="themes">
      {#each themes.list as { theme } (theme.name)}
        <button
          class="theme"
          aria-pressed={theme === themes.shown}
          style:background={theme.background}
          style:color={theme.text}
          onclick={() => pick(theme.name)}
        >
          <span class="sample" aria-hidden="true">
            <span style:background={theme.library}></span>
            <span class="threads">
              {#each [theme.calmest, theme.calm, theme.energetic] as color (color)}
                <span style:background={color}></span>
              {/each}
            </span>
            <span style:background={theme.player}></span>
          </span>
          <span class="label">{theme.name}</span>
        </button>
      {/each}
    </div>
    {#if themes.list.length > 0 && !themes.current}
      <p role="status">The theme {themes.chosen} can’t be used, so the default is shown.</p>
    {/if}
    {#each themes.badFiles as bad (bad.file)}
      <p role="status">Can’t use themes/{bad.file}: {bad.message}.</p>
    {/each}
    {#if themes.error}<p role="alert">{themes.error}.</p>{/if}
    {#if deleting && file}
      <p>Delete {themes.chosen}? This can’t be undone.</p>
      <div class="buttons">
        <button class="primary" onclick={() => remove(file)}>Delete theme</button>
        <button onclick={() => (deleting = false)}>Keep it</button>
      </div>
    {:else}
      <div class="buttons">
        <button onclick={() => themes.copy()}>Make a copy</button>
        {#if file}
          <button onclick={() => themes.edit()}>Edit</button>
          <button onclick={() => (deleting = true)}>Delete</button>
        {/if}
      </div>
    {/if}
  {/if}
</section>

<style>
  section,
  form {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  h3 {
    margin: 0;
    font-size: 18px;
  }
  p {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .themes {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
  }
  .theme {
    padding: 0;
    overflow: hidden;
    border-color: color-mix(in srgb, var(--text) 30%, var(--background));
    border-radius: 8px;
    text-align: left;
  }
  .theme[aria-pressed="true"] {
    border-color: var(--text);
    box-shadow: 0 0 0 2px var(--text);
  }
  .sample {
    display: grid;
    grid-template-columns: 24% 1fr 24%;
    height: 34px;
  }
  .threads {
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    padding: 7px 0;
  }
  .threads span {
    height: 4px;
  }
  .label {
    display: block;
    padding: 6px 10px 8px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-weight: 600;
  }
  .color {
    display: grid;
    grid-template-columns: 44px 1fr 104px;
    align-items: center;
    gap: 10px;
  }
  input {
    height: 44px;
    padding: 0 12px;
    border: 2px solid var(--text);
    border-radius: 6px;
    background: var(--background);
    font-weight: 400;
  }
  input[type="color"] {
    width: 44px;
    padding: 0;
    overflow: hidden;
  }
  .code {
    width: 100%;
    padding: 0 8px;
    font: 500 15px var(--mono);
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
</style>
