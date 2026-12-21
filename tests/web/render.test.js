// The note renderer of relevo web (src/web/app.js), run with plain node by tests/web.rs:
// `node tests/web/render.test.js`. Note text is untrusted: it must come out as text nodes and a
// few allowed elements, never as HTML.
'use strict';
const assert = require('node:assert/strict');
const path = require('node:path');
const { parseNote, parseInline, toDom, noteHeader, linkButton, markCopied, preview, rowText, leadingMentions, pickKey, askShown, focusAfter, togglesRow, rowKeydown, addedThreads, convoUpdates, rowState, short, noteTime, ago, absolute } = require(
  path.join(__dirname, '..', '..', 'src', 'web', 'app.js')
);

// A document that records what is built, and refuses every way of parsing HTML.
function fakeDocument() {
  const refuse = (what) => () => {
    throw new Error(what + ' used');
  };
  function node(tag) {
    const n = { tag, children: [], className: '', _text: null };
    Object.defineProperty(n, 'textContent', {
      set(v) {
        n.children = [];
        n._text = String(v);
      },
      get() {
        return n._text !== null ? n._text : n.children.map((c) => c.textContent).join('');
      },
    });
    for (const bad of ['innerHTML', 'outerHTML']) {
      Object.defineProperty(n, bad, { set: refuse(bad), get: refuse(bad) });
    }
    n.insertAdjacentHTML = refuse('insertAdjacentHTML');
    // Only ARIA attributes (a link button's name), kept to check: nothing that runs code,
    // loads anything, or carries note text.
    n.attrs = {};
    n.setAttribute = (name, value) => {
      if (!/^aria-/.test(name)) refuse('setAttribute ' + name)();
      n.attrs[name] = String(value);
    };
    n.appendChild = (c) => {
      n._text = null;
      n.children.push(c);
      return c;
    };
    return n;
  }
  return {
    created: [],
    createElement(tag) {
      this.created.push(tag);
      return node(tag);
    },
    createTextNode(text) {
      const t = { tag: '#text', children: [] };
      Object.defineProperty(t, 'textContent', { get: () => text });
      return t;
    },
    createDocumentFragment() {
      return node('#fragment');
    },
    write: refuse('document.write'),
  };
}

// The tree as compact markup, to compare: text escaped so that it cannot pass for a tag.
function show(n) {
  if (n.tag === '#text') return n.textContent.replace(/&/g, '&amp;').replace(/</g, '&lt;');
  const inner = n._text !== null ? n._text.replace(/&/g, '&amp;').replace(/</g, '&lt;') : n.children.map(show).join('');
  if (n.tag === '#fragment') return inner;
  const cls = n.className ? '.' + n.className : '';
  const link = n.tag === 'a' ? ' href=' + n.href.replace(/&/g, '&amp;').replace(/</g, '&lt;') + ' rel=' + n.rel + ' target=' + n.target : '';
  return '<' + n.tag + cls + link + '>' + inner + '</' + n.tag + '>';
}

function render(text) {
  const doc = fakeDocument();
  return { html: show(toDom(parseNote(text), doc)), tags: doc.created };
}

const ALLOWED = new Set([
  'p', 'br', 'code', 'pre', 'ul', 'li', 'strong', 'em', 'span', 'h3', 'h4', 'h5', 'hr', 'blockquote', 'a', 'div',
  'table', 'thead', 'tbody', 'tr', 'th', 'td',
]);
let count = 0;
function check(name, f) {
  f();
  count++;
}

check('script tags and HTML stay text', () => {
  const r = render('Hi <script>alert(1)</script> <img src=x onerror=alert(2)> &amp;');
  assert.equal(r.html, '<p>Hi &lt;script>alert(1)&lt;/script> &lt;img src=x onerror=alert(2)> &amp;amp;</p>');
  assert.deepEqual(r.tags, ['p']);
});

check('paragraphs and line breaks', () => {
  assert.equal(render('one\ntwo\n\n\nthree').html, '<p>one<br></br>two</p><p>three</p>');
  assert.equal(render('\n\n').html, '');
});

