// relevo web: the timeline page (docs/web.md). It only reads: GET /api/timeline and
// GET /api/timeline/threads/:id, through the local server, with the key of this tab.
//
// Note text is untrusted, and never parsed as HTML: `parseNote` turns it into a small tree of
// allowed nodes, and `toDom` builds DOM nodes from that tree with createElement and text nodes
// only. A link is an `<a>` only for http(s) and mailto addresses; any other stays text.
'use strict';

// ---------- the note renderer ----------

const FENCE = /^ {0,3}(`{3,}|~{3,})/;
// After a character that is not a letter, digit, `.`, `_`, `-`, `+`, `/`, `@` or backtick.
const NOT_BEFORE_MENTION = /[A-Za-z0-9._\-+/@`]/;
const MENTION = /^@([A-Za-z0-9][A-Za-z0-9_-]{1,31})(\/[A-Za-z0-9._@/-]*)?/;
const TRAILING = /[.,;:!?)\-/']+$/;
// A list item: `-`, `*` or `•`, a space, its text.
const ITEM = /^ {0,3}[-*•] +(\S.*)$/;
// A heading: one to six `#`, then a space, a tab or the end of the line.
const HEADING = /^ {0,3}(#{1,6})(?:[ \t]([\s\S]*))?$/;
// A separator: three or more `-`, `*` or `_`, the same, spaces and tabs between.
const RULE = /^ {0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$/;
// A quote's line: `>` and the space after it, if any.
const QUOTE = /^ {0,3}> ?/;
// Quotes inside quotes, at most this deep; past it, `>` is text.
const QUOTE_DEPTH = 3;
// A table's line under its header: cells of `-`, with `:` for the alignment.
const ALIGN = /^:?-+:?$/;
// The addresses a link may have: no space, and no `(` (the address ends at the first `)`).
const SAFE_URL = /^(?:https?:\/\/|mailto:)[^\s(]+$/i;

/// A heading's number of marks, and its text without them, the closing ones (`## Plan ##`) and
/// the spaces around; `null` when `line` is no heading (`#431`, `####### x`).
function heading(line) {
  const m = HEADING.exec(line);
  if (!m) return null;
  let text = (m[2] || '').replace(/[ \t]+$/, '');
  const open = text.replace(/#+$/, '');
  if (open === '' || /[ \t]$/.test(open)) text = open;
  return { marks: m[1].length, text: text.replace(/^[ \t]+|[ \t]+$/g, '') };
}

/// A table line's cells, trimmed: without the `|` it starts and ends with, split at every other
/// `|`; `\|` is a `|` inside a cell.
function cells(line) {
  let s = line.trim();
  if (s.startsWith('|')) s = s.slice(1);
  if (s.endsWith('|') && !s.endsWith('\\|')) s = s.slice(0, -1);
  const out = [];
  let cell = '';
  for (let i = 0; i < s.length; i++) {
    if (s[i] === '\\' && s[i + 1] === '|') {
      cell += '|';
      i++;
    } else if (s[i] === '|') {
      out.push(cell.trim());
      cell = '';
    } else cell += s[i];
  }
  out.push(cell.trim());
  return out;
}

/// The alignment of each column of the table whose header is line `i` (`''`, `'c'` or `'r'`), or
/// null when no table starts there: a header with a `|`, and under it a line of as many cells,
/// each `-` with or without `:`, with a `|` too.
function tableAt(lines, i) {
  if (!lines[i].includes('|') || i + 1 >= lines.length || !lines[i + 1].includes('|')) return null;
  const marks = cells(lines[i + 1]);
  if (!marks.every((m) => ALIGN.test(m)) || marks.length !== cells(lines[i]).length) return null;
  return marks.map((m) => (m.endsWith(':') ? (m.startsWith(':') ? 'c' : 'r') : ''));
}

/// A note as a list of blocks: { t: 'p', children }, { t: 'pre', text }, { t: 'ul', children }
/// (consecutive lines starting with `- `, `* ` or `• `, each a { t: 'li', children }), headings
/// (`#` is an h3, `##` an h4, `###` to `######` an h5), { t: 'hr' }, { t: 'blockquote', children }
/// (consecutive lines starting with `>`, as blocks of their own) and { t: 'table', children }.
function parseNote(text, depth = 0) {
  const lines = String(text).replace(/\r\n?/g, '\n').split('\n');
  const blocks = [];
  let para = [];
  const endPara = () => {
    if (para.length) blocks.push({ t: 'p', children: parseInline(para.join('\n')) });
    para = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const open = FENCE.exec(lines[i]);
    if (open) {
      endPara();
      const mark = open[1];
      const close = new RegExp('^ {0,3}' + (mark[0] === '`' ? '`' : '~') + '{' + mark.length + ',}\\s*$');
      const code = [];
      i++;
      while (i < lines.length && !close.test(lines[i])) code.push(lines[i++]);
      blocks.push({ t: 'pre', text: code.join('\n') });
      continue;
    }
    // Neither a heading nor an item inside an inline code span the paragraph opened and a later
    // line of it closes.
    const head = heading(lines[i]);
    if (head !== null && !inCodeSpan(para, lines, i)) {
      endPara();
      if (head.text) blocks.push({ t: 'h' + (Math.min(head.marks, 3) + 2), children: parseInline(head.text) });
      continue;
    }
    if (RULE.test(lines[i]) && !inCodeSpan(para, lines, i)) {
      endPara();
      blocks.push({ t: 'hr' });
      continue;
    }
    const align = tableAt(lines, i);
    if (align && !inCodeSpan(para, lines, i)) {
      endPara();
      // A row's own cells, those past the header's dropped; none added, so that a row of a few
      // bytes is never drawn as thousands of empty cells.
      const row = (line, cell) => {
        const texts = cells(line).slice(0, align.length);
        return { t: 'tr', children: texts.map((text, n) => ({ t: cell, cls: align[n], children: parseInline(text) })) };
      };
      const table = [{ t: 'thead', children: [row(lines[i], 'th')] }];
      const body = [];
      for (i += 2; i < lines.length && lines[i].trim() !== '' && lines[i].includes('|'); i++) body.push(row(lines[i], 'td'));
      i--;
      if (body.length) table.push({ t: 'tbody', children: body });
      blocks.push({ t: 'table', children: table });
      continue;
    }
    if (depth < QUOTE_DEPTH && QUOTE.test(lines[i]) && !inCodeSpan(para, lines, i)) {
      endPara();
      const quoted = [];
      for (; i < lines.length && QUOTE.test(lines[i]); i++) quoted.push(lines[i].replace(QUOTE, ''));
      i--;
      const inner = parseNote(quoted.join('\n'), depth + 1);
      if (inner.length) blocks.push({ t: 'blockquote', children: inner });
      continue;
    }
    const item = ITEM.exec(lines[i]);
    if (item && !inCodeSpan(para, lines, i)) {
      endPara();
      const items = [];
      while (i < lines.length) {
        const m = ITEM.exec(lines[i]);
        if (m) {
          items.push([m[1]]);
          i++;
        } else if (items.length && /^\s/.test(lines[i]) && lines[i].trim() !== '') {
          // An indented line goes on with the item above (an item wrapped, or a deeper
          // marker, which is not nested: it reads as text of that item).
          items[items.length - 1].push(lines[i].trim());
          i++;
        } else break;
      }
      i--;
      blocks.push({ t: 'ul', children: items.map((item) => ({ t: 'li', children: parseInline(item.join('\n')) })) });
      continue;
    }
    if (lines[i].trim() === '') endPara();
    else para.push(lines[i]);
  }
  endPara();
  return blocks;
}

/// Whether line `i` sits inside an inline code span: the paragraph so far (`para`) opened a run
/// of backticks that it has not closed, and a later line of the paragraph (before a blank line)
/// closes it.
function inCodeSpan(para, lines, i) {
  const s = para.join('\n');
  let open = 0;
  for (let j = 0; j < s.length; ) {
    if (s[j] !== '`') {
      j++;
      continue;
    }
    let n = 0;
    while (s[j + n] === '`') n++;
    const close = closingTicks(s, j + n, n);
    if (close < 0) {
      open = n;
      break;
    }
    j = close + n;
  }
  if (!open) return false;
  const rest = [];
  for (let k = i; k < lines.length && lines[k].trim() !== ''; k++) rest.push(lines[k]);
  return closingTicks(rest.join('\n'), 0, open) >= 0;
}

/// One paragraph's inline nodes: text, br, code, strong, em, mention and a (`[text](address)`,
/// with an http(s) or mailto address; none inside another: `inLink`).
function parseInline(s, inLink = false) {
  const out = [];
  let buf = '';
  const flush = () => {
    if (buf) out.push({ t: 'text', text: buf });
    buf = '';
  };
  // The next `]` and `)` from where the last search began (Infinity: none), so that a long text
  // full of `[` is not read again from each.
  const next = (c, from) => {
    const j = s.indexOf(c, from);
    return j < 0 ? Infinity : j;
  };
  let bracket = -1;
  let paren = -1;
  let i = 0;
  while (i < s.length) {
    const c = s[i];
    if (c === '`') {
      let n = 0;
      while (s[i + n] === '`') n++;
      const close = closingTicks(s, i + n, n);
      if (close >= 0) {
        flush();
        let code = s.slice(i + n, close).replace(/\n/g, ' ');
        if (code.length > 2 && code[0] === ' ' && code[code.length - 1] === ' ' && code.trim()) {
          code = code.slice(1, -1);
        }
        out.push({ t: 'code', text: code });
        i = close + n;
      } else {
        buf += s.slice(i, i + n);
        i += n;
      }
      continue;
    }
    if (c === '*' && s[i + 1] === '*') {
      const close = s.indexOf('**', i + 2);
      if (close > i + 2 && !/\s/.test(s[i + 2]) && !/\s/.test(s[close - 1])) {
        flush();
        out.push({ t: 'strong', children: parseInline(s.slice(i + 2, close), inLink) });
        i = close + 2;
        continue;
      }
    }
    if (c === '*' && s[i + 1] !== '*' && !/[A-Za-z0-9*]/.test(s[i - 1] || '')) {
      const close = closingStar(s, i + 1);
      if (close > i + 1 && !/\s/.test(s[i + 1]) && !/\s/.test(s[close - 1])) {
        flush();
        out.push({ t: 'em', children: parseInline(s.slice(i + 1, close), inLink) });
        i = close + 1;
        continue;
      }
    }
    if (c === '@' && (i === 0 || !NOT_BEFORE_MENTION.test(s[i - 1]))) {
      const m = MENTION.exec(s.slice(i));
      if (m) {
        const word = m[0].replace(TRAILING, '');
        if (/^@[A-Za-z0-9][A-Za-z0-9_-]{1,31}/.test(word)) {
          flush();
          out.push({ t: 'mention', text: word });
          i += word.length;
          continue;
        }
      }
    }
    if (c === '[' && !inLink) {
      const open = next('[', i + 1);
      if (bracket <= i) bracket = next(']', i + 1);
      // The text is up to the first `]`, with no `[` in it: of `[a [b](…)`, `[b](…)` is the link.
      if (bracket > i + 1 && bracket < open && s[bracket + 1] === '(') {
        if (paren <= bracket) paren = next(')', bracket + 2);
        const href = paren < Infinity ? s.slice(bracket + 2, paren) : '';
        if (SAFE_URL.test(href)) {
          flush();
          out.push({ t: 'a', href, children: parseInline(s.slice(i + 1, bracket), true) });
          i = paren + 1;
          continue;
        }
      }
    }
    if (c === '\n') {
      flush();
      out.push({ t: 'br' });
      i++;
      continue;
    }
    buf += c;
    i++;
  }
  flush();
  return out;
}

/// Where a run of exactly `n` backticks starts, from `from` on; -1 if none.
function closingTicks(s, from, n) {
  let j = from;
  while (j < s.length) {
    if (s[j] !== '`') {
      j++;
      continue;
    }
    let m = 0;
    while (s[j + m] === '`') m++;
    if (m === n) return j;
    j += m;
  }
  return -1;
}

/// The `*` that closes an emphasis opened before `from` (not part of `**`); -1 if none.
function closingStar(s, from) {
  for (let j = from; j < s.length; j++) {
    if (s[j] === '\n' && s[j + 1] === '\n') return -1;
    if (s[j] === '*' && s[j + 1] !== '*' && s[j - 1] !== '*') return j;
  }
  return -1;
}

const TAGS = {
  p: 'p', pre: 'pre', ul: 'ul', li: 'li', code: 'code', strong: 'strong', em: 'em', mention: 'span', br: 'br',
  h3: 'h3', h4: 'h4', h5: 'h5', hr: 'hr', blockquote: 'blockquote', a: 'a',
  table: 'table', thead: 'thead', tbody: 'tbody', tr: 'tr', th: 'th', td: 'td',
};

/// The DOM of a parsed note, built in `doc` with createElement and text nodes only. A table goes
/// in a `div.table` that scrolls it sideways when it is wider than the note; a link opens in a new
/// tab, and tells the address it goes to nothing of this page.
function toDom(blocks, doc) {
  const frag = doc.createDocumentFragment();
  const add = (parent, node) => {
    if (node.t === 'text') {
      parent.appendChild(doc.createTextNode(node.text));
      return;
    }
    const tag = TAGS[node.t];
    if (!tag) return;
    const el = doc.createElement(tag);
    let out = el;
    if (node.t === 'mention') el.className = 'mention';
    if (node.cls) el.className = node.cls;
    if (node.t === 'a') {
      el.href = node.href;
      el.rel = 'noopener noreferrer nofollow';
      el.target = '_blank';
    }
    if (node.t === 'table') {
      out = doc.createElement('div');
      out.className = 'table';
      out.appendChild(el);
    }
    if (node.t === 'pre') {
      const code = doc.createElement('code');
      code.textContent = node.text;
      el.appendChild(code);
    } else if (node.t === 'code' || node.t === 'mention') {
      el.textContent = node.text;
    } else if (node.children) {
      node.children.forEach((child) => add(el, child));
    }
    parent.appendChild(out);
  };
  blocks.forEach((block) => add(frag, block));
  return frag;
}

/// The note `text` as a `div.md`.
function renderNote(text, doc) {
  const div = doc.createElement('div');
  div.className = 'md';
  div.appendChild(toDom(parseNote(text), doc));
  return div;
}

/// A note's header: the author's name (or You), `bot` for a person marked as one, `via <label>`
/// and the time (`time`, an element), on one line. A long name or label is cut with an ellipsis
/// (the label first), the whole of it on hover; `bot` and the time keep their place.
function noteHeader(doc, name, bot, label, time) {
  const el = (tag, cls, text) => {
    const e = doc.createElement(tag);
    if (cls) e.className = cls;
    e.textContent = text;
    return e;
  };
  const who = doc.createElement('div');
  who.className = 'who';
  const b = el('b', '', name);
  b.title = name;
  who.appendChild(b);
  if (bot) who.appendChild(el('span', 'bot', 'bot'));
  const via = el('span', '', 'via ' + label);
  via.title = via.textContent;
  who.appendChild(via);
  who.appendChild(time);
  return who;
}

/// The button that copies a thread's link: in a row, an icon before the time; at the end of an
/// open thread (`end`), the words *Copy link*. Its click copies (`copy`) and stops there: the row
/// around it neither opens nor closes, by mouse or by key (Enter and Space click a button).
function linkButton(doc, end, copied, copy) {
  const b = doc.createElement('button');
  b.type = 'button';
  b.setAttribute('aria-label', 'Copy link to this thread');
  markCopied(b, end, copied);
  b.onclick = (e) => {
    e.stopPropagation();
    copy();
  };
  return b;
}

/// A link button as it shows: *Copied* for a moment after it copied, else at rest.
function markCopied(b, end, copied) {
  b.className = 'share' + (end ? ' end' : '') + (copied ? ' copied' : '');
  b.textContent = copied ? 'Copied' : end ? 'Copy link' : '';
}

/// The first line that is not blank, as the server makes the title of it (docs/protocol.md:
/// trimmed, without leading `#`).
function titleLine(text) {
  const lines = String(text).split('\n');
  const first = lines.findIndex((l) => l.trim() !== '');
  return { lines, first, line: first >= 0 ? lines[first].trim().replace(/^#+/, '').trim() : '' };
}

/// The key of this tab: from the address (`#k=`) when it has one, else what this tab kept.
function pickKey(hash, kept) {
  return new URLSearchParams(String(hash || '').replace(/^#/, '')).get('k') || kept || '';
}

/// A note as one paragraph, for a row's preview (the row clamps it to two lines): line breaks
/// are spaces, a code block is its first line as inline code, a heading is its text in bold, a quote its
/// text, a table its cells (` · ` between them), a separator nothing, and a link its text (the
/// row is a button: nothing to press inside it).
function preview(text) {
  const flat = (n) =>
    n.t === 'br' ? [{ t: 'text', text: ' ' }]
      : n.t === 'a' ? n.children.flatMap(flat)
        : n.children ? [Object.assign({}, n, { children: n.children.flatMap(flat) })] : [n];
  const children = [];
  const words = (nodes) => {
    if (children.length) children.push({ t: 'text', text: ' ' });
    nodes.forEach((c) => children.push(...flat(c)));
  };
  const blocks = (list) => list.forEach((b) => {
    if (b.t === 'hr') return;
    if (b.t === 'blockquote') return blocks(b.children);
    if (b.t === 'pre') {
      // Its first line only; the row's own clamp says when there is more (two '…' read as a typo).
      words([{ t: 'code', text: b.text.split('\n')[0] }]);
    } else if (b.t === 'ul') {
      b.children.forEach((li) => words([{ t: 'text', text: '• ' }].concat(li.children)));
    } else if (b.t === 'table') {
      const cells = b.children.flatMap((part) => part.children.flatMap((tr) => tr.children));
      words(cells.flatMap((cell, n) => (n ? [{ t: 'text', text: ' · ' }] : []).concat(cell.children)));
    } else if (b.t === 'p') {
      words(b.children);
    } else {
      // A heading, in bold: still a title, at the size of the text
      words([{ t: 'strong', children: b.children }]);
    }
  });
  blocks(parseNote(text));
  return children.length ? [{ t: 'p', children }] : [];
}

// ---------- time ----------

const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

function hhmm(d) {
  return String(d.getHours()).padStart(2, '0') + ':' + String(d.getMinutes()).padStart(2, '0');
}

/// Calendar days from `d` to `now`.
function daysTo(d, now) {
  const day = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  return Math.round((day(now) - day(d)) / 86400000);
}

function date(d, now) {
  return d.getDate() + ' ' + MONTHS[d.getMonth()] + (d.getFullYear() === now.getFullYear() ? '' : ' ' + d.getFullYear());
}

/// A row's time: "now", "15m", "3h", "Tue", "4 Nov", "4 Nov 2025".
function short(iso, now) {
  const d = new Date(iso);
  const secs = (now - d) / 1000;
  if (secs < 60) return 'now';
  if (secs < 3600) return Math.floor(secs / 60) + 'm';
  if (secs < 86400) return Math.floor(secs / 3600) + 'h';
  return daysTo(d, now) < 7 ? DAYS[d.getDay()] : date(d, now);
}

/// A note's time in a conversation: "16:32", "Tue 16:32", "4 Nov 16:32".
function noteTime(iso, now) {
  const d = new Date(iso);
  const days = daysTo(d, now);
  if (days === 0) return hhmm(d);
  return (days < 7 ? DAYS[d.getDay()] : date(d, now)) + ' ' + hhmm(d);
}

/// The foot's "Updated …": "just now", "2 min ago", "3 h ago".
function ago(then, now) {
  const secs = (now - then) / 1000;
  if (secs < 60) return 'just now';
  if (secs < 3600) return Math.floor(secs / 60) + ' min ago';
  return Math.floor(secs / 3600) + ' h ago';
}

function absolute(iso) {
  const d = new Date(iso);
  // In English, as the rest of the page, whatever the system's language.
  return d.toLocaleString('en-GB', { dateStyle: 'full', timeStyle: 'short' });
}

/// Every page the person has loaded, asked again: the first page, then on with `before` until past
/// the oldest thread shown. `shown` threads are shown, `shownCursor` is the cursor of the last
/// page loaded (null when it was the last page). `ask(before, limit)` answers one page, or null
/// when the answer is not wanted any more (then so is this). Returns the first answer, every
/// thread (once) and the cursor of the last page asked.
async function askShown(ask, shown, shownCursor) {
  const limit = Math.min(50, Math.max(20, shown));
  const bound = !shown ? Infinity : shownCursor ? Number(shownCursor) : -Infinity;
  const ids = new Set();
  const threads = [];
  let first = null;
  let cursor = null;
  do {
    const v = await ask(cursor, limit);
    if (!v) return null;
    if (!first) first = v;
    v.threads.forEach((t) => {
      if (!ids.has(t.id)) threads.push(t);
      ids.add(t.id);
    });
    cursor = v.cursor;
  } while (cursor && Number(cursor) > bound);
  return { first, threads, cursor };
}

/// Where the focus goes when a redraw dropped the row that had it: the row now at `at` (the one
/// that took its place), else the one before it, else nothing — the feed itself.
function focusAfter(rows, at) {
  return rows[at] || rows[at - 1] || null;
}

/// Whether a keydown on a row opens or closes it: Enter or Space on the row itself, not on a
/// control inside it (the conversation's *Try again*, whose own Enter must not reach the row).
function togglesRow(e, row) {
  return (e.key === 'Enter' || e.key === ' ') && e.target === row;
}

/// The row's keydown handler: Enter or Space on the row itself calls `toggle` (and is not
/// scrolled or clicked by the browser); any other key, or one on a control inside, goes on.
function rowKeydown(row, toggle) {
  return (e) => {
    if (togglesRow(e, row)) {
      e.preventDefault();
      toggle();
    }
  };
}

/// The threads *Load more* brings in: the ones not shown yet, in the order they came.
function addedThreads(known, threads) {
  return threads.filter((t) => !known.has(t.id));
}

/// What a refresh does to the conversations read before (`convos`, by thread id), now that the
/// rows are `threads`. One whose thread has another number of notes than its row says is out of
/// date: opened, it would end on another reply than the row's latest. An open one is read again
/// (the copy shown stays until then), as is an open one not read yet; a closed one is dropped, to
/// be read when it is opened.
function convoUpdates(convos, open, threads) {
  const row = new Map(threads.map((t) => [t.id, t]));
  const outdated = (id) => convos.has(id) && row.has(id) && convos.get(id).notes.length !== row.get(id).notes;
  return {
    reload: [...open].filter((id) => !convos.has(id) || outdated(id)),
    drop: [...convos.keys()].filter((id) => !open.has(id) && outdated(id)),
  };
}

/// How a row shows. Not `asked` open: `collapsed`, closed up. Asked open: `open`, unless the person
/// has just asked (`waits`: not shown open since) and it needs its conversation (it has replies, or
/// its first note was cut), not `loaded` yet nor `failed`: then it is `busy`, closed up still, so
/// that it changes height once, when it comes. A row already open stays open meanwhile.
function rowState(t, asked, loaded, failed, waits) {
  if (!asked) return 'collapsed';
  const needs = t.notes > 1 || Boolean(t.first_note && t.first_note.truncated);
  return waits && needs && !loaded && !failed ? 'busy' : 'open';
}

/// One @mention at the start of a note (a handle, maybe with a context), and what separates it
/// from the next.
const LEADING_MENTION = /^@[A-Za-z0-9][A-Za-z0-9_-]{1,31}(?:\/[A-Za-z0-9._@/-]*)?[\s,:;]*/;
/// Mentions a closed-up row shows before it says '+N' for the rest of a leading run.
const MENTIONS_SHOWN = 3;

/// A note as its row shows it. Open: the whole note. Closed up: the note from its first line on,
/// @mentions and all, as one paragraph the page clamps to two lines, without a heading's #, and
/// ending in '…' when the server cut it; a run of more than three @mentions it starts with shows
/// the first three and '+N', so the two lines still say what it is about.
/// The @mentions a note starts with (from its first line on), as written, and what follows them.
function leadingMentions(text) {
  const { lines, first, line } = titleLine(text);
  let rest = first < 0 ? '' : [line].concat(lines.slice(first + 1)).join('\n');
  const run = [];
  for (let m; (m = rest.match(LEADING_MENTION)); rest = rest.slice(m[0].length)) run.push(m[0].trim().replace(/[,:;]+$/, ''));
  return { run, rest };
}

function rowText(text, truncated, open) {
  if (open) return text;
  const { lines, first, line } = titleLine(text);
  if (first < 0) return truncated ? '…' : '';
  const { run, rest } = leadingMentions(text);
  const head = run.length > MENTIONS_SHOWN
    ? run.slice(0, MENTIONS_SHOWN).join(' ') + ' +' + (run.length - MENTIONS_SHOWN) + (rest ? ' ' : '')
    : null;
  const shown = head === null ? [line].concat(lines.slice(first + 1)).join('\n') : head + rest;
  return shown + (truncated ? '…' : '');
}

if (typeof module === 'object' && module.exports) {
  module.exports = {
    parseNote,
    parseInline,
    toDom,
    renderNote,
    noteHeader,
    linkButton,
    markCopied,
    preview,
    rowText,
    leadingMentions,
    MENTIONS_SHOWN,
    pickKey,
    askShown,
    focusAfter,
    togglesRow,
    rowKeydown,
    addedThreads,
    convoUpdates,
    rowState,
    short,
    noteTime,
    ago,
    absolute,
  };
}

// ---------- the page ----------

if (typeof document !== 'undefined') {
  // The key of this tab. The one of the address is good for one trade: the first answer gives
  // back a session key, which the server keeps in memory and this tab in its `sessionStorage`.
  // From then on the server refuses the key of the address, so the copy the browser kept of it
  // (history, a synced session) asks for nothing. The address is cleared of it at once besides.
  const SESSION_HEADER = 'Relevo-Web-Session';
  let KEY = '';
  function keepKey(key) {
    if (!key) return;
    KEY = key;
    try {
      sessionStorage.setItem('relevo-web-key', key);
    } catch (e) {
      // Storage refused: the key lives in this page only, and a reload needs the address again.
    }
  }
  let kept = '';
  try {
    kept = sessionStorage.getItem('relevo-web-key') || '';
  } catch (e) {
    kept = '';
  }
  keepKey(pickKey(location.hash, kept));
  if (location.hash) history.replaceState(null, '', location.pathname + location.search);
  const REFRESH_MS = 30000;
  const $ = (id) => document.getElementById(id);
  const state = {
    // The view: Everyone (`board`) or For you (`threads`), with a `show` and maybe a team.
    tab: 'board',
    show: 'all',
    team: null,
    // The latest answer (counts, teams, you); For you's pending threads, shown first with All;
    // the threads of the view, their cursor, and every name known.
    data: null,
    needs: [],
    threads: [],
    cursor: null,
    names: {},
    // The handles of the people marked as bots, of every answer (the timeline's `bots`).
    bots: new Set(),
    // Conversations open, loaded, being loaded and failed; the one the person just opened.
    open: new Set(),
    convos: new Map(),
    convoLoading: new Set(),
    convoFailed: new Set(),
    convoAgain: new Set(),
    opening: null,
    // Rows the person opened or closed: when drawn again, their height goes from what it was to
    // what it is now. Kept while the row waits for its conversation.
    resize: new Set(),
    // Threads whose Waiting on you pill has already grown in, so a refresh doesn't replay it.
    reached: new Set(),
    // Link buttons that just copied (`<id>` in the row, `<id> end` at the end of the open thread),
    // with the timer that puts them back: a row drawn again meanwhile still says Copied.
    copied: new Map(),
    growing: 0,
    lastOk: null,
    lastTry: 0,
    // The key was refused: nothing is asked again until the page is opened from a new address.
    keyBad: false,
    // Each view the person picks is a new generation: an answer for an older one is dropped when
    // it comes. `busy` is the generation a load is running for, if any.
    gen: 0,
    busy: null,
    // No answer yet for this view (its old rows stay meanwhile); the last try for it failed; it
    // has taken over 300 ms.
    loading: true,
    failed: false,
    slow: false,
  };

  function el(tag, cls, text) {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  }

  function colour(handle) {
    let h = 0;
    for (const ch of handle) h = (h * 31 + ch.codePointAt(0)) >>> 0;
    return 'c' + (h % 8);
  }

  // The first character the eye sees: a whole grapheme (an emoji with its skin tone, a letter
  // with its accent), after any leading spaces.
  const graphemes = typeof Intl !== 'undefined' && Intl.Segmenter ? new Intl.Segmenter(undefined, { granularity: 'grapheme' }) : null;
  function initial(name) {
    const trimmed = String(name).trim().normalize('NFC');
    const first = graphemes ? graphemes.segment(trimmed)[Symbol.iterator]().next().value : null;
    return ((first ? first.segment : Array.from(trimmed)[0]) || '?').toUpperCase();
  }

  /// A note's avatar: an initial in a colour from the handle, or, for a note the server marks as
  /// its own (`system`: the release notes), the Relevo mark.
  function avatar(handle, system) {
    if (system) {
      const mark = el('img', 'av system');
      mark.src = document.querySelector('header .mark').src;
      mark.alt = '';
      mark.setAttribute('aria-hidden', 'true');
      return mark;
    }
    const name = state.names[handle] || handle;
    const a = el('div', 'av ' + colour(handle), initial(name));
    a.setAttribute('aria-hidden', 'true');
    return a;
  }

  const you = () => (state.data ? state.data.you : '');
  // Takes an answer's `bots` as the truth for every person it names, so a mark taken off goes
  // away on the next refresh. A server before 0.8.0 sends no `bots`.
  const knowBots = (v) => {
    Object.keys(v.names || {}).forEach((h) => state.bots.delete(h));
    (v.bots || []).forEach((h) => state.bots.add(h));
  };
  // One name for the person, everywhere: the row, the answer and the notes of a conversation all
  // say `You`. Who wrote it is the `via …` beside it.
  const nameOf = (handle) => (handle === you() ? 'You' : state.names[handle] || handle);
  // For you with All: two groups, Needs you and The rest.
  const grouped = () => state.tab === 'threads' && state.show === 'all' && !state.team;

  /// A time; `tick` moves it on in place.
  function timeEl(iso, format) {
    const t = el('time', '', format(iso, new Date()));
    t.dateTime = iso;
    t.title = absolute(iso);
    t.format = format;
    return t;
  }

  function tick() {
    const now = new Date();
    document.querySelectorAll('time').forEach((t) => {
      const text = t.format(t.dateTime, now);
      if (t.textContent !== text) t.textContent = text;
    });
    renderFoot();
  }

  /// A short line for screen readers (the list itself is not read out again on each refresh).
  function announce(text) {
    const box = $('announce');
    box.textContent = '';
    if (text) setTimeout(() => (box.textContent = text), 50);
  }

  /// Unreachable server, wrong key, refused request: a line at the top; what is shown stays. Its
  /// space is reserved and it is a live region always rendered, so the rows never jump and the
  /// words are read out.
  function problem(err) {
    let text;
    if (err.status === 403) {
      // Trying again cannot help, nor can the old address (its key is good once): only a new
      // run of relevo web. Stop, say only that.
      state.keyBad = true;
      text = "This page's key is used up or wrong: restart relevo web and use the page it opens.";
    } else if (err.status === 502 || err.status === 504) {
      text = "Can't reach the team's server.";
    } else if (err.status) {
      const msg = err.body && err.body.error && err.body.error.message;
      text = 'The server said no' + (msg ? ': ' + msg : ' (' + err.status + ')') + '.';
    } else {
      text = "Can't reach relevo web: is it still running?";
    }
    if (state.lastOk) text += ' Last updated ' + hhmm(state.lastOk) + '.';
    $('banner').textContent = text;
  }

  function fine() {
    state.lastOk = new Date();
    $('banner').textContent = '';
  }

  async function api(path) {
    let res;
    try {
      res = await fetch(path, { headers: { 'Relevo-Web-Key': KEY }, cache: 'no-store' });
    } catch (e) {
      throw { status: 0 };
    }
    // The answer to the first request carries this tab's session key: the key of the address is
    // spent with it.
    const session = res.headers.get(SESSION_HEADER);
    if (session) keepKey(session);
    let body = null;
    try {
      body = await res.json();
    } catch (e) {
      body = null;
    }
    if (!res.ok) throw { status: res.status, body };
    return body;
  }

  function query(show, before, limit) {
    const q = new URLSearchParams({ tab: state.tab });
    if (state.tab === 'threads') {
      if (show !== 'all') q.set('show', show);
      if (state.team) q.set('team', state.team);
    }
    if (before) q.set('before', before);
    if (limit) q.set('limit', String(limit));
    return '/api/timeline?' + q.toString();
  }

  /// Every page shown, asked again (so a thread far down that was handled is shown so),
  /// and with For you's All every pending thread, whatever page it is on. An answer for a view no
  /// longer shown is dropped.
  async function refresh() {
    if (state.keyBad) return;
    const gen = state.gen;
    if (state.busy === gen) return;
    state.busy = gen;
    state.lastTry = Date.now();
    const slow = setTimeout(() => {
      if (gen === state.gen && state.loading) {
        state.slow = true;
        renderFoot();
      }
    }, 300);
    try {
      const ask = (show) => async (before, limit) => {
        const v = await api(query(show, before, limit));
        return gen === state.gen ? v : null;
      };
      let needs = null;
      if (grouped()) {
        needs = await askShown(ask('waiting'), 50, null);
        if (!needs) return;
      }
      const shown = state.loading ? 0 : state.threads.length;
      const got = await askShown(ask(state.show), shown, state.loading ? null : state.cursor);
      if (!got) return;
      // Not on a view's first load: what is new, or has a new note, is tinted for a moment.
      const again = !state.loading;
      const before = new Map();
      if (again) state.needs.concat(state.threads).forEach((t) => before.set(t.id, t));
      const all = (needs ? needs.threads : []).concat(got.threads);
      const isNew = (t) => again && !before.has(t.id);
      const fresh = new Set(all.filter((t) => isNew(t) || (again && before.get(t.id).notes !== t.notes)).map((t) => t.id));
      const added = new Set(all.filter(isNew).map((t) => t.id)).size;
      if (state.loading) {
        state.open.clear();
        state.resize.clear();
      }
      state.data = got.first;
      state.names = Object.assign({}, state.names, needs ? needs.first.names : {}, got.first.names);
      if (needs) knowBots(needs.first);
      knowBots(got.first);
      state.needs = needs ? needs.threads : [];
      state.threads = got.threads;
      state.cursor = got.cursor;
      state.loading = state.failed = state.slow = false;
      fine();
      render(fresh);
      if (added) announce(added === 1 ? '1 new thread' : added + ' new threads');
      const { reload, drop } = convoUpdates(state.convos, state.open, all);
      drop.forEach((id) => state.convos.delete(id));
      reload.forEach((id) => loadConvo(id));
    } catch (err) {
      if (gen !== state.gen) return;
      state.failed = true;
      problem(err);
      render();
    } finally {
      clearTimeout(slow);
      if (state.busy === gen) state.busy = null;
    }
  }

  async function loadMore() {
    const gen = state.gen;
    if (state.busy !== null || !state.cursor) return;
    // The button disables and hides itself while it works: whether it had the focus decides where
    // it goes afterwards, so that it never falls to the page body.
    const hadFocus = document.activeElement === $('loadmore');
    state.busy = gen;
    $('loadmore').disabled = true;
    // null when the answer is not wanted any more (the person changed the view).
    let added = null;
    try {
      const v = await api(query(state.show, state.cursor, 20));
      if (gen !== state.gen) return;
      added = addedThreads(new Set(state.threads.map((t) => t.id)), v.threads);
      state.threads = state.threads.concat(added);
      state.cursor = v.cursor;
      state.names = Object.assign({}, state.names, v.names);
      knowBots(v);
      fine();
      render();
    } catch (err) {
      if (gen === state.gen) problem(err);
    } finally {
      if (state.busy === gen) state.busy = null;
      $('loadmore').disabled = false;
      if (hadFocus && added) {
        const first = added.length ? document.querySelector('[data-id="' + CSS.escape(added[0].id) + '"]') : null;
        const back = first || ($('loadmore').hidden ? $('feed') : $('loadmore'));
        back.focus({ preventScroll: true });
      }
    }
  }

  async function loadConvo(id) {
    // Asked again while it loads (a refresh saw a new note): read it again once this answers, so
    // it ends on the reply the row shows as the latest.
    if (state.convoLoading.has(id)) {
      state.convoAgain.add(id);
      return;
    }
    state.convoLoading.add(id);
    try {
      const t = await api('/api/timeline/threads/' + encodeURIComponent(id));
      state.names = Object.assign({}, state.names, t.names);
      knowBots(t);
      t.loaded = Date.now();
      state.convos.set(id, t);
      state.convoFailed.delete(id);
      fine();
    } catch (err) {
      state.convoFailed.add(id);
      problem(err);
    } finally {
      state.convoLoading.delete(id);
    }
    if (state.convoAgain.delete(id)) return loadConvo(id);
    if (state.open.has(id) && !state.loading) renderFeed();
  }

  /// Another tab or filter: a new generation. Its rows replace the old ones when they come.
  function select(tab, show, team) {
    state.gen++;
    state.tab = tab;
    state.show = show || 'all';
    state.team = team || null;
    state.loading = true;
    state.failed = state.slow = false;
    if (!state.keyBad) $('feed').classList.add('stale');
    renderTabs();
    renderFilters();
    refresh();
  }

  // ---------- drawing ----------

  /// The '+N' after the first three @mentions of a closed-up row: coloured like them, as it
  /// stands for more of them, and naming them on hover.
  function markMore(textEl, text) {
    const { run } = leadingMentions(text);
    if (run.length <= MENTIONS_SHOWN) return;
    const third = textEl.querySelectorAll('.mention')[MENTIONS_SHOWN - 1];
    const node = third && third.nextSibling;
    const m = node && node.nodeType === 3 && node.data.match(/^ \+\d+/);
    if (!m) return;
    node.splitText(m[0].length); // node keeps ' +N'; what follows stays as it was
    const more = el('span', 'mention mention-more', m[0].trim());
    more.title = run.slice(MENTIONS_SHOWN).join(' ');
    node.replaceWith(document.createTextNode(' '), more);
  }

  /// Note text as one clamped paragraph (a row's preview).
  function md(text, cls) {
    const div = el('div', cls);
    div.appendChild(toDom(preview(text), document));
    return div;
  }

  /// A line of the conversation box in the message grid, under the text column; when the thread
  /// is pending, the thread line runs past it to the seat.
  function inColumn(content, pending) {
    const avCol = el('div', 'av-col');
    if (pending) {
      const lineEl = el('div', 'line joined');
      lineEl.setAttribute('aria-hidden', 'true');
      avCol.append(lineEl);
    }
    const body = el('div', 'msg-body');
    body.append(content);
    const msg = el('div', 'msg');
    msg.append(avCol, body);
    return msg;
  }

  /// A note's header (`noteHeader`), by its author's handle.
  function header(author, label, iso, format) {
    return noteHeader(document, nameOf(author), author !== you() && state.bots.has(author), label, timeEl(iso, format));
  }

  /// The link button of thread `t` (none without a link: links off, or not a participant). The
  /// page's only action: it copies the link the timeline gave, here, and writes nothing anywhere
  /// else. Where the clipboard cannot be written, the link is shown to copy by hand.
  function shareButton(t, end) {
    if (!t.link) return null;
    const key = t.id + (end ? ' end' : '');
    const paint = () => {
      const b = document.querySelector('[data-id="' + CSS.escape(t.id) + '"] .share' + (end ? '.end' : ':not(.end)'));
      if (!b) return;
      // Back to the icon, at once: not the icon fading out where Copied was
      b.style.transition = 'none';
      markCopied(b, end, state.copied.has(key));
      void b.offsetWidth;
      b.style.transition = '';
    };
    const b = linkButton(document, end, state.copied.has(key), () => {
      const write = navigator.clipboard ? navigator.clipboard.writeText(t.link) : Promise.reject();
      write.then(
        () => {
          clearTimeout(state.copied.get(key));
          state.copied.set(key, setTimeout(() => {
            state.copied.delete(key);
            paint();
          }, 1500));
          paint();
          announce('Link copied');
        },
        () => window.prompt("Couldn't copy the link. Copy it from here:", t.link)
      );
    });
    // Every row's button has the same name: its row's author and text tell them apart
    b.setAttribute('aria-describedby', 'row-' + t.id + '-from row-' + t.id + '-text');
    return b;
  }

  /// A closed-up row's latest reply: avatar, name, time and two lines; the thread line runs on
  /// from it to your seat when the thread waits for you.
  function latest(n, pending) {
    const avCol = el('div', 'av-col');
    avCol.append(avatar(n.author, n.system));
    if (pending) {
      const lineEl = el('div', 'line joined');
      lineEl.setAttribute('aria-hidden', 'true');
      avCol.append(lineEl);
    }
    const body = el('div', 'msg-body');
    const textEl = md(rowText(n.text, n.truncated, false), 'text');
    markMore(textEl, n.text);
    body.append(header(n.author, n.via, n.created_at, short), textEl);
    const msg = el('div', 'msg latest');
    msg.append(avCol, body);
    return msg;
  }

  /// The expanded conversation: replies only (the opener is already in the card's first .msg).
  function convo(t, full, pending) {
    const box = el('div', 'convo');
    box.id = 'convo-' + t.id;
    if (!full) {
      if (state.convoFailed.has(t.id) && !state.convoLoading.has(t.id)) {
        const retry = el('button', 'retry', 'Try again');
        retry.onclick = () => {
          state.resize.add(t.id);
          loadConvo(t.id);
          renderFeed();
        };
        const line = el('div', 'who wrap', "Couldn't load the conversation.");
        line.append(retry);
        box.append(inColumn(line, pending));
      } else {
        box.append(inColumn(el('div', 'who wrap', 'Loading…'), pending));
      }
      return box;
    }
    full.notes.forEach((n, i) => {
      if (i === 0) return; // opener shown in the card's first .msg
      const avCol = el('div', 'av-col');
      avCol.append(avatar(n.author, n.system));
      // The thread line runs on from each reply to the next, and from the last to your seat
      if (pending || i < full.notes.length - 1) {
        const lineEl = el('div', 'line joined');
        lineEl.setAttribute('aria-hidden', 'true');
        avCol.append(lineEl);
      }
      const msgBody = el('div', 'msg-body');
      msgBody.append(header(n.author, n.via + (n.context ? ' in ' + n.context : ''), n.created_at, noteTime));
      if (n.text.trim()) msgBody.append(renderNote(n.text, document));
      const msg = el('div', 'msg');
      msg.append(avCol, msgBody);
      box.append(msg);
    });
    if (state.opening === t.id) {
      box.classList.add('opening');
      state.opening = null;
    }
    return box;
  }

  function row(t) {
    const asked = state.open.has(t.id);
    const shows = rowState(t, asked, state.convos.has(t.id), state.convoFailed.has(t.id), state.resize.has(t.id));
    const open = shows === 'open';
    const full = open ? state.convos.get(t.id) : null;
    const first = (full && full.notes && full.notes[0]) ? full.notes[0] : t.first_note;
    const cls = 'card' + (open ? ' open' : '') + (shows === 'busy' ? ' busy' : '');
    const a = el('article', cls);
    a.dataset.id = t.id;
    a.setAttribute('role', 'button');
    a.setAttribute('tabindex', '0');
    a.setAttribute('aria-expanded', String(asked));
    if (asked && t.notes > 1) a.setAttribute('aria-controls', 'convo-' + t.id);
    if (shows === 'busy') a.setAttribute('aria-busy', 'true');

    // Opener message
    const hasReplies = t.notes > 1;
    const avCol = el('div', 'av-col');
    avCol.append(avatar(t.from, first.system));
    if (hasReplies || t.pending) {
      // Joined to what comes next: the latest reply (closed up), the replies (open), your seat
      const lineEl = el('div', t.pending || !open || full ? 'line joined' : 'line');
      lineEl.setAttribute('aria-hidden', 'true');
      avCol.append(lineEl);
    }
    const msgBody = el('div', 'msg-body');
    // Open, the first note is one note of the conversation: its time and context as the replies'.
    const label = first.via + (open && first.context ? ' in ' + first.context : '');
    const who = header(t.from, label, first.created_at, open ? noteTime : short);
    // The link, before the time; its place kept, so the time never moves
    const share = shareButton(t, false);
    if (share) who.insertBefore(share, who.lastChild);
    msgBody.append(who);
    const shown = rowText(first.text, first.truncated, open);
    let textEl;
    if (open) {
      textEl = renderNote(shown, document);
      textEl.classList.add('text');
    } else {
      textEl = md(shown, 'text');
      markMore(textEl, first.text);
    }
    msgBody.append(textEl);
    // The row's name, for screen readers: who opened it, what it says and its status, not the
    // whole row (the latest reply, an open conversation). The status comes right after the text.
    const base = 'row-' + t.id;
    who.firstChild.id = base + '-from';
    textEl.id = base + '-text';
    const names = [who.firstChild.id];
    const botTag = who.querySelector('.bot');
    if (botTag) {
      botTag.id = base + '-bot';
      names.push(botTag.id);
    }
    names.push(textEl.id);
    if (t.pending) {
      const sr = el('span', 'sr', ' Waiting on you' + (t.kind === 'global' ? ', mentioned you' : '') + '.');
      sr.id = base + '-status';
      msgBody.append(sr);
      names.push(sr.id);
    }
    a.setAttribute('aria-labelledby', names.join(' '));
    // Closed up, the latest reply is shown below: say how many more the line passes over
    const more = t.notes - 2;
    if (more > 0) msgBody.append(el('div', 'replies', more.toLocaleString('en') + (more === 1 ? ' more reply' : ' more replies')));
    const openerMsg = el('div', 'msg');
    openerMsg.append(avCol, msgBody);
    a.append(openerMsg);

    // Closed up: the latest reply, what the thread is at now
    if (hasReplies && !open && t.last_note) a.append(latest(t.last_note, t.pending));

    // Expanded conversation — only when there are replies
    if (hasReplies) a.append(convo(t, full, t.pending));

    // Your turn: the thread line runs on to an empty seat for you, with your name and the pill.
    // It grows in the first time the row is drawn.
    if (t.pending) {
      const seat = el('div', 'av-col');
      const ghost = avatar(you());
      ghost.classList.add('ghost');
      seat.append(ghost);
      const body = el('div', 'msg-body');
      body.append(el('b', '', 'You'), el('span', 'status', 'Waiting on you'));
      if (t.kind === 'global') body.append(el('span', 'label', 'mentioned you'));
      const turn = el('div', 'msg turn');
      turn.setAttribute('aria-hidden', 'true'); // said once, in the opener
      turn.append(seat, body);
      if (!state.reached.has(t.id)) {
        state.reached.add(t.id);
        turn.classList.add('grow');
        // Several at once grow 50 ms apart, up to 200 ms
        turn.style.setProperty('--d', Math.min(state.growing++, 4) * 50 + 'ms');
        // Grown: drop the class, or moving the row to another group (a filter, a tab) would
        // restart it. The body's animation ends last.
        body.addEventListener('animationend', (e) => {
          if (e.target !== body) return;
          turn.classList.remove('grow');
          turn.style.removeProperty('--d');
        });
      }
      a.append(turn);
    }

    // Open, the thread ends on its link, as words
    const end = open && shareButton(t, true);
    if (end) {
      const line = inColumn(end, false);
      line.classList.add('link-end');
      a.append(line);
    }

    a.onclick = (e) => {
      // A link in the note opens its address, not the row
      if (e.target.closest('.convo, a')) return;
      if (String(window.getSelection())) return;
      toggle(t.id);
    };
    a.onkeydown = rowKeydown(a, () => toggle(t.id));
    return a;
  }

  function toggle(id) {
    if (state.loading) return;
    state.resize.add(id);
    if (state.open.has(id)) state.open.delete(id);
    else {
      state.open.add(id);
      state.opening = id;
      // A failure before is not this time's: it waits closed up for the answer again
      state.convoFailed.delete(id);
      const t = [...state.threads, ...state.needs].find((t) => t.id === id);
      const needsFull = !t || t.notes > 1 || (t.first_note && t.first_note.truncated);
      if (needsFull && !state.convos.has(id)) loadConvo(id);
    }
    renderFeed();
    const card = document.querySelector('[data-id="' + CSS.escape(id) + '"]');
    if (card) card.focus({ preventScroll: true });
  }

  /// What a row shows: drawn again only when it changes, so focus, a text selection and an open
  /// conversation stay as they are when nothing in that thread changed.
  function rowSig(t) {
    const notes = [t.first_note, t.last_note, t.last_other_note].filter(Boolean);
    const handles = [t.from, ...t.participants, ...notes.map((n) => n.author)];
    const open = state.open.has(t.id);
    const full = open && state.convos.get(t.id);
    const convoState = !open ? '' : full ? full.loaded : state.convoFailed.has(t.id) && !state.convoLoading.has(t.id) ? 'failed' : 'loading';
    return JSON.stringify([t, convoState, you(), handles.map((h) => [state.names[h], state.bots.has(h)])]);
  }

  /// Puts `nodes` in `parent`, in order, moving only what must move (a node moved loses focus and
  /// selection): what is gone goes first.
  function place(parent, nodes) {
    const keep = new Set(nodes);
    for (const c of [...parent.children]) if (!keep.has(c)) c.remove();
    nodes.forEach((n, i) => {
      const at = parent.children[i];
      if (at !== n) parent.insertBefore(n, at || null);
    });
  }

  const SHOWS = [
    ['all', 'All', 'threads'],
    ['waiting', 'Needs you', 'waiting'],
    ['answered', 'Answered', 'answered'],
  ];

  /// The view's name, for the heading of a list with no groups (read by screen readers only).
  function viewName() {
    if (state.tab === 'board') return 'Everyone';
    if (state.team) return 'For you: @' + state.team;
    return 'For you: ' + SHOWS.find(([s]) => s === state.show)[1];
  }

  const calm = window.matchMedia('(prefers-reduced-motion: reduce)');
  const EASE_OUT = getComputedStyle(document.documentElement).getPropertyValue('--ease-out').trim() || 'ease-out';

  /// A row the person opened or closed goes from the height it had (where it is, if it was still
  /// moving) to its new one: opening 240 ms, closing faster. Its content is clipped meanwhile. One
  /// that waited dimmed (`dim`, its opacity) comes back to full in 150 ms, not in one step.
  function resize(r, from, dim) {
    if (dim < 1 && !r.classList.contains('busy')) {
      r.querySelectorAll(':scope > :not(.convo)').forEach((c) => c.animate({ opacity: [dim, 1] }, { duration: 150, easing: EASE_OUT }));
    }
    const to = r.getBoundingClientRect().height;
    if (from === to || calm.matches) return;
    r.classList.add('sizing');
    const a = r.animate({ height: [from + 'px', to + 'px'] }, { duration: to > from ? 240 : 160, easing: EASE_OUT });
    a.onfinish = a.oncancel = () => r.classList.remove('sizing');
  }

  function renderFeed(fresh) {
    const feed = $('feed');
    state.growing = 0;
    const focused = document.activeElement;
    const focusedRow = focused && focused.closest ? focused.closest('.card') : null;
    // Where the focused card sits among the cards shown, in case this redraw drops it.
    const at = focusedRow ? [...feed.querySelectorAll('.card')].indexOf(focusedRow) : -1;
    const old = new Map();
    feed.querySelectorAll('.card').forEach((r) => old.set(r.dataset.id, r));
    // Rows the person opened or closed, drawn again, and the height they had.
    const heights = new Map();
    const rows = (threads) =>
      threads.map((t) => {
        const sig = rowSig(t);
        const was = old.get(t.id);
        if (was && was.sig === sig) return was;
        const r = row(t);
        r.sig = sig;
        // Not on a refresh: only what the person does moves a row.
        if (was && state.resize.has(t.id) && !fresh) {
          const dim = was.classList.contains('busy') ? Number(getComputedStyle(was.firstElementChild).opacity) : 1;
          heights.set(r, [was.getBoundingClientRect().height, dim]);
          // Done once it shows what was asked (or that it failed); kept while it waits.
          const failed = state.convoFailed.has(t.id) && !state.convoLoading.has(t.id);
          if (rowState(t, state.open.has(t.id), state.convos.has(t.id), failed, true) !== 'busy') state.resize.delete(t.id);
        }
        if (fresh && fresh.has(t.id)) r.classList.add('fresh');
        return r;
      });
    let groups;
    if (grouped()) {
      const needs = new Set(state.needs.map((t) => t.id));
      groups = [
        ['needs', 'Needs you', state.needs],
        ['rest', 'The rest', state.threads.filter((t) => !needs.has(t.id) && !t.pending)],
      ].filter(([, , list]) => list.length);
    } else {
      groups = state.threads.length ? [['flat', viewName(), state.threads]] : [];
    }
    renderFeed.sections = renderFeed.sections || new Map();
    const sections = groups.map(([key, name, list]) => {
      let s = renderFeed.sections.get(key);
      if (!s) {
        s = el('section');
        s.append(el('h2'), el('div', 'list'));
        renderFeed.sections.set(key, s);
      }
      const h2 = s.firstChild;
      h2.className = key === 'flat' ? 'sr' : '';
      const head = [name, key === 'needs' ? list.length : ''];
      if (h2.head !== String(head)) {
        h2.head = String(head);
        h2.replaceChildren(name + (key === 'needs' ? ' ' : ''));
        if (key === 'needs') h2.append(el('span', 'n', String(list.length)));
      }
      place(s.lastChild, rows(list));
      return s;
    });
    place(feed, sections);
    heights.forEach(([from, dim], r) => resize(r, from, dim));
    // The row that had focus, if it was drawn again; else the row that took its place, or the one
    // before it, or the feed: focus never falls to the page body.
    if (focusedRow && !focusedRow.isConnected) {
      const again = document.querySelector('[data-id="' + CSS.escape(focusedRow.dataset.id) + '"]');
      if (again) {
        // On its link button, if that had it
        const share = focused.classList.contains('share') && again.querySelector(focused.classList.contains('end') ? '.share.end' : '.share:not(.end)');
        (share || again).focus({ preventScroll: true });
      } else {
        const near = focusAfter([...feed.querySelectorAll('.card')], at);
        const next = near || feed;
        next.focus({ preventScroll: true });
      }
    }
  }

  function renderTabs() {
    for (const [tab, id] of [['board', 'tab-board'], ['threads', 'tab-threads']]) {
      const on = state.tab === tab;
      $(id).setAttribute('aria-selected', String(on));
      $(id).tabIndex = on ? 0 : -1;
      if (on) $('feed').setAttribute('aria-labelledby', id);
    }
    // An amber dot, no number, when something waits for the person: seen from Everyone too
    const n = state.data ? state.data.counts.waiting : 0;
    $('for-you-dot').hidden = n === 0;
    $('for-you-sr').textContent = n > 0 ? ', ' + n + ' need you' : '';
  }

  /// For you's filters, drawn again only when they change; the one focused keeps the focus.
  function renderFilters() {
    const v = state.data;
    const nav = $('filters');
    // They come and go with their tab's rows, not before, so the rows shown meanwhile do not move;
    // leaving For you, they dim with its rows.
    const off = state.tab !== 'threads' || !v;
    if (!state.loading || state.failed) nav.hidden = off;
    nav.classList.toggle('stale', off && !nav.hidden);
    if (off || nav.hidden) return;
    const sig = JSON.stringify([v.teams, v.counts, state.show, state.team]);
    if (sig === nav.sig) return;
    nav.sig = sig;
    const focused = nav.contains(document.activeElement) ? document.activeElement.dataset.f : null;
    const button = (key, label, n, on, pick) => {
      const b = el('button', '', label + ' ');
      b.append(el('b', '', String(n)));
      b.dataset.f = key;
      b.setAttribute('aria-pressed', String(on));
      b.onclick = pick;
      return b;
    };
    const shows = SHOWS.map(([show, label, count]) =>
      button(show, label, v.counts[count], !state.team && state.show === show, () => select('threads', show))
    );
    const teams = v.teams.map((t) =>
      button('@' + t, '@' + t, v.counts.teams[t] || 0, state.team === t, () => select('threads', 'all', t))
    );
    const sep = el('span', 'sep');
    sep.setAttribute('aria-hidden', 'true');
    nav.replaceChildren(...shows, ...(teams.length ? [sep, ...teams] : []));
    if (focused) {
      const again = nav.querySelector('[data-f="' + CSS.escape(focused) + '"]');
      if (again) again.focus();
    }
  }

  function renderFoot() {
    const foot = $('foot');
    const text = state.loading && state.slow ? 'Loading…' : state.lastOk ? 'Updated ' + ago(state.lastOk, new Date()) : '';
    if (foot.textContent !== text) foot.textContent = text;
    foot.hidden = !text;
  }

  function render(fresh) {
    renderTabs();
    renderFilters();
    // Another view is on its way: the rows of this one dim (after a moment) until it comes.
    $('feed').classList.toggle('stale', state.loading && !state.failed);
    if (state.loading && state.failed) {
      // Not the old view's rows under the new one's name.
      $('feed').replaceChildren();
    } else if (!state.loading) {
      renderFeed(fresh);
    }
    const empty = $('empty');
    let text = '';
    if (state.loading && state.failed && !state.keyBad) text = "Couldn't load this. It is tried again every 30 seconds.";
    else if (!state.loading && !state.threads.length && !state.needs.length) {
      text = state.tab === 'board' ? 'Nothing on the board yet.' : grouped() ? 'Nothing for you yet.' : 'Nothing here.';
    }
    empty.textContent = text;
    empty.hidden = !text;
    $('loadmore').hidden = state.loading || !state.cursor;
    renderFoot();
  }

  $('tab-board').onclick = () => select('board');
  $('tab-threads').onclick = () => select('threads');
  // The tabs, as a tablist: the arrow keys (and Home, End) move between them.
  $('tabs').addEventListener('keydown', (e) => {
    const tabs = ['tab-board', 'tab-threads'];
    const at = tabs.indexOf(e.target.id);
    if (at < 0) return;
    let to = null;
    if (e.key === 'ArrowRight') to = (at + 1) % tabs.length;
    else if (e.key === 'ArrowLeft') to = (at + tabs.length - 1) % tabs.length;
    else if (e.key === 'Home') to = 0;
    else if (e.key === 'End') to = tabs.length - 1;
    if (to === null) return;
    e.preventDefault();
    $(tabs[to]).focus();
    if (to !== at) select(to === 0 ? 'board' : 'threads');
  });
  $('foot').onclick = () => refresh();
  $('loadmore').onclick = () => loadMore();
  setInterval(() => {
    if (document.visibilityState === 'visible') refresh();
  }, REFRESH_MS);
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible' && Date.now() - state.lastTry > REFRESH_MS) refresh();
  });
  // Times move on even when nothing new comes, in place.
  setInterval(() => {
    if (document.visibilityState === 'visible') tick();
  }, 30000);
  render();
  refresh();
}
