import { useCallback, useState } from "react";
import type { DisplayInfo } from "../../dockApps";
import {
	addCustomFolder,
	DEFAULT_ENABLED_FOLDERS,
	removeCustomFolder,
	toggleEnabledFolder,
	toggleHiddenDrive
} from "../../dockExtras";
import { applySetting, readBool, type SettingPersistence } from "./useSettingPersistence";

export function useDockSettingsState(
	persistence: Pick<SettingPersistence, "saveSetting">,
	displays: DisplayInfo[]
) {
	const { saveSetting } = persistence;

	const [dockEnabled, setDockEnabled] = useState(
		() => localStorage.getItem("zenith-dock-enabled") === "true"
	);
	const [dockPreviewEnabled, setDockPreviewEnabled] = useState(true);
	const [dockIconOnly, setDockIconOnly] = useState(
		() => localStorage.getItem("zenith-dock-icon-only") === "true"
	);
	const [dockSeparatorEnabled, setDockSeparatorEnabled] = useState(
		() => localStorage.getItem("zenith-dock-separator-enabled") !== "false"
	);
	const [startIcon, setStartIcon] = useState(
		() => localStorage.getItem("zenith-start-icon") || "default"
	);
	const [dockAdaptive, setDockAdaptive] = useState(
		() => localStorage.getItem("zenith-dock-adaptive") === "true"
	);
	const [dockWinNumberEnabled, setDockWinNumberEnabled] = useState(
		() => localStorage.getItem("zenith-dock-win-number-enabled") !== "false"
	);
	const [dockExtrasPosition, setDockExtrasPosition] = useState(
		() => localStorage.getItem("zenith-dock-extras-position") || "off"
	);
	const [dockExtrasDrives, setDockExtrasDrives] = useState(
		() => localStorage.getItem("zenith-dock-extras-drives") !== "false"
	);
	const [dockExtrasHiddenDrives, setDockExtrasHiddenDrives] = useState(
		() => localStorage.getItem("zenith-dock-extras-hidden-drives") || ""
	);
	const [dockExtrasRecycleBin, setDockExtrasRecycleBin] = useState(
		() => localStorage.getItem("zenith-dock-extras-recycle-bin") !== "false"
	);
	const [dockTaskView, setDockTaskView] = useState(
		() => localStorage.getItem("zenith-dock-task-view") === "true"
	);
	const [dockExtrasFolders, setDockExtrasFolders] = useState(
		() => localStorage.getItem("zenith-dock-extras-folders") ?? DEFAULT_ENABLED_FOLDERS
	);
	const [dockExtrasCustomFolders, setDockExtrasCustomFolders] = useState(
		() => localStorage.getItem("zenith-dock-extras-custom-folders") || "[]"
	);
	const [dockMode, setDockMode] = useState(() => {
		const raw = localStorage.getItem("zenith-dock-mode") || "smart";
		return raw === "auto-hide" ? "smart" : raw;
	});
	const [dockEdgeDelay, setDockEdgeDelay] = useState(() => {
		const val = localStorage.getItem("zenith-dock-edge-delay");
		return val !== null ? parseInt(val) : 200;
	});
	const [dockDisplay, setDockDisplay] = useState(
		() => localStorage.getItem("zenith-dock-display") || "primary"
	);
	const [dockIsolation, setDockIsolation] = useState(
		() => localStorage.getItem("zenith-dock-isolation") === "true"
	);

	const toggleDock = () => {
		const next = !dockEnabled;
		setDockEnabled(next);
		saveSetting("zenith-dock-enabled", String(next));
	};

	const toggleDockPreview = () => {
		const next = !dockPreviewEnabled;
		setDockPreviewEnabled(next);
		saveSetting("zenith-dock-preview-enabled", String(next));
	};

	const toggleDockIconOnly = () => {
		const next = !dockIconOnly;
		setDockIconOnly(next);
		saveSetting("zenith-dock-icon-only", String(next));
	};

	const toggleDockSeparator = () => {
		const next = !dockSeparatorEnabled;
		setDockSeparatorEnabled(next);
		saveSetting("zenith-dock-separator-enabled", String(next));
	};

	const handleStartIconChange = (icon: string) => {
		setStartIcon(icon);
		saveSetting("zenith-start-icon", icon);
	};

	const toggleDockAdaptive = () => {
		const next = !dockAdaptive;
		setDockAdaptive(next);
		saveSetting("zenith-dock-adaptive", String(next));
	};

	const toggleDockWinNumber = () => {
		const next = !dockWinNumberEnabled;
		setDockWinNumberEnabled(next);
		saveSetting("zenith-dock-win-number-enabled", String(next));
	};

	const handleDockExtrasPositionChange = (position: string) => {
		setDockExtrasPosition(position);
		saveSetting("zenith-dock-extras-position", position);
	};

	const toggleDockExtrasDrives = () => {
		const next = !dockExtrasDrives;
		setDockExtrasDrives(next);
		saveSetting("zenith-dock-extras-drives", String(next));
	};

	const toggleDockExtrasDrive = (letter: string) => {
		const next = toggleHiddenDrive(dockExtrasHiddenDrives, letter);
		setDockExtrasHiddenDrives(next);
		saveSetting("zenith-dock-extras-hidden-drives", next);
	};

	const toggleDockExtrasRecycleBin = () => {
		const next = !dockExtrasRecycleBin;
		setDockExtrasRecycleBin(next);
		saveSetting("zenith-dock-extras-recycle-bin", String(next));
	};

	const toggleDockTaskView = () => {
		const next = !dockTaskView;
		setDockTaskView(next);
		saveSetting("zenith-dock-task-view", String(next));
	};

	const toggleDockExtraFolder = (id: string) => {
		const next = toggleEnabledFolder(dockExtrasFolders, id);
		setDockExtrasFolders(next);
		saveSetting("zenith-dock-extras-folders", next);
	};

	const handleAddDockExtraFolder = async () => {
		try {
			const { open: openDialog } = await import("@tauri-apps/plugin-dialog");
			const selected = await openDialog({
				title: "Add a folder to the dock",
				directory: true,
				multiple: false
			});
			if (typeof selected === "string") {
				const next = addCustomFolder(dockExtrasCustomFolders, selected);
				setDockExtrasCustomFolders(next);
				saveSetting("zenith-dock-extras-custom-folders", next);
			}
		} catch (e) {
			console.error("Folder picker failed:", e);
		}
	};

	const handleRemoveDockExtraFolder = (path: string) => {
		const next = removeCustomFolder(dockExtrasCustomFolders, path);
		setDockExtrasCustomFolders(next);
		saveSetting("zenith-dock-extras-custom-folders", next);
	};

	const setDockModeValue = (newMode: string) => {
		setDockMode(newMode);
		saveSetting("zenith-dock-mode", newMode);
	};

	const setDockDisplayValue = (val: string) => {
		const target = displays.length <= 1 ? "primary" : val;
		setDockDisplay(target);
		saveSetting("zenith-dock-display", target);
	};

	const toggleDockIsolation = () => {
		const next = !dockIsolation;
		setDockIsolation(next);
		saveSetting("zenith-dock-isolation", String(next));
	};

	const handleDockEdgeDelayChange = (val: number) => {
		setDockEdgeDelay(val);
		saveSetting("zenith-dock-edge-delay", val.toString());
	};

	const applyLoaded = useCallback((getVal: (key: string) => string | null) => {
		applySetting(getVal("zenith-dock-enabled"), setDockEnabled, readBool);
		applySetting(getVal("zenith-dock-preview-enabled"), setDockPreviewEnabled, readBool);
		applySetting(getVal("zenith-dock-icon-only"), setDockIconOnly, readBool);
		applySetting(getVal("zenith-dock-separator-enabled"), setDockSeparatorEnabled, readBool);
		applySetting(getVal("zenith-start-icon"), setStartIcon, (v) => v);
		applySetting(getVal("zenith-dock-adaptive"), setDockAdaptive, readBool);
		applySetting(getVal("zenith-dock-win-number-enabled"), setDockWinNumberEnabled, readBool);
		applySetting(getVal("zenith-dock-extras-position"), setDockExtrasPosition, (v) => v);
		applySetting(getVal("zenith-dock-extras-drives"), setDockExtrasDrives, readBool);
		applySetting(getVal("zenith-dock-extras-recycle-bin"), setDockExtrasRecycleBin, readBool);
		applySetting(getVal("zenith-dock-task-view"), setDockTaskView, readBool);
		applySetting(getVal("zenith-dock-extras-hidden-drives"), setDockExtrasHiddenDrives, (v) => v);
		applySetting(getVal("zenith-dock-extras-folders"), setDockExtrasFolders, (v) => v);
		applySetting(getVal("zenith-dock-extras-custom-folders"), setDockExtrasCustomFolders, (v) => v);
		applySetting(getVal("zenith-dock-mode"), setDockMode, (v) => (v === "auto-hide" ? "smart" : v));
		applySetting(getVal("zenith-dock-edge-delay"), setDockEdgeDelay, parseInt);
		applySetting(getVal("zenith-dock-display"), setDockDisplay, (v) => v);
		applySetting(getVal("zenith-dock-isolation"), setDockIsolation, readBool);
	}, []);

	const syncHandlers: Record<string, (value: any) => void> = {
		"zenith-dock-display": setDockDisplay,
		"zenith-dock-mode": setDockMode,
		"zenith-dock-edge-delay": setDockEdgeDelay,
		"zenith-dock-enabled": setDockEnabled,
		"zenith-dock-icon-only": setDockIconOnly,
		"zenith-dock-separator-enabled": setDockSeparatorEnabled,
		"zenith-start-icon": setStartIcon,
		"zenith-dock-preview-enabled": setDockPreviewEnabled,
		"zenith-dock-adaptive": setDockAdaptive,
		"zenith-dock-win-number-enabled": setDockWinNumberEnabled,
		"zenith-dock-extras-position": setDockExtrasPosition,
		"zenith-dock-extras-drives": setDockExtrasDrives,
		"zenith-dock-extras-recycle-bin": setDockExtrasRecycleBin,
		"zenith-dock-task-view": setDockTaskView,
		"zenith-dock-extras-hidden-drives": setDockExtrasHiddenDrives,
		"zenith-dock-extras-folders": setDockExtrasFolders,
		"zenith-dock-extras-custom-folders": setDockExtrasCustomFolders,
		"zenith-dock-isolation": setDockIsolation
	};

	return {
		dockEnabled,
		toggleDock,
		dockMode,
		setDockModeValue,
		dockEdgeDelay,
		handleDockEdgeDelayChange,
		dockDisplay,
		setDockDisplay,
		setDockDisplayValue,
		dockIsolation,
		toggleDockIsolation,
		dockPreviewEnabled,
		toggleDockPreview,
		dockIconOnly,
		toggleDockIconOnly,
		dockSeparatorEnabled,
		toggleDockSeparator,
		startIcon,
		handleStartIconChange,
		dockAdaptive,
		toggleDockAdaptive,
		dockWinNumberEnabled,
		toggleDockWinNumber,
		dockExtrasPosition,
		handleDockExtrasPositionChange,
		dockExtrasDrives,
		toggleDockExtrasDrives,
		dockExtrasHiddenDrives,
		toggleDockExtrasDrive,
		dockExtrasRecycleBin,
		toggleDockExtrasRecycleBin,
		dockTaskView,
		toggleDockTaskView,
		dockExtrasFolders,
		toggleDockExtraFolder,
		dockExtrasCustomFolders,
		handleAddDockExtraFolder,
		handleRemoveDockExtraFolder,
		applyLoaded,
		syncHandlers
	};
}
