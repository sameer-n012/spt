import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [svelte()],
  // keeps Rust errors visible in `tauri dev`
  clearScreen: false,
  // same port as devUrl in src-tauri/tauri.conf.json
  server: { port: 8420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
});