check('fenced code blocks, with a script inside', () => {
  const r = render('Look:\n```js\n<script>x()</script>\n  **not bold**\n```\nafter');
  assert.equal(
    r.html,
    '<p>Look:</p><pre><code>&lt;script>x()&lt;/script>\n  **not bold**</code></pre><p>after</p>'
  );
  // Tildes, longer fences, and an unclosed fence that runs to the end.
  assert.equal(render('~~~~\na\n~~~\nb\n~~~~').html, '<pre><code>a\n~~~\nb</code></pre>');
  assert.equal(render('```\n@ana <b>').html, '<pre><code>@ana &lt;b></code></pre>');
  // A fence closes only with the same character.
  assert.equal(render('```\na\n~~~\n```').html, '<pre><code>a\n~~~</code></pre>');
});

check('inline code, bold, italic', () => {
  assert.equal(render('use `a <b> c` now').html, '<p>use <code>a &lt;b> c</code> now</p>');
  assert.equal(render('``a ` b``').html, '<p><code>a ` b</code></p>');
  assert.equal(render('a ` lone').html, '<p>a ` lone</p>');
  assert.equal(render('**bold** and *it*').html, '<p><strong>bold</strong> and <em>it</em></p>');
  assert.equal(render('**bold *in* it**').html, '<p><strong>bold <em>in</em> it</strong></p>');
  assert.equal(render('2*3*4 and * not *').html, '<p>2*3*4 and * not *</p>');
  assert.equal(render('** no **').html, '<p>** no **</p>');
});

check('mentions are highlighted, as the server reads them', () => {
  assert.equal(render('@ana look').html, '<p><span.mention>@ana</span> look</p>');
  assert.equal(render('(@ana).').html, '<p>(<span.mention>@ana</span>).</p>');
  assert.equal(
    render('ask @ana/pagos-api@feat/refunds.').html,
    '<p>ask <span.mention>@ana/pagos-api@feat/refunds</span>.</p>'
  );
  // Emails, URLs, @@ and code mention nobody.
  for (const text of ['pedro@empresa.com', 'https://x.com/@ana', '@@ana', '`@ana`', '@a', '@ alone']) {
    assert.ok(!render(text).html.includes('mention'), text);
  }
});

// The cases of links() in src/share.rs.
check('links: http(s) and mailto only, opened apart and told nothing; any other stays text', () => {
  const a = (href, text) => '<a href=' + href + ' rel=noopener noreferrer nofollow target=_blank>' + text + '</a>';
  for (const [text, out] of [
    ['see [the PR](https://github.com/o/r/pull/69).', '<p>see ' + a('https://github.com/o/r/pull/69', 'the PR') + '.</p>'],
    ['[**Docs** `x` @ana](HTTP://x.y/a?b=1&c=2)', '<p>' + a('HTTP://x.y/a?b=1&amp;c=2', '<strong>Docs</strong> <code>x</code> <span.mention>@ana</span>') + '</p>'],
    ['[mail](mailto:ana@x.y)', '<p>' + a('mailto:ana@x.y', 'mail') + '</p>'],
    // The address is a property of the element, never markup.
    ['[x](https://x.y/"onmouseover=\'alert`1`\'<b>)', '<p>' + a('https://x.y/"onmouseover=\'alert`1`\'&lt;b>', 'x') + '</p>'],
    // No link inside a link: of `[a [b](…)`, `[b](…)` is the link.
    ['[a [b](https://b.c) c](https://d.e)', '<p>[a ' + a('https://b.c', 'b') + ' c](https://d.e)</p>'],
  ]) {
    assert.equal(render(text).html, out, JSON.stringify(text));
  }
  for (const text of [
    '[x](javascript:alert(1))', '[x](JavaScript:alert(1))', '[x]( https://x.y)', '[x](\u0001javascript:alert(1))',
    '[x](data:text/html,<script>alert(1)</script>)', '[x](vbscript:msgbox(1))', '[x](//evil.example)', '[x](/relative)',
    '[x](https://x.y z)', '[Rust](https://w.org/Rust_(language))', '[x](https://)', '[](https://x.y)', '[x] (https://x.y)', 'see https://evil.example/?a=<x>',
  ]) {
    const r = render(text);
    assert.ok(!r.tags.includes('a'), text + ': ' + r.html);
    assert.ok(r.tags.every((t) => ALLOWED.has(t)), text);
  }
  // In a row's preview a link is its text: the row is a button, with nothing to press inside.
  assert.equal(show(toDom(preview('see [the PR](https://x.y) now'), fakeDocument())), '<p>see the PR now</p>');
});

