export type NotchPanel = "calendar" | "command-center" | "prayer" | "tasks" | "ai-chat";

export const NOTCH_PANELS: readonly NotchPanel[] = [
	"calendar",
	"command-center",
	"prayer",
	"tasks",
	"ai-chat"
];

export const asNotchPanel = (value: unknown): NotchPanel | null =>
	NOTCH_PANELS.includes(value as NotchPanel) ? (value as NotchPanel) : null;

export type NotchPanelMode =
	| "music"
	| "calendar"
	| "command-center"
	| "prayer"
	| "tasks"
	| "ai-chat"
	| "translator"
	| "converter"
	| "status"
	| "shelf"
	| "wifi"
	| "bluetooth"
	| "notifications";

export interface MediaInfo {
	title: string;
	artist: string;
	is_playing: boolean;
	has_media: boolean;
	artwork?: string[];
	position_ms?: number;
	duration_ms?: number;
	seek_enabled?: boolean;
	position_updated_at?: number;
}

export interface WifiStatus {
	enabled: boolean;
	connected: boolean;
	ssid: string | null;
}

// A shelf file's preview from the backend: a picture when one can be made,
// else the opening text of a document or text file, and whether it's a folder
// (for the placeholder icon).
export interface ShelfPreview {
	thumb: string | null;
	text: string | null;
	folder: boolean;
}

export interface ShelfItem {
	id: string;
	type: "file" | "text";
	name: string;
	path?: string;
	text?: string;
	timestamp: number;
}

export interface NotchTranslationState {
	id: number;
	status: "loading" | "result";
	title: string;
	text: string;
	error: boolean;
	fontSize: number;
	timeoutSec: number;
}

export interface NotchConverterToastState {
	id: number;
	status: "completed" | "failed";
	targetFormat: string;
	targetLabel: string;
	inputs: string[];
	outputs: string[];
	error?: string;
}

// Pomodoro timer limit.
export const MAX_TIMER_SECONDS = 180 * 60;
/** Gap (CSS px) between the top screen edge and a floating notch. */
export const NOTCH_FLOAT_GAP = 8;
/** Inset (CSS px) from left/right monitor edges when aligned to a side. */
export const NOTCH_EDGE_INSET = 24;
// The shelf is a short-lived stash: one row, newest first, oldest evicted.
export const SHELF_MAX_ITEMS = 10;
