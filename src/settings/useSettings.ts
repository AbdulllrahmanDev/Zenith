import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { DisplayInfo } from "../dockApps";
import { reloadIfMirrorWasStale } from "../hooks/settingsMirror";
import { useSettingsSync } from "../hooks/useSettingsSync";
import { useAppearanceSettings } from "./store/useAppearanceSettings";
import { useConverterSettingsState } from "./store/useConverterSettingsState";
import { useDockSettingsState } from "./store/useDockSettingsState";
import { useGeneralSettings } from "./store/useGeneralSettings";
import { useMouseSettingsState } from "./store/useMouseSettingsState";
import { useNotchSettingsState } from "./store/useNotchSettingsState";
import { useOverlaySettingsState } from "./store/useOverlaySettingsState";
import { useSettingPersistence } from "./store/useSettingPersistence";
import { useTranslatorAiSettingsState } from "./store/useTranslatorAiSettingsState";

export function useSettings() {
	const persistence = useSettingPersistence();
	const [displays, setDisplays] = useState<DisplayInfo[]>([]);

	const general = useGeneralSettings(persistence);
	const appearance = useAppearanceSettings(persistence);
	const notch = useNotchSettingsState(persistence, displays);
	const dock = useDockSettingsState(persistence, displays);
	const overlays = useOverlaySettingsState(persistence);
	const mouse = useMouseSettingsState(persistence);
	const converter = useConverterSettingsState(persistence);
	const translatorAi = useTranslatorAiSettingsState(persistence);

	const { applyLoaded: applyGeneral } = general;
	const { applyLoaded: applyAppearance } = appearance;
	const { applyLoaded: applyNotch, setNotchDisplay } = notch;
	const { applyLoaded: applyDock, setDockDisplay } = dock;
	const { applyLoaded: applyOverlays } = overlays;
	const { applyLoaded: applyMouse } = mouse;
	const { applyLoaded: applyConverter } = converter;
	const { applyLoaded: applyTranslatorAi } = translatorAi;
	const { saveSetting } = persistence;

	const loadAllSettings = useCallback(async () => {
		try {
			const settings: Record<string, string> = await invoke("load_settings");
			if (await reloadIfMirrorWasStale(settings)) return;
			const getVal = (key: string) => {
				const val = settings[key];
				if (val !== undefined && val !== null) return String(val);
				return localStorage.getItem(key);
			};

			applyGeneral(getVal);
			applyAppearance(getVal);
			applyNotch(getVal);
			applyDock(getVal);
			applyOverlays(getVal);
			applyMouse(getVal);
			applyConverter(getVal);
			applyTranslatorAi(getVal);
		} catch (e) {
			console.error("Failed to load settings:", e);
		}
	}, [
		applyAppearance,
		applyConverter,
		applyDock,
		applyGeneral,
		applyMouse,
		applyNotch,
		applyOverlays,
		applyTranslatorAi
	]);

	useEffect(() => {
		let disposed = false;
		void loadAllSettings();

		invoke<DisplayInfo[]>("get_available_displays")
			.then((disps) => {
				if (disposed) return;
				setDisplays(disps);
				if (disps.length <= 1) {
					if (localStorage.getItem("zenith-notch-display") !== "primary") {
						setNotchDisplay("primary");
						void saveSetting("zenith-notch-display", "primary");
					}
					if (localStorage.getItem("zenith-dock-display") !== "primary") {
						setDockDisplay("primary");
						void saveSetting("zenith-dock-display", "primary");
					}
				}
			})
			.catch(() => {});

		return () => {
			disposed = true;
		};
	}, [loadAllSettings, saveSetting, setDockDisplay, setNotchDisplay]);

	useSettingsSync(
		{
			...general.syncHandlers,
			...appearance.syncHandlers,
			...notch.syncHandlers,
			...dock.syncHandlers,
			...overlays.syncHandlers,
			...mouse.syncHandlers,
			...converter.syncHandlers,
			...translatorAi.syncHandlers
		},
		undefined,
		{
			shouldApply: (key, value, source) => {
				if (source !== "local-event") return true;
				const pending = persistence.pendingLocalWrites.current[key];
				if (!pending || Date.now() > pending.until) return true;
				return String(pending.value ?? "") === String(value ?? "");
			}
		}
	);

	return {
		saveError: persistence.saveError,
		dismissSaveError: persistence.dismissSaveError,

		// System & Updates
		autostart: general.autostart,
		toggleAutostart: general.toggleAutostart,
		autoUpdate: general.autoUpdate,
		toggleAutoUpdate: general.toggleAutoUpdate,
		lowBatteryThreshold: general.lowBatteryThreshold,
		handleThresholdChange: general.handleThresholdChange,
		timeFormat24h: general.timeFormat24h,
		toggleTimeFormat24h: general.toggleTimeFormat24h,
		showUpdateIndicator: general.showUpdateIndicator,
		toggleUpdateIndicator: general.toggleUpdateIndicator,
		updateStatus: general.updateStatus,
		updateVersion: general.updateVersion,
		appVersion: general.appVersion,
		checkForUpdates: general.checkForUpdates,
		installUpdate: general.installUpdate,

		// Theme & Appearance
		scale: appearance.scale,
		handleScaleChange: appearance.handleScaleChange,
		cornersEnabled: appearance.cornersEnabled,
		toggleCorners: appearance.toggleCorners,
		notchFloating: appearance.notchFloating,
		toggleNotchFloating: appearance.toggleNotchFloating,
		themeMode: appearance.themeMode,
		handleThemeModeChange: appearance.handleThemeModeChange,
		themeColor: appearance.themeColor,
		handleThemeColorChange: appearance.handleThemeColorChange,
		themeOpacity: appearance.themeOpacity,
		handleOpacityChange: appearance.handleOpacityChange,
		themeSaturation: appearance.themeSaturation,
		handleSaturationChange: appearance.handleSaturationChange,
		themeBrightness: appearance.themeBrightness,
		handleBrightnessChange: appearance.handleBrightnessChange,

		// Notch, Weather, Prayer, Widgets, Notifications
		displays,
		notchMode: notch.notchMode,
		setNotchModeValue: notch.setNotchModeValue,
		notchEdgeDelay: notch.notchEdgeDelay,
		handleNotchEdgeDelayChange: notch.handleNotchEdgeDelayChange,
		notchWorkDelay: notch.notchWorkDelay,
		toggleNotchWorkNever: notch.toggleNotchWorkNever,
		handleNotchWorkDelayChange: notch.handleNotchWorkDelayChange,
		notchPosition: notch.notchPosition,
		setNotchPositionValue: notch.setNotchPositionValue,
		notchDisplay: notch.notchDisplay,
		setNotchDisplayValue: notch.setNotchDisplayValue,
		calendarEnabled: notch.calendarEnabled,
		toggleCalendar: notch.toggleCalendar,
		prayerEnabled: notch.prayerEnabled,
		togglePrayer: notch.togglePrayer,
		prayerCity: notch.prayerCity,
		setPrayerCityValue: notch.setPrayerCityValue,
		prayerCountry: notch.prayerCountry,
		setPrayerCountryValue: notch.setPrayerCountryValue,
		prayerLocationMode: notch.prayerLocationMode,
		setPrayerLocationModeValue: notch.setPrayerLocationModeValue,
		prayerMethod: notch.prayerMethod,
		setPrayerMethodValue: notch.setPrayerMethodValue,
		prayerTimeOffset: notch.prayerTimeOffset,
		setPrayerTimeOffsetValue: notch.setPrayerTimeOffsetValue,
		prayerAlertType: notch.prayerAlertType,
		setPrayerAlertTypeValue: notch.setPrayerAlertTypeValue,
		prayerPreAlert: notch.prayerPreAlert,
		togglePrayerPreAlert: notch.togglePrayerPreAlert,
		prayerNotchPopup: notch.prayerNotchPopup,
		togglePrayerNotchPopup: notch.togglePrayerNotchPopup,
		prayerLat: notch.prayerLat,
		prayerLon: notch.prayerLon,
		setPrayerCoordsValue: notch.setPrayerCoordsValue,
		timerSoundEnabled: notch.timerSoundEnabled,
		toggleTimerSound: notch.toggleTimerSound,
		musicModeEnabled: notch.musicModeEnabled,
		toggleMusicMode: notch.toggleMusicMode,
		notchRememberPanel: notch.notchRememberPanel,
		toggleNotchRememberPanel: notch.toggleNotchRememberPanel,
		notchDefaultPanel: notch.notchDefaultPanel,
		changeNotchDefaultPanel: notch.changeNotchDefaultPanel,
		musicCompactNotch: notch.musicCompactNotch,
		toggleMusicCompactNotch: notch.toggleMusicCompactNotch,
		shelfPersist: notch.shelfPersist,
		toggleShelfPersist: notch.toggleShelfPersist,
		mediaLayout: notch.mediaLayout,
		toggleMediaLayout: notch.toggleMediaLayout,
		mediaAmbienceEnabled: notch.mediaAmbienceEnabled,
		toggleAmbience: notch.toggleAmbience,
		mediaCompactGlowEnabled: notch.mediaCompactGlowEnabled,
		toggleCompactGlow: notch.toggleCompactGlow,
		weatherEnabled: notch.weatherEnabled,
		toggleWeather: notch.toggleWeather,
		tempUnitFahrenheit: notch.tempUnitFahrenheit,
		toggleTempUnit: notch.toggleTempUnit,
		cityName: notch.cityName,
		setCityName: notch.setCityName,
		citySearchResults: notch.citySearchResults,
		showCityDropdown: notch.showCityDropdown,
		setShowCityDropdown: notch.setShowCityDropdown,
		selectCity: notch.selectCity,
		handleCityClear: notch.handleCityClear,
		statusWidgets: notch.statusWidgets,
		handleWidgetsChange: notch.handleWidgetsChange,
		notificationsEnabled: notch.notificationsEnabled,
		toggleNotifications: notch.toggleNotifications,
		notificationsSilent: notch.notificationsSilent,
		toggleNotificationsSilent: notch.toggleNotificationsSilent,
		notificationsNotchEnabled: notch.notificationsNotchEnabled,
		toggleNotificationsNotch: notch.toggleNotificationsNotch,

		// Dock
		dockEnabled: dock.dockEnabled,
		toggleDock: dock.toggleDock,
		dockMode: dock.dockMode,
		setDockModeValue: dock.setDockModeValue,
		dockEdgeDelay: dock.dockEdgeDelay,
		handleDockEdgeDelayChange: dock.handleDockEdgeDelayChange,
		dockDisplay: dock.dockDisplay,
		setDockDisplayValue: dock.setDockDisplayValue,
		dockIsolation: dock.dockIsolation,
		toggleDockIsolation: dock.toggleDockIsolation,
		dockPreviewEnabled: dock.dockPreviewEnabled,
		toggleDockPreview: dock.toggleDockPreview,
		dockIconOnly: dock.dockIconOnly,
		toggleDockIconOnly: dock.toggleDockIconOnly,
		dockSeparatorEnabled: dock.dockSeparatorEnabled,
		toggleDockSeparator: dock.toggleDockSeparator,
		startIcon: dock.startIcon,
		handleStartIconChange: dock.handleStartIconChange,
		dockAdaptive: dock.dockAdaptive,
		toggleDockAdaptive: dock.toggleDockAdaptive,
		dockWinNumberEnabled: dock.dockWinNumberEnabled,
		toggleDockWinNumber: dock.toggleDockWinNumber,
		dockExtrasPosition: dock.dockExtrasPosition,
		handleDockExtrasPositionChange: dock.handleDockExtrasPositionChange,
		dockExtrasDrives: dock.dockExtrasDrives,
		toggleDockExtrasDrives: dock.toggleDockExtrasDrives,
		dockExtrasHiddenDrives: dock.dockExtrasHiddenDrives,
		toggleDockExtrasDrive: dock.toggleDockExtrasDrive,
		dockExtrasRecycleBin: dock.dockExtrasRecycleBin,
		toggleDockExtrasRecycleBin: dock.toggleDockExtrasRecycleBin,
		dockTaskView: dock.dockTaskView,
		toggleDockTaskView: dock.toggleDockTaskView,
		dockExtrasFolders: dock.dockExtrasFolders,
		toggleDockExtraFolder: dock.toggleDockExtraFolder,
		dockExtrasCustomFolders: dock.dockExtrasCustomFolders,
		handleAddDockExtraFolder: dock.handleAddDockExtraFolder,
		handleRemoveDockExtraFolder: dock.handleRemoveDockExtraFolder,

		// Overlays
		volumeOverlayEnabled: overlays.volumeOverlayEnabled,
		toggleVolumeOverlay: overlays.toggleVolumeOverlay,
		volumeEdgeEnabled: overlays.volumeEdgeEnabled,
		toggleVolumeEdge: overlays.toggleVolumeEdge,
		brightnessOverlayEnabled: overlays.brightnessOverlayEnabled,
		toggleBrightnessOverlay: overlays.toggleBrightnessOverlay,
		brightnessEdgeEnabled: overlays.brightnessEdgeEnabled,
		toggleBrightnessEdge: overlays.toggleBrightnessEdge,

		// Mouse & Radial Menu
		mouseRadialEnabled: mouse.mouseRadialEnabled,
		toggleMouseRadial: mouse.toggleMouseRadial,
		mouseTriggerButton: mouse.mouseTriggerButton,
		handleMouseTriggerButtonChange: mouse.handleMouseTriggerButtonChange,
		mouseTriggerMode: mouse.mouseTriggerMode,
		handleMouseTriggerModeChange: mouse.handleMouseTriggerModeChange,
		mousePlacement: mouse.mousePlacement,
		handleMousePlacementChange: mouse.handleMousePlacementChange,
		mouseMonitor: mouse.mouseMonitor,
		handleMouseMonitorChange: mouse.handleMouseMonitorChange,
		mouseSelectionMode: mouse.mouseSelectionMode,
		handleMouseSelectionModeChange: mouse.handleMouseSelectionModeChange,
		mouseAreaWedges: mouse.mouseAreaWedges,
		toggleMouseAreaWedges: mouse.toggleMouseAreaWedges,
		mouseInstantActivate: mouse.mouseInstantActivate,
		handleMouseInstantActivateChange: mouse.handleMouseInstantActivateChange,
		mouseInstantDwellMs: mouse.mouseInstantDwellMs,
		handleMouseInstantDwellMsChange: mouse.handleMouseInstantDwellMsChange,
		mouseInstantSensitivity: mouse.mouseInstantSensitivity,
		handleMouseInstantSensitivityChange: mouse.handleMouseInstantSensitivityChange,
		mouseNumberLaunch: mouse.mouseNumberLaunch,
		toggleMouseNumberLaunch: mouse.toggleMouseNumberLaunch,
		mouseNumberLabels: mouse.mouseNumberLabels,
		toggleMouseNumberLabels: mouse.toggleMouseNumberLabels,
		mouseWorkspacePeek: mouse.mouseWorkspacePeek,
		toggleMouseWorkspacePeek: mouse.toggleMouseWorkspacePeek,
		mouseWorkspacePeekStyle: mouse.mouseWorkspacePeekStyle,
		handleMouseWorkspacePeekStyleChange: mouse.handleMouseWorkspacePeekStyleChange,
		mouseWorkspacePeekDelayMs: mouse.mouseWorkspacePeekDelayMs,
		handleMouseWorkspacePeekDelayMsChange: mouse.handleMouseWorkspacePeekDelayMsChange,
		mouseGameModeEnabled: mouse.mouseGameModeEnabled,
		toggleMouseGameMode: mouse.toggleMouseGameMode,
		mouseGameModeScope: mouse.mouseGameModeScope,
		handleMouseGameModeScopeChange: mouse.handleMouseGameModeScopeChange,
		mouseGameModeBlockedApps: mouse.mouseGameModeBlockedApps,
		handleMouseGameModeBlockedAppsChange: mouse.handleMouseGameModeBlockedAppsChange,
		mouseGameModeAutoDetect: mouse.mouseGameModeAutoDetect,
		toggleMouseGameModeAutoDetect: mouse.toggleMouseGameModeAutoDetect,
		mouseSoundEnabled: mouse.mouseSoundEnabled,
		toggleMouseSound: mouse.toggleMouseSound,
		mouseSoundVolume: mouse.mouseSoundVolume,
		handleMouseSoundVolumeChange: mouse.handleMouseSoundVolumeChange,
		mouseMenuRadius: mouse.mouseMenuRadius,
		handleMouseMenuRadiusChange: mouse.handleMouseMenuRadiusChange,
		mouseIconSize: mouse.mouseIconSize,
		handleMouseIconSizeChange: mouse.handleMouseIconSizeChange,
		mouseAppSpacing: mouse.mouseAppSpacing,
		handleMouseAppSpacingChange: mouse.handleMouseAppSpacingChange,
		mouseBackdropOpacity: mouse.mouseBackdropOpacity,
		handleMouseBackdropOpacityChange: mouse.handleMouseBackdropOpacityChange,
		mouseHoverColor: mouse.mouseHoverColor,
		handleMouseHoverColorChange: mouse.handleMouseHoverColorChange,
		mouseActivationThreshold: mouse.mouseActivationThreshold,
		handleMouseActivationThresholdChange: mouse.handleMouseActivationThresholdChange,
		mouseShowLabels: mouse.mouseShowLabels,
		toggleMouseShowLabels: mouse.toggleMouseShowLabels,
		mouseAlwaysShowLabels: mouse.mouseAlwaysShowLabels,
		toggleMouseAlwaysShowLabels: mouse.toggleMouseAlwaysShowLabels,
		mouseShowWorkspacePill: mouse.mouseShowWorkspacePill,
		toggleMouseShowWorkspacePill: mouse.toggleMouseShowWorkspacePill,
		mouseOpenSound: mouse.mouseOpenSound,
		handleMouseOpenSoundChange: mouse.handleMouseOpenSoundChange,
		mouseHoverSound: mouse.mouseHoverSound,
		handleMouseHoverSoundChange: mouse.handleMouseHoverSoundChange,

		// Converter
		converterEnabled: converter.converterEnabled,
		toggleConverterEnabled: converter.toggleConverterEnabled,
		converterTriggerKey: converter.converterTriggerKey,
		handleConverterTriggerKeyChange: converter.handleConverterTriggerKeyChange,
		converterBrowserDrag: converter.converterBrowserDrag,
		toggleConverterBrowserDrag: converter.toggleConverterBrowserDrag,
		converterOutputMode: converter.converterOutputMode,
		handleConverterOutputModeChange: converter.handleConverterOutputModeChange,
		converterOutputFolder: converter.converterOutputFolder,
		handleConverterOutputFolderChange: converter.handleConverterOutputFolderChange,
		converterExplorerMenu: converter.converterExplorerMenu,

		// Translator
		translatorEnabled: translatorAi.translatorEnabled,
		toggleTranslatorEnabled: translatorAi.toggleTranslatorEnabled,
		translatorEngine: translatorAi.translatorEngine,
		handleTranslatorEngineChange: translatorAi.handleTranslatorEngineChange,
		translatorProvider: translatorAi.translatorProvider,
		handleTranslatorProviderChange: translatorAi.handleTranslatorProviderChange,
		translatorApiKey: translatorAi.translatorApiKey,
		handleTranslatorApiKeyChange: translatorAi.handleTranslatorApiKeyChange,
		translatorGroqApiKey: translatorAi.translatorGroqApiKey,
		handleTranslatorGroqApiKeyChange: translatorAi.handleTranslatorGroqApiKeyChange,
		translatorOpenaiApiKey: translatorAi.translatorOpenaiApiKey,
		handleTranslatorOpenaiApiKeyChange: translatorAi.handleTranslatorOpenaiApiKeyChange,
		translatorCustomApiUrl: translatorAi.translatorCustomApiUrl,
		handleTranslatorCustomApiUrlChange: translatorAi.handleTranslatorCustomApiUrlChange,
		translatorCustomApiKey: translatorAi.translatorCustomApiKey,
		handleTranslatorCustomApiKeyChange: translatorAi.handleTranslatorCustomApiKeyChange,
		translatorCustomModel: translatorAi.translatorCustomModel,
		handleTranslatorCustomModelChange: translatorAi.handleTranslatorCustomModelChange,
		translatorCustomApiFormat: translatorAi.translatorCustomApiFormat,
		handleTranslatorCustomApiFormatChange: translatorAi.handleTranslatorCustomApiFormatChange,
		translatorTargetLanguage: translatorAi.translatorTargetLanguage,
		handleTranslatorTargetLanguageChange: translatorAi.handleTranslatorTargetLanguageChange,
		translatorOutputMode: translatorAi.translatorOutputMode,
		handleTranslatorOutputModeChange: translatorAi.handleTranslatorOutputModeChange,
		translatorDisplayTarget: translatorAi.translatorDisplayTarget,
		handleTranslatorDisplayTargetChange: translatorAi.handleTranslatorDisplayTargetChange,
		translatorSelectAllFallback: translatorAi.translatorSelectAllFallback,
		toggleTranslatorSelectAllFallback: translatorAi.toggleTranslatorSelectAllFallback,
		translatorAutoPasteArToEn: translatorAi.translatorAutoPasteArToEn,
		toggleTranslatorAutoPasteArToEn: translatorAi.toggleTranslatorAutoPasteArToEn,
		translatorHotkeyArToEn: translatorAi.translatorHotkeyArToEn,
		translatorHotkeyAnyToAr: translatorAi.translatorHotkeyAnyToAr,
		translatorHotkeyScreen: translatorAi.translatorHotkeyScreen,
		translatorHotkeyFullpage: translatorAi.translatorHotkeyFullpage,
		translatorHotkeyToggle: translatorAi.translatorHotkeyToggle,
		handleTranslatorHotkeyChange: translatorAi.handleTranslatorHotkeyChange,
		translatorFontSize: translatorAi.translatorFontSize,
		handleTranslatorFontSizeChange: translatorAi.handleTranslatorFontSizeChange,
		translatorCardTimeoutSec: translatorAi.translatorCardTimeoutSec,
		handleTranslatorCardTimeoutSecChange: translatorAi.handleTranslatorCardTimeoutSecChange,
		translatorOverlayOpacity: translatorAi.translatorOverlayOpacity,
		handleTranslatorOverlayOpacityChange: translatorAi.handleTranslatorOverlayOpacityChange,
		translatorCustomPromptInplace: translatorAi.translatorCustomPromptInplace,
		handleTranslatorCustomPromptInplaceChange: translatorAi.handleTranslatorCustomPromptInplaceChange,
		translatorCustomPromptQuick: translatorAi.translatorCustomPromptQuick,
		handleTranslatorCustomPromptQuickChange: translatorAi.handleTranslatorCustomPromptQuickChange,

		// AI Chat
		aiChatEnabled: translatorAi.aiChatEnabled,
		toggleAiChatEnabled: translatorAi.toggleAiChatEnabled,
		aiChatProvider: translatorAi.aiChatProvider,
		handleAiChatProviderChange: translatorAi.handleAiChatProviderChange,
		aiChatSystemPrompt: translatorAi.aiChatSystemPrompt,
		handleAiChatSystemPromptChange: translatorAi.handleAiChatSystemPromptChange,

		// Tasks & Notes
		tasksEnabled: translatorAi.tasksEnabled,
		toggleTasksEnabled: translatorAi.toggleTasksEnabled,
		tasksDefaultTab: translatorAi.tasksDefaultTab,
		handleTasksDefaultTabChange: translatorAi.handleTasksDefaultTabChange,
		tasksShowTasksTab: translatorAi.tasksShowTasksTab,
		toggleTasksShowTasksTab: translatorAi.toggleTasksShowTasksTab,
		tasksShowNotesTab: translatorAi.tasksShowNotesTab,
		toggleTasksShowNotesTab: translatorAi.toggleTasksShowNotesTab,
		tasksShowQuickAdd: translatorAi.tasksShowQuickAdd,
		toggleTasksShowQuickAdd: translatorAi.toggleTasksShowQuickAdd,
		tasksShowCompleted: translatorAi.tasksShowCompleted,
		toggleTasksShowCompleted: translatorAi.toggleTasksShowCompleted,
		tasksShowTaskNotes: translatorAi.tasksShowTaskNotes,
		toggleTasksShowTaskNotes: translatorAi.toggleTasksShowTaskNotes,
		tasksShowSourceBadge: translatorAi.tasksShowSourceBadge,
		toggleTasksShowSourceBadge: translatorAi.toggleTasksShowSourceBadge,
		tasksDensity: translatorAi.tasksDensity,
		handleTasksDensityChange: translatorAi.handleTasksDensityChange,
		tasksDefaultSource: translatorAi.tasksDefaultSource,
		handleTasksDefaultSourceChange: translatorAi.handleTasksDefaultSourceChange,
		tasksAutoSync: translatorAi.tasksAutoSync,
		toggleTasksAutoSync: translatorAi.toggleTasksAutoSync,
		tasksSyncIntervalSec: translatorAi.tasksSyncIntervalSec,
		handleTasksSyncIntervalSecChange: translatorAi.handleTasksSyncIntervalSecChange,
		tasksNotionToken: translatorAi.tasksNotionToken,
		handleTasksNotionTokenChange: translatorAi.handleTasksNotionTokenChange,
		tasksNotionTasksDb: translatorAi.tasksNotionTasksDb,
		handleTasksNotionTasksDbChange: translatorAi.handleTasksNotionTasksDbChange,
		tasksNotionNotesDb: translatorAi.tasksNotionNotesDb,
		handleTasksNotionNotesDbChange: translatorAi.handleTasksNotionNotesDbChange,
		tasksGoogleClientId: translatorAi.tasksGoogleClientId,
		handleTasksGoogleClientIdChange: translatorAi.handleTasksGoogleClientIdChange,
		tasksGoogleClientSecret: translatorAi.tasksGoogleClientSecret,
		handleTasksGoogleClientSecretChange: translatorAi.handleTasksGoogleClientSecretChange,
		tasksGoogleListId: translatorAi.tasksGoogleListId,
		handleTasksGoogleListIdChange: translatorAi.handleTasksGoogleListIdChange,

		// Import / Export
		exportStatus: persistence.exportStatus,
		importStatus: persistence.importStatus,
		handleExportSettings: persistence.handleExportSettings,
		handleImportSettings: () => persistence.handleImportSettings(loadAllSettings),

		// Utilities
		restartZenith: () => invoke("restart_zenith"),
		resetToDefaults: persistence.resetToDefaults,
		quitZenith: () => invoke("quit_zenith")
	};
}
