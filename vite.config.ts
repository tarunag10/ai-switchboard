import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  build: {
    rolldownOptions: {
      output: {
        codeSplitting: true,
        manualChunks(id) {
          if (!id.includes("node_modules")) return undefined;
          if (id.includes("recharts")) return "charts";
          if (id.includes("@sentry") || id.includes("@tauri-apps")) return "platform";
          if (id.includes("react") || id.includes("scheduler")) return "react-vendor";
          return "vendor";
        }
      }
    }
  },
  test: {
    environment: "jsdom",
    setupFiles: ["src/test/setup.ts"],
    coverage: {
      provider: "v8",
      include: ["src/components/**/*.tsx", "src/lib/**/*.ts", "src/app/**/*.tsx"],
      exclude: [
        "src/lib/types.ts",
        "src/**/*.test.{ts,tsx}"
      ],
      reporter: ["text", "json-summary", "html"],
      thresholds: {
        // Legacy gates: keep the 90% bar for components and lib combined.
        "src/{components,lib}/**/*.{ts,tsx}": {
          lines: 90,
          statements: 90,
          functions: 90,
          branches: 82
        },
        // TrayApp.tsx is a 3.6k-line orchestrator whose render paths depend on
        // Tauri IPC; gate it at a realistic floor so it can no longer drift
        // untracked outside coverage.
        "src/app/**/*.tsx": {
          lines: 40,
          statements: 40,
          functions: 40,
          branches: 32
        }
      }
    }
  },
  server: {
    port: 1420,
    strictPort: true
  }
});
