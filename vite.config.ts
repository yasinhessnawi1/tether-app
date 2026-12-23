import { defineConfig } from "vite";

export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { rollupOptions: { input: ["index.html", "notch.html"] }, target: "safari15", sourcemap: false, chunkSizeWarningLimit: 4000 },
});
