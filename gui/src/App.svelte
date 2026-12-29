<script lang="ts">
  import { onMount } from "svelte";
  import ConnectScreen from "./lib/ConnectScreen.svelte";
  import Workbench from "./lib/Workbench.svelte";
  import { view } from "./lib/view.svelte";
  import { paint, themes } from "./lib/themes.svelte";
  import { connect, getSettings, toCommandError, type CommandError } from "./lib/api";

  let serverUrl = $state("");
  let connected = $state(false);
  let busy = $state(true);
  let error = $state<CommandError | null>(null);

  $effect(() => {
    if (themes.shown) paint(themes.shown);
  });

  async function tryConnect(url: string): Promise<void> {
    busy = true;
    try {
      serverUrl = (await connect(url)).serverUrl;
      error = null;
      connected = true;
    } catch (e) {
      error = toCommandError(e);
    } finally {
      busy = false;
    }
  }

  onMount(async () => {
    void themes.load();
    try {
      const settings = await getSettings();
      serverUrl = settings.serverUrl;
      themes.chosen = settings.theme;
      view.threads = settings.threads;
    } catch (e) {
      error = toCommandError(e);
      busy = false;
      return;
    }
    await tryConnect(serverUrl);
  });
</script>

{#if connected}
  <Workbench />
{:else}
  <ConnectScreen bind:serverUrl {busy} {error} onconnect={tryConnect} />
{/if}
