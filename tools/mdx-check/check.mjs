// Builds every page of docs/ the way the Docs7 site does and fails on what breaks it there.
//
// - The page compiles as MDX (with GFM and front matter).
// - Every name an expression uses is defined: by the page's own `export const`, by an
//   `import`, as a parameter, or as a JavaScript global. `{`...`}` and `{" "}` are
//   fine; `{browser}` with no `browser` defined fails the page on Docs7.
// - No relative link to a `.md` file: Docs7 serves those raw. Use the site route
//   (`/tutorials/selectors`), in Markdown links and in component `href`s alike.
// - No link whose target is a Rust path (`self`, `Self::build`, `seleniumbase_rs::sb_cdp::T`):
//   rustdoc resolves those, Docs7 shows them as broken links.
// - The front matter has a title.
// - Every page is in the navigation of docs.json, and every page there exists.
// - The copy of the tree component on a page, and every layout tree between its markers, is
//   the one tools/docs_layout_tree.py prints (CONTRIBUTING.md at the root included);
//   `mise run layout-tree` writes them again.
//
// Usage: mise run mdx  (or: bun tools/mdx-check/check.mjs docs)
import { compile } from "@mdx-js/mdx";
import remarkFrontmatter from "remark-frontmatter";
import remarkGfm from "remark-gfm";
import { visit } from "unist-util-visit";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = process.argv[2] ?? "docs";
const SKIP = new Set(["SUMMARY.md"]); // mdBook's table of contents, not a Docs7 page
const SKIP_DIRS = new Set(["node_modules", "book", "images", "logo"]);
const GLOBALS = new Set([
  "undefined", "NaN", "Infinity", "Math", "JSON", "Date", "Array", "Object", "String",
  "Number", "Boolean", "RegExp", "Map", "Set", "Promise", "Symbol", "console", "window",
  "document", "props", "React", "encodeURIComponent", "decodeURIComponent", "parseInt",
  "parseFloat", "isNaN",
]);
const RELATIVE_MD = /^(?!https?:|mailto:|\/|#)[^\s]*\.mdx?(#.*)?$/;
// A rustdoc intra-doc link target (`self`, `super::X`, `Self::f`, `crate::m`,
// `seleniumbase_rs::sb_cdp::T`, `Type::method`): it resolves in `cargo doc`, not on Docs7.
const RUST_PATH = /^(?:self|super|crate|Self)(?:::\S*)?$|^[A-Za-z_][A-Za-z0-9_]*::\S+$/;

function pages(dir, out = []) {
  for (const name of readdirSync(dir).sort()) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) {
      if (!SKIP_DIRS.has(name)) pages(path, out);
    } else if ((name.endsWith(".md") || name.endsWith(".mdx")) && !SKIP.has(relative(root, path))) {
      out.push(path);
    }
  }
  return out;
}

// Names bound by a pattern: `x`, `{ a, b: c }`, `[d, ...e]`, `f = 1`.
function patternNames(pattern, out = new Set()) {
  if (!pattern) return out;
  switch (pattern.type) {
    case "Identifier": out.add(pattern.name); break;
    case "ObjectPattern":
      for (const p of pattern.properties) patternNames(p.type === "RestElement" ? p.argument : p.value, out);
      break;
    case "ArrayPattern": for (const e of pattern.elements) patternNames(e, out); break;
    case "RestElement": patternNames(pattern.argument, out); break;
    case "AssignmentPattern": patternNames(pattern.left, out); break;
  }
  return out;
}

// The free names of an estree node, given the names in scope.
function freeNames(node, scope, out) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) { for (const n of node) freeNames(n, scope, out); return; }
  switch (node.type) {
    case "Identifier":
      if (!scope.has(node.name) && !GLOBALS.has(node.name)) out.add(node.name);
      return;
    case "MemberExpression":
      freeNames(node.object, scope, out);
      if (node.computed) freeNames(node.property, scope, out);
      return;
    case "Property":
      if (node.computed) freeNames(node.key, scope, out);
      freeNames(node.value, scope, out);
      return;
    case "ArrowFunctionExpression":
    case "FunctionExpression":
    case "FunctionDeclaration": {
      const inner = new Set(scope);
      if (node.id) inner.add(node.id.name);
      for (const p of node.params) patternNames(p, inner);
      collectDeclarations(node.body, inner);
      for (const p of node.params) if (p.type === "AssignmentPattern") freeNames(p.right, inner, out);
      freeNames(node.body, inner, out);
      return;
    }
    case "VariableDeclarator":
      freeNames(node.init, scope, out);
      return;
    case "JSXIdentifier": case "JSXMemberExpression": case "JSXNamespacedName":
      return; // component and attribute names: Docs7 provides the components
    case "JSXAttribute":
      freeNames(node.value, scope, out);
      return;
    case "TemplateElement": case "Literal":
      return;
  }
  for (const key of Object.keys(node)) {
    if (key === "type" || key === "start" || key === "end" || key === "loc" || key === "range" || key === "comments") continue;
    freeNames(node[key], scope, out);
  }
}

