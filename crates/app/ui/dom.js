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
  back: 'M10 3.5L5.500 8l4.500 4.500', next: 'M6 3.500L10.500 8 6 12.500', close: 'M4 4l8 8M12 4l-8 8',
  ok: 'M3 8.500l3.200 3.200L13 5', bad: 'M8 3.500v5.200M8 12v.1', look: 'M4 2.500l8.500 6-4 .7L6.300 13z',
  folder: 'M2 4.500h4l1.500 1.500H14v6.500H2z',
  mark: 'M3 13l1-3.500L10.500 3 13 5.500 6.500 12z',
};
const SOLID = { play: 'M4 2.500l9.500 5.500L4 13.500z', pause: 'M4 3h3v10H4zM9 3h3v10H9z' };

export function icon(name) {
  const make = (tag, props) => {
    const element = document.createElementNS('http://www.w3.org/2000/svg', tag);
    for (const [key, value] of Object.entries(props)) element.setAttribute(key, value);
    return element;
  };
  const svg = make('svg', { width: 15, height: 15, viewBox: '0 0 16 16', 'aria-hidden': true, fill: 'none', stroke: 'currentColor', 'stroke-width': 1.7, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' });
  svg.append(make('path', SOLID[name] ? { d: SOLID[name], fill: 'currentColor', stroke: 'none' } : { d: PATHS[name] }));
  return svg;
}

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

export const $ = (id) => document.getElementById(id);
