export type OverlayMode =
	| "idle"
	| "volume"
	| "brightness"
	| "splash"
	| "updating"
	| "radial"
	| "converter";

export interface AudioSession {
	pid: number;
	name: string;
	process_path: string | null;
	volume: number;
	is_muted: boolean;
}

export interface RadialPosition {
	x: number;
	y: number;
	width?: number;
	height?: number;
}

// Mixer panel geometry. The expanded card grows with the number of apps (one
// narrow column each) up to a max, so a single app doesn't open a wide card.
// `MIXER_PANEL_PADDING` must match the horizontal padding on .volume-mixer-list.
export const MIXER_COLUMN_WIDTH = 44;
export const MIXER_COLUMN_GAP = 4;
export const MIXER_PANEL_PADDING = 8;
export const MIXER_MAX_COLUMNS = 4;
export const MIXER_EMPTY_COLUMNS = 2;

// The widest the mixer panel gets, for the overlay's window region.
export const MIXER_MAX_PANEL_WIDTH =
	MIXER_PANEL_PADDING * 2 +
	MIXER_MAX_COLUMNS * MIXER_COLUMN_WIDTH +
	(MIXER_MAX_COLUMNS - 1) * MIXER_COLUMN_GAP;

// A HUD card's size in CSS px before `zenith-scale`; the backend's edge
// hit-testing uses the same 42x196.
export const HUD_CARD_WIDTH = 42;
export const HUD_CARD_HEIGHT = 196;
