import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { host: "localhost", port: 1430, strictPort: true },
  preview: { host: "localhost", port: 1431, strictPort: true },
  build: {
    outDir: "dist",
    target: "es2022",
    // The CSP allows fonts from 'self' only, so nothing may be inlined as data:.
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
    sourcemap: false,
    chunkSizeWarningLimit: 1200,
  },
});
