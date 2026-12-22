import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";
import { viteSingleFile } from "vite-plugin-singlefile";

// `vite build --mode preview` собирает один HTML-файл с поддельным ядром: дизайн можно показать без установки.
export default defineConfig(({ mode }) => ({
  plugins: [svelte(), ...(mode === "preview" ? [viteSingleFile()] : [])],
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  build: { target: "es2022", outDir: mode === "preview" ? "dist-preview" : "dist" },
}));
