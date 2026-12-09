import { DEFAULT_ENABLED_FOLDERS } from "../dockExtras";
import { DEFAULT_WHEEL_CONFIG, DEFAULT_WORKSPACES } from "../radial/types";

export interface SettingDef<T> {
	readonly defaultValue: T;
	parse(raw: string | null | undefined): T;
	serialize(value: T): string;
}

function boolSetting(defaultValue: boolean): SettingDef<boolean> {
	return {
		defaultValue,
		parse: (raw) => (defaultValue ? raw !== "false" : raw === "true"),
		serialize: (value) => String(value)
	};
}

function numSetting(
	defaultValue: number,
	opts?: { int?: boolean; min?: number; max?: number }
): SettingDef<number> {
	return {
		defaultValue,
		parse: (raw) => {
			if (raw === null || raw === undefined || raw.trim() === "") return defaultValue;
			const parsed = opts?.int ? parseInt(raw, 10) : Number(raw);
			if (!Number.isFinite(parsed)) return defaultValue;
			let val = parsed;
			if (opts?.min !== undefined && val < opts.min) val = opts.min;
			if (opts?.max !== undefined && val > opts.max) val = opts.max;
			return val;
		},
		serialize: (value) => String(value)
	};
}

function strSetting(defaultValue: string): SettingDef<string> {
	return {
		defaultValue,
		parse: (raw) => (raw === null || raw === undefined ? defaultValue : raw),
		serialize: (value) => value
	};
}

function enumSetting<const T extends readonly string[]>(
	values: T,
	defaultValue: T[number],
	aliases?: Record<string, T[number]>
): SettingDef<T[number]> {
	return {
		defaultValue,
		parse: (raw) => {
			if (raw === null || raw === undefined) return defaultValue;
			const mapped = aliases?.[raw] ?? raw;
			return (values as readonly string[]).includes(mapped) ? (mapped as T[number]) : defaultValue;
		},
		serialize: (value) => value
	};
}

