// A small block editor. It reads and writes the same comment-delimited markup as
// WordPress. A block it cannot reproduce exactly is kept verbatim as raw HTML.
// Post content is only ever placed in form fields, never parsed into this page.
(function () {
  'use strict';

  const TOKEN = /<!--\s+(\/)?wordr:([a-z0-9/-]+)\s+(\{[\s\S]*?\}\s+)?(\/)?-->/g;

  const escapeText = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  const escapeAttr = (s) => escapeText(s).replace(/"/g, '&quot;');
  const unescape = (s) => s.replace(/&quot;/g, '"').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&');

  function wrap(name, attrs, inner) {
    const json = attrs && Object.keys(attrs).length ? JSON.stringify(attrs) + ' ' : '';
    return `<!-- wordr:${name} ${json}-->\n${inner}\n<!-- /wordr:${name} -->`;
  }

  const paragraph = (text) => wrap('paragraph', null, `<p>${text}</p>`);
  const listItem = (text) => wrap('list-item', null, `<li>${text}</li>`);

  const rows = (text) => text.split('\n').filter((line) => line.trim());
  const pair = (line) => { const at = line.lastIndexOf('|'); return at < 0 ? [line.trim(), ''] : [line.slice(0, at).trim(), line.slice(at + 1).trim()]; };

  // Blocks that hold other blocks between a fixed opening and closing tag.
  const containers = ['group', 'columns', 'column', 'gallery', 'details'];
  const container = (b) => wrap(b.type, b.attrs,
    b.open + (b.type === 'details' ? `<summary>${b.summary}</summary>` : '') + serialize(b.children) + b.close);

  const media = (tag) => (b) => wrap(tag, b.attrs,
    `<figure class="wordr-block-${tag}"><${tag} controls src="${escapeAttr(b.url)}"></${tag}></figure>`);

  // How each editable block is written out.
  const write = {
    paragraph: (b) => paragraph(b.text),
    heading: (b) => wrap('heading', b.level === 2 ? null : { level: b.level },
      `<h${b.level} class="wordr-block-heading">${b.text}</h${b.level}>`),
    list: (b) => {
      const tag = b.ordered ? 'ol' : 'ul';
      const items = b.text.split('\n').filter((line) => line.trim()).map(listItem).join('\n\n');
      return wrap('list', b.ordered ? { ordered: true } : null, `<${tag} class="wordr-block-list">${items}</${tag}>`);
    },
    quote: (b) => wrap('quote', null, '<blockquote class="wordr-block-quote">' +
      b.text.split('\n').filter((line) => line.trim()).map(paragraph).join('\n\n') + '</blockquote>'),
    code: (b) => wrap('code', null, `<pre class="wordr-block-code"><code>${escapeText(b.text)}</code></pre>`),
    separator: () => wrap('separator', null, '<hr class="wordr-block-separator has-alpha-channel-opacity"/>'),
    image: (b) => wrap('image', b.id ? { id: b.id, sizeSlug: 'large', linkDestination: 'none' } : null,
      `<figure class="wordr-block-image${b.id ? ' size-large' : ''}"><img src="${escapeAttr(b.url)}" alt="${escapeAttr(b.alt)}"` +
      `${b.id ? ` class="wordr-image-${b.id}"` : ''}/></figure>`),
    html: (b) => wrap('html', null, b.text),
    preformatted: (b) => wrap('preformatted', b.attrs, `<pre class="wordr-block-preformatted">${b.text}</pre>`),
    verse: (b) => wrap('verse', b.attrs, `<pre class="wordr-block-verse">${b.text}</pre>`),
    pullquote: (b) => wrap('pullquote', b.attrs, '<figure class="wordr-block-pullquote"><blockquote>' +
      `<p>${b.text}</p>${b.cite ? `<cite>${b.cite}</cite>` : ''}</blockquote></figure>`),
    table: (b) => wrap('table', b.attrs, `<figure class="wordr-block-table"><table${b.fixed ? ' class="has-fixed-layout"' : ''}><tbody>` +
      rows(b.text).map((line) => `<tr>${line.split('|').map((cell) => `<td>${cell.trim()}</td>`).join('')}</tr>`).join('') +
      '</tbody></table></figure>'),
    buttons: (b) => wrap('buttons', b.attrs, '<div class="wordr-block-buttons">' + rows(b.text).map((line) => {
      const [label, url] = pair(line);
      return wrap('button', null, '<div class="wordr-block-button"><a class="wordr-block-button__link wordr-element-button"' +
        `${url ? ` href="${escapeAttr(url)}"` : ''}>${label}</a></div>`);
    }).join('\n\n') + '</div>'),
    embed: (b) => wrap('embed', { ...b.attrs, url: b.url },
      `<figure class="${b.classes}"><div class="wordr-block-embed__wrapper">\n${escapeText(b.url)}\n</div></figure>`),
    video: media('video'),
    audio: media('audio'),
    file: (b) => wrap('file', b.attrs, `<div class="wordr-block-file"><a href="${escapeAttr(b.url)}">${b.text}</a></div>`),
    spacer: (b) => wrap('spacer', b.height === '100px' ? null : { height: b.height },
      `<div style="height:${escapeAttr(b.height)}" aria-hidden="true" class="wordr-block-spacer"></div>`),
    shortcode: (b) => wrap('shortcode', null, b.text),
    more: () => wrap('more', null, '<!--more-->'),
    nextpage: () => wrap('nextpage', null, '<!--nextpage-->'),
    group: container,
    columns: container,
    column: container,
    gallery: container,
    details: container,
    raw: (b) => b.text,
  };

  const serialize = (blocks) => blocks.map((b) => write[b.type](b)).join('\n\n');

  // Reads the editable fields of one block, or nothing if the shape is unknown.
  function read(name, attrs, inner) {
    const body = inner.replace(/^\n|\n$/g, '');
    const one = (pattern) => body.match(pattern);
    const lines = (pattern) => [...body.matchAll(pattern)].map((m) => m[1]).join('\n');
    let m;

    switch (name) {
      case 'paragraph':
        return (m = one(/^<p>([\s\S]*)<\/p>$/)) && { type: name, text: m[1] };
      case 'heading':
        return (m = one(/^<h([1-6]) class="wordr-block-heading">([\s\S]*)<\/h\1>$/)) &&
          { type: name, level: Number(m[1]), text: m[2] };
      case 'list':
        return { type: name, ordered: Boolean(attrs.ordered), text: lines(/<li>([\s\S]*?)<\/li>/g) };
      case 'quote':
        return { type: name, text: lines(/<p>([\s\S]*?)<\/p>/g) };
      case 'code':
        return (m = one(/^<pre class="wordr-block-code"><code>([\s\S]*)<\/code><\/pre>$/)) &&
          { type: name, text: unescape(m[1]) };
      case 'separator':
        return { type: name };
      case 'image':
        return (m = one(/<img src="([^"]*)" alt="([^"]*)"/)) &&
          { type: name, id: attrs.id || 0, url: unescape(m[1]), alt: unescape(m[2]) };
      case 'html':
      case 'shortcode':
        return { type: name, text: body };
      case 'preformatted':
      case 'verse':
        return (m = one(/^<pre class="wordr-block-[a-z]+">([\s\S]*)<\/pre>$/)) && { type: name, attrs, text: m[1] };
      case 'pullquote':
        return (m = one(/<blockquote><p>([\s\S]*?)<\/p>(?:<cite>([\s\S]*?)<\/cite>)?<\/blockquote>/)) &&
          { type: name, attrs, text: m[1], cite: m[2] || '' };
      case 'table':
        return { type: name, attrs, fixed: body.includes('<table class="has-fixed-layout">'),
          text: [...body.matchAll(/<tr>([\s\S]*?)<\/tr>/g)]
            .map((row) => [...row[1].matchAll(/<td>([\s\S]*?)<\/td>/g)].map((cell) => cell[1]).join(' | ')).join('\n') };
      case 'buttons':
        return { type: name, attrs,
          text: [...body.matchAll(/<a class="wordr-block-button__link wordr-element-button"(?: href="([^"]*)")?>([\s\S]*?)<\/a>/g)]
            .map((a) => (a[1] ? `${a[2]} | ${unescape(a[1])}` : a[2])).join('\n') };
      case 'embed':
        return (m = one(/^<figure class="([^"]*)"><div class="wordr-block-embed__wrapper">\n([\s\S]*)\n<\/div><\/figure>$/)) &&
          { type: name, attrs, classes: m[1], url: unescape(m[2]) };
      case 'video':
      case 'audio':
        return (m = one(/ src="([^"]*)"/)) && { type: name, attrs, url: unescape(m[1]) };
      case 'file':
        return (m = one(/<a href="([^"]*)">([\s\S]*?)<\/a>/)) && { type: name, attrs, url: unescape(m[1]), text: m[2] };
      case 'spacer':
        return (m = one(/style="height:([0-9a-z.%]+)"/)) && { type: name, height: m[1] };
      case 'more':
      case 'nextpage':
        return { type: name };
      case 'group':
      case 'columns':
      case 'column':
        return (m = one(/^(<div class="wordr-block-[^"]*"[^>]*>)([\s\S]*)(<\/div>)$/)) &&
          { type: name, attrs, open: m[1], children: parse(m[2]), close: m[3] };
      case 'gallery':
        return (m = one(/^(<figure class="wordr-block-gallery[^"]*">)([\s\S]*)(<\/figure>)$/)) &&
          { type: name, attrs, open: m[1], children: parse(m[2]), close: m[3] };
      case 'details':
        return (m = one(/^(<details class="wordr-block-details"[^>]*>)<summary>([\s\S]*?)<\/summary>([\s\S]*)(<\/details>)$/)) &&
          { type: name, attrs, open: m[1], summary: m[2], children: parse(m[3]), close: m[4] };
      default:
        return null;
    }
  }

  function parse(content) {
    const source = content.replace(/\r\n/g, '\n');
    const blocks = [];
    const loose = (text) => { if (text.trim()) blocks.push({ type: 'raw', text: text.trim() }); };
    const tokens = new RegExp(TOKEN);
    let depth = 0;
    let start = 0;
    let open = null;
    let done = 0;
    let token;

    while ((token = tokens.exec(source))) {
      const [whole, closing, name, json, selfClosing] = token;

      if (depth === 0 && !closing) {
        loose(source.slice(done, token.index));
        start = token.index;
        if (selfClosing) {
          done = tokens.lastIndex;
          blocks.push({ type: 'raw', text: whole });
          continue;
        }
        open = { name, json, body: tokens.lastIndex };
      }

      if (!selfClosing) depth += closing ? -1 : 1;

      if (depth === 0 && open) {
        const raw = source.slice(start, tokens.lastIndex);
        let block = null;
        try {
          block = read(open.name, open.json ? JSON.parse(open.json) : {}, source.slice(open.body, token.index));
        } catch (error) {
          block = null;
        }
        // Only edit what can be written back unchanged.
        blocks.push(block && write[block.type](block) === raw ? block : { type: 'raw', text: raw });
        done = tokens.lastIndex;
        open = null;
      }
      if (depth < 0) depth = 0;
    }

    loose(source.slice(done));
    return blocks;
  }

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = { parse, serialize };
    return;
  }

  const host = document.getElementById('editor');
  const textarea = document.getElementById('content');
  if (!host || !textarea) return;

  // Content written without blocks stays as it is, in the HTML box.
  if (textarea.value.trim() && !textarea.value.includes('<!-- wordr:')) return;

  const images = JSON.parse(host.dataset.images || '[]');
  let blocks = parse(textarea.value);
  const sync = () => { textarea.value = serialize(blocks); };

  function element(tag, props, ...children) {
    const node = Object.assign(document.createElement(tag), props);
    node.append(...children);
    return node;
  }

  const button = (label, run) => element('button', { type: 'button', textContent: label, onclick: run });

  function field(block, key, rows) {
    const input = element(rows ? 'textarea' : 'input', { value: block[key] });
    if (rows) input.rows = rows; else input.type = 'text';
    input.oninput = () => { block[key] = input.value; sync(); };
    return input;
  }

  function select(options, current, change) {
    const node = element('select', {}, ...options.map(([value, label]) => element('option', { value, textContent: label })));
    node.value = current;
    node.onchange = () => { change(node.value); sync(); };
    return node;
  }

  const hint = (text) => element('div', { className: 'muted', textContent: text });

  function labelled(block, key, placeholder, lines) {
    const input = field(block, key, lines);
    input.placeholder = placeholder;
    return input;
  }

  function controls(block) {
    if (containers.includes(block.type)) {
      const summary = block.type === 'details' ? [labelled(block, 'summary', 'Summary')] : [];
      const allowed = { columns: ['column'], gallery: ['image'] }[block.type];
      return [...summary, element('div', { className: 'children' }, ...nodes(block.children, allowed))];
    }

    switch (block.type) {
      case 'table':
        return [hint('One row per line, cells separated by |'), field(block, 'text', 5)];
      case 'buttons':
        return [hint('One button per line: Label | https://address'), field(block, 'text', 3)];
      case 'pullquote':
        return [field(block, 'text', 3), labelled(block, 'cite', 'Attribution')];
      case 'embed':
      case 'video':
      case 'audio':
        return [labelled(block, 'url', 'Address')];
      case 'file':
        return [labelled(block, 'url', 'File address'), labelled(block, 'text', 'Link text')];
      case 'spacer':
        return [labelled(block, 'height', 'Height, for example 40px')];
      case 'more':
      case 'nextpage':
        return [element('hr', {})];
      case 'heading':
        return [select([2, 3, 4, 5, 6, 1].map((n) => [String(n), 'H' + n]), String(block.level), (v) => { block.level = Number(v); }),
          field(block, 'text')];
      case 'list':
        return [select([['0', 'Bulleted'], ['1', 'Numbered']], block.ordered ? '1' : '0', (v) => { block.ordered = v === '1'; }),
          element('div', { className: 'muted', textContent: 'One item per line' }), field(block, 'text', 4)];
      case 'separator':
        return [element('hr', {})];
      case 'image': {
        const nodes = [];
        if (images.length) {
          nodes.push(select([['0', 'Choose from the media library…'], ...images.map((i) => [String(i.id), i.title])],
            String(block.id), (v) => {
              const image = images.find((i) => String(i.id) === v);
              if (image) Object.assign(block, { id: image.id, url: image.large, alt: image.alt });
              draw();
            }));
        }
        const url = field(block, 'url');
        url.placeholder = 'Image address';
        const alt = field(block, 'alt');
        alt.placeholder = 'Alternative text';
        return [...nodes, url, alt];
      }
      default:
        return [field(block, 'text', block.type === 'paragraph' ? 3 : 5)];
    }
  }

  const figure = (name) => ({ open: `<figure class="wordr-block-${name} has-nested-images columns-default is-cropped">`, close: '</figure>' });
  const div = (name) => ({ open: `<div class="wordr-block-${name}">`, close: '</div>' });
  const column = () => ({ type: 'column', attrs: {}, ...div('column'), children: [] });

  // What "Add" creates, per type.
  const fresh = {
    paragraph: () => ({ text: '' }), heading: () => ({ level: 2, text: '' }), image: () => ({ id: 0, url: '', alt: '' }),
    list: () => ({ ordered: false, text: '' }), quote: () => ({ text: '' }), code: () => ({ text: '' }), separator: () => ({}),
    html: () => ({ text: '' }), table: () => ({ attrs: {}, fixed: true, text: '' }), buttons: () => ({ attrs: {}, text: '' }),
    pullquote: () => ({ attrs: {}, text: '', cite: '' }), preformatted: () => ({ attrs: {}, text: '' }), verse: () => ({ attrs: {}, text: '' }),
    embed: () => ({ attrs: {}, classes: 'wordr-block-embed', url: '' }), video: () => ({ attrs: {}, url: '' }), audio: () => ({ attrs: {}, url: '' }),
    file: () => ({ attrs: {}, url: '', text: '' }), shortcode: () => ({ text: '' }), spacer: () => ({ height: '100px' }),
    more: () => ({}), nextpage: () => ({}),
    group: () => ({ attrs: {}, ...div('group'), children: [] }),
    columns: () => ({ attrs: {}, ...div('columns'), children: [column(), column()] }),
    column,
    gallery: () => ({ attrs: {}, ...figure('gallery'), children: [] }),
    details: () => ({ attrs: {}, open: '<details class="wordr-block-details">', close: '</details>', summary: '', children: [] }),
  };

  // The editing widgets for one list of blocks, ending with its "Add" bar.
  function nodes(blocks, allowed) {
    const cards = blocks.map((block, index) => {
      const move = (by) => () => {
        const other = index + by;
        if (other < 0 || other >= blocks.length) return;
        [blocks[index], blocks[other]] = [blocks[other], blocks[index]];
        sync();
        draw();
      };
      return element('div', { className: 'block' },
        element('div', {}, element('strong', { textContent: block.type === 'raw' ? 'Unsupported block (kept as is)' : block.type }), ' ',
          button('↑', move(-1)), button('↓', move(1)), button('Remove', () => { blocks.splice(index, 1); sync(); draw(); })),
        ...controls(block));
    });

    const types = allowed || Object.keys(fresh).filter((type) => type !== 'column');
    const picker = element('select', {}, ...types.map((type) => element('option', { value: type, textContent: type })));
    const add = element('p', {}, picker, ' ', button('Add block', () => {
      blocks.push({ type: picker.value, ...fresh[picker.value]() });
      sync();
      draw();
    }));

    return [...cards, add];
  }

  function draw() {
    host.replaceChildren(...nodes(blocks));
  }

  const source = textarea.closest('p');
  source.hidden = true;
  let raw = false;
  const toggle = button('Edit as HTML', () => {
    raw = !raw;
    source.hidden = !raw;
    host.hidden = raw;
    toggle.textContent = raw ? 'Edit as blocks' : 'Edit as HTML';
    if (!raw) { blocks = parse(textarea.value); draw(); }
  });
  host.before(toggle);
  draw();
})();
