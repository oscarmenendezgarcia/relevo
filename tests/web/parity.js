// `node tests/web/parity.js <notes.json>`: each note of the file (a JSON array of strings) as
// relevo web draws it (`parseNote` and `toDom` in src/web/app.js), written as the HTML the page
// of a thread's link makes of it (src/share.rs, `render::html`), printed as a JSON array. A test
// of src/share.rs gives it random notes and compares: the two renderers must agree on every one.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const { parseNote, toDom } = require(path.join(__dirname, '..', '..', 'src', 'web', 'app.js'));

// Just enough of a document for `toDom`: elements with a class, children and text, and the link
// properties it sets.
const doc = {
  createElement(tag) {
    const n = { tag, className: '', children: [], text: null, appendChild: (c) => (n.children.push(c), c) };
    Object.defineProperty(n, 'textContent', { set: (v) => (n.text = String(v)) });
    return n;
  },
  createTextNode: (text) => ({ tag: '#text', text }),
  createDocumentFragment() {
    return this.createElement('#fragment');
  },
};

const escape = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;');
const VOID = new Set(['br', 'hr']);

function html(n) {
  if (n.tag === '#text') return escape(n.text);
  const inner = n.text !== null ? escape(n.text) : n.children.map(html).join('');
  if (n.tag === '#fragment') return inner;
  let attrs = n.className ? ' class="' + n.className + '"' : '';
  if (n.tag === 'a') attrs = ' href="' + escape(n.href) + '" rel="' + n.rel + '" target="' + n.target + '"';
  return VOID.has(n.tag) ? '<' + n.tag + attrs + '>' : '<' + n.tag + attrs + '>' + inner + '</' + n.tag + '>';
}

const notes = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
process.stdout.write(JSON.stringify(notes.map((text) => html(toDom(parseNote(text), doc)))));
