// Shared DOM and accessibility inspection helpers embedded by MCP devtools
// (`src/mcp/devtools.js`) and `sbrs session snapshot` (`crates/cli/.../snapshot.rs`).
// Kept free of global bindings so callers can inline it inside any function scope.

var SB_INTERACTIVE_ROLES = [
  "button", "link", "checkbox", "radio", "textbox", "searchbox", "combobox",
  "listbox", "slider", "spinbutton", "switch", "tab", "menuitem",
  "menuitemcheckbox", "menuitemradio", "option", "treeitem"
];
var SB_TEXT_LIMIT = 80;
var SB_SNAPSHOT_SKIP_TAGS = {
  script: true, style: true, noscript: true, template: true,
  meta: true, link: true, head: true, svg: true, path: true
};
var SB_SNAPSHOT_STRUCTURAL_TAGS = {
  h1: true, h2: true, h3: true, h4: true, h5: true, h6: true,
  nav: true, main: true, header: true, footer: true, aside: true,
  form: true, section: true, img: true, label: true, p: true, li: true
};

function sbNormal(text) {
  return String(text == null ? "" : text).replace(/\s+/g, " ").trim();
}

function sbClip(text, limit) {
  text = sbNormal(text);
  limit = limit || SB_TEXT_LIMIT;
  return text.length > limit ? text.slice(0, limit - 1) + "…" : text;
}

function sbCssIdent(value) {
  if (window.CSS && CSS.escape) return CSS.escape(value);
  return String(value).replace(/[^a-zA-Z0-9_-]/g, function (c) { return "\\" + c; });
}

function sbInputType(el) {
  return (el.getAttribute("type") || "text").toLowerCase();
}

function sbIsVisible(el, snapshotMode) {
  if (!el || !el.isConnected) return false;
  if (snapshotMode && (el.hidden || el.getAttribute("aria-hidden") === "true")) return false;
  var view = el.ownerDocument && el.ownerDocument.defaultView;
  if (!view) return false;
  var style = view.getComputedStyle(el);
  if (!style || style.display === "none") return false;
  if (style.visibility === "hidden" || style.visibility === "collapse") return false;
  if (!snapshotMode && parseFloat(style.opacity) === 0) return false;
  var r = el.getBoundingClientRect();
  return snapshotMode ? (r.width > 0 || r.height > 0) : (r.width > 0 && r.height > 0);
}

function sbIsEnabled(el) {
  if (el.disabled) return false;
  if (el.getAttribute("aria-disabled") === "true") return false;
  var fieldset = el.closest && el.closest("fieldset[disabled]");
  return !fieldset;
}

function sbRoleOf(el, opts) {
  var landmarks = opts && opts.landmarks;
  var fallbackTag = opts && opts.fallbackTag;
  var explicit = el.getAttribute("role");
  if (explicit) {
    var first = explicit.trim().split(/\s+/)[0];
    return landmarks ? first.toLowerCase() : first;
  }
  switch (el.localName) {
    case "a": return el.hasAttribute("href") ? "link" : (fallbackTag ? "a" : "generic");
    case "button": case "summary": return "button";
    case "select": return !landmarks && (el.multiple || el.size > 1) ? "listbox" : "combobox";
    case "textarea": return "textbox";
    case "img": return "img";
    case "nav": if (landmarks) return "navigation"; break;
    case "main": if (landmarks) return "main"; break;
    case "form": if (landmarks) return "form"; break;
    case "h1": case "h2": case "h3": case "h4": case "h5": case "h6": return "heading";
    case "input": {
      var t = sbInputType(el);
      if (landmarks) {
        if (t === "checkbox") return "checkbox";
        if (t === "radio") return "radio";
        if (t === "submit" || t === "button" || t === "reset") return "button";
        if (t === "search") return "searchbox";
        return "textbox";
      }
      var roles = {
        button: "button", submit: "button", reset: "button", image: "button",
        checkbox: "checkbox", radio: "radio", range: "slider", number: "spinbutton",
        search: "searchbox", hidden: "none"
      };
      return roles[t] || "textbox";
    }
  }
  if (fallbackTag) return el.localName;
  return el.isContentEditable ? "textbox" : "generic";
}

function sbIsInteractive(el, snapshotMode) {
  var tag = el.localName;
  if (tag === "input") return snapshotMode ? true : sbInputType(el) !== "hidden";
  if (tag === "button" || tag === "select" || tag === "textarea" || tag === "summary" ||
      (snapshotMode && tag === "option")) return true;
  if (tag === "a" && (snapshotMode || el.hasAttribute("href"))) return true;
  if (el.isContentEditable && (snapshotMode || !(el.parentElement && el.parentElement.isContentEditable))) {
    return true;
  }
  var role = el.getAttribute("role");
  if (role && SB_INTERACTIVE_ROLES.indexOf(role.trim().split(/\s+/)[0].toLowerCase()) !== -1) {
    return true;
  }
  if (el.hasAttribute("onclick") || (snapshotMode && typeof el.onclick === "function")) return true;
  var tabindex = el.getAttribute("tabindex");
  return tabindex !== null && Number(tabindex) >= 0 &&
    (snapshotMode || (tag !== "iframe" && tag !== "body"));
}

function sbTextOfIds(ids, root, preferInnerText) {
  return ids.split(/\s+/).map(function (id) {
    var target = root && root.getElementById ? root.getElementById(id) : document.getElementById(id);
    if (!target) return "";
    return preferInnerText ? (target.innerText || target.textContent || "").trim() : target.textContent;
  }).filter(Boolean).join(" ");
}

function sbAccessibleName(el, opts) {
  var snapshotMode = opts && opts.snapshotMode;
  var root = el.getRootNode ? el.getRootNode() : document;
  if (snapshotMode) {
    var ariaSnap = el.getAttribute("aria-label");
    if (ariaSnap && ariaSnap.trim()) return ariaSnap.trim();
    var labelledBySnap = el.getAttribute("aria-labelledby");
    if (labelledBySnap) {
      var byIdsSnap = sbTextOfIds(labelledBySnap, document, true);
      if (byIdsSnap) return byIdsSnap;
    }
    if (el.id) {
      var lbl = document.querySelector('label[for="' + sbCssIdent(el.id) + '"]');
      if (lbl && lbl.innerText) return lbl.innerText.trim();
    }
    var parentLabel = el.closest && el.closest("label");
    if (parentLabel && parentLabel.innerText) return parentLabel.innerText.trim();
    var snapAttrs = ["placeholder", "alt", "title"];
    for (var i = 0; i < snapAttrs.length; i++) {
      var v = el.getAttribute(snapAttrs[i]);
      if (v && v.trim()) return v.trim();
    }
    return sbNormal(el.innerText || el.textContent || "").slice(0, 120);
  }
  var labelledBy = el.getAttribute("aria-labelledby");
  if (labelledBy) {
    var byIds = sbClip(sbTextOfIds(labelledBy, root, false));
    if (byIds) return byIds;
  }
  var aria = el.getAttribute("aria-label");
  if (aria && aria.trim()) return sbClip(aria);
  if (el.labels && el.labels.length) {
    var labels = sbClip(Array.prototype.map.call(el.labels, function (l) { return l.textContent; }).join(" "));
    if (labels) return labels;
  }
  var tag = el.localName;
  if (tag === "input") {
    var type = sbInputType(el);
    if (type === "submit" || type === "button" || type === "reset") return sbClip(el.value || type);
    if (type === "image") return sbClip(el.getAttribute("alt") || "");
  }
  if (tag === "img") return sbClip(el.getAttribute("alt") || "");
  if (tag !== "input" && tag !== "select" && tag !== "textarea") {
    var text = sbClip(el.textContent);
    if (text) return text;
    var img = el.querySelector("img[alt]");
    if (img && img.getAttribute("alt").trim()) return sbClip(img.getAttribute("alt"));
  }
  var title = el.getAttribute("title");
  if (title && title.trim()) return sbClip(title);
  var placeholder = el.getAttribute("placeholder");
  if (placeholder && placeholder.trim()) return sbClip(placeholder);
  return "";
}

function sbUniqueCssSelector(el) {
  function isUnique(sel) {
    try { return document.querySelectorAll(sel).length === 1; } catch (e) { return false; }
  }
  if (el.id) {
    var byId = "#" + sbCssIdent(el.id);
    if (isUnique(byId)) return byId;
  }
  var testId = el.getAttribute("data-testid") || el.getAttribute("data-test");
  if (testId) {
    var attr = el.hasAttribute("data-testid") ? "data-testid" : "data-test";
    var byTest = "[" + attr + '="' + sbCssIdent(testId) + '"]';
    if (isUnique(byTest)) return byTest;
  }
  var nameAttr = el.getAttribute("name");
  if (nameAttr) {
    var byName = el.localName + '[name="' + sbCssIdent(nameAttr) + '"]';
    if (isUnique(byName)) return byName;
  }
  var parts = [];
  var cur = el;
  while (cur && cur.nodeType === 1 && cur !== document.body && parts.length < 8) {
    var tag = cur.localName;
    var idx = 1;
    var sib = cur.previousElementSibling;
    while (sib) {
      if (sib.localName === tag) idx++;
      sib = sib.previousElementSibling;
    }
    parts.unshift(tag + ":nth-of-type(" + idx + ")");
    var candidate = parts.join(" > ");
    if (isUnique(candidate)) return candidate;
    cur = cur.parentElement;
  }
  return parts.join(" > ") || el.localName;
}

function sbSnapshotDom(full, limit) {
  var out = [];
  var roleOpts = { landmarks: true, fallbackTag: true };
  var nameOpts = { snapshotMode: true };
  function walk(el, depth) {
    if (!el || out.length >= limit || SB_SNAPSHOT_SKIP_TAGS[el.localName]) return;
    if (!sbIsVisible(el, true)) return;
    var tag = el.localName;
    var role = sbRoleOf(el, roleOpts);
    var interactive = sbIsInteractive(el, true);
    var include = interactive || /^h[1-6]$/.test(tag) ||
      (full && (SB_SNAPSHOT_STRUCTURAL_TAGS[tag] || el.hasAttribute("role")));
    if (include) {
      var name = sbAccessibleName(el, nameOpts);
      if (interactive || name.length > 0) {
        var value = null;
        if (tag === "input" || tag === "textarea" || tag === "select") {
          value = sbInputType(el) === "password" ? (el.value ? "***" : "") : String(el.value == null ? "" : el.value);
        }
        var checked = null;
        if (tag === "input" && (el.type === "checkbox" || el.type === "radio")) {
          checked = Boolean(el.checked);
        } else if (el.hasAttribute("aria-checked")) {
          checked = el.getAttribute("aria-checked") === "true";
        }
        var href = tag === "a" ? el.getAttribute("href") : null;
        out.push({
          role: role,
          name: name,
          tag: tag,
          selector: sbUniqueCssSelector(el),
          value: value,
          href: href,
          disabled: !sbIsEnabled(el),
          checked: checked,
          interactive: interactive,
          depth: depth
        });
      }
    }
    var nextDepth = include ? depth + 1 : depth;
    for (var i = 0; i < el.children.length; i++) {
      if (out.length >= limit) break;
      walk(el.children[i], nextDepth);
    }
  }
  if (document.body) walk(document.body, 0);
  return out;
}
