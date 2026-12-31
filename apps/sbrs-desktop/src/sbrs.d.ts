/**
 * Ambient TypeScript definitions for `sbrs-desktop` Script Studio
 * (sandboxed `oxc` + `rquickjs` runtime).
 */
declare global {
  interface SbrsApi {
    /** Navigate the active tab to `url` (lazily launches the browser on first call). */
    open(url: string): Promise<void>;
    /** Click the first element matching a CSS or XPath selector. */
    click(selector: string): Promise<void>;
    /** Clear and type `text` into an editable element. */
    type(selector: string, text: string): Promise<void>;
    /** Wait until an element matching `selector` is visible (default timeout: 10_000 ms). */
    waitFor(selector: string, timeoutMs?: number): Promise<void>;
    /** Read visible text content from the element matching `selector`. */
    text(selector: string): Promise<string>;
    /** Return the current document title. */
    title(): Promise<string>;
    /** Return the current page URL. */
    url(): Promise<string>;
    /** Evaluate a JavaScript expression inside the browser page context. */
    eval<T = unknown>(expression: string): Promise<T>;
    /** Capture a screenshot and return its saved file path. */
    screenshot(filename?: string): Promise<string>;
    /** Assert that visible text on the page (or inside `selector`) contains `expected`. */
    assertText(expected: string, selector?: string): Promise<void>;
    /** Pause execution asynchronously for `ms` milliseconds. */
    sleep(ms: number): Promise<void>;
    /**
     * Optional wire-level HTTP/3 fetch via `StealthSession`
     * (available when `sbrs-desktop` is compiled with `--features stealth`).
     */
    fetch?(url: string, init?: { method?: string; headers?: Record<string, string>; body?: string }): Promise<{
      status: number;
      url: string;
      text: string;
    }>;
  }

  const sbrs: SbrsApi;
}

export {};