// The cases of tables() in src/share.rs.
check('tables: a header, a line of -, rows; anything else stays text', () => {
  const r = render('| Tool | Does | PR |\n|---|:-:|--:|\n| `link` | gives a link | #63 |\n| @ana | <b> | |\nafter');
  assert.equal(
    r.html,
    '<div.table><table><thead><tr><th>Tool</th><th.c>Does</th><th.r>PR</th></tr></thead><tbody>' +
      '<tr><td><code>link</code></td><td.c>gives a link</td><td.r>#63</td></tr>' +
      '<tr><td><span.mention>@ana</span></td><td.c>&lt;b></td><td.r></td></tr></tbody></table></div><p>after</p>'
  );
  assert.ok(r.tags.every((t) => ALLOWED.has(t)));
  assert.equal(
    render('a | b\n--|--\n`x \\| y` | 2 | 3\nonly').html,
    '<div.table><table><thead><tr><th>a</th><th>b</th></tr></thead><tbody><tr><td><code>x | y</code></td><td>2</td></tr></tbody></table></div><p>only</p>'
  );
  // A short row is not filled in: its own cells only.
  assert.equal(
    render('| a | b |\n|---|---|\n| 1 |').html,
    '<div.table><table><thead><tr><th>a</th><th>b</th></tr></thead><tbody><tr><td>1</td></tr></tbody></table></div>'
  );
  // A wide header and rows of a single `|`: as many nodes as the note has cells, not its columns
  // times its rows.
  const wide = '|'.repeat(10001) + '\n' + '-|'.repeat(10000) + '\n' + '|\n'.repeat(16000);
  assert.ok(render(wide).tags.length < 2 * wide.length);
  assert.equal(render('|a|\n|-|').html, '<div.table><table><thead><tr><th>a</th></tr></thead></table></div>');
  for (const [text, out] of [
    ['| a | b |\n| c | d |', '<p>| a | b |<br></br>| c | d |</p>'],
    ['| a | b |\n|---|', '<p>| a | b |<br></br>|---|</p>'],
    ['| a |\n|-x-|', '<p>| a |<br></br>|-x-|</p>'],
    ['a | b\n---', '<p>a | b</p><hr></hr>'],
    ['Run `a\n| b |\n|---|\nc`', '<p>Run <code>a | b | |---| c</code></p>'],
  ]) {
    assert.equal(render(text).html, out, JSON.stringify(text));
  }
  // In a row's preview, its cells, a dot between them.
  assert.equal(show(toDom(preview('Tools:\n| a | b |\n|---|---|\n| 1 | 2 |'), fakeDocument())), '<p>Tools: a · b · 1 · 2</p>');
});

// The cases of quotes_and_separators() in src/share.rs.
check('quotes, as notes of their own up to three deep; separators', () => {
  assert.equal(
    render('> **said**\n>- one\n>\n> > deeper\nafter').html,
    '<blockquote><p><strong>said</strong></p><ul><li>one</li></ul><blockquote><p>deeper</p></blockquote></blockquote><p>after</p>'
  );
  assert.equal(render('>').html, '');
  assert.equal(render('>>>> four').html, '<blockquote><blockquote><blockquote><p>> four</p></blockquote></blockquote></blockquote>');
  assert.equal(render('> <script>').html, '<blockquote><p>&lt;script></p></blockquote>');
  for (const text of ['---', '***', '___', ' - - -', '*\t*\t*  ']) assert.equal(render(text).html, '<hr></hr>', JSON.stringify(text));
  assert.equal(render('a\n---\nb').html, '<p>a</p><hr></hr><p>b</p>');
  for (const [text, out] of [['--', '<p>--</p>'], ['-*-', '<p>-*-</p>'], ['    ---', '<p>    ---</p>'], ['Run `a\n---\nb`', '<p>Run <code>a --- b</code></p>']]) {
    assert.equal(render(text).html, out, JSON.stringify(text));
  }
  // In a row's preview, a quote is its text and a separator nothing.
  assert.equal(show(toDom(preview('a\n\n---\n> b'), fakeDocument())), '<p>a b</p>');
});