export const SETTINGS_SCHEMA = {
	// General / Display
	"zenith-scale": numSetting(1.0, { min: 0.5, max: 2.0 }),
	"zenith-corners-enabled": boolSetting(false),
	"zenith-notch-enabled": boolSetting(true),
	"zenith-notch-fixed-wings": boolSetting(false),
	"zenith-notch-wing-active-app": boolSetting(true),
	"zenith-notch-wing-window-controls": boolSetting(true),
	"zenith-notch-wing-status": boolSetting(true),
	"zenith-notch-floating": boolSetting(true),
	"zenith-notch-nav-position": enumSetting(
		["integrated", "right", "left", "off"] as const,
		"integrated",
		{ bottom: "integrated" }
	),
	"zenith-show-update-indicator": boolSetting(true),
	"zenith-time-format-24h": boolSetting(false),
	"zenith-low-battery-threshold": numSetting(20, { int: true, min: 5, max: 50 }),
	"zenith-notifications-muted-apps": strSetting("[]"),

	// Overlays / Side HUDs
	"zenith-overlays-work-mode": boolSetting(false),
	"zenith-overlays-cycle-key": enumSetting(["alt", "tab", "shift", "space", "off"] as const, "alt"),
	"zenith-volume-overlay-enabled": boolSetting(true),
	"zenith-volume-overlay-side": enumSetting(["left", "right"] as const, "left"),
	"zenith-volume-edge-enabled": boolSetting(true),
	"zenith-brightness-overlay-enabled": boolSetting(true),
	"zenith-brightness-overlay-side": enumSetting(["left", "right"] as const, "right"),
	"zenith-brightness-edge-enabled": boolSetting(true),
	"zenith-keyboard-overlay-enabled": boolSetting(true),
	"zenith-keyboard-overlay-side": enumSetting(["left", "right"] as const, "right"),
	"zenith-mic-overlay-enabled": boolSetting(true),
	"zenith-mic-overlay-side": enumSetting(["left", "right"] as const, "left"),
	"zenith-warmth-overlay-enabled": boolSetting(true),
	"zenith-warmth-overlay-side": enumSetting(["left", "right"] as const, "right"),

	// Dock
	"zenith-dock-enabled": boolSetting(false),
	"zenith-dock-mode": enumSetting(["fixed", "smart", "peek"] as const, "smart", {
		"auto-hide": "smart"
	}),
	"zenith-dock-position": enumSetting(["bottom", "left", "right"] as const, "bottom"),
	"zenith-dock-preview-enabled": boolSetting(true),
	"zenith-dock-icon-only": boolSetting(false),
	"zenith-dock-separator-enabled": boolSetting(true),
	"zenith-dock-adaptive": boolSetting(false),
	"zenith-dock-fixed-wings": boolSetting(false),
	"zenith-dock-wing-tray": boolSetting(true),
	"zenith-dock-wing-media": boolSetting(true),
	"zenith-dock-full-width": boolSetting(false),
	"zenith-dock-scale": numSetting(1.0, { min: 0.75, max: 1.5 }),
	"zenith-dock-icon-size": numSetting(36, { min: 24, max: 48 }),
	"zenith-dock-floating": boolSetting(false),
	"zenith-dock-bottom-offset": numSetting(12, { int: true, min: 0, max: 48 }),
	"zenith-dock-stacks-enabled": boolSetting(true),
	"zenith-dock-drag-drop-open": boolSetting(true),
	"zenith-dock-window-actions": boolSetting(true),
	"zenith-dock-stacks": strSetting("[]"),
	"zenith-dock-spacers": strSetting("[]"),
	"zenith-dock-isolation": boolSetting(false),
	"zenith-dock-task-view": boolSetting(false),
	"zenith-start-icon": strSetting("default"),
	"zenith-dock-extras-position": strSetting("off"),
	"zenith-dock-extras-drives": boolSetting(true),
	"zenith-dock-extras-recycle-bin": boolSetting(true),
	"zenith-dock-extras-hidden-drives": strSetting(""),
	"zenith-dock-extras-folders": strSetting(DEFAULT_ENABLED_FOLDERS),
	"zenith-dock-extras-custom-folders": strSetting("[]"),

	// Mouse Radial Wheel
	"zenith-mouse-radial-enabled": boolSetting(true),
	"zenith-mouse-trigger-mode": enumSetting(["hold", "click"] as const, "hold"),
	"zenith-mouse-placement": enumSetting(["cursor", "center"] as const, "cursor"),
	"zenith-mouse-selection-mode": enumSetting(["area", "cursor"] as const, "area"),
	"zenith-mouse-area-wedges": boolSetting(true),
	"zenith-mouse-instant-activate": enumSetting(["off", "dwell"] as const, "off"),
	"zenith-mouse-instant-dwell-ms": numSetting(220, { int: true }),
	"zenith-mouse-instant-sensitivity": enumSetting(["low", "medium", "high"] as const, "medium"),
	"zenith-mouse-number-launch": boolSetting(true),
	"zenith-mouse-number-labels": boolSetting(true),
	"zenith-mouse-workspace-peek": boolSetting(true),
	"zenith-mouse-workspace-peek-style": enumSetting(["fan", "ring"] as const, "fan"),
	"zenith-mouse-workspace-peek-delay-ms": numSetting(220, { int: true }),
	"zenith-mouse-sound-enabled": boolSetting(true),
	"zenith-mouse-sound-volume": numSetting(70, { int: true, min: 0, max: 100 }),
	"zenith-mouse-workspaces": strSetting(JSON.stringify(DEFAULT_WORKSPACES)),
	"zenith-mouse-active-workspace": strSetting("main"),
	"zenith-mouse-menu-radius": numSetting(DEFAULT_WHEEL_CONFIG.menuRadius, { int: true }),
	"zenith-mouse-icon-size": numSetting(DEFAULT_WHEEL_CONFIG.iconSize, { int: true }),
	"zenith-mouse-app-spacing": numSetting(DEFAULT_WHEEL_CONFIG.appSpacing, { int: true }),
	"zenith-mouse-backdrop-opacity": numSetting(DEFAULT_WHEEL_CONFIG.backdropOpacity),
	"zenith-mouse-hover-color": strSetting(DEFAULT_WHEEL_CONFIG.hoverColor),
	"zenith-mouse-activation-threshold": numSetting(DEFAULT_WHEEL_CONFIG.activationThreshold, {
		int: true
	}),
	"zenith-mouse-show-labels": boolSetting(true),
	"zenith-mouse-always-show-labels": boolSetting(false),
	"zenith-mouse-show-workspace-pill": boolSetting(true),
	"zenith-mouse-open-sound": strSetting(DEFAULT_WHEEL_CONFIG.openSoundId),
	"zenith-mouse-hover-sound": strSetting(DEFAULT_WHEEL_CONFIG.hoverSoundId),

	// Converter
	"zenith-converter-enabled": boolSetting(true),
	"zenith-converter-trigger-key": enumSetting(["ctrl", "alt", "shift", "right-drag"] as const, "ctrl"),
	"zenith-converter-flip-key": enumSetting(
		["trigger", "tab", "space", "ctrl", "alt", "shift", "right-click", "off"] as const,
		"trigger"
	),
	"zenith-converter-browser-drag": boolSetting(true),
	"zenith-converter-output-mode": enumSetting(["next-to-source", "folder"] as const, "next-to-source"),
	"zenith-converter-output-folder": strSetting(""),

	// Clipboard & Online Share
	"zenith-clipboard-enabled": boolSetting(true),
	"zenith-clipboard-max-items": strSetting("40"),
	"zenith-clipboard-save-images": boolSetting(true),
	"zenith-clipboard-ignore-passwords": boolSetting(true),
	"zenith-clipboard-clear-on-exit": boolSetting(false),
	"zenith-share-provider": strSetting("tunnel"),
	"zenith-share-temp-expiry": strSetting("24h"),
	"zenith-share-custom-url": strSetting(""),
	"zenith-share-custom-field": strSetting("file"),
	"zenith-share-custom-headers": strSetting(""),
	"zenith-share-custom-json-path": strSetting(""),
	"zenith-share-auto-copy": boolSetting(true),

	// Automations & Local AI Model
	"zenith-automations-enabled": boolSetting(true),
	"zenith-translator-local-model-id": strSetting("qwen2.5-1.5b-instruct-q4_k_m")
} as const satisfies Record<string, SettingDef<any>>;

export type SettingKey = keyof typeof SETTINGS_SCHEMA;
export type SettingValue<K extends SettingKey> = ReturnType<(typeof SETTINGS_SCHEMA)[K]["parse"]>;

export function parseSetting<K extends SettingKey>(
	key: K,
	raw: string | null | undefined
): SettingValue<K> {
	return SETTINGS_SCHEMA[key].parse(raw) as SettingValue<K>;
}

export function serializeSetting<K extends SettingKey>(key: K, value: SettingValue<K>): string {
	return (SETTINGS_SCHEMA[key] as SettingDef<SettingValue<K>>).serialize(value);
}
