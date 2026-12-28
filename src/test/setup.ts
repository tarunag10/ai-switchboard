import "@testing-library/jest-dom/vitest";
import { afterEach } from "vitest";
import { cleanup } from "@testing-library/react";

// Node >= 25 defines a global `localStorage` accessor of its own (backed by
// `--localstorage-file`). Vitest's jsdom environment only overrides globals
// from its allowlist, so on newer Node versions the jsdom Storage object is
// shadowed and `localStorage` is `undefined` inside tests. Provide an in-memory
// Storage fallback when that happens; on Node versions without the global the
// jsdom implementation is left untouched.
if (typeof globalThis.localStorage === "undefined") {
  const store = new Map<string, string>();
  const storage: Storage = {
    getItem: (key: string) => (store.has(key) ? (store.get(key) as string) : null),
    setItem: (key: string, value: string) => {
      store.set(key, String(value));
    },
    removeItem: (key: string) => {
      store.delete(key);
    },
    clear: () => {
      store.clear();
    },
    key: (index: number) => Array.from(store.keys())[index] ?? null,
    get length() {
      return store.size;
    },
  };
  Object.defineProperty(globalThis, "localStorage", {
    value: storage,
    configurable: true,
    writable: true,
  });
}

afterEach(() => {
  cleanup();
});