check('only allowed elements, whatever the text', () => {
  const nasty = [
    '<iframe src=x>', '```\n</code></pre><script>', '**<b>**', '*<i>*', '`</code>`',
    '@<script>', '\u0000‮ text', '<!-- x -->', '<svg onload=alert(1)>',
    '[<b>](https://x.y/<b>)', '| <i> | `</td>` |\n|---|---|\n| <script> | [x](javascript:1) |',
    '> <iframe>\n> > <img src=x>', '# <svg>\n---\n## <style>',
  ];
  for (const text of nasty) {
    const r = render(text);
    assert.ok(r.tags.every((t) => ALLOWED.has(t)), text + ': ' + r.tags);
    assert.ok(!/<(script|iframe|svg|img|style|i|b)\b/.test(r.html), text + ': ' + r.html);
  }
  // A node of a kind it does not know is dropped, not built.
  const doc = fakeDocument();
  const frag = toDom([{ t: 'script', text: 'x' }, { t: 'p', children: [{ t: 'img', text: 'y' }] }], doc);
  assert.equal(show(frag), '<p></p>');
});

check('a row: the note from its first line, once, closed up or open', () => {
  // A note that is only its title line: shown once, never title + note.
  const only = '@pedro Is the embeddings service in production?';
  assert.equal(rowText(only, false, true), only);
  assert.equal(rowText(only, false, false), only);
  // A first line and a body: closed up both, @mentions and all (the page makes them one clamped
  // paragraph); open, the whole note.
  const both = '@oscar @ana Refunds contract\nI need to know whether the 422 breaks anything.';
  assert.equal(rowText(both, false, false), both);
  assert.equal(rowText(both, false, true), both);
  // Cut by the timeline: an ellipsis closed up.
  assert.equal(rowText(both, true, false), both + '…');
  // A heading's # goes; leading blank lines go; nothing stays nothing.
  assert.equal(rowText('# Refunds\nbody', false, false), 'Refunds\nbody');
  assert.equal(rowText('\n\n@ana hi', false, false), '@ana hi');
  assert.equal(rowText('\n\n', false, false), '');
  // A long run of leading mentions: three and +N closed up, all of them open; three or fewer stay.
  const many = '@ana @luis, @pedro/api @sam @raquel: can you all check the 422?';
  assert.equal(rowText(many, false, false), '@ana @luis @pedro/api +2 can you all check the 422?');
  assert.equal(rowText(many, false, true), many);
  assert.equal(rowText('@ana @luis @pedro hi', false, false), '@ana @luis @pedro hi');
  assert.equal(rowText('@a1 @b2 @c3 @d4', false, false), '@a1 @b2 @c3 +1');
  // What the row's '+N' stands for: the run as written, and what follows it.
  assert.deepEqual(leadingMentions(many).run, ['@ana', '@luis', '@pedro/api', '@sam', '@raquel']);
  assert.equal(leadingMentions(many).rest, 'can you all check the 422?');
  // A mention later in the text is left alone.
  assert.equal(rowText('hi @ana @luis @pedro @sam', false, false), 'hi @ana @luis @pedro @sam');
});

check('lists: lines starting with - * or • are items, inline marks kept', () => {
  const doc = fakeDocument();
  const text = 'Changes:\n- one **bold**\n* two `code` <b>\n• three @ana\nafter';
  assert.equal(
    show(toDom(parseNote(text), doc)),
    '<p>Changes:</p><ul><li>one <strong>bold</strong></li><li>two <code>code</code> &lt;b></li><li>three <span.mention>@ana</span></li></ul><p>after</p>'
  );
  assert.ok(doc.created.every((t) => ALLOWED.has(t)));
  // Not an item: no space after the dash, a negative number, a dash inside a line.
  assert.equal(show(toDom(parseNote('-1 degrees\nnot - an item'), fakeDocument())), '<p>-1 degrees<br></br>not - an item</p>');
  // In a row's preview, items become one line with bullets.
  assert.equal(show(toDom(preview('Notes\n- a\n- b'), fakeDocument())), '<p>Notes • a • b</p>');
});

