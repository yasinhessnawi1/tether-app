import { defineConfig } from "vitest/config";

// The pure tier only: import-free modules under src/, run in plain Node (no DOM).
export default defineConfig({
  test: {
    include: ["src/**/*.test.ts"],
    environment: "node",
    watch: false,
  },
});
