// Run with: node tests/editor.js
const assert = require('node:assert');
const { parse, serialize } = require('../resources/admin/editor.js');

const doc = serialize([
  { type: 'paragraph', text: 'Hi <strong>there</strong>' },
  { type: 'heading', level: 3, text: 'Title' },
  { type: 'list', ordered: true, text: 'one\ntwo' },
  { type: 'quote', text: 'q1\nq2' },
  { type: 'code', text: 'a < b && "c"' },
  { type: 'separator' },
  { type: 'image', id: 7, url: '/a.png?x=1&y=2', alt: 'an "a"' },
  { type: 'html', text: '<div>\n x\n</div>' },
]);
assert.deepStrictEqual(parse(doc).map((b) => b.type),
  ['paragraph', 'heading', 'list', 'quote', 'code', 'separator', 'image', 'html']);
assert.strictEqual(serialize(parse(doc)), doc);

// Anything that would not survive editing is kept verbatim.
for (const odd of [
  '<!-- wordr:paragraph {"align":"center"} -->\n<p class="has-text-align-center">x</p>\n<!-- /wordr:paragraph -->',
  '<!-- wordr:cover -->\n<div><!-- wordr:column -->\n<div></div>\n<!-- /wordr:column --></div>\n<!-- /wordr:cover -->',
  '<!-- wordr:latest-posts {"a":{"b":1}} /-->',
  '<p>classic text</p>',
  '<!-- wordr:paragraph -->\n<p>never closed</p>',
]) {
  const blocks = parse(odd);
  assert.deepStrictEqual(blocks.map((b) => b.type), ['raw'], odd);
  assert.strictEqual(serialize(blocks), odd);
}
// Markup as WordPress itself writes it stays editable and unchanged.
const b = (name, inner, attrs) => `<!-- wordr:${name} ${attrs ? attrs + ' ' : ''}-->\n${inner}\n<!-- /wordr:${name} -->`;
const p = b('paragraph', '<p>x</p>');
for (const [type, markup] of [
  ['preformatted', b('preformatted', '<pre class="wordr-block-preformatted">a\n b</pre>')],
  ['verse', b('verse', '<pre class="wordr-block-verse">roses</pre>')],
  ['pullquote', b('pullquote', '<figure class="wordr-block-pullquote"><blockquote><p>q</p><cite>me</cite></blockquote></figure>')],
  ['table', b('table', '<figure class="wordr-block-table"><table class="has-fixed-layout"><tbody><tr><td>a</td><td>b</td></tr></tbody></table></figure>')],
  ['buttons', b('buttons', '<div class="wordr-block-buttons">' + b('button', '<div class="wordr-block-button"><a class="wordr-block-button__link wordr-element-button" href="/go?a=1&amp;b=2">Go</a></div>') + '</div>')],
  ['embed', b('embed', '<figure class="wordr-block-embed is-type-video is-provider-youtube"><div class="wordr-block-embed__wrapper">\nhttps://youtu.be/abc\n</div></figure>', '{"url":"https://youtu.be/abc","type":"video"}')],
  ['video', b('video', '<figure class="wordr-block-video"><video controls src="/v.mp4"></video></figure>', '{"id":3}')],
  ['audio', b('audio', '<figure class="wordr-block-audio"><audio controls src="/a.mp3"></audio></figure>')],
  ['file', b('file', '<div class="wordr-block-file"><a href="/f.pdf">Get it</a></div>')],
  ['spacer', b('spacer', '<div style="height:40px" aria-hidden="true" class="wordr-block-spacer"></div>', '{"height":"40px"}')],
  ['shortcode', b('shortcode', '[year]')],
  ['more', b('more', '<!--more-->')],
  ['nextpage', b('nextpage', '<!--nextpage-->')],
  ['group', b('group', `<div class="wordr-block-group">${p}\n\n${p}</div>`, '{"layout":{"type":"constrained"}}')],
  ['columns', b('columns', `<div class="wordr-block-columns">${b('column', `<div class="wordr-block-column">${p}</div>`)}</div>`)],
  ['gallery', b('gallery', `<figure class="wordr-block-gallery has-nested-images">${b('image', '<figure class="wordr-block-image"><img src="/i.png" alt=""/></figure>')}</figure>`)],
  ['details', b('details', `<details class="wordr-block-details"><summary>More</summary>${p}</details>`)],
]) {
  const blocks = parse(markup);
  assert.deepStrictEqual(blocks.map((x) => x.type), [type], markup);
  assert.strictEqual(serialize(blocks), markup);
}

// An edit inside a nested block is written back in place.
const nested = parse(b('group', `<div class="wordr-block-group">${p}</div>`));
nested[0].children[0].text = 'changed';
assert.ok(serialize(nested).includes('<div class="wordr-block-group"><!-- wordr:paragraph -->\n<p>changed</p>'));
console.log('editor: ok');

const site = require('../resources/admin/site-editor.js');
const tree = [site.create('site-title'), site.create('columns'), site.create('search')];
assert.ok(site.move(tree, '2', '1.0', true));
assert.strictEqual(tree[1].children[0].children[0].type, 'search');
assert.ok(site.move(tree, '1.0.0', '0', false));
assert.deepStrictEqual(tree.map((b) => b.type), ['search', 'site-title', 'columns']);
assert.ok(!site.move(tree, '2', '2.0', true), 'a block cannot move inside itself');
console.log('site editor: ok');