check('headings: # an h3, ## an h4, the rest an h5, without the marks; the cases of headings() in src/share.rs', () => {
  const html = (text) => show(toDom(parseNote(text), fakeDocument()));
  for (const [text, out] of [
    ['# Relevo 0.5.0', '<h3>Relevo 0.5.0</h3>'],
    ['## Plan', '<h4>Plan</h4>'],
    ['   ### Plan ###  ', '<h5>Plan</h5>'],
    ['#\tTabbed', '<h3>Tabbed</h3>'],
    ['###### six', '<h5>six</h5>'],
    ['# C# #', '<h3>C#</h3>'],
    ['# **a** `b` @ana', '<h3><strong>a</strong> <code>b</code> <span.mention>@ana</span></h3>'],
    ['#', ''],
    ['# #', ''],
    ['a\n# b\nc', '<p>a</p><h3>b</h3><p>c</p>'],
    ['# - a\n- b', '<h3>- a</h3><ul><li>b</li></ul>'],
    ['<b>\n## <i>', '<p>&lt;b></p><h4>&lt;i></h4>'],
    ['#431 is open', '<p>#431 is open</p>'],
    ['####### x', '<p>####### x</p>'],
    ['    # code', '<p>    # code</p>'],
    ['Run `make\n# all` now', '<p>Run <code>make # all</code> now</p>'],
    ['```\n# x\n```', '<pre><code># x</code></pre>'],
  ]) {
    assert.equal(html(text), out, JSON.stringify(text));
  }
  // A closed row's preview: the first line without its mark, a later heading in bold.
  assert.equal(show(toDom(preview(rowText('# Plan\n## Next\nship', false, false)), fakeDocument())), '<p>Plan <strong>Next</strong> ship</p>');
});

check('lists: not inside an open code span; wrapped items; deeper markers read as text', () => {
  const html = (text) => show(toDom(parseNote(text), fakeDocument()));
  // A `- ` line inside an inline code span the paragraph opened and a later line closes: code.
  assert.equal(html('Run `make\n- all` now'), '<p>Run <code>make - all</code> now</p>');
  // A backtick nothing closes is text: the item is an item.
  assert.equal(html('Run `make\n- all'), '<p>Run `make</p><ul><li>all</li></ul>');
  // A span closed on its own line opens nothing.
  assert.equal(html('Run `make` then\n- all'), '<p>Run <code>make</code> then</p><ul><li>all</li></ul>');
  // An item wrapped onto an indented line goes on in that item.
  assert.equal(html('- one long\n  item\n- two'), '<ul><li>one long<br></br>item</li><li>two</li></ul>');
  // A deeper marker is no nesting: an indented one is its own item, a far-indented one text of
  // the item above. Nothing is lost or garbled.
  assert.equal(html('- one\n  - sub\n- two'), '<ul><li>one</li><li>sub</li><li>two</li></ul>');
  assert.equal(html('- one\n    - deep\n- two'), '<ul><li>one<br></br>- deep</li><li>two</li></ul>');
  // A blank line ends the list.
  assert.equal(html('- one\n\n  later'), '<ul><li>one</li></ul><p>  later</p>');
});

check('the key: from the address, else what the tab kept', () => {
  assert.equal(pickKey('#k=abc', 'old'), 'abc');
  assert.equal(pickKey('', 'old'), 'old');
  assert.equal(pickKey('#x=1', ''), '');
  assert.equal(pickKey(undefined, undefined), '');
});

check('absolute times are in English', () => {
  const t = absolute(new Date(2026, 10, 11, 15, 31).toISOString());
  assert.match(t, /^Wednesday,? 11 November 2026/);
  assert.match(t, /15:31/);
});

