import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: "localhost" },
  // Fonts must stay separate files: the page policy does not allow data: fonts.
  build: { target: "es2022", assetsInlineLimit: 0 },
});
