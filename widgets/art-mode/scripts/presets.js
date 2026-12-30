// Preset definitions for CLIP STUDIO PAINT and MOKO PAINT.
// Every button's shortcut can also be rebound live in the widget and saved in data/presets.json!
var Presets = (function () {
	'use strict';

	const DATA = {
		csp: {
			id: 'csp',
			name: 'CLIP STUDIO PAINT',
			short: 'CLIP STUDIO',
			tag: 'CSP',
			undo: { id: 'undo', label: 'UNDO', key: 'Ctrl+Z' },
			redo: { id: 'redo', label: 'REDO', key: 'Ctrl+Y' },
			brushDown: { id: 'brush_down', label: 'BRUSH -', key: '[' },
			brushUp: { id: 'brush_up', label: 'BRUSH +', key: ']' },
			zoomIn: { id: 'zoom_in', label: 'ZOOM +', key: 'Ctrl+=' },
			zoomOut: { id: 'zoom_out', label: 'ZOOM -', key: 'Ctrl+-' },
			fitView: { id: 'fit_view', label: 'FIT', key: 'Ctrl+0' },
			save: { id: 'save', label: 'SAVE', key: 'Ctrl+S' },
			flipH: { id: 'flip_h', label: 'FLIP H', key: 'Shift+H' },
			rotL: { id: 'rot_l', label: 'ROT -', key: '-' },
			rotR: { id: 'rot_r', label: 'ROT +', key: 'Alt+Space' },
			rotReset: { id: 'rot_reset', label: '0° RST', key: 'Alt+R' },
			mods: [
				{ id: 'mod_space', label: 'PAN', sub: 'SPACE', key: 'Space' },
				{ id: 'mod_alt', label: 'PICK', sub: 'ALT', key: 'Alt' },
				{ id: 'mod_shift', label: 'LINE', sub: 'SHIFT', key: 'Shift' },
				{ id: 'mod_ctrl', label: 'MOVE', sub: 'CTRL', key: 'Ctrl' },
			],
			tools: [
				{ id: 'pen', label: 'PEN', key: 'P', ico: 'pen' },
				{ id: 'brush', label: 'BRUSH', key: 'B', ico: 'brush' },
				{ id: 'eraser', label: 'ERASER', key: 'E', ico: 'eraser' },
				{ id: 'transp', label: 'TRANSP', key: 'C', ico: 'transp', accent: true },
				{ id: 'blend', label: 'BLEND', key: 'J', ico: 'blend' },
				{ id: 'fill', label: 'FILL', key: 'G', ico: 'fill' },
				{ id: 'lasso', label: 'SELECT', key: 'M', ico: 'lasso' },
				{ id: 'picker', label: 'PICKER', key: 'I', ico: 'picker' },
				{ id: 'move', label: 'MOVE', key: 'K', ico: 'move' },
				{ id: 'figure', label: 'SHAPE', key: 'U', ico: 'shape' },
				{ id: 'object', label: 'OBJECT', key: 'O', ico: 'object' },
				{ id: 'hand', label: 'HAND', key: 'H', ico: 'hand' },
			],
			actions: [
				{ id: 'new_layer', label: 'NEW LYR', key: 'Ctrl+Shift+N', ico: 'layer' },
				{ id: 'transform', label: 'TRANSF', key: 'Ctrl+T', ico: 'transform' },
				{ id: 'deselect', label: 'DESEL', key: 'Ctrl+D', ico: 'desel' },
				{ id: 'clear', label: 'CLEAR', key: 'Delete', ico: 'trash' },
				{ id: 'swap_col', label: 'SWAP C', key: 'X', ico: 'swap' },
				{ id: 'fit_act', label: 'FIT ALL', key: 'Ctrl+0', ico: 'fit' },
				{ id: 'merge', label: 'MERGE', key: 'Ctrl+E', ico: 'merge' },
				{ id: 'hide_ui', label: 'HIDE UI', key: 'Tab', ico: 'ui' },
				{ id: 'copy', label: 'COPY', key: 'Ctrl+C', ico: 'copy' },
				{ id: 'paste', label: 'PASTE', key: 'Ctrl+V', ico: 'paste' },
				{ id: 'invert_sel', label: 'INV SEL', key: 'Ctrl+Shift+I', ico: 'invert' },
				{ id: 'save_act', label: 'SAVE', key: 'Ctrl+S', ico: 'save' },
			],
		},
		moko: {
			id: 'moko',
			name: 'MOKO PAINT',
			short: 'MOKO PAINT',
			tag: 'MOKO',
			undo: { id: 'undo', label: 'UNDO', key: 'Ctrl+Z' },
			redo: { id: 'redo', label: 'REDO', key: 'Ctrl+Shift+Z' },
			brushDown: { id: 'brush_down', label: 'BRUSH -', key: '[' },
			brushUp: { id: 'brush_up', label: 'BRUSH +', key: ']' },
			zoomIn: { id: 'zoom_in', label: 'ZOOM +', key: 'Ctrl+=' },
			zoomOut: { id: 'zoom_out', label: 'ZOOM -', key: 'Ctrl+-' },
			fitView: { id: 'fit_view', label: 'FIT', key: 'Ctrl+0' },
			save: { id: 'save', label: 'SAVE', key: 'Ctrl+S' },
			flipH: { id: 'flip_h', label: 'FLIP H', key: 'F' },
			rotL: { id: 'rot_l', label: 'ROTATE', key: 'R' },
			rotR: { id: 'rot_r', label: 'ZOOM', key: 'Z' },
			rotReset: { id: 'rot_reset', label: 'FIT 0°', key: 'Ctrl+0' },
			mods: [
				{ id: 'mod_space', label: 'PAN', sub: 'SPACE', key: 'Space' },
				{ id: 'mod_alt', label: 'PICK', sub: 'ALT', key: 'Alt' },
				{ id: 'mod_shift', label: 'SNAP', sub: 'SHIFT', key: 'Shift' },
				{ id: 'mod_e', label: 'ERASE', sub: 'HOLD E', key: 'E' },
			],
			tools: [
				{ id: 'brush', label: 'BRUSH', key: 'B', ico: 'brush', accent: true },
				{ id: 'eraser', label: 'ERASER', key: 'E', ico: 'eraser' },
				{ id: 'smudge', label: 'SMUDGE', key: 'S', ico: 'blend' },
				{ id: 'picker', label: 'PICKER', key: 'I', ico: 'picker' },
				{ id: 'lasso', label: 'LASSO', key: 'L', ico: 'lasso' },
				{ id: 'marquee', label: 'SELECT', key: 'M', ico: 'shape' },
				{ id: 'fill', label: 'FILL', key: 'G', ico: 'fill' },
				{ id: 'move', label: 'MOVE', key: 'V', ico: 'move' },
				{ id: 'hand', label: 'HAND', key: 'H', ico: 'hand' },
				{ id: 'zoom', label: 'ZOOM', key: 'Z', ico: 'fit' },
				{ id: 'rotate', label: 'ROTATE', key: 'R', ico: 'rot' },
				{ id: 'flip_tool', label: 'FLIP H', key: 'F', ico: 'flip', accent: true },
			],
			actions: [
				{ id: 'new_layer', label: 'NEW LYR', key: 'Ctrl+Shift+N', ico: 'layer' },
				{ id: 'dup_layer', label: 'DUP LYR', key: 'Ctrl+J', ico: 'copy' },
				{ id: 'transform', label: 'TRANSF', key: 'Ctrl+T', ico: 'transform' },
				{ id: 'deselect', label: 'DESEL', key: 'Ctrl+D', ico: 'desel' },
				{ id: 'clear', label: 'CLEAR', key: 'Delete', ico: 'trash' },
				{ id: 'swap_col', label: 'SWAP C', key: 'X', ico: 'swap' },
				{ id: 'merge', label: 'MERGE', key: 'Ctrl+E', ico: 'merge' },
				{ id: 'hide_ui', label: 'HIDE UI', key: 'Tab', ico: 'ui' },
				{ id: 'copy', label: 'COPY', key: 'Ctrl+C', ico: 'copy' },
				{ id: 'paste', label: 'PASTE', key: 'Ctrl+V', ico: 'paste' },
				{ id: 'fit_act', label: 'FIT ALL', key: 'Ctrl+0', ico: 'fit' },
				{ id: 'save_act', label: 'SAVE', key: 'Ctrl+S', ico: 'save' },
			],
		},
	};

	function get(id) { return DATA[id] || DATA.csp; }

	function resolveKey(presetId, actionId, defaultKey, overrides) {
		if (overrides && overrides[presetId] && overrides[presetId][actionId]) {
			return overrides[presetId][actionId];
		}
		return defaultKey;
	}

	return { get, resolveKey };
})();
