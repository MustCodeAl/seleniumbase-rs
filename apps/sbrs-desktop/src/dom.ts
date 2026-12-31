// Shared typed DOM helpers and accessible ARIA tablist wiring.

export interface ElAttrs {
  className?: string;
  textContent?: string;
  type?: string;
  checked?: boolean;
  value?: string;
  placeholder?: string;
  scope?: string;
  ariaLabel?: string;
  dataLabel?: string;
}

export function req<T extends Element>(sel: string, ctor: abstract new (...args: never[]) => T): T {
  const found = document.querySelector(sel);
  if (!(found instanceof ctor)) throw new Error(`Expected ${ctor.name} for "${sel}"`);
  return found;
}

export const byEl = (sel: string): HTMLElement => req(sel, HTMLElement);
export const byIn = (sel: string): HTMLInputElement => req(sel, HTMLInputElement);
export const bySel = (sel: string): HTMLSelectElement => req(sel, HTMLSelectElement);
export const byBtn = (sel: string): HTMLButtonElement => req(sel, HTMLButtonElement);
export const byList = (sel: string): HTMLUListElement => req(sel, HTMLUListElement);
export const byPre = (sel: string): HTMLPreElement => req(sel, HTMLPreElement);
export const byArea = (sel: string): HTMLTextAreaElement => req(sel, HTMLTextAreaElement);

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: ElAttrs = {},
  ...kids: (Node | string | null | undefined)[]
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (attrs.className !== undefined) node.className = attrs.className;
  if (attrs.textContent !== undefined) node.textContent = attrs.textContent;
  if (attrs.ariaLabel !== undefined) node.setAttribute("aria-label", attrs.ariaLabel);
  if (attrs.dataLabel !== undefined) node.setAttribute("data-label", attrs.dataLabel);
  if (attrs.scope !== undefined && node instanceof HTMLTableCellElement) node.scope = attrs.scope;
  if (node instanceof HTMLInputElement) {
    if (attrs.type !== undefined) node.type = attrs.type;
    if (attrs.checked !== undefined) node.checked = attrs.checked;
    if (attrs.value !== undefined) node.value = attrs.value;
    if (attrs.placeholder !== undefined) node.placeholder = attrs.placeholder;
  } else if (node instanceof HTMLTextAreaElement) {
    if (attrs.value !== undefined) node.value = attrs.value;
    if (attrs.placeholder !== undefined) node.placeholder = attrs.placeholder;
  } else if (
    node instanceof HTMLButtonElement &&
    (attrs.type === "button" || attrs.type === "submit" || attrs.type === "reset")
  ) {
    node.type = attrs.type;
  }
  for (const kid of kids) {
    if (kid != null) node.append(kid);
  }
  return node;
}

export interface TablistOptions {
  root: ParentNode;
  tabSelector: string;
  panelSelector: string;
  panelDatasetKey: "panel" | "modePanel";
  scrollIntoView?: boolean;
  onSelect?: (tab: HTMLButtonElement) => void;
}

// Wires roving tabindex, arrow/Home/End keys, and find-in-page beforematch expansion.
export function wireTablist(opts: TablistOptions): void {
  const tabs = [...opts.root.querySelectorAll(opts.tabSelector)].filter(
    (node): node is HTMLButtonElement => node instanceof HTMLButtonElement,
  );
  const panels = [...opts.root.querySelectorAll(opts.panelSelector)].filter(
    (node): node is HTMLElement => node instanceof HTMLElement,
  );

  function selectTab(nextTab: HTMLButtonElement, focusTab = false): void {
    for (const tab of tabs) {
      const active = tab === nextTab;
      tab.ariaSelected = active ? "true" : "false";
      tab.tabIndex = active ? 0 : -1;
      tab.toggleAttribute("focusgroupstart", active);
      const panelId = tab.dataset[opts.panelDatasetKey];
      const panel = panelId ? document.getElementById(panelId) : null;
      if (panel) {
        if (active) panel.removeAttribute("hidden");
        else panel.setAttribute("hidden", "until-found");
      }
    }
    if (opts.scrollIntoView) nextTab.scrollIntoView({ block: "nearest", inline: "nearest" });
    if (focusTab) nextTab.focus();
    opts.onSelect?.(nextTab);
  }

  for (const tab of tabs) {
    tab.tabIndex = tab.ariaSelected === "true" ? 0 : -1;
    tab.addEventListener("click", () => selectTab(tab));
    tab.addEventListener("keydown", (event: KeyboardEvent) => {
      const idx = tabs.indexOf(tab);
      const nav: Record<string, number> = {
        ArrowRight: (idx + 1) % tabs.length,
        ArrowLeft: (idx - 1 + tabs.length) % tabs.length,
        Home: 0,
        End: tabs.length - 1,
      };
      const nextIdx = nav[event.key];
      const nextTab = nextIdx !== undefined ? tabs[nextIdx] : undefined;
      if (nextTab) {
        event.preventDefault();
        selectTab(nextTab, true);
      }
    });
  }

  for (const panel of panels) {
    panel.addEventListener("beforematch", () => {
      const tab = tabs.find((t) => t.dataset[opts.panelDatasetKey] === panel.id);
      if (tab) selectTab(tab);
    });
  }
}
