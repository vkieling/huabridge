import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// Tauri runs the dev server on a fixed port and proxies the webview to it.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  build: {
    target: "safari14",
    // Production bundles ship without source maps so the shipped JavaScript cannot be mapped back
    // to the UI sources. The dev server keeps its own inline maps, so debugging stays unchanged.
    sourcemap: false,
  },
});