// `const`/`let`/`function` declared anywhere in a block, for the scope of that block.
function collectDeclarations(node, scope) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) { for (const n of node) collectDeclarations(n, scope); return; }
  if (node.type === "VariableDeclarator") patternNames(node.id, scope);
  if (node.type === "FunctionDeclaration" && node.id) scope.add(node.id.name);
  if (node.type.endsWith("FunctionExpression") || node.type === "ArrowFunctionExpression") return;
  for (const key of Object.keys(node)) {
    if (key === "type" || key === "loc" || key === "range") continue;
    if (node[key] && typeof node[key] === "object") collectDeclarations(node[key], scope);
  }
}

function checkTree(problems, validRoutes) {
  return () => (tree) => {
    const defined = new Set();
    visit(tree, "mdxjsEsm", (node) => {
      for (const statement of node.data?.estree?.body ?? []) {
        if (statement.type === "ImportDeclaration") {
          for (const s of statement.specifiers) defined.add(s.local.name);
        }
        const declaration = statement.type === "ExportNamedDeclaration" ? statement.declaration : statement;
        if (declaration?.type === "VariableDeclaration") {
          for (const d of declaration.declarations) patternNames(d.id, defined);
        } else if (declaration?.type === "FunctionDeclaration" && declaration.id) {
          defined.add(declaration.id.name);
        }
      }
    });
    const at = (node) => `${node.position?.start?.line ?? "?"}:${node.position?.start?.column ?? "?"}`;
    const report = (node, estree, what) => {
      const free = new Set();
      freeNames(estree, defined, free);
      for (const name of free) problems.push(`${at(node)}: ${what} uses \`${name}\`, which is not defined (MDX evaluates braces outside code; write \\{ \\} or put it in backticks)`);
    };
    const checkSiteRoute = (node, rawUrl, label) => {
      if (!validRoutes || typeof rawUrl !== "string" || !rawUrl.startsWith("/")) return;
      const route = rawUrl.split("#")[0].split("?")[0];
      if (!route || route === "/" || route === "/llms.txt" || route.startsWith("/images/") || route.startsWith("/logo/")) return;
      if (!validRoutes.has(route)) {
        problems.push(`${at(node)}: ${label} (${rawUrl}) points to a route that does not exist in docs/ or docs.json redirects`);
      }
    };
    visit(tree, (node) => {
      if ((node.type === "mdxFlowExpression" || node.type === "mdxTextExpression") && node.data?.estree) {
        report(node, node.data.estree, "an expression");
      }
      if (node.type === "mdxJsxFlowElement" || node.type === "mdxJsxTextElement") {
        for (const attribute of node.attributes ?? []) {
          if (attribute.type === "mdxJsxAttribute" && typeof attribute.value === "string" && attribute.name === "href") {
            if (RELATIVE_MD.test(attribute.value)) {
              problems.push(`${at(node)}: href="${attribute.value}" opens the raw file on Docs7; use the site route (/path/page)`);
            } else {
              checkSiteRoute(node, attribute.value, "href");
            }
          }
          const estree = attribute.value?.data?.estree ?? attribute.data?.estree;
          if (estree) report(node, estree, `the attribute ${attribute.name ?? "{...}"}`);
        }
      }
      if ((node.type === "link" || node.type === "definition") && RELATIVE_MD.test(node.url ?? "")) {
        problems.push(`${at(node)}: link (${node.url}) opens the raw file on Docs7; use the site route (/path/page)`);
      }
      if ((node.type === "link" || node.type === "definition") && RUST_PATH.test(node.url ?? "")) {
        problems.push(`${at(node)}: link (${node.url}) is a Rust path: it resolves in cargo doc, not on Docs7; link the site route or write the name in backticks`);
      }
      if ((node.type === "link" || node.type === "definition") && typeof node.url === "string" && node.url.startsWith("/")) {
        checkSiteRoute(node, node.url, "link");
      }
    });
  };
}

