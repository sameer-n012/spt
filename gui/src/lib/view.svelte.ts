// How the window shows the pipeline.
import { showThreads, toCommandError } from "./api";

class View {
  /** Threads next to the tracks, or only a table. */
  threads = $state(true);
  error = $state("");

  async setThreads(shown: boolean): Promise<void> {
    this.threads = shown;
    this.error = "";
    try {
      await showThreads(shown);
    } catch (e) {
      this.error = toCommandError(e).message;
    }
  }
}

export const view = new View();
