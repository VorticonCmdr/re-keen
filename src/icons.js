// Small stroke icon set. Markup declares <i data-icon="name"></i>; hydrate() swaps in the SVG.
const PATHS = {
  search: '<circle cx="11" cy="11" r="6.5"/><path d="M16 16l5 5"/>',
  folder: '<path d="M3 6.5h6l2 2.5h10V19H3z"/>',
  file: '<path d="M6 3h8l4 4v14H6z"/><path d="M14 3v4h4"/>',
  open: '<path d="M12 16V4M7 9l5-5 5 5M4 20h16"/>',
  download: '<path d="M12 4v12M7 11l5 5 5-5M4 20h16"/>',
  close: '<path d="M6 6l12 12M18 6L6 18"/>',
  left: '<path d="M15 5l-7 7 7 7"/>',
  right: '<path d="M9 5l7 7-7 7"/>',
  play: '<path d="M8 5l11 7-11 7z" fill="currentColor"/>',
  stop: '<rect x="6.5" y="6.5" width="11" height="11" rx="1.5" fill="currentColor"/>',
  brush: '<path d="M4 20l1-4L16 5l3 3L8 19z"/><path d="M13.5 7.5l3 3"/>',
  erase: '<path d="M4 15.5L13 6.5l5.5 5.5-7 7H8z"/><path d="M9.5 10l5.5 5.5M12 19h8"/>',
  fill: '<path d="M4.5 12.5L11 6l7 7-6.5 6.5z"/><path d="M8 3l3 3M4.5 12.5h13.5M20 16.5c0 1.5-1 2.5-1 2.5s-1-1-1-2.5l1-2z"/>',
  rectangle: '<rect x="4" y="6" width="16" height="12" rx="1"/>',
  select: '<rect x="4" y="5" width="16" height="14" rx="1" stroke-dasharray="3 3"/>',
  pick: '<path d="M14.5 4.5l5 5-3 3-5-5z"/><path d="M12.5 8.5L5 16v3h3l7.5-7.5"/>',
  pan: '<path d="M12 3v18M3 12h18M9 6l3-3 3 3M9 18l3 3 3-3M6 9l-3 3 3 3M18 9l3 3-3 3"/>',
  undo: '<path d="M8 5L4 9l4 4"/><path d="M4 9h10.5a5 5 0 010 10H9"/>',
  redo: '<path d="M16 5l4 4-4 4"/><path d="M20 9H9.5a5 5 0 000 10H15"/>',
  help: '<circle cx="12" cy="12" r="9"/><path d="M9.5 9.5a2.5 2.5 0 115 0c0 2-2.5 2-2.5 4M12 17v.5"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  minus: '<path d="M5 12h14"/>',
  fit: '<path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/>',
  external: '<path d="M9 6h9v9M18 6L7 17"/>',
  star: '<path d="M12 4l2.5 5 5.5.8-4 3.9.9 5.5-4.9-2.6-4.9 2.6.9-5.5-4-3.9 5.5-.8z"/>',
  panel: '<rect x="3" y="4.5" width="18" height="15" rx="2"/><path d="M15 4.5v15"/>',
  grid: '<rect x="4" y="4" width="16" height="16" rx="1"/><path d="M4 12h16M12 4v16"/>',
  layers: '<path d="M12 4l9 5-9 5-9-5z"/><path d="M3 14l9 5 9-5"/>',
  shield: '<path d="M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z"/><path d="M9 12l2 2 4-4"/>',
  speaker: '<path d="M4 9.5v5h4l5 4v-13l-5 4z"/><path d="M16.5 9a4 4 0 010 6"/>',
};
export function icon(name, size = 16) {
  const holder = document.createElement('span');
  holder.innerHTML = `<svg class="icon" viewBox="0 0 24 24" width="${size}" height="${size}" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${PATHS[name] || ''}</svg>`;
  return holder.firstChild;
}
export function hydrate(root = document) {
  for (const node of root.querySelectorAll('i[data-icon]')) node.replaceWith(icon(node.dataset.icon, Number(node.dataset.size) || 16));
}