check('a row\'s times are short', () => {
  const now = new Date(2026, 10, 11, 15, 0, 0);
  const ago_ = (mins) => new Date(now.getTime() - mins * 60000).toISOString();
  assert.equal(short(ago_(0.5), now), 'now');
  assert.equal(short(ago_(15), now), '15m');
  assert.equal(short(ago_(180), now), '3h');
  assert.equal(short(new Date(2026, 10, 10, 9, 0).toISOString(), now), 'Tue');
  assert.equal(short(new Date(2026, 10, 5, 9, 0).toISOString(), now), 'Thu');
  assert.equal(short(new Date(2026, 10, 4, 9, 0).toISOString(), now), '4 Nov');
  assert.equal(short(new Date(2025, 9, 3, 9, 0).toISOString(), now), '3 Oct 2025');
});

check('a note\'s time in a conversation, and the foot\'s', () => {
  const now = new Date(2026, 10, 11, 17, 0, 0);
  assert.equal(noteTime(new Date(2026, 10, 11, 16, 32).toISOString(), now), '16:32');
  assert.equal(noteTime(new Date(2026, 10, 10, 9, 5).toISOString(), now), 'Tue 09:05');
  assert.equal(noteTime(new Date(2026, 10, 1, 9, 5).toISOString(), now), '1 Nov 09:05');
  assert.equal(ago(new Date(now.getTime() - 20000), now), 'just now');
  assert.equal(ago(new Date(now.getTime() - 125000), now), '2 min ago');
  assert.equal(ago(new Date(now.getTime() - 3 * 3600000), now), '3 h ago');
});

check('a row\'s preview is one paragraph, only allowed elements', () => {
  const doc = fakeDocument();
  const text = 'Here is the **snippet** <img src=x>\nnext line:\n```js\nconst x = 1;\nmore\n```\nInline `<b>`';
  assert.equal(
    show(toDom(preview(text), doc)),
    '<p>Here is the <strong>snippet</strong> &lt;img src=x> next line: <code>const x = 1;</code> Inline <code>&lt;b></code></p>'
  );
  assert.ok(doc.created.every((t) => ALLOWED.has(t)));
  assert.deepEqual(preview(''), []);
});

check('parseInline keeps line breaks inside a paragraph', () => {
  assert.deepEqual(parseInline('a\nb'), [{ t: 'text', text: 'a' }, { t: 'br' }, { t: 'text', text: 'b' }]);
});

check('a redraw that drops the focused row moves focus to its neighbour', () => {
  const rows = ['a', 'b', 'c'];
  // The row that took its place (the rows shifted up when it went).
  assert.equal(focusAfter(rows, 0), 'a');
  assert.equal(focusAfter(rows, 1), 'b');
  // It was the last one: the one before it.
  assert.equal(focusAfter(rows, 3), 'c');
  assert.equal(focusAfter(rows, 2), 'c');
  // Nothing left to focus: the feed itself.
  assert.equal(focusAfter([], 0), null);
  assert.equal(focusAfter([], -1), null);
  assert.equal(focusAfter(rows, -1), null);
});

check('*Load more* knows the rows it added, in order', () => {
  const known = new Set(['a', 'b']);
  const page = [{ id: 'b' }, { id: 'c' }, { id: 'd' }];
  assert.deepEqual(addedThreads(known, page).map((t) => t.id), ['c', 'd']);
  assert.deepEqual(addedThreads(known, [{ id: 'a' }]), []);
  assert.deepEqual(addedThreads(new Set(), []).map((t) => t.id), []);
});

