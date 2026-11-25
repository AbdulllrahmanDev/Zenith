import { useCallback, useState } from "react";
import { applySetting, readBool, type SettingPersistence } from "./useSettingPersistence";

export function useConverterSettingsState(
	persistence: Pick<SettingPersistence, "saveSetting" | "saveSettingDebounced">
) {
	const { saveSetting, saveSettingDebounced } = persistence;

	const [converterEnabled, setConverterEnabled] = useState(
		() => localStorage.getItem("zenith-converter-enabled") !== "false"
	);
	const [converterTriggerKey, setConverterTriggerKey] = useState<
		"ctrl" | "alt" | "shift" | "right-drag"
	>(() => {
		const k = localStorage.getItem("zenith-converter-trigger-key");
		return k === "alt" || k === "shift" || k === "right-drag" ? k : "ctrl";
	});
	const [converterBrowserDrag, setConverterBrowserDrag] = useState(
		() => localStorage.getItem("zenith-converter-browser-drag") !== "false"
	);
	const [converterOutputMode, setConverterOutputMode] = useState<"next-to-source" | "folder">(
		() => (localStorage.getItem("zenith-converter-output-mode") === "folder" ? "folder" : "next-to-source")
	);
	const [converterOutputFolder, setConverterOutputFolder] = useState(
		() => localStorage.getItem("zenith-converter-output-folder") || ""
	);
	const [converterExplorerMenu, setConverterExplorerMenu] = useState(
		() => localStorage.getItem("zenith-converter-explorer-menu") === "true"
	);

	const toggleConverterEnabled = () => {
		const next = !converterEnabled;
		setConverterEnabled(next);
		saveSetting("zenith-converter-enabled", String(next));
	};

	const handleConverterTriggerKeyChange = (v: "ctrl" | "alt" | "shift" | "right-drag") => {
		setConverterTriggerKey(v);
		saveSetting("zenith-converter-trigger-key", v);
	};

	const toggleConverterBrowserDrag = () => {
		const next = !converterBrowserDrag;
		setConverterBrowserDrag(next);
		saveSetting("zenith-converter-browser-drag", String(next));
	};

	const handleConverterOutputModeChange = (v: "next-to-source" | "folder") => {
		setConverterOutputMode(v);
		saveSetting("zenith-converter-output-mode", v);
	};

	const handleConverterOutputFolderChange = (v: string) => {
		setConverterOutputFolder(v);
		saveSettingDebounced("zenith-converter-output-folder", v);
	};

	const applyLoaded = useCallback((getVal: (key: string) => string | null) => {
		applySetting(getVal("zenith-converter-enabled"), setConverterEnabled, (v) => v !== "false");
		applySetting(getVal("zenith-converter-trigger-key"), setConverterTriggerKey, (v) =>
			v === "alt" || v === "shift" || v === "right-drag" ? v : "ctrl"
		);
		applySetting(
			getVal("zenith-converter-browser-drag"),
			setConverterBrowserDrag,
			(v) => v !== "false"
		);
		applySetting(getVal("zenith-converter-output-mode"), setConverterOutputMode, (v) =>
			v === "folder" ? "folder" : "next-to-source"
		);
		applySetting(getVal("zenith-converter-output-folder"), setConverterOutputFolder, (v) => v);
		applySetting(getVal("zenith-converter-explorer-menu"), setConverterExplorerMenu, readBool);
	}, []);

	const syncHandlers: Record<string, (value: any) => void> = {
		"zenith-converter-enabled": (v: unknown) => setConverterEnabled(v !== false && v !== "false"),
		"zenith-converter-trigger-key": (v: unknown) =>
			setConverterTriggerKey(v === "alt" || v === "shift" || v === "right-drag" ? v : "ctrl"),
		"zenith-converter-browser-drag": (v: unknown) =>
			setConverterBrowserDrag(v !== false && v !== "false"),
		"zenith-converter-output-mode": (v: unknown) =>
			setConverterOutputMode(v === "folder" ? "folder" : "next-to-source"),
		"zenith-converter-output-folder": (v: unknown) => setConverterOutputFolder(String(v ?? "")),
		"zenith-converter-explorer-menu": (v: unknown) =>
			setConverterExplorerMenu(v === true || v === "true")
	};

	return {
		converterEnabled,
		toggleConverterEnabled,
		converterTriggerKey,
		handleConverterTriggerKeyChange,
		converterBrowserDrag,
		toggleConverterBrowserDrag,
		converterOutputMode,
		handleConverterOutputModeChange,
		converterOutputFolder,
		handleConverterOutputFolderChange,
		converterExplorerMenu,
		applyLoaded,
		syncHandlers
	};
}
