export const PANEL_MINIMUM_HEIGHT = 100;
export const EDITOR_MINIMUM_HEIGHT = 100;
export const PANEL_HEIGHT_KEYBOARD_STEP = 10;

export function panelHeightLimits(heightOfEditorAndPanel) {
	return {
		minimum: PANEL_MINIMUM_HEIGHT,
		maximum: Math.max(PANEL_MINIMUM_HEIGHT, heightOfEditorAndPanel - EDITOR_MINIMUM_HEIGHT),
	};
}

export function clampedPanelHeight(height, limits) {
	return Math.min(limits.maximum, Math.max(limits.minimum, height));
}

export function panelHeightAfterKey(key, height, limits) {
	switch (key) {
		case 'ArrowUp':
			return clampedPanelHeight(height + PANEL_HEIGHT_KEYBOARD_STEP, limits);
		case 'ArrowDown':
			return clampedPanelHeight(height - PANEL_HEIGHT_KEYBOARD_STEP, limits);
		case 'Home':
			return limits.minimum;
		case 'End':
			return limits.maximum;
	}
	return null;
}