function navPages(config) {
  const found = new Set();
  const walk = (value) => {
    if (Array.isArray(value)) value.forEach(walk);
    else if (value && typeof value === "object") {
      for (const [key, inner] of Object.entries(value)) {
        if (key === "pages" && Array.isArray(inner)) {
          for (const page of inner) typeof page === "string" ? found.add(page) : walk(page);
        } else walk(inner);
      }
    }
  };
  walk(config.navigation);
  return found;
}

// The layout trees. A page's copy of the tree component, and a layout tree between its
// markers, must be what tools/docs_layout_tree.py prints; `mise run layout-tree` writes them again.
const LAYOUT_SCRIPT = fileURLToPath(new URL("../docs_layout_tree.py", import.meta.url));
const COMPONENT_MARKERS = ["{/* layout-tree-component:start */}", "{/* layout-tree-component:end */}"];
const TREE_MARKERS = ["{/* layout-tree:start */}", "{/* layout-tree:end */}"];
const TEXT_TREE_MARKERS = ["<!-- layout-tree:start -->", "<!-- layout-tree:end -->"];

// The canonical blocks. The script refuses (and says why) when the tree it describes no
// longer matches the repository.
function canonicalLayout() {
  const print = (kind, scope = "") => {
    const args = ["run", "--python", "python3", "--script", LAYOUT_SCRIPT, "--print", kind];
    if (scope) args.push("--scope", scope);
    return execFileSync("uv", args, {
      encoding: "utf8", stdio: ["ignore", "pipe", "pipe"],
    }).replace(/\n$/, "");
  };
  return { component: print("component"), tree: print("mdx"), text: print("md"), print };
}

// Every layout-tree block: { start, close, scope, startText }.
function treeBlocks(raw, startRe, endMarker) {
  const blocks = [];
  for (const match of raw.matchAll(startRe)) {
    const close = raw.indexOf(endMarker, match.index + match[0].length);
    blocks.push({ start: match.index, close, scope: match[1] || "", startText: match[0] });
  }
  return blocks;
}

// [line, message] for each way the layout trees of one page differ from the canonical ones.
function layoutProblems(raw, canon) {
  const problems = [];
  const lineOf = (index) => raw.slice(0, index).split("\n").length;
  const compare = (start, close, startText, endMarker, body, what) => {
    if (close < 0) { problems.push([lineOf(start), `${startText} has no ${endMarker}`]); return; }
    const found = raw.slice(start, close + endMarker.length).split("\n");
    const wanted = `${startText}\n\n${body}\n\n${endMarker}`.split("\n");
    let n = 0;
    while (n < found.length && n < wanted.length && found[n] === wanted[n]) n++;
    if (n < found.length || n < wanted.length) {
      problems.push([lineOf(start) + n, `${what} differs from the canonical one at line ${n + 1} of its block (mise run layout-tree writes it again)`]);
    }
  };
  const componentStart = raw.indexOf(COMPONENT_MARKERS[0]);
  if (componentStart >= 0) {
    compare(componentStart, raw.indexOf(COMPONENT_MARKERS[1], componentStart), COMPONENT_MARKERS[0], COMPONENT_MARKERS[1], canon.component, "the tree component");
  }
  const scopes = new Map();
  const bodyFor = (kind, scope) => {
    const key = `${kind}\0${scope}`;
    if (!scopes.has(key)) scopes.set(key, scope ? canon.print(kind, scope) : (kind === "mdx" ? canon.tree : canon.text));
    return scopes.get(key);
  };
  for (const block of treeBlocks(raw, /\{\/\* layout-tree:start(?:[ \t]+(\S+))?[ \t]*\*\/\}/g, TREE_MARKERS[1])) {
    const what = block.scope ? `the layout tree of ${block.scope}` : "the layout tree";
    compare(block.start, block.close, block.startText, TREE_MARKERS[1], bodyFor("mdx", block.scope), what);
  }
  for (const block of treeBlocks(raw, /<!-- layout-tree:start(?:[ \t]+(\S+))?[ \t]*-->/g, TEXT_TREE_MARKERS[1])) {
    const what = block.scope ? `the layout tree of ${block.scope}` : "the layout tree";
    compare(block.start, block.close, block.startText, TEXT_TREE_MARKERS[1], bodyFor("md", block.scope), what);
  }
  const defines = raw.indexOf("export const LayoutTree");
  if (defines >= 0 && !raw.includes(COMPONENT_MARKERS[0]) && !raw.includes(canon.component)) {
    problems.push([lineOf(defines), "the tree component is not the canonical one in tools/layout_tree/component.mdx (python3 -I tools/docs_layout_tree.py --adopt PAGE puts it between markers)"]);
  }
  const uses = raw.indexOf("<LayoutTree");
  if (uses >= 0 && defines < 0) {
    problems.push([lineOf(uses), "the page uses <LayoutTree> but does not define it (the tree component is in tools/layout_tree/component.mdx)"]);
  }
  return problems;
}

