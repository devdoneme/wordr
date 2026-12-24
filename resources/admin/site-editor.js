'use strict';

// Blocks that hold other blocks, and the fields each block offers.
const CONTAINERS = ['columns', 'column', 'group', 'post-list'];
const FIELDS = {
  heading: [['text', 'Text'], ['level', 'Level (1-6)']],
  paragraph: [['text', 'Text']],
  image: [['url', 'Image address'], ['alt', 'Description']],
  spacer: [['height', 'Height in pixels']],
  navigation: [['location', 'Menu: primary or footer']],
  html: [['code', 'HTML']],
};
const BLOCKS = [
  'site-title', 'tagline', 'navigation', 'search', 'heading', 'paragraph', 'image', 'separator', 'spacer',
  'columns', 'column', 'group', 'html', 'archive-title', 'post-list', 'post-title', 'post-meta',
  'featured-image', 'post-content', 'post-terms', 'comments', 'pagination', 'sidebar', 'footer-widgets',
  'categories-list',
];

// Paths are positions such as "2.0.1": the third block, its first child, and so on.
const parts = (path) => (path === '' ? [] : path.split('.').map(Number));

function listAt(blocks, path) {
  let list = blocks;
  for (const index of parts(path)) list = list[index].children || (list[index].children = []);
  return list;
}

function blockAt(blocks, path) {
  const way = parts(path);
  const last = way.pop();
  return listAt(blocks, way.join('.'))[last];
}

function create(type) {
  const block = { type, attrs: {}, children: [] };
  if (type === 'columns') block.children = [create('column'), create('column')];
  if (type === 'post-list') block.children = [create('post-title'), create('post-meta'), create('post-content')];
  return block;
}

/** Moves the block at `from` before the block at `to`, or into it. */
function move(blocks, from, to, into) {
  if (to === from || to.startsWith(from + '.')) return false;
  const source = parts(from);
  const sourceIndex = source.pop();
  const sourceList = listAt(blocks, source.join('.'));
  const moved = sourceList[sourceIndex];
  const way = parts(to);
  const targetIndex = way.pop();
  const targetList = listAt(blocks, way.join('.'));
  const target = targetList[targetIndex];
  sourceList.splice(sourceIndex, 1);
  if (into) (target.children || (target.children = [])).push(moved);
  else targetList.splice(targetList.indexOf(target), 0, moved);
  return true;
}