check('a conversation read before its thread grew is not shown again as it was', () => {
  const convo = (n) => ({ notes: Array.from({ length: n }, (_, i) => ({ id: 'n' + i })) });
  // a: opened, closed, and then a reply came (the bug: opened again, it ended on the old reply).
  // b: open, and a reply came. c: closed, nothing new. d: open, not read yet. e: read, then gone
  // from the rows (another page): kept.
  const convos = new Map([['a', convo(6)], ['b', convo(3)], ['c', convo(2)], ['e', convo(4)]]);
  const open = new Set(['b', 'd']);
  const rows = [{ id: 'a', notes: 7 }, { id: 'b', notes: 4 }, { id: 'c', notes: 2 }, { id: 'd', notes: 5 }];
  assert.deepEqual(convoUpdates(convos, open, rows), { reload: ['b', 'd'], drop: ['a'] });
  // Nothing grew: nothing to do.
  const same = [{ id: 'a', notes: 6 }, { id: 'b', notes: 3 }, { id: 'c', notes: 2 }];
  assert.deepEqual(convoUpdates(convos, new Set(['b']), same), { reload: [], drop: [] });
});

// `check` is synchronous: these run after it, and fail the process when they fail.
const pending = [];
function checkAsync(name, f) {
  pending.push(
    f().then(
      () => count++,
      (e) => {
        console.error('FAILED: ' + name);
        throw e;
      }
    )
  );
}

// Threads with cursors 60 (newest) down to 1, as the server pages them.
function server(cursors) {
  const asked = [];
  const ask = async (before, limit) => {
    asked.push([before, limit]);
    const all = cursors.filter((c) => before === null || c < Number(before));
    const page = all.slice(0, limit);
    const more = all.length > limit;
    return {
      threads: page.map((c) => ({ id: 't' + c, cursor: String(c) })),
      cursor: more ? String(page[page.length - 1]) : null,
    };
  };
  return { ask, asked };
}
const sixty = Array.from({ length: 60 }, (_, i) => 60 - i);

checkAsync('a refresh asks again every page shown, past the first 50', async () => {
  // Nothing shown: the first page.
  let s = server(sixty);
  let got = await askShown(s.ask, 0, null);
  assert.deepEqual(s.asked, [[null, 20]]);
  assert.equal(got.threads.length, 20);
  assert.equal(got.cursor, '41');
  // 60 shown (Load more until thread 1, cursor null at the end): every page, to the end.
  s = server(sixty);
  got = await askShown(s.ask, 60, null);
  assert.deepEqual(s.asked, [[null, 50], ['11', 50]]);
  assert.equal(got.threads.length, 60);
  assert.equal(got.cursor, null);
  // 55 shown, down to cursor 6: down to it, not further than a page past it.
  s = server(sixty);
  got = await askShown(s.ask, 55, '6');
  assert.deepEqual(s.asked, [[null, 50], ['11', 50]]);
  assert.equal(got.cursor, null);
  // 40 shown, down to 21: one page of 40 is enough.
  s = server(sixty);
  got = await askShown(s.ask, 40, '21');
  assert.deepEqual(s.asked, [[null, 40]]);
  assert.equal(got.cursor, '21');
  // Thread 55 changed far down without a new note (marked seen, say): it is in the answer as it
  // is now.
  assert.ok(got.threads.some((t) => t.id === 't55'));
  // An answer no longer wanted stops it.
  got = await askShown(async () => null, 60, null);
  assert.equal(got, null);
});

check('Enter and Space toggle a row only when the row itself has focus', () => {
  const row = { tag: 'article' };
  const retry = { tag: 'button' };
  for (const key of ['Enter', ' ']) {
    assert.equal(togglesRow({ key, target: row }, row), true, key);
    // The conversation's *Try again* inside the row: its Enter retries, and must not close the row.
    assert.equal(togglesRow({ key, target: retry }, row), false, key);
  }
  assert.equal(togglesRow({ key: 'a', target: row }, row), false);
  assert.equal(togglesRow({ key: 'Tab', target: row }, row), false);
});

check("the row's keydown handler: a retry's Enter reaches the retry, not the row", () => {
  const row = { tag: 'article' };
  const retry = { tag: 'button' };
  let toggled = 0;
  const onkeydown = rowKeydown(row, () => toggled++);
  const press = (key, target) => {
    const e = { key, target, prevented: false, preventDefault() { this.prevented = true; } };
    onkeydown(e);
    return e;
  };
  // Enter bubbling up from *Try again*: the row neither toggles nor takes the key from the button.
  assert.equal(press('Enter', retry).prevented, false);
  assert.equal(press(' ', retry).prevented, false);
  assert.equal(toggled, 0);
  // On the row itself: it toggles, and the browser does not also scroll.
  assert.equal(press('Enter', row).prevented, true);
  assert.equal(press(' ', row).prevented, true);
  assert.equal(toggled, 2);
  assert.equal(press('a', row).prevented, false);
  assert.equal(toggled, 2);
});

