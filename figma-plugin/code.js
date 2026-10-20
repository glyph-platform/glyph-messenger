// Figma Plugin: Glyph Shadcn Zinc Modernizer
// Updates outdated AI palette to canonical Shadcn Zinc and eliminates duplicate account avatar

function hexToRgb(hex) {
  const clean = hex.replace('#', '').toLowerCase();
  const num = parseInt(clean, 16);
  return {
    r: ((num >> 16) & 255) / 255,
    g: ((num >> 8) & 255) / 255,
    b: (num & 255) / 255
  };
}

function rgbToHex(c) {
  const r = Math.round(c.r * 255).toString(16).padStart(2, '0');
  const g = Math.round(c.g * 255).toString(16).padStart(2, '0');
  const b = Math.round(c.b * 255).toString(16).padStart(2, '0');
  return ('#' + r + g + b).toLowerCase();
}

// Color replacement map (Legacy AI Palette -> Shadcn Zinc)
const COLOR_MAP = {
  // Backgrounds & Surfaces
  '#111215': '#09090b', // Canvas / App background -> zinc-950
  '#141519': '#09090b', // Workspace rail -> zinc-950
  '#191a1f': '#18181b', // Panels / Conversations sidebar -> zinc-900
  '#212228': '#18181b', // Surface / Cards -> zinc-900
  '#292a32': '#27272a', // Raised surface / Hover -> zinc-800

  // Strokes / Borders
  '#303139': '#27272a', // Outdated 1px borders -> zinc-800
  '#383942': '#27272a',

  // Outdated Purple / Lilac accents -> Shadcn High-contrast
  '#b7a3ff': '#fafafa', // Primary action button fill -> zinc-50
  '#382a43': '#27272a', // Outgoing bubble / secondary -> zinc-800
  '#8a2be2': '#fafafa',

  // Text
  '#f1f0f5': '#fafafa', // Primary text -> zinc-50
  '#a6a6b3': '#a1a1aa', // Secondary text -> zinc-400
  '#777986': '#71717a', // Tertiary / subtle text -> zinc-500
};

let updatedFills = 0;
let updatedStrokes = 0;
let deletedNodes = 0;
let cleanedBubbles = 0;

function updateNodePaints(node) {
  // Update fills
  if ('fills' in node && Array.isArray(node.fills)) {
    const newFills = [];
    let fillChanged = false;

    for (const fill of node.fills) {
      if (fill.type === 'SOLID' && fill.color) {
        const hex = rgbToHex(fill.color);
        if (COLOR_MAP[hex]) {
          const target = hexToRgb(COLOR_MAP[hex]);
          newFills.push(Object.assign({}, fill, { color: target }));
          fillChanged = true;
          updatedFills++;
        } else {
          newFills.push(fill);
        }
      } else {
        newFills.push(fill);
      }
    }

    if (fillChanged) {
      node.fills = newFills;
    }
  }

  // Update strokes
  if ('strokes' in node && Array.isArray(node.strokes)) {
    const newStrokes = [];
    let strokeChanged = false;

    for (const stroke of node.strokes) {
      if (stroke.type === 'SOLID' && stroke.color) {
        const hex = rgbToHex(stroke.color);
        if (COLOR_MAP[hex]) {
          const target = hexToRgb(COLOR_MAP[hex]);
          newStrokes.push(Object.assign({}, stroke, { color: target }));
          strokeChanged = true;
          updatedStrokes++;
        } else {
          newStrokes.push(stroke);
        }
      } else {
        newStrokes.push(stroke);
      }
    }

    if (strokeChanged) {
      node.strokes = newStrokes;
    }
  }

  // Remove duplicate account avatar in Workspace rail
  if (node.parent && node.parent.name === 'Workspace rail') {
    if (node.name.includes('Avatar') || node.name.includes('Initials') || node.id === '8:32643') {
      node.remove();
      deletedNodes++;
      return;
    }
  }

  // Clean message bubble boxes: remove heavy enclosing background & stroke if it's an incoming message
  if (node.type === 'FRAME' && node.name.toLowerCase().includes('message') && !node.name.toLowerCase().includes('you')) {
    // Check if it has a dark fill that should be transparent
    if (node.fills && node.fills.length > 0 && node.parent && node.parent.name.toLowerCase().includes('conversation')) {
      node.fills = [];
      node.strokes = [];
      cleanedBubbles++;
    }
  }

  // Recurse children
  if ('children' in node && Array.isArray(node.children)) {
    const childrenCopy = [...node.children];
    for (const child of childrenCopy) {
      updateNodePaints(child);
    }
  }
}

async function run() {
  const targetNodes = figma.currentPage.selection.length > 0 
    ? figma.currentPage.selection 
    : figma.currentPage.children;

  for (const root of targetNodes) {
    updateNodePaints(root);
  }

  const msg = `✨ Готово: обновлено ${updatedFills} заливок, ${updatedStrokes} рамок. Устранено дублирование аккаунта.`;
  figma.notify(msg, { timeout: 4000 });
  figma.closePlugin();
}

run();