let bad = 0;
const files = pages(root);
const configPath = join(root, "docs.json");
const docsConfig = existsSync(configPath) ? JSON.parse(readFileSync(configPath, "utf8")) : null;
const onDisk = new Set(files.map((f) => relative(root, f).replace(/\.mdx?$/, "")));
const validRoutes = new Set([...onDisk].map((p) => `/${p}`));
if (docsConfig?.redirects) {
  for (const r of docsConfig.redirects) {
    if (typeof r?.source === "string") validRoutes.add(r.source);
  }
}
let canon = null;
try {
  canon = canonicalLayout();
} catch (e) {
  bad++;
  console.log(String(e.stderr || `tools/docs_layout_tree.py: ${e.message}`).trim());
}

for (const file of files) {
  const raw = readFileSync(file, "utf8");
  const problems = [];
  const front = raw.match(/^---\n([\s\S]*?)\n---\n/);
  if (!front || !/^title:\s*\S/m.test(front[1])) problems.push("1:1: the page has no title in its front matter");
  try {
    await compile({ value: raw, path: file }, {
      format: file.endsWith(".mdx") ? "mdx" : "mdx",
      remarkPlugins: [remarkFrontmatter, remarkGfm, checkTree(problems, validRoutes)],
    });
  } catch (e) {
    const line = e.line ?? e.place?.line ?? e.position?.start?.line ?? "?";
    const column = e.column ?? e.place?.column ?? e.position?.start?.column ?? "?";
    problems.push(`${line}:${column}: does not compile: ${String(e.reason ?? e.message).split("\n")[0]}`);
  }
  if (canon) for (const [line, message] of layoutProblems(raw, canon)) problems.push(`${line}:1: ${message}`);
  if (problems.length) {
    bad++;
    for (const p of problems) console.log(`${file}:${p}`);
  }
}

// CONTRIBUTING.md at the repository root is read on GitHub, not on Docs7, but it holds the text tree.
const rootDoc = resolve(root, "..", "CONTRIBUTING.md");
if (canon && existsSync(rootDoc)) {
  const found = layoutProblems(readFileSync(rootDoc, "utf8"), canon);
  for (const [line, message] of found) console.log(`${relative(process.cwd(), rootDoc)}:${line}:1: ${message}`);
  if (found.length) bad++;
}

let navBad = 0;
if (docsConfig) {
  const nav = navPages(docsConfig);
  for (const page of [...onDisk].sort()) {
    if (!nav.has(page)) { navBad++; console.log(`${configPath}: ${page} is in no menu of the navigation`); }
  }
  for (const page of [...nav].sort()) {
    if (!onDisk.has(page)) { navBad++; console.log(`${configPath}: the navigation lists ${page}, which has no file`); }
  }
  for (const redirect of docsConfig.redirects ?? []) {
    const dst = String(redirect?.destination ?? "").split("#")[0].replace(/^\//, "");
    if (dst && dst !== "llms.txt" && !onDisk.has(dst)) {
      navBad++;
      console.log(`${configPath}: redirect ${redirect.source} -> ${redirect.destination} does not point directly to an existing page`);
    }
  }
}

console.log(`${files.length} pages checked, ${bad} with errors${navBad ? `, ${navBad} navigation problems` : ""}`);
process.exit(bad || navBad ? 1 : 0);