check('a note by a bot says bot after the name, as text a screen reader reads', () => {
  const doc = fakeDocument();
  const time = doc.createElement('time');
  time.textContent = '3m';
  const bot = noteHeader(doc, 'Reviewer', true, 'Hermes', time);
  assert.equal(show(bot), '<div.who><b>Reviewer</b><span.bot>bot</span><span>via Hermes</span><time>3m</time></div>');
  assert.equal(bot.children[0].title, 'Reviewer');
  assert.equal(bot.children[2].title, 'via Hermes');
  // Anyone else: the header as before, with no tag.
  const other = noteHeader(fakeDocument(), 'Ana <b>', false, 'Claude Code', time);
  assert.equal(show(other), '<div.who><b>Ana &lt;b></b><span>via Claude Code</span><time>3m</time></div>');
});

check("a thread's link button: named, copies, and never opens or closes its row", () => {
  const doc = fakeDocument();
  let copies = 0;
  const icon = linkButton(doc, false, false, () => copies++);
  assert.equal(icon.tag, 'button');
  assert.equal(icon.type, 'button');
  assert.equal(icon.attrs['aria-label'], 'Copy link to this thread');
  // In the row, an icon (drawn by the stylesheet), no words; copied, it says so.
  assert.equal(show(icon), '<button.share></button>');
  markCopied(icon, false, true);
  assert.equal(show(icon), '<button.share copied>Copied</button>');
  markCopied(icon, false, false);
  assert.equal(show(icon), '<button.share></button>');
  // At the end of an open thread, words.
  const end = linkButton(doc, true, false, () => copies++);
  assert.equal(show(end), '<button.share end>Copy link</button>');
  assert.equal(show(linkButton(doc, true, true, () => {})), '<button.share end copied>Copied</button>');
  // A click (Enter and Space on a button are clicks) copies and goes no further: the row's own
  // click never hears it.
  let stopped = 0;
  for (const b of [icon, end]) b.onclick({ stopPropagation: () => stopped++ });
  assert.equal(copies, 2);
  assert.equal(stopped, 2);
  // And its keys are not the row's: Enter and Space on it do not toggle the row.
  const row = { tag: 'article' };
  for (const key of ['Enter', ' ']) assert.equal(togglesRow({ key, target: icon }, row), false, key);
  let toggled = 0;
  rowKeydown(row, () => toggled++)({ key: 'Enter', target: icon, preventDefault() {} });
  assert.equal(toggled, 0);
});

check('a row asked open waits closed up for its conversation, so it changes height once', () => {
  const replies = { notes: 3, first_note: { truncated: false } };
  const cut = { notes: 1, first_note: { truncated: true } };
  const whole = { notes: 1, first_note: { truncated: false } };
  for (const t of [replies, cut, whole]) assert.equal(rowState(t, false, false, false, true), 'collapsed');
  // Replies, or a first note cut by the server: busy until the conversation comes.
  assert.equal(rowState(replies, true, false, false, true), 'busy');
  assert.equal(rowState(cut, true, false, false, true), 'busy');
  assert.equal(rowState(replies, true, true, false, true), 'open');
  // A failure opens it, to say so and offer to try again; it stays open while that runs.
  assert.equal(rowState(replies, true, false, true, true), 'open');
  // A note shown whole needs nothing more: it opens at once.
  assert.equal(rowState(whole, true, false, false, true), 'open');
  // Already shown open (a whole note that got a reply on a refresh): it stays open while the
  // conversation loads, never closes up again.
  assert.equal(rowState(replies, true, false, false, false), 'open');
});

Promise.all(pending).then(
  () => console.log('renderer: ' + count + ' checks passed'),
  (e) => {
    console.error(e);
    process.exit(1);
  }
);
