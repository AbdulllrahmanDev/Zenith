import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { hexToHsl } from "../../theme";
import { applySetting, readBool, type SettingPersistence } from "./useSettingPersistence";

export function useAppearanceSettings(persistence: Pick<SettingPersistence, "saveSetting">) {
	const { saveSetting } = persistence;

	const [cornersEnabled, setCornersEnabled] = useState(
		() => localStorage.getItem("zenith-corners-enabled") === "true"
	);
	const [notchFloating, setNotchFloating] = useState(
		() => localStorage.getItem("zenith-notch-floating") !== "false"
	);
	const [scale, setScale] = useState(() =>
		parseFloat(localStorage.getItem("zenith-scale") || "1.0")
	);
	const [themeMode, setThemeMode] = useState(
		() => localStorage.getItem("zenith-theme-mode") || "dark"
	);
	const [themeColor, setThemeColor] = useState(
		() => localStorage.getItem("zenith-theme-color") || "#007aff"
	);
	const [themeOpacity, setThemeOpacity] = useState(() => {
		const val = localStorage.getItem("zenith-theme-opacity");
		return val !== null ? parseFloat(val) : 0.8;
	});
	const [themeSaturation, setThemeSaturation] = useState(() => {
		const val = localStorage.getItem("zenith-theme-saturation");
		return val !== null ? parseFloat(val) : 0.5;
	});
	const [themeBrightness, setThemeBrightness] = useState(() => {
		const val = localStorage.getItem("zenith-theme-brightness");
		return val !== null ? parseFloat(val) : 0.15;
	});

	// Listen for system accent changes (adaptive theme)
	useEffect(() => {
		let disposed = false;
		let unlisten: (() => void) | undefined;

		listen<string>("system-accent-changed", (event) => {
			if (disposed) return;
			const mode = localStorage.getItem("zenith-theme-mode") || "dark";
			if (mode === "adaptive") {
				try {
					const hsl = hexToHsl(event.payload);
					setThemeSaturation(hsl.s / 100);
					setThemeBrightness(hsl.l / 100);
				} catch (e) {
					console.error("Failed to parse system accent color change HSL:", e);
				}
			}
		})
			.then((fn) => {
				if (disposed) fn();
				else unlisten = fn;
			})
			.catch(() => {});

		return () => {
			disposed = true;
			unlisten?.();
		};
	}, []);

	const toggleCorners = () => {
		const next = !cornersEnabled;
		setCornersEnabled(next);
		saveSetting("zenith-corners-enabled", String(next));
	};

	const toggleNotchFloating = () => {
		const next = !notchFloating;
		setNotchFloating(next);
		saveSetting("zenith-notch-floating", String(next));
	};

	const handleScaleChange = (val: number) => {
		setScale(val);
		saveSetting("zenith-scale", val.toString());
	};

	const handleThemeModeChange = async (mode: string) => {
		setThemeMode(mode);
		saveSetting("zenith-theme-mode", mode);

		if (mode === "adaptive") {
			try {
				const accentHex = await invoke<string>("get_system_accent_color");
				const hsl = hexToHsl(accentHex);
				setThemeSaturation(hsl.s / 100);
				saveSetting("zenith-theme-saturation", String(hsl.s / 100));
				setThemeBrightness(hsl.l / 100);
				saveSetting("zenith-theme-brightness", String(hsl.l / 100));
			} catch (e) {
				console.error("Failed to parse adaptive accent HSL:", e);
			}
		}
	};

	const handleThemeColorChange = (color: string) => {
		setThemeColor(color);
		saveSetting("zenith-theme-color", color);

		try {
			const hsl = hexToHsl(color);
			setThemeSaturation(hsl.s / 100);
			saveSetting("zenith-theme-saturation", String(hsl.s / 100));
			setThemeBrightness(hsl.l / 100);
			saveSetting("zenith-theme-brightness", String(hsl.l / 100));
		} catch (e) {
			console.error("Failed to parse custom color HSL:", e);
		}
	};

	const handleOpacityChange = (value: number) => {
		setThemeOpacity(value);
		saveSetting("zenith-theme-opacity", String(value));
	};

	const handleSaturationChange = (value: number) => {
		setThemeSaturation(value);
		saveSetting("zenith-theme-saturation", String(value));
	};

	const handleBrightnessChange = (value: number) => {
		setThemeBrightness(value);
		saveSetting("zenith-theme-brightness", String(value));
	};

	const applyLoaded = useCallback((getVal: (key: string) => string | null) => {
		applySetting(getVal("zenith-corners-enabled"), setCornersEnabled, readBool);
		applySetting(getVal("zenith-notch-floating"), setNotchFloating, readBool);
		applySetting(getVal("zenith-scale"), setScale, parseFloat);
		applySetting(getVal("zenith-theme-mode"), setThemeMode, (v) => v);
		applySetting(getVal("zenith-theme-color"), setThemeColor, (v) => v);
		applySetting(getVal("zenith-theme-opacity"), setThemeOpacity, parseFloat);
		applySetting(getVal("zenith-theme-saturation"), setThemeSaturation, parseFloat);
		applySetting(getVal("zenith-theme-brightness"), setThemeBrightness, parseFloat);
	}, []);

	const syncHandlers: Record<string, (value: any) => void> = {
		"zenith-corners-enabled": setCornersEnabled,
		"zenith-notch-floating": setNotchFloating,
		"zenith-scale": setScale,
		"zenith-theme-mode": setThemeMode,
		"zenith-theme-color": setThemeColor,
		"zenith-theme-opacity": setThemeOpacity,
		"zenith-theme-saturation": setThemeSaturation,
		"zenith-theme-brightness": setThemeBrightness
	};

	return {
		scale,
		handleScaleChange,
		cornersEnabled,
		toggleCorners,
		notchFloating,
		toggleNotchFloating,
		themeMode,
		handleThemeModeChange,
		themeColor,
		handleThemeColorChange,
		themeOpacity,
		handleOpacityChange,
		themeSaturation,
		handleSaturationChange,
		themeBrightness,
		handleBrightnessChange,
		applyLoaded,
		syncHandlers
	};
}
