/** Makes an element. Text is always text, never markup. */
export function h(tag, props = {}, ...children) {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(props)) {
    if (name.startsWith('aria-')) { if (value !== undefined) element.setAttribute(name, value); continue; }
    if (value === undefined || value === null || value === false) continue;
    if (name.startsWith('on')) element.addEventListener(name.slice(2), value);
    else if (name === 'style') Object.assign(element.style, value);
    else if (name === 'value') element.value = value;
    else element.setAttribute(name === 'cls' ? 'class' : name, value === true ? '' : value);
  }
  element.append(...children.flat(Infinity).filter((c) => c !== null && c !== undefined && c !== false));
  return element;
}

const PATHS = {
  hinge: 'M3.500 2v12M3.500 12.500h9M6 5.500a7 7 0 0 1 5 4.500M8.300 4.800L6 5.500l1 2.200',
  slider: 'M2.500 4.500h11M2.500 11.500h11M4.500 8h7M9.500 6l2 2-2 2',
  wheel: 'M8 2a6 6 0 1 1 0 12A6 6 0 0 1 8 2zM8 6.500a1.500 1.500 0 1 1 0 3 1.500 1.500 0 0 1 0-3zM8 2v4.500M8 9.500V14',
  track: 'M5 4.500h6a3.500 3.500 0 0 1 0 7H5a3.500 3.500 0 0 1 0-7zM5 8v.01M8 8v.01M11 8v.01',
  free: 'M8 2v12M2 8h12M6.300 3.700L8 2l1.700 1.700M6.300 12.300L8 14l1.700-1.700M3.700 6.300L2 8l1.700 1.700M12.300 6.300L14 8l-1.700 1.700',
  sideways: 'M2.500 8h11M5 5.500L2.500 8 5 10.500M11 5.500L13.500 8 11 10.500',
  upright: 'M8 2.500v11M5.500 5L8 2.500 10.500 5M5.500 11L8 13.500l2.500-2.500',
  forward: 'M4 12l8-8M7.500 4H12v4.500M4 8v4h4',
  export: 'M8 10V2.500M5 5.500l3-3 3 3M3 9v4.500h10V9',
  own: 'M3 3.500h7v9H3zM12.500 5v7M5.500 6.200v3.600L8.300 8z',
  creature: 'M8 8c-1.7 0-3.3 1.7-3.3 3.3 0 1.1.8 1.7 1.7 1.7.6 0 1-.3 1.6-.3s1 .3 1.6.3c.9 0 1.7-.6 1.7-1.7C11.3 9.7 9.7 8 8 8zM3.4 6.2v1.2M12.6 6.2v1.2M6.2 3.2v1.4M9.8 3.2v1.4',
  rerun: 'M13 8a5 5 0 1 1-1.500-3.600M12.500 1.800v3h-3',
  cube: 'M8 2l5.500 3v6L8 14l-5.500-3V5zM2.500 5L8 8l5.500-3M8 8v6',
  sprites: 'M2.500 2.500H7V7H2.500zM9 2.500h4.500V7H9zM2.500 9H7v4.500H2.500zM9 9h4.500v4.500H9z',
  parts: 'M8 2l6 3-6 3-6-3zM2 8l6 3 6-3M2 11l6 3 6-3',
  back: 'M10 3.5L5.500 8l4.500 4.500',
  next: 'M6 3.500L10.500 8 6 12.500',
  swap: 'M2.500 5.500h10M10 3l2.500 2.500L10 8M13.500 10.500h-10M6 8l-2.500 2.500L6 13',
  add: 'M6.500 2.500a2 2 0 1 1 0 4 2 2 0 0 1 0-4zM2 13.500c0-3 1.800-5 4.500-5s4.500 2 4.500 5M12.500 3v4M10.500 5h4',
  clips: 'M2.5 3.5h11v9h-11zM6.8 6l3.2 2-3.200 2z',
  tests: 'M3.5 3.500h9v10h-9zM6 2.500h4v2H6zM5.800 9l1.700 1.700 3-3.400',
  char: 'M8 2.500a2 2 0 1 1 0 4 2 2 0 0 1 0-4zM3.500 13.500c0-3 1.800-5 4.500-5s4.500 2 4.500 5',
  look: 'M4 2.500l8.500 6-4 .7L6.300 13z',
  mark: 'M3 13l1-3.500L10.500 3 13 5.500 6.500 12z',
  skel: 'M8 1.500a1.500 1.500 0 1 1 0 3 1.500 1.500 0 0 1 0-3zM8 4.500v5M3.500 6.500h9M8 9.500l-3 5M8 9.500l3 5',
  near: 'M2.500 5.500h7.500v8H2.500zM6 5.500v-3h7.500v8H10',
  arc: 'M2.500 13.500C3 7 7 3.500 12.500 4.500M9.800 2.300l2.900 2.200-2.200 2.800',
  variants: 'M2.500 8H13.500M5.500 8C9 8 8 3.500 13.500 3.500M5.500 8C9 8 8 12.500 13.500 12.500',
  compare: 'M6 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM10 4a4 4 0 1 1 0 8 4 4 0 0 1 0-8z',
  ok: 'M3 8.500l3.200 3.200L13 5',
  close: 'M4 4l8 8M12 4l-8 8',
  bad: 'M8 3v6M8 12.500v.01',
  wait: 'M8 4.500a3.500 3.500 0 1 1 0 7 3.500 3.500 0 0 1 0-7z',
  follow: 'M1.500 8C3.500 4.800 5.500 3.500 8 3.500S12.500 4.800 14.500 8C12.500 11.200 10.500 12.500 8 12.500S3.500 11.200 1.500 8zM8 6a2 2 0 1 1 0 4 2 2 0 0 1 0-4z',
  stop: 'M4 4h8v8H4z',
  resume: 'M5 3l8 5-8 5z',
  copy: 'M5.500 5.500h8v8h-8zM10.500 5.500v-3h-8v8h3',
  undo: 'M3 6.500h7a3.500 3.500 0 0 1 0 7H6M5.500 4L3 6.500 5.500 9',
  info: 'M8 2a6 6 0 1 1 0 12A6 6 0 0 1 8 2zM8 7.500V11M8 5v.01',
  agent: 'M8 2l1.500 4.500L14 8l-4.500 1.500L8 14l-1.500-4.500L2 8l4.500-1.500z',
  folder: 'M2 3.500h4L7.500 5H14v8H2z',
  plus: 'M8 3v10M3 8h10',
  align: 'M2.500 5.500v-3h3M10.500 2.500h3v3M13.500 10.500v3h-3M5.500 13.500h-3v-3M8 6.500a1.500 1.500 0 1 1 0 3 1.500 1.500 0 0 1 0-3z',
  hit: 'M8 3a5 5 0 1 1 0 10A5 5 0 0 1 8 3zM8 1v4M8 11v4M1 8h4M11 8h4',
  power: 'M9 1.500L3.500 9H8l-1 5.500L12.500 7H8z',
  foot: 'M3 2.500V10h10.500c0-2-1.500-2.500-4-3L7 2.500zM2 13h12',
  floor: 'M2 10h12M8 2v5M5.500 5L8 7.500 10.500 5M3.500 13.500l1.500-3.500M8.500 13.500L10 10',
  limit: 'M2.500 3v10M13.500 3v10M4.500 8h7M9.500 6l2 2-2 2',
  fingers: 'M4.500 9V4.500M7 8V2.500M9.500 8V3M12 9V5M12 9c0 3-1.500 5-4 5s-3.500-1-4.500-3L2 8.500',
  face: 'M8 2a6 6 0 1 1 0 12A6 6 0 0 1 8 2zM6 6.500v.01M10 6.500v.01M5.500 9.500c1.500 1.700 3.500 1.700 5 0',
  cloth: 'M3.500 3h9l1 10c-1.500 1-2.500-1-3.700 0s-2.500 1-3.700 0-2 .8-3.600 0zM6.500 3L6 9M9.500 3l.5 6',
  through: 'M2 5h7v7H2zM7 3h7v7H7z',
  jerk: 'M1.500 8h3l2-5 3 10 2-5h3',
  reach: 'M2 13.500L6 6l4 7.500M6 6V2.500M12 3v10M10.500 4.500L12 3l1.500 1.500',
};
const SOLID = { play: 'M4 2.500l9.500 5.500L4 13.500z', pause: 'M4 3h3v10H4zM9 3h3v10H9z' };

