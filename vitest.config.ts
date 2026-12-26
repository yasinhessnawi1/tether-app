import { defineConfig } from "vitest/config";

// The pure tier only: import-free modules under src/ and scripts/, run in plain Node (no DOM).
export default defineConfig({
  test: {
    include: ["src/**/*.test.ts", "scripts/**/*.test.mjs"],
    environment: "node",
    watch: false,
  },
});