function start() {
  const state = JSON.parse(document.getElementById('state').value);
  const save = document.getElementById('save');
  const action = document.getElementById('preview').getAttribute('action');
  const canvas = document.getElementById('canvas');
  const templateSelect = document.getElementById('template');
  const addSelect = document.getElementById('add');
  const managed = new Set(state.managed);
  let template = 'index';
  let selected = '';
  let dragged = '';
  let timer = 0;
  let request = 0;

  const element = (tag, props = {}, ...children) => {
    const node = Object.assign(document.createElement(tag), props);
    node.append(...children);
    return node;
  };
  const blocks = () => state.templates[template];
  // Saving writes the edited templates; a preview also needs the one on screen.
  const layout = (names = managed) => JSON.stringify({
    styles: state.styles,
    templates: Object.fromEntries([...names].map((name) => [name, state.templates[name]])),
  });

  function changed() {
    managed.add(template);
    document.getElementById('status').textContent = 'Unsaved changes';
    draw();
    preview();
  }

  function select(path) {
    selected = path;
    draw();
    mark();
  }

  function mark() {
    const page = canvas.contentDocument;
    if (!page || !page.body) return;
    page.querySelectorAll('[data-block]').forEach((node) => {
      for (const child of node.children) child.style.outline = node.dataset.block === selected ? '2px solid #2271b1' : '';
    });
  }

  function drop(to, event) {
    event.preventDefault();
    event.stopPropagation();
    if (dragged === '') return;
    const target = blockAt(blocks(), to);
    const into = CONTAINERS.includes(target.type) && !event.shiftKey;
    if (move(blocks(), dragged, to, into)) {
      selected = '';
      changed();
    }
    dragged = '';
  }

  // Click to select and drag to move, directly on the preview.
  canvas.addEventListener('load', () => {
    const page = canvas.contentDocument;
    const hit = (event) => event.target.closest && event.target.closest('[data-block]');
    page.querySelectorAll('[data-block] > *').forEach((node) => { node.draggable = true; });
    page.addEventListener('click', (event) => {
      event.preventDefault();
      const node = hit(event);
      if (node) select(node.dataset.block);
    });
    page.addEventListener('dragstart', (event) => {
      const node = hit(event);
      dragged = node ? node.dataset.block : '';
    });
    page.addEventListener('dragover', (event) => event.preventDefault());
    page.addEventListener('drop', (event) => {
      const node = hit(event);
      if (node) drop(node.dataset.block, event);
      else event.preventDefault();
    });
    mark();
  });

  function preview() {
    clearTimeout(timer);
    timer = setTimeout(async () => {
      const mine = ++request;
      const body = new URLSearchParams({ _token: save._token.value, theme: save.theme.value, template, layout: layout(new Set([...managed, template])) });
      const response = await fetch(action, { method: 'POST', body });
      const html = await response.text();
      if (mine === request) canvas.srcdoc = response.ok ? html : '<p>The preview could not be rendered.</p>';
    }, 250);
  }

  function outline(list, prefix) {
    return element('ul', { style: 'list-style:none;margin:0;padding-left:12px' }, ...list.map((block, index) => {
      const path = prefix === '' ? String(index) : `${prefix}.${index}`;
      const name = element('button', { type: 'button', className: 'link', textContent: block.type, draggable: true });
      if (path === selected) name.style.fontWeight = 'bold';
      name.onclick = () => select(path);
      name.ondragstart = () => { dragged = path; };
      name.ondragover = (event) => event.preventDefault();
      name.ondrop = (event) => drop(path, event);
      const item = element('li', {}, name);
      if (block.children && block.children.length) item.append(outline(block.children, path));
      return item;
    }));
  }

  function properties() {
    const panel = document.getElementById('properties');
    const block = selected === '' ? null : blockAt(blocks(), selected);
    if (!block) {
      panel.replaceChildren(element('p', { className: 'muted', textContent: 'Select a block to edit it.' }));
      return;
    }
    const fields = (FIELDS[block.type] || []).map(([name, label]) => {
      const input = element(name === 'code' || name === 'text' ? 'textarea' : 'input', { className: 'wide', value: block.attrs[name] || '' });
      input.oninput = () => {
        block.attrs[name] = input.value;
        managed.add(template);
        document.getElementById('status').textContent = 'Unsaved changes';
        preview();
      };
      return element('p', {}, element('label', {}, label, input));
    });
    const button = (label, run) => element('button', { type: 'button', className: 'link', textContent: label, onclick: run });
    const way = parts(selected);
    const index = way.pop();
    const list = listAt(blocks(), way.join('.'));
    const shift = (by) => {
      const to = index + by;
      if (to < 0 || to >= list.length) return;
      [list[index], list[to]] = [list[to], list[index]];
      selected = [...way, to].join('.');
      changed();
    };
    panel.replaceChildren(
      element('strong', { textContent: block.type }),
      ...fields,
      element('p', {},
        button('Move up', () => shift(-1)),
        button('Move down', () => shift(1)),
        button('Remove', () => { list.splice(index, 1); selected = ''; changed(); })),
    );
  }

  function styles() {
    const labels = [['accent', 'Accent colour (#hex)'], ['text', 'Text colour'], ['background', 'Background'], ['width', 'Content width (720px)'], ['font', 'Font family']];
    document.getElementById('styles').replaceChildren(element('strong', { textContent: 'Global styles' }), ...labels.map(([name, label]) => {
      const input = element('input', { className: 'wide', value: state.styles[name] || '' });
      input.oninput = () => {
        state.styles[name] = input.value.trim();
        document.getElementById('status').textContent = 'Unsaved changes';
        preview();
      };
      return element('p', {}, element('label', {}, label, input));
    }));
  }

  function draw() {
    document.getElementById('outline').replaceChildren(element('strong', { textContent: 'Blocks' }), outline(blocks(), ''));
    properties();
  }

  Object.keys(state.templates).forEach((name) => templateSelect.append(element('option', { value: name, textContent: name })));
  templateSelect.value = template;
  templateSelect.onchange = () => { template = templateSelect.value; selected = ''; draw(); preview(); };
  addSelect.append(element('option', { value: '', textContent: 'Choose…' }), ...BLOCKS.map((type) => element('option', { value: type, textContent: type })));
  addSelect.onchange = () => {
    if (!addSelect.value) return;
    const inside = selected !== '' && CONTAINERS.includes(blockAt(blocks(), selected).type) ? selected : '';
    listAt(blocks(), inside).push(create(addSelect.value));
    addSelect.value = '';
    changed();
  };
  save.onsubmit = () => { save.layout.value = layout(); };

  styles();
  draw();
  preview();
}

if (typeof module !== 'undefined') module.exports = { create, move, listAt, blockAt };
else start();