export function icon(name) {
  const make = (tag, props) => {
    const element = document.createElementNS('http://www.w3.org/2000/svg', tag);
    for (const [key, value] of Object.entries(props)) element.setAttribute(key, value);
    return element;
  };
  const svg = make('svg', { width: 16, height: 16, viewBox: '0 0 16 16', 'aria-hidden': true, fill: 'none', stroke: 'currentColor', 'stroke-width': 1.5, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' });
  svg.append(make('path', SOLID[name] ? { d: SOLID[name], fill: 'currentColor', stroke: 'none' } : { d: PATHS[name] }));
  return svg;
}

/** A button that is only an icon. Its name and what it does are in the tooltip. One that is off still explains itself. */
export function tool(name, label, tip, go, { cls = 'i', on, off = false, more } = {}) {
  return h('button', { type: 'button', cls: `${cls}${on ? ' on' : ''}`, 'aria-label': label, 'data-tip': tip, 'aria-pressed': on, 'aria-disabled': off || undefined, onclick: (e) => { if (!off) go(e); } }, icon(name), more);
}

/** An icon that shows a state. */
export const sign = (name, label, cls = '', tip = '') => h('span', { role: 'img', cls: `sign ${cls}`, 'aria-label': label, 'data-tip': tip }, icon(name));

/** Fills a place again. A field that is being typed in keeps its text, cursor and focus, and lists keep their scroll. */
export function fill(place, ...children) {
  const field = place.contains(document.activeElement) && document.activeElement.id ? document.activeElement : null;
  const kept = field && { id: field.id, value: field.value, start: field.selectionStart, end: field.selectionEnd };
  const scroll = place.scrollTop;
  place.replaceChildren(...children.flat(Infinity).filter((c) => c !== null && c !== undefined && c !== false));
  place.scrollTop = scroll;
  const again = kept && document.getElementById(kept.id);
  if (!again) return;
  if (kept.value !== undefined) again.value = kept.value;
  again.focus({ preventScroll: true });
  if (kept.start !== null && kept.start !== undefined) again.setSelectionRange(kept.start, kept.end);
}

/** Says that something is being made, until whatever takes its place. */
export const working = (text) => h('p', { cls: 'working', role: 'status' }, text);

/** An image that is ready to draw. */
export async function load(url) {
  const image = new Image();
  image.src = url;
  await image.decode();
  return image;
}

export const $ = (id) => document.getElementById(id);
