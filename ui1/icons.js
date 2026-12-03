/* duang-agent ui1 原型 · 内置 SVG 图标（stroke 风格，统一 1.7px 线宽）
   用法：icon('folder', 16) 返回 svg 字符串；全部 aria-hidden，语义由相邻文本或按钮 aria-label 承担。 */
(function () {
  const P = {
    'folder': '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
    'folder-open': '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v1H7.5a2 2 0 0 0-1.9 1.4L3 17z"/><path d="M3 17l2.6-5.6A2 2 0 0 1 7.5 10H21l-2.6 5.6a2 2 0 0 1-1.9 1.4z"/>',
    'clock': '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>',
    'chevron-right': '<path d="M9 6l6 6-6 6"/>',
    'chevron-down': '<path d="M6 9l6 6 6-6"/>',
    'cube': '<path d="M12 2l8 4.5v9L12 20l-8-4.5v-9z"/><path d="M12 11l8-4.5M12 11v9M12 11L4 6.5"/>',
    'layout': '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 9h18M9 9v11"/>',
    'layers': '<path d="M12 3l9 5-9 5-9-5z"/><path d="M3 13l9 5 9-5"/>',
    'search': '<circle cx="11" cy="11" r="7"/><path d="M20 20l-3.5-3.5"/>',
    'copy': '<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>',
    'check': '<path d="M4 12.5l5 5L20 6.5"/>',
    'x': '<path d="M6 6l12 12M18 6L6 18"/>',
    'eye': '<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7z"/><circle cx="12" cy="12" r="3"/>',
    'edit': '<path d="M4 20h4L19.5 8.5a2.1 2.1 0 0 0-3-3L5 17z"/><path d="M13.5 6.5l3 3"/>',
    'sparkles': '<path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9z"/><path d="M19 15l.9 2.1L22 18l-2.1.9L19 21l-.9-2.1L16 18l2.1-.9z"/>',
    'hammer': '<path d="M14 4l6 6-2 2-6-6z"/><path d="M12 6L3 15l3 3 9-9"/><path d="M2 21l4-4"/>',
    'graph': '<circle cx="6" cy="6" r="2.5"/><circle cx="18" cy="6" r="2.5"/><circle cx="12" cy="18" r="2.5"/><path d="M7.5 8l3 7.5M16.5 8l-3 7.5M8.5 6h7"/>',
    'list-tree': '<path d="M4 4h6v5H4zM14 10h6v5h-6zM14 17h6v4h-6z"/><path d="M7 9v9h7M7 13h7"/>',
    'plus': '<path d="M12 5v14M5 12h14"/>',
    'minus': '<path d="M5 12h14"/>',
    'maximize': '<path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/>',
    'file-text': '<path d="M6 2h8l5 5v13a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2z"/><path d="M14 2v5h5M9 12h6M9 16h6"/>',
    'alert': '<path d="M12 3l10 17H2z"/><path d="M12 10v4M12 17.5v.5"/>',
    'arrow-right': '<path d="M4 12h15M13 6l6 6-6 6"/>',
    'collapse-all': '<path d="M4 9l4-4 4 4M4 15l4 4 4-4"/><path d="M14 7h6M14 12h6M14 17h6"/>',
    'plug': '<path d="M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0z"/><path d="M12 17v4"/>',
    'send': '<path d="M3 11l18-7-7 18-2.5-7.5z"/><path d="M21 4l-9.5 10.5"/>',
    'save': '<path d="M5 3h11l5 5v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z"/><path d="M8 3v5h7V3M8 21v-7h8v7"/>',
    'external': '<path d="M14 4h6v6"/><path d="M20 4L10 14"/><path d="M20 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h5"/>',
    'home': '<path d="M3 11l9-8 9 8"/><path d="M5 10v10h5v-6h4v6h5V10"/>',
    'gear': '<path d="M10.3 3.2h3.4l.5 2.2 1.7 1 2.1-.7 1.7 2.9-1.6 1.6v1.6l1.6 1.6-1.7 2.9-2.1-.7-1.7 1-.5 2.2h-3.4l-.5-2.2-1.7-1-2.1.7-1.7-2.9 1.6-1.6v-1.6L4.3 8.6l1.7-2.9 2.1.7 1.7-1z"/><circle cx="12" cy="12" r="3"/>',
    'ban': '<circle cx="12" cy="12" r="9"/><path d="M5.7 5.7l12.6 12.6"/>',
    'info': '<circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 7.5v.5"/>'
  };
  window.icon = function (name, size = 16, cls = '') {
    const body = P[name] || P['info'];
    return `<svg class="ic ${cls}" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">${body}</svg>`;
  };
})();