// SeleniumBase Pure CDP page helpers.
//
// Injected into every document by `Page.addScriptToEvaluateOnNewDocument` and
// evaluated once into the current one. Everything hangs off `window.__sbcdp`,
// so repeated injection is a no-op.
//
// A locator is a *chain* of steps, resolved left to right. Each step finds
// elements inside every element the previous step produced, optionally keeps
// only the visible ones, and optionally narrows to one by position:
//
//   { selector: { kind, value }, visible: bool, nth: number | null, last: bool, confine: bool }
//
// `kind` is decided by the Rust side; nothing here guesses it from the text.
// Errors whose message starts with `sbcdp:` are turned into typed errors.
(function () {
  if (window.__sbcdp) return;

  function xpath(expression, scope, confine) {
    // An absolute path such as "//a" or "(//a)[1]" ignores the context node and
    // searches the whole document, so it must be confined to the scope.
    // Relative ones ("./a", "..", "parent::div") start at the scope already and
    // may legitimately lead out of it.
    // `confine` is the Rust side saying that some branch of the path starts at
    // the root ("a | //b", "(a | //b)[1]", "id('x')"), which the pattern below,
    // that reads the start only, does not see.
    const absolute = confine === true || /^\s*\(*\s*\//.test(expression);
    const out = [];
    const owner = scope.nodeType === 9 ? scope : scope.ownerDocument;
    const snapshot = owner.evaluate(
      expression, scope, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
    for (let i = 0; i < snapshot.snapshotLength; i++) {
      const node = snapshot.snapshotItem(i);
      if (!node || node.nodeType !== 1) continue;
      if (absolute && scope.nodeType !== 9 && !scope.contains(node)) continue;
      out.push(node);
    }
    return out;
  }

  // Where to search for a step whose scope is `scope`. A frame is searched
  // inside its own document, which lets `locator("#frame").locator("button")`
  // reach into it. A frame whose document a script cannot read (another origin,
  // a data: URL, a sandbox) has no matches here: it is noted in `blocked`, with
  // the step that was to search it, for the Rust side to enter through the
  // protocol (see `resolve`).
  let blocked = [];

  function rootOf(scope, step) {
    if (scope.nodeType === 1 && (scope.tagName === "IFRAME" || scope.tagName === "FRAME")) {
      let doc = null;
      try { doc = scope.contentDocument; } catch (e) { doc = null; }
      if (!doc) blocked.push({ step, el: scope });
      return doc;
    }
    return scope;
  }

  // A CSS selector that crosses shadow roots, `host::shadow inner`, the way
  // Python SeleniumBase reads it in the WebDriver engine: it is cut at each
  // `::shadow` that is followed by white space or ends the text, the first
  // piece is looked for in `root`, and each of the others in the open shadow
  // root of every element the piece before it matched. A closed root cannot be
  // entered from a page script. A selector without the combinator is one
  // plain `querySelectorAll`.
  const SHADOW = /::shadow(?=\s|$)/;
  function cssQuery(value, root) {
    if (!SHADOW.test(value)) return Array.from(root.querySelectorAll(value));
    const pieces = value.split(SHADOW).map((piece) => piece.trim());
    if (pieces[pieces.length - 1] === "") {
      throw new Error("sbcdp:bad-selector:A Shadow DOM selector cannot end on a shadow root element! " +
        "End the selector with an element inside the shadow root!");
    }
    if (pieces.some((piece) => piece === "")) {
      throw new Error("sbcdp:bad-selector:a Shadow DOM selector needs an element before and after each ::shadow");
    }
    let scopes = [root];
    let matches = [];
    pieces.forEach((piece, i) => {
      const found = new Set();
      for (const scope of scopes) {
        for (const el of scope.querySelectorAll(piece)) found.add(el);
      }
      matches = Array.from(found);
      scopes = i < pieces.length - 1
        ? matches.filter((el) => el.shadowRoot).map((el) => el.shadowRoot)
        : [];
    });
    return matches;
  }


  function query(selector, scope, step, confine) {
    const root = rootOf(scope, step);
    if (!root) return [];
    switch (selector.kind) {
      case "css":
        return cssQuery(selector.value, root);
      case "xpath":
        return xpath(selector.value, root, confine);
      case "id": {
        if (root.getElementById) {
          const el = root.getElementById(selector.value);
          return el ? [el] : [];
        }
        return Array.from(root.querySelectorAll(`[id="${CSS.escape(selector.value)}"]`));
      }
      case "name":
        return Array.from(root.querySelectorAll(`[name="${CSS.escape(selector.value)}"]`));
      case "tag_name":
        return Array.from(root.getElementsByTagName(selector.value));
      case "class_name":
        return Array.from(root.getElementsByClassName(selector.value));
      case "link_text": {
        const wanted = selector.value.trim();
        return Array.from(root.querySelectorAll("a"))
          .filter((a) => (a.textContent || "").trim() === wanted);
      }
      case "partial_link_text":
        return Array.from(root.querySelectorAll("a"))
          .filter((a) => (a.textContent || "").includes(selector.value));
      default:
        throw new Error("sbcdp:bad-selector:" + selector.kind);
    }
  }

  function visible(el) {
    if (!el || !el.isConnected) return false;
    const view = el.ownerDocument.defaultView;
    if (!view) return false;
    const style = view.getComputedStyle(el);
    if (style.display === "none") return false;
    if (style.visibility === "hidden" || style.visibility === "collapse") return false;
    if (parseFloat(style.opacity) === 0) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
  }

  // Every element the chain currently matches, in document order per step.
  function search(chain) {
    blocked = [];
    if (chain.length === 1) {
      const step = chain[0];
      if (step.selector.kind === "css" && !SHADOW.test(step.selector.value)) {
        let matches = Array.from(document.querySelectorAll(step.selector.value));
        if (step.visible) matches = matches.filter(visible);
        if (step.last) return matches.slice(-1);
        if (step.nth !== null && step.nth !== undefined) {
          return matches.slice(step.nth, step.nth + 1);
        }
        return matches;
      }
    }
    let scopes = [document];
    chain.forEach((step, index) => {
      const found = new Set();
      for (const scope of scopes) {
        for (const el of query(step.selector, scope, index, step.confine)) found.add(el);
      }
      let matches = Array.from(found);
      if (step.visible) matches = matches.filter(visible);
      if (step.last) matches = matches.slice(-1);
      else if (step.nth !== null && step.nth !== undefined) matches = matches.slice(step.nth, step.nth + 1);
      scopes = matches;
    });
    return scopes;
  }

    // Every element the chain currently matches, in document order per step. When
    // it matches nothing and some frame on its way could not be entered, the
    // answer is not "nothing" yet: the Rust side enters those frames through the
    // protocol, so this throws `sbcdp:frames` for it to take over.
    // A plain CSS string bypasses chain/Set/Array allocation and returns the
    // `NodeList` directly (used by count, presence, and actionable checks).
    function resolve(chain) {
      if (typeof chain === "string") return document.querySelectorAll(chain);
      const found = search(chain);
      if (found.length === 0 && blocked.length > 0) throw new Error("sbcdp:frames");
      return found;
    }

    // For each frame the last search could not enter, the index of the chain step
    // from which the search goes on inside it.
    function blockedSteps(chain) {
      search(chain);
      return blocked.map((b) => b.step);
    }

    // The `index`-th frame the search could not enter, or null.
    function blockedFrame(chain, index) {
      search(chain);
      return blocked[index] ? blocked[index].el : null;
    }

  function one(chain) {
    if (typeof chain === "string") {
      const el = document.querySelector(chain);
      if (!el) throw new Error("sbcdp:not-found");
      return el;
    }
    const els = resolve(chain);
    if (els.length === 0) throw new Error("sbcdp:not-found");
    return els[0];
  }

  function textOf(el) {
      const own = el.innerText !== undefined ? el.innerText : (el.textContent || "");
      if (own !== "" || !el.querySelectorAll) return own;
      // innerText stops at a slot, so a container that only slots its content
      // has none of its own, though the page shows the slotted text in it (and
      // WebDriver's element text reports it). Read it from the nodes that the
      // slots show.
      let shown = "";
      for (const slot of el.querySelectorAll("slot")) {
        for (const node of slot.assignedNodes({ flatten: true })) {
          shown += node.nodeType === 1 && node.innerText !== undefined ? node.innerText : (node.textContent || "");
        }
      }
      return shown;
    }

  // The text a text check compares, as Python's `text_all` gives it: the value
  // of an input or a textarea, which have no rendered text, and the rendered
  // text of any other element.
  function fieldText(el) {
    if (el.tagName === "INPUT" || el.tagName === "TEXTAREA") return el.value;
    return textOf(el);
  }


  function attrs(el) {
    const out = {};
    for (const a of el.attributes) out[a.name] = a.value;
    return out;
  }

  function rectOf(el) {
    const r = el.getBoundingClientRect();
    return { x: r.left + window.scrollX, y: r.top + window.scrollY,
             width: r.width, height: r.height };
  }

  function info(el) {
    return {
      tag: el.tagName.toLowerCase(),
      text: textOf(el),
      html: el.outerHTML,
      attributes: attrs(el),
      rect: rectOf(el),
      visible: visible(el),
    };
  }

  // Scrolls an element to the middle of the viewport if it is not already
  // fully inside it, and returns the viewport coordinates of its centre, ready
  // for synthetic mouse events.
  function center(el) {
    let r = el.getBoundingClientRect();
    const view = el.ownerDocument.defaultView || window;
    const inView = r.width > 0 && r.height > 0
      && r.top >= 0 && r.left >= 0
      && r.bottom <= view.innerHeight && r.right <= view.innerWidth;
    if (!inView || view.frameElement) {
      el.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
      r = el.getBoundingClientRect();
    }
    if (r.width === 0 && r.height === 0) {
      throw new Error("sbcdp:not-interactable:the element has no size");
    }
    const localX = r.left + r.width / 2;
    const localY = r.top + r.height / 2;
    const top = el.ownerDocument.elementFromPoint(localX, localY);
    const covered = !!top && top !== el && !el.contains(top);
    // Mouse events use top-level viewport coordinates, so add the offset of
    // every frame the element sits in. A frame this script cannot see out of
    // (another origin) is added by the Rust side, with `frameOrigin`.
    const offset = windowOffset(el.ownerDocument.defaultView);
    return { x: localX + offset.x, y: localY + offset.y, covered };
  }

  // Where the content of a frame starts, in the viewport of the document that
  // holds the frame element: past its border and its padding.
  function contentOrigin(frame) {
    const r = frame.getBoundingClientRect();
    const style = frame.ownerDocument.defaultView.getComputedStyle(frame);
    return {
      x: r.left + frame.clientLeft + (parseFloat(style.paddingLeft) || 0),
      y: r.top + frame.clientTop + (parseFloat(style.paddingTop) || 0),
    };
  }

  // How far the top-left corner of a window's viewport is from the top-level
  // viewport: the sum over the frame elements it sits in, as far as they can be
  // read (`frameElement` is null across origins).
  function windowOffset(view) {
    let x = 0;
    let y = 0;
    while (view && view.frameElement) {
      const origin = contentOrigin(view.frameElement);
      x += origin.x;
      y += origin.y;
      view = view.parent;
    }
    return { x, y };
  }

  // Where the content of the frame element `frame` starts in the viewport of the
  // window its document is in, or of the top level when it can be read out to it.
  function frameOrigin(frame) {
    const origin = contentOrigin(frame);
    const outer = windowOffset(frame.ownerDocument.defaultView);
    return { x: origin.x + outer.x, y: origin.y + outer.y };
  }

  // Native value setters cached once at helper injection so `setValue` avoids
  // repeated prototype descriptor lookups on every clear/fill call.
  const INPUT_VALUE_SETTER = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
  const TEXTAREA_VALUE_SETTER = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set;
  const SELECT_VALUE_SETTER = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")?.set;

  // Sets a value through the native setter, so controlled inputs in React and
  // similar frameworks notice it, then fires the events a user's edit would.
  function setValue(el, value) {
    const tag = el.tagName;
    if (tag === "INPUT") {
      if (INPUT_VALUE_SETTER) INPUT_VALUE_SETTER.call(el, value); else el.value = value;
    } else if (tag === "TEXTAREA") {
      if (TEXTAREA_VALUE_SETTER) TEXTAREA_VALUE_SETTER.call(el, value); else el.value = value;
    } else if (tag === "SELECT") {
      if (SELECT_VALUE_SETTER) SELECT_VALUE_SETTER.call(el, value); else el.value = value;
    } else if (el.isContentEditable) {
      el.textContent = value;
    } else {
      el.value = value;
    }
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  }

  // Validates that `el` is editable, focuses it, sets its value using the
  // cached native prototype setter, and dispatches `input` + `change` events.
  function fillValue(el, val) {
    const tag = el.tagName;
    if (tag === "INPUT" || tag === "TEXTAREA") {
      if (el.disabled || el.readOnly) {
        throw new Error("sbcdp:not-interactable:the element is not editable");
      }
      el.focus();
      if (tag === "INPUT") {
        if (INPUT_VALUE_SETTER) INPUT_VALUE_SETTER.call(el, val); else el.value = val;
      } else {
        if (TEXTAREA_VALUE_SETTER) TEXTAREA_VALUE_SETTER.call(el, val); else el.value = val;
      }
    } else if (el.isContentEditable) {
      el.focus();
      el.textContent = val;
    } else {
      throw new Error("sbcdp:not-interactable:the element is not editable");
    }
    el.dispatchEvent(new InputEvent("input", {
      bubbles: true,
      composed: true,
      inputType: "insertText",
      data: val,
    }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  }

  // Extracts raw `href` and `src` attribute values on `el` and its descendants
  // in document order, alongside `location.href`, without serializing full
  // `outerHTML` or `innerText` over DevTools.
  function urlsOf(el) {
    const raw = [];
    const push = (node) => {
      const href = node.getAttribute("href");
      if (href !== null) raw.push(href);
      const src = node.getAttribute("src");
      if (src !== null) raw.push(src);
    };
    push(el);
    if (el.querySelectorAll) {
      for (const child of el.querySelectorAll("[href], [src]")) push(child);
    }
    return { base: window.location.href, raw };
  }

  function focus(el) {
    el.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
    el.focus();
  }

  // Puts the caret after what a text field holds, as a WebDriver `send_keys`
  // does: focusing a field leaves it at the start of one nobody typed in.
  function caretToEnd(el) {
    try {
      if (typeof el.setSelectionRange === "function" && typeof el.value === "string") {
        el.setSelectionRange(el.value.length, el.value.length);
      } else if (el.isContentEditable) {
        const range = el.ownerDocument.createRange();
        range.selectNodeContents(el);
        range.collapse(false);
        const selection = el.ownerDocument.defaultView.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
      }
    } catch (error) {
      // An input type that has no caret (a number, an email address) types where it is.
    }
  }


  function selectOption(el, by, wanted) {
    if (el.tagName !== "SELECT") throw new Error("sbcdp:not-interactable:the element is not a <select>");
    const options = Array.from(el.options);
    let index = -1;
    if (by === "text") index = options.findIndex((o) => o.text.trim() === String(wanted).trim());
    else if (by === "value") index = options.findIndex((o) => o.value === String(wanted));
    else if (by === "index") index = Number(wanted) < options.length ? Number(wanted) : -1;
    if (index < 0) throw new Error("sbcdp:no-option:" + by + "=" + wanted);
    el.selectedIndex = index;
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  }

  // Briefly outlines an element, then restores its previous style.
  function flash(el, color, millis) {
    const prevOutline = el.style.outline;
    const prevOffset = el.style.outlineOffset;
    el.style.outline = "4px solid " + (color || "#FFC107");
    el.style.outlineOffset = "2px";
    setTimeout(() => {
      el.style.outline = prevOutline;
      el.style.outlineOffset = prevOffset;
    }, millis || 800);
  }

  // Uncaught errors and unhandled promise rejections in this document, oldest
  // first. The helper is installed before any page script runs, so none are
  // missed. A failed image or script load is not one of these: it fires on the
  // element and does not reach `window`.
  const errors = [];
  window.addEventListener("error", (event) => {
    errors.push(String(event.message || (event.error && event.error.message) || "script error"));
  });
  window.addEventListener("unhandledrejection", (event) => {
    const reason = event.reason;
    errors.push("Unhandled promise rejection: " + String((reason && reason.message) || reason));
  });

  window.__sbcdp = {
    resolve, search, one, visible, info, center, frameOrigin, blockedSteps, blockedFrame,
    setValue, fillValue, focus, caretToEnd, selectOption, flash,
    textOf, fieldText, rectOf, attrs, urlsOf, errors,
  };
})();
