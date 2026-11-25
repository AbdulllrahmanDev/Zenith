import { useCallback, useEffect, useRef, useState } from "react";
import { emit } from "@tauri-apps/api/event";
import type { DisplayInfo } from "../../dockApps";
import type { WidgetConfig } from "../types";
import { applySetting, readBool, type SettingPersistence } from "./useSettingPersistence";

export function useNotchSettingsState(
	persistence: Pick<SettingPersistence, "saveSetting" | "saveSettingDebounced" | "saveLocation">,
	displays: DisplayInfo[]
) {
	const { saveSetting, saveSettingDebounced, saveLocation } = persistence;

	const [weatherEnabled, setWeatherEnabled] = useState(true);
	const [calendarEnabled, setCalendarEnabled] = useState(true);
	const [prayerEnabled, setPrayerEnabled] = useState(
		() => localStorage.getItem("zenith-prayer-enabled") !== "false"
	);
	const [prayerCity, setPrayerCity] = useState(
		() => localStorage.getItem("zenith-prayer-city") || ""
	);
	const [prayerCountry, setPrayerCountry] = useState(
		() => localStorage.getItem("zenith-prayer-country") || ""
	);
	const [prayerLocationMode, setPrayerLocationMode] = useState<"auto" | "manual">(
		() => (localStorage.getItem("zenith-prayer-location-mode") === "manual" ? "manual" : "auto")
	);
	const [prayerMethod, setPrayerMethod] = useState(
		() => localStorage.getItem("zenith-prayer-method") || "5"
	);
	const [prayerTimeOffset, setPrayerTimeOffset] = useState(
		() => localStorage.getItem("zenith-prayer-time-offset") || "0"
	);
	const [prayerAlertType, setPrayerAlertType] = useState(
		() => localStorage.getItem("zenith-prayer-alert-type") || "sound_notification"
	);
	const [prayerPreAlert, setPrayerPreAlert] = useState(
		() => localStorage.getItem("zenith-prayer-pre-alert") !== "false"
	);
	const [prayerNotchPopup, setPrayerNotchPopup] = useState(
		() => localStorage.getItem("zenith-prayer-notch-popup") !== "false"
	);
	const [prayerLat, setPrayerLat] = useState<string>(
		() => localStorage.getItem("zenith-prayer-lat") || localStorage.getItem("bloom-prayer-lat") || ""
	);
	const [prayerLon, setPrayerLon] = useState<string>(
		() => localStorage.getItem("zenith-prayer-lon") || localStorage.getItem("bloom-prayer-lon") || ""
	);
	const [notificationsEnabled, setNotificationsEnabled] = useState(
		() => localStorage.getItem("zenith-notifications-enabled") !== "false"
	);
	const [notificationsSilent, setNotificationsSilent] = useState(
		() => localStorage.getItem("zenith-notifications-silent") === "true"
	);
	const [notificationsNotchEnabled, setNotificationsNotchEnabled] = useState(
		() => localStorage.getItem("zenith-notifications-notch-enabled") !== "false"
	);
	const [timerSoundEnabled, setTimerSoundEnabled] = useState(
		() => localStorage.getItem("zenith-timer-sound-enabled") !== "false"
	);
	const [musicModeEnabled, setMusicModeEnabled] = useState(true);
	const [notchRememberPanel, setNotchRememberPanel] = useState(
		() =>
			(localStorage.getItem("zenith-notch-remember-panel") ??
				localStorage.getItem("zenith-notch-click-to-open")) !== "false"
	);
	const [notchDefaultPanel, setNotchDefaultPanel] = useState<
		"calendar" | "command-center" | "prayer" | "tasks" | "ai-chat"
	>(() => {
		const s = localStorage.getItem("zenith-notch-default-panel");
		if (s === "command-center" || s === "prayer" || s === "tasks" || s === "ai-chat") return s;
		return "calendar";
	});
	const [musicCompactNotch, setMusicCompactNotch] = useState(true);
	const [shelfPersist, setShelfPersist] = useState(
		() => localStorage.getItem("zenith-shelf-persist") === "true"
	);
	const [mediaAmbienceEnabled, setMediaAmbienceEnabled] = useState(true);
	const [mediaCompactGlowEnabled, setMediaCompactGlowEnabled] = useState(true);
	const [mediaLayout, setMediaLayout] = useState<"classic" | "compact">(
		() => (localStorage.getItem("zenith-media-layout") as "classic" | "compact") || "classic"
	);
	const [tempUnitFahrenheit, setTempUnitFahrenheit] = useState(false);
	const [cityName, setCityNameState] = useState("");
	const userTypedCityRef = useRef(false);
	const setCityName = (name: string) => {
		userTypedCityRef.current = true;
		setCityNameState(name);
	};
	const [citySearchResults, setCitySearchResults] = useState<
		Array<{ name: string; country: string; latitude: number; longitude: number }>
	>([]);
	const [showCityDropdown, setShowCityDropdown] = useState(false);
	const [statusWidgets, setStatusWidgets] = useState<WidgetConfig>({
		left: ["weather"],
		right: ["battery"]
	});
	const [notchMode, setNotchMode] = useState("fixed");
	const [notchEdgeDelay, setNotchEdgeDelay] = useState(() => {
		const val = localStorage.getItem("zenith-notch-edge-delay");
		return val !== null ? parseInt(val) : 200;
	});
	const [notchWorkDelay, setNotchWorkDelay] = useState(() => {
		const val = localStorage.getItem("zenith-notch-work-delay");
		if (val && val.trim().toLowerCase() === "never") return "never";
		const parsed = val !== null ? parseInt(val, 10) : 0;
		return Number.isFinite(parsed) ? String(Math.min(5000, Math.max(0, parsed))) : "0";
	});
	const [notchWorkLastDelayMs, setNotchWorkLastDelayMs] = useState(() => {
		const val = localStorage.getItem("zenith-notch-work-delay");
		const parsed = val !== null ? parseInt(val, 10) : 0;
		return Number.isFinite(parsed) ? Math.min(5000, Math.max(0, parsed)) : 0;
	});
	const [notchPosition, setNotchPosition] = useState<"left" | "center" | "right">(() => {
		const val = localStorage.getItem("zenith-notch-position");
		return val === "left" || val === "right" ? val : "center";
	});
	const [notchDisplay, setNotchDisplay] = useState(
		() => localStorage.getItem("zenith-notch-display") || "primary"
	);

	// City search debounce
	useEffect(() => {
		if (!userTypedCityRef.current) {
			return;
		}
		if (cityName.trim().length < 2) {
			setCitySearchResults([]);
			setShowCityDropdown(false);
			return;
		}

		const controller = new AbortController();
		const timeout = setTimeout(async () => {
			try {
				const res = await fetch(
					`https://geocoding-api.open-meteo.com/v1/search?name=${encodeURIComponent(cityName)}&count=5&language=en&format=json`,
					{ signal: controller.signal }
				);
				if (!res.ok) {
					setCitySearchResults([]);
					return;
				}
				const data = await res.json();
				if (controller.signal.aborted) return;
				if (data.results && data.results.length > 0) {
					setCitySearchResults(
						data.results.map((r: any) => ({
							name: r.name,
							country: r.country || "",
							latitude: r.latitude,
							longitude: r.longitude
						}))
					);
					setShowCityDropdown(true);
				} else {
					setCitySearchResults([]);
				}
			} catch (err) {
				if ((err as { name?: string })?.name !== "AbortError") {
					setCitySearchResults([]);
				}
			}
		}, 300);

		return () => {
			clearTimeout(timeout);
			controller.abort();
		};
	}, [cityName]);

	const toggleWeather = () => {
		const next = !weatherEnabled;
		setWeatherEnabled(next);
		saveSetting("zenith-weather-enabled", String(next));
	};

	const toggleCalendar = () => {
		const next = !calendarEnabled;
		setCalendarEnabled(next);
		saveSetting("zenith-calendar-enabled", String(next));
	};

	const togglePrayer = () => {
		const next = !prayerEnabled;
		setPrayerEnabled(next);
		saveSetting("zenith-prayer-enabled", String(next));
	};

	const setPrayerCityValue = (val: string) => {
		setPrayerCity(val);
		saveSetting("zenith-prayer-city", val);
	};

	const setPrayerCountryValue = (val: string) => {
		setPrayerCountry(val);
		saveSetting("zenith-prayer-country", val);
	};

	const setPrayerLocationModeValue = (val: "auto" | "manual") => {
		setPrayerLocationMode(val);
		saveSetting("zenith-prayer-location-mode", val);
	};

	const setPrayerMethodValue = (val: string) => {
		setPrayerMethod(val);
		saveSetting("zenith-prayer-method", val);
	};

	const setPrayerTimeOffsetValue = (val: string) => {
		setPrayerTimeOffset(val);
		saveSetting("zenith-prayer-time-offset", val);
	};

	const setPrayerAlertTypeValue = (val: string) => {
		setPrayerAlertType(val);
		saveSetting("zenith-prayer-alert-type", val);
	};

	const togglePrayerPreAlert = () => {
		const next = !prayerPreAlert;
		setPrayerPreAlert(next);
		saveSetting("zenith-prayer-pre-alert", String(next));
	};

	const togglePrayerNotchPopup = () => {
		const next = !prayerNotchPopup;
		setPrayerNotchPopup(next);
		saveSetting("zenith-prayer-notch-popup", String(next));
	};

	const setPrayerCoordsValue = (lat: string, lon: string, city?: string, country?: string) => {
		setPrayerLat(lat);
		setPrayerLon(lon);
		saveSetting("zenith-prayer-lat", lat);
		saveSetting("zenith-prayer-lon", lon);
		if (city !== undefined && city.trim()) {
			setPrayerCity(city);
			saveSetting("zenith-prayer-city", city);
		}
		if (country !== undefined && country.trim()) {
			setPrayerCountry(country);
			saveSetting("zenith-prayer-country", country);
		}
	};

	const toggleNotifications = () => {
		const next = !notificationsEnabled;
		setNotificationsEnabled(next);
		saveSetting("zenith-notifications-enabled", String(next));
	};

	const toggleNotificationsSilent = () => {
		const next = !notificationsSilent;
		setNotificationsSilent(next);
		saveSetting("zenith-notifications-silent", String(next));
	};

	const toggleNotificationsNotch = () => {
		const next = !notificationsNotchEnabled;
		setNotificationsNotchEnabled(next);
		saveSetting("zenith-notifications-notch-enabled", String(next));
	};

	const toggleTimerSound = () => {
		const next = !timerSoundEnabled;
		setTimerSoundEnabled(next);
		saveSetting("zenith-timer-sound-enabled", String(next));
	};

	const toggleMusicMode = () => {
		const next = !musicModeEnabled;
		setMusicModeEnabled(next);
		saveSetting("zenith-music-mode-enabled", String(next));
	};

	const toggleNotchRememberPanel = () => {
		const next = !notchRememberPanel;
		setNotchRememberPanel(next);
		saveSetting("zenith-notch-remember-panel", String(next));
	};

	const changeNotchDefaultPanel = (
		panel: "calendar" | "command-center" | "prayer" | "tasks" | "ai-chat"
	) => {
		setNotchDefaultPanel(panel);
		saveSetting("zenith-notch-default-panel", panel);
	};

	const toggleMusicCompactNotch = () => {
		const next = !musicCompactNotch;
		setMusicCompactNotch(next);
		saveSetting("zenith-music-compact-notch", String(next));
	};

	const toggleShelfPersist = () => {
		const next = !shelfPersist;
		setShelfPersist(next);
		saveSetting("zenith-shelf-persist", String(next));
	};

	const toggleMediaLayout = (layout: "classic" | "compact") => {
		setMediaLayout(layout);
		saveSetting("zenith-media-layout", layout);
	};

	const toggleAmbience = () => {
		const next = !mediaAmbienceEnabled;
		setMediaAmbienceEnabled(next);
		saveSetting("zenith-media-ambience-enabled", String(next));
	};

	const toggleCompactGlow = () => {
		const next = !mediaCompactGlowEnabled;
		setMediaCompactGlowEnabled(next);
		saveSetting("zenith-media-compact-glow-enabled", String(next));
	};

	const toggleTempUnit = () => {
		const next = !tempUnitFahrenheit;
		setTempUnitFahrenheit(next);
		saveSetting("zenith-temp-unit", next ? "fahrenheit" : "celsius");
	};

	const setNotchModeValue = (newMode: string) => {
		setNotchMode(newMode);
		saveSetting("zenith-notch-mode", newMode);
	};

	const setNotchDisplayValue = (val: string) => {
		const target = displays.length <= 1 ? "primary" : val;
		setNotchDisplay(target);
		saveSetting("zenith-notch-display", target);
	};

	const handleNotchEdgeDelayChange = (val: number) => {
		setNotchEdgeDelay(val);
		saveSetting("zenith-notch-edge-delay", val.toString());
	};

	const toggleNotchWorkNever = () => {
		if (notchWorkDelay === "never") {
			const next = String(notchWorkLastDelayMs);
			setNotchWorkDelay(next);
			saveSetting("zenith-notch-work-delay", next);
		} else {
			setNotchWorkDelay("never");
			saveSetting("zenith-notch-work-delay", "never");
		}
	};

	const handleNotchWorkDelayChange = (ms: number) => {
		const clamped = Math.min(5000, Math.max(0, Math.round(ms)));
		setNotchWorkLastDelayMs(clamped);
		const next = String(clamped);
		setNotchWorkDelay(next);
		saveSettingDebounced("zenith-notch-work-delay", next);
	};

	const setNotchPositionValue = (pos: "left" | "center" | "right") => {
		setNotchPosition(pos);
		saveSetting("zenith-notch-position", pos);
	};

	const handleWidgetsChange = (config: WidgetConfig) => {
		setStatusWidgets(config);
		saveSetting("zenith-status-widgets", JSON.stringify(config));
	};

	const selectCity = async (city: {
		name: string;
		country: string;
		latitude: number;
		longitude: number;
	}) => {
		userTypedCityRef.current = false;
		setCityNameState(city.name);
		setShowCityDropdown(false);
		setCitySearchResults([]);
		const saved =
			(await saveLocation("zenith-weather-lat", city.latitude.toString())) &&
			(await saveLocation("zenith-weather-lon", city.longitude.toString())) &&
			(await saveSetting("zenith-weather-city", city.name));
		if (saved) emit("weather-refresh", { lat: city.latitude, lon: city.longitude });
	};

	const handleCityClear = async () => {
		userTypedCityRef.current = false;
		setCityNameState("");
		setShowCityDropdown(false);
		setCitySearchResults([]);
		const saved =
			(await saveLocation("zenith-weather-lat", null)) &&
			(await saveLocation("zenith-weather-lon", null)) &&
			(await saveSetting("zenith-weather-city", null));
		if (saved) emit("weather-refresh", true);
	};

	const applyLoaded = useCallback((getVal: (key: string) => string | null) => {
		applySetting(getVal("zenith-weather-enabled"), setWeatherEnabled, readBool);
		applySetting(getVal("zenith-calendar-enabled"), setCalendarEnabled, readBool);
		applySetting(getVal("zenith-timer-sound-enabled"), setTimerSoundEnabled, readBool);
		applySetting(getVal("zenith-music-mode-enabled"), setMusicModeEnabled, readBool);
		applySetting(
			getVal("zenith-notch-remember-panel") ?? getVal("zenith-notch-click-to-open"),
			setNotchRememberPanel,
			readBool
		);
		applySetting(getVal("zenith-notch-default-panel"), setNotchDefaultPanel, (v) =>
			v === "command-center" || v === "prayer" || v === "tasks" || v === "ai-chat"
				? v
				: "calendar"
		);
		applySetting(getVal("zenith-music-compact-notch"), setMusicCompactNotch, readBool);
		applySetting(getVal("zenith-shelf-persist"), setShelfPersist, readBool);
		applySetting(getVal("zenith-media-ambience-enabled"), setMediaAmbienceEnabled, readBool);
		applySetting(getVal("zenith-media-compact-glow-enabled"), setMediaCompactGlowEnabled, readBool);
		applySetting(getVal("zenith-temp-unit"), setTempUnitFahrenheit, (v) => v === "fahrenheit");
		applySetting(getVal("zenith-notch-mode"), setNotchMode, (v) => (v === "auto-hide" ? "smart" : v));
		applySetting(getVal("zenith-notch-edge-delay"), setNotchEdgeDelay, parseInt);
		const rawWorkDelay = getVal("zenith-notch-work-delay");
		if (typeof rawWorkDelay === "string") {
			if (rawWorkDelay.trim().toLowerCase() === "never") {
				setNotchWorkDelay("never");
			} else {
				const parsed = parseInt(rawWorkDelay, 10);
				const clamped = Number.isFinite(parsed) ? Math.min(5000, Math.max(0, parsed)) : 0;
				setNotchWorkLastDelayMs(clamped);
				setNotchWorkDelay(String(clamped));
			}
		}
		applySetting(getVal("zenith-notch-position"), setNotchPosition, (v) =>
			v === "left" || v === "right" ? v : "center"
		);
		applySetting(getVal("zenith-notch-display"), setNotchDisplay, (v) => v);

		const savedCity = getVal("zenith-weather-city");
		if (savedCity) setCityNameState(savedCity);

		applySetting(getVal("zenith-prayer-enabled"), setPrayerEnabled, readBool);
		applySetting(getVal("zenith-prayer-city"), setPrayerCity, (v) => v);
		applySetting(getVal("zenith-prayer-country"), setPrayerCountry, (v) => v);
		applySetting(getVal("zenith-prayer-location-mode"), setPrayerLocationMode, (v) =>
			v === "manual" ? "manual" : "auto"
		);
		applySetting(getVal("zenith-prayer-method"), setPrayerMethod, (v) => v);
		applySetting(getVal("zenith-prayer-time-offset"), setPrayerTimeOffset, (v) => v);
		applySetting(getVal("zenith-prayer-alert-type"), setPrayerAlertType, (v) => v);
		applySetting(getVal("zenith-prayer-pre-alert"), setPrayerPreAlert, readBool);
		applySetting(getVal("zenith-prayer-notch-popup"), setPrayerNotchPopup, readBool);
		applySetting(getVal("zenith-prayer-lat"), setPrayerLat, (v) => v);
		applySetting(getVal("zenith-prayer-lon"), setPrayerLon, (v) => v);
		applySetting(getVal("zenith-notifications-enabled"), setNotificationsEnabled, readBool);
		applySetting(getVal("zenith-notifications-silent"), setNotificationsSilent, readBool);
		applySetting(
			getVal("zenith-notifications-notch-enabled"),
			setNotificationsNotchEnabled,
			readBool
		);

		const widgetsVal = getVal("zenith-status-widgets");
		if (widgetsVal) {
			try {
				const parsed = JSON.parse(widgetsVal);
				if (parsed && Array.isArray(parsed.left) && Array.isArray(parsed.right)) {
					setStatusWidgets(parsed);
				}
			} catch {}
		}
	}, []);

	const syncHandlers: Record<string, (value: any) => void> = {
		"zenith-notch-display": setNotchDisplay,
		"zenith-notch-mode": setNotchMode,
		"zenith-notch-edge-delay": setNotchEdgeDelay,
		"zenith-notch-work-delay": (v: unknown) => {
			if (typeof v === "string" && v.trim().toLowerCase() === "never") {
				setNotchWorkDelay("never");
				return;
			}
			const parsed = typeof v === "number" ? v : parseInt(String(v), 10);
			const clamped = Number.isFinite(parsed)
				? Math.min(5000, Math.max(500, Math.round(parsed)))
				: 2000;
			setNotchWorkLastDelayMs(clamped);
			setNotchWorkDelay(String(clamped));
		},
		"zenith-notch-position": (v: unknown) =>
			setNotchPosition(v === "left" || v === "right" ? v : "center"),
		"zenith-weather-enabled": setWeatherEnabled,
		"zenith-calendar-enabled": setCalendarEnabled,
		"zenith-prayer-enabled": setPrayerEnabled,
		"zenith-prayer-city": setPrayerCity,
		"zenith-prayer-country": setPrayerCountry,
		"zenith-prayer-location-mode": (v: unknown) =>
			setPrayerLocationMode(v === "manual" ? "manual" : "auto"),
		"zenith-prayer-method": setPrayerMethod,
		"zenith-prayer-time-offset": setPrayerTimeOffset,
		"zenith-prayer-alert-type": setPrayerAlertType,
		"zenith-prayer-pre-alert": setPrayerPreAlert,
		"zenith-prayer-notch-popup": setPrayerNotchPopup,
		"zenith-prayer-lat": setPrayerLat,
		"zenith-prayer-lon": setPrayerLon,
		"zenith-notifications-enabled": setNotificationsEnabled,
		"zenith-notifications-silent": setNotificationsSilent,
		"zenith-notifications-notch-enabled": setNotificationsNotchEnabled,
		"zenith-timer-sound-enabled": setTimerSoundEnabled,
		"zenith-music-mode-enabled": setMusicModeEnabled,
		"zenith-notch-remember-panel": setNotchRememberPanel,
		"zenith-notch-default-panel": (v: unknown) =>
			setNotchDefaultPanel(
				v === "command-center" || v === "prayer" || v === "tasks" || v === "ai-chat"
					? (v as "command-center" | "prayer" | "tasks" | "ai-chat")
					: "calendar"
			),
		"zenith-music-compact-notch": setMusicCompactNotch,
		"zenith-media-ambience-enabled": setMediaAmbienceEnabled,
		"zenith-media-compact-glow-enabled": setMediaCompactGlowEnabled,
		"zenith-media-layout": setMediaLayout,
		"zenith-temp-unit": (v) => setTempUnitFahrenheit(v === "fahrenheit"),
		"zenith-weather-city": (v) => setCityNameState(v ? String(v) : ""),
		"zenith-shelf-persist": setShelfPersist,
		"zenith-status-widgets": setStatusWidgets
	};

	return {
		notchMode,
		setNotchModeValue,
		notchEdgeDelay,
		handleNotchEdgeDelayChange,
		notchWorkDelay,
		toggleNotchWorkNever,
		handleNotchWorkDelayChange,
		notchPosition,
		setNotchPositionValue,
		notchDisplay,
		setNotchDisplay,
		setNotchDisplayValue,
		calendarEnabled,
		toggleCalendar,
		prayerEnabled,
		togglePrayer,
		prayerCity,
		setPrayerCityValue,
		prayerCountry,
		setPrayerCountryValue,
		prayerLocationMode,
		setPrayerLocationModeValue,
		prayerMethod,
		setPrayerMethodValue,
		prayerTimeOffset,
		setPrayerTimeOffsetValue,
		prayerAlertType,
		setPrayerAlertTypeValue,
		prayerPreAlert,
		togglePrayerPreAlert,
		prayerNotchPopup,
		togglePrayerNotchPopup,
		prayerLat,
		prayerLon,
		setPrayerCoordsValue,
		timerSoundEnabled,
		toggleTimerSound,
		musicModeEnabled,
		toggleMusicMode,
		notchRememberPanel,
		toggleNotchRememberPanel,
		notchDefaultPanel,
		changeNotchDefaultPanel,
		musicCompactNotch,
		toggleMusicCompactNotch,
		shelfPersist,
		toggleShelfPersist,
		mediaLayout,
		toggleMediaLayout,
		mediaAmbienceEnabled,
		toggleAmbience,
		mediaCompactGlowEnabled,
		toggleCompactGlow,
		weatherEnabled,
		toggleWeather,
		tempUnitFahrenheit,
		toggleTempUnit,
		cityName,
		setCityName,
		citySearchResults,
		showCityDropdown,
		setShowCityDropdown,
		selectCity,
		handleCityClear,
		statusWidgets,
		handleWidgetsChange,
		notificationsEnabled,
		toggleNotifications,
		notificationsSilent,
		toggleNotificationsSilent,
		notificationsNotchEnabled,
		toggleNotificationsNotch,
		applyLoaded,
		syncHandlers
	};
}
