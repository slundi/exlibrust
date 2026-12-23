// Vite builds the Svelte front-end into `dist/` (embedded by `cargo tauri
// build`) and serves it on a fixed port for `cargo tauri dev` (`devUrl` in
// tauri.conf.json).
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [svelte()],
  // Keep the Rust compiler's output visible in `cargo tauri dev`.
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    // Rust sources change the Tauri side, not the page.
    watch: { ignored: ["**/src-tauri/**", "**/target/**"] },
  },
  build: {
    // WebKitGTK 2.4x (Linux), Safari 16+ (macOS), WebView2 (Windows).
    target: "es2022",
    outDir: "dist",
    emptyOutDir: true,
  },
});
