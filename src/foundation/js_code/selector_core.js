// Shared selector core helpers embedded by MCP devtools (`src/mcp/devtools.js`)
// and mirrored into `seleniumbase-rs-companion` (`src/shared/selector-core.js`).
// Kept free of global bindings and ES5-compatible so callers can inline it inside
// any function scope or re-export it as an ES module.

var SB_TESTID_ATTRIBUTES = [
  "data-testid", "data-test-id", "data-test", "data-qa", "data-cy", "data-pw",
  "data-automation-id", "data-e2e"
];

function sbNormalizeSpace(text) {
  return String(text == null ? "" : text)
    .replace(/[ \t\r\n]+/g, " ")
    .replace(/^ | $/g, "");
}

function sbCssEscape(value) {
  var text = String(value);
  var first = text.charCodeAt(0);
  var out = "";
  for (var i = 0; i < text.length; i++) {
    var c = text.charCodeAt(i);
    if (c === 0) {
      out += "\ufffd";
    } else if (
      (c >= 0x1 && c <= 0x1f) ||
      c === 0x7f ||
      (i === 0 && c >= 0x30 && c <= 0x39) ||
      (i === 1 && c >= 0x30 && c <= 0x39 && first === 0x2d)
    ) {
      out += "\\" + c.toString(16) + " ";
    } else if (i === 0 && text.length === 1 && c === 0x2d) {
      out += "\\" + text.charAt(i);
    } else if (
      c >= 0x80 ||
      c === 0x2d ||
      c === 0x5f ||
      (c >= 0x30 && c <= 0x39) ||
      (c >= 0x41 && c <= 0x5a) ||
      (c >= 0x61 && c <= 0x7a)
    ) {
      out += text.charAt(i);
    } else {
      out += "\\" + text.charAt(i);
    }
  }
  return out;
}

function sbCssQuote(value) {
  var body = String(value)
    .replace(/[\\"]/g, "\\$&")
    .replace(/\n/g, "\\a ")
    .replace(/\r/g, "\\d ")
    .replace(/\f/g, "\\c ")
    .replace(/\0/g, "\ufffd");
  return '"' + body + '"';
}

function sbXpathLiteral(value) {
  var text = String(value);
  if (text.indexOf('"') === -1) return '"' + text + '"';
  if (text.indexOf("'") === -1) return "'" + text + "'";
  var pieces = [];
  var rest = text;
  while (rest.length > 0) {
    var at = rest.indexOf('"');
    if (at === -1) {
      pieces.push('"' + rest + '"');
      break;
    }
    if (at > 0) pieces.push('"' + rest.slice(0, at) + '"');
    pieces.push("'\"'");
    rest = rest.slice(at + 1);
  }
  return "concat(" + pieces.join(", ") + ")";
}

function sbCaseTransitions(segment) {
  var count = 0;
  var previous = null;
  for (var i = 0; i < segment.length; i++) {
    var ch = segment.charAt(i);
    var kind = /[a-z]/.test(ch) ? "l" : /[A-Z]/.test(ch) ? "u" : null;
    if (kind === null) continue;
    if (previous !== null && previous !== kind) count++;
    previous = kind;
  }
  return count;
}

function sbLooksGenerated(token) {
  var text = String(token);
  if (text.length > 32) return true;
  if (text.indexOf(":") !== -1) return true;
  if (/\d{3,}/.test(text)) return true;
  if (/^(css|sc|jsx|emotion|ember|mui|chakra|svelte)-/i.test(text)) return true;
  if (/__[a-zA-Z0-9]{5}$/.test(text)) return true;
  if (/[0-9a-f]{6,}/i.test(text) && /\d/.test(text)) return true;
  var segments = text.split(/[-_.]/);
  for (var i = 0; i < segments.length; i++) {
    var segment = segments[i];
    if (segment.length >= 5 && /[A-Za-z]/.test(segment) && /\d/.test(segment)) return true;
    if (segment.length >= 5 && segment.length <= 12 && sbCaseTransitions(segment) >= 3) return true;
  }
  return false;
}

function sbSelectorSyntax(text) {
  var s = String(text);
  if (/^(link|link_text|text|partial_link|partial_link_text|partial_text|p_link|p_link_text|p_text)=/.test(s)) {
    return "link";
  }
  if (/^(\/|\.\/|\.\.\/|\()/.test(s)) return "xpath";
  return "css";
}
