import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getStoredLanguage, getTranslations } from "../../i18n";

export function readBool(val: string | null): boolean {
	return val === "true";
}

export type CustomApiFormat = "auto" | "openai" | "anthropic" | "gemini";

export function parseCustomApiFormat(v: unknown): CustomApiFormat {
	return v === "openai" || v === "anthropic" || v === "gemini" ? v : "auto";
}

export function applySetting<T>(
	val: string | null,
	setter: (v: T) => void,
	transform: (v: string) => T
): void {
	if (val !== null) setter(transform(val));
}

export type PendingLocalWritesMap = Record<string, { value: string | null; until: number }>;

export interface SettingPersistence {
	saveError: boolean;
	dismissSaveError: () => void;
	pendingLocalWrites: React.MutableRefObject<PendingLocalWritesMap>;
	saveSetting: (key: string, value: string | null) => Promise<boolean>;
	saveSettingDebounced: (key: string, value: string | null, delayMs?: number) => void;
	saveLocation: (key: "zenith-weather-lat" | "zenith-weather-lon", value: string | null) => Promise<boolean>;
	exportStatus: "idle" | "exporting" | "success" | "error";
	importStatus: "idle" | "importing" | "success" | "error";
	handleExportSettings: () => Promise<void>;
	handleImportSettings: (onReloadSettings: () => Promise<void>) => Promise<void>;
	resetToDefaults: () => Promise<void>;
}

export function useSettingPersistence(): SettingPersistence {
	const [saveError, setSaveError] = useState(
		() => sessionStorage.getItem("zenith-settings-save-error") !== null
	);
	const saveQueue = useRef<Promise<void>>(Promise.resolve());
	const saveFailed = useRef(false);
	const debouncedSaveTimers = useRef<Record<string, number>>({});
	const pendingLocalWrites = useRef<PendingLocalWritesMap>({});

	const [exportStatus, setExportStatus] = useState<"idle" | "exporting" | "success" | "error">(
		"idle"
	);
	const [importStatus, setImportStatus] = useState<"idle" | "importing" | "success" | "error">(
		"idle"
	);

	const saveSetting = useCallback((key: string, value: string | null): Promise<boolean> => {
		pendingLocalWrites.current[key] = { value, until: Date.now() + 900 };
		const operation = saveQueue.current.then(async () => {
			try {
				await invoke<void>("save_setting", { key, value });
			} catch (error) {
				console.error(`Failed to save ${key}:`, error);
				saveFailed.current = true;
				sessionStorage.setItem("zenith-settings-save-error", "true");
				setSaveError(true);
				return false;
			}
			saveFailed.current = false;
			try {
				if (value === null) localStorage.removeItem(key);
				else localStorage.setItem(key, value);
				sessionStorage.removeItem("zenith-settings-save-error");
			} catch (error) {
				console.warn("Settings mirror update failed:", error);
			}
			setSaveError(false);
			return true;
		});
		saveQueue.current = operation.then(() => {});
		return operation;
	}, []);

	const saveSettingDebounced = useCallback(
		(key: string, value: string | null, delayMs = 90) => {
			pendingLocalWrites.current[key] = { value, until: Date.now() + 900 };
			try {
				if (value === null) localStorage.removeItem(key);
				else localStorage.setItem(key, value);
			} catch {}
			const existing = debouncedSaveTimers.current[key];
			if (existing !== undefined) {
				window.clearTimeout(existing);
			}
			debouncedSaveTimers.current[key] = window.setTimeout(() => {
				delete debouncedSaveTimers.current[key];
				void saveSetting(key, value);
			}, delayMs);
		},
		[saveSetting]
	);

	useEffect(() => {
		return () => {
			for (const timerId of Object.values(debouncedSaveTimers.current)) {
				window.clearTimeout(timerId);
			}
		};
	}, []);

	const saveLocation = useCallback(
		(key: "zenith-weather-lat" | "zenith-weather-lon", value: string | null): Promise<boolean> => {
			const operation = saveQueue.current.then(async () => {
				try {
					await invoke<void>("save_setting", { key, value });
				} catch (error) {
					console.error(`Failed to save ${key}:`, error);
					saveFailed.current = true;
					sessionStorage.setItem("zenith-settings-save-error", "true");
					setSaveError(true);
					return false;
				}
				saveFailed.current = false;
				try {
					localStorage.removeItem(key);
					sessionStorage.removeItem("zenith-settings-save-error");
				} catch (error) {
					console.warn("Settings mirror cleanup failed:", error);
				}
				setSaveError(false);
				return true;
			});
			saveQueue.current = operation.then(() => {});
			return operation;
		},
		[]
	);

	const dismissSaveError = useCallback(() => {
		saveFailed.current = false;
		sessionStorage.removeItem("zenith-settings-save-error");
		setSaveError(false);
	}, []);

	const resetToDefaults = useCallback(async () => {
		try {
			const t = getTranslations(getStoredLanguage()).general;
			const { ask } = await import("@tauri-apps/plugin-dialog");
			const confirmed = await ask(t.resetConfirmMessage, {
				title: t.resetConfirmTitle,
				kind: "warning",
				okLabel: t.resetConfirmOk,
				cancelLabel: t.resetConfirmCancel
			});
			if (!confirmed) return;

			await invoke("reset_settings");

			const keep = new Set(["zenith-first-run", "zenith-app-version"]);
			for (const key of Object.keys(localStorage)) {
				if (key.startsWith("zenith-") && !keep.has(key)) {
					localStorage.removeItem(key);
				}
			}

			await invoke("restart_zenith").catch(console.error);
		} catch (e) {
			console.error("Reset failed:", e);
		}
	}, []);

	const handleExportSettings = useCallback(async () => {
		setExportStatus("exporting");
		try {
			const filePath = await invoke<string | null>("export_settings_to_file");
			if (filePath) {
				setExportStatus("success");
				setTimeout(() => setExportStatus("idle"), 2000);
			} else {
				setExportStatus("idle");
			}
		} catch (e) {
			console.error("Export failed:", e);
			setExportStatus("error");
			setTimeout(() => setExportStatus("idle"), 3000);
		}
	}, []);

	const handleImportSettings = useCallback(async (onReloadSettings: () => Promise<void>) => {
		setImportStatus("importing");
		try {
			const filePath = await invoke<string | null>("import_settings_from_file");
			if (filePath) {
				await onReloadSettings();
				setImportStatus("success");
				setTimeout(() => setImportStatus("idle"), 2000);
			} else {
				setImportStatus("idle");
			}
		} catch (e) {
			console.error("Import failed:", e);
			setImportStatus("error");
			setTimeout(() => setImportStatus("idle"), 3000);
		}
	}, []);

	return {
		saveError,
		dismissSaveError,
		pendingLocalWrites,
		saveSetting,
		saveSettingDebounced,
		saveLocation,
		exportStatus,
		importStatus,
		handleExportSettings,
		handleImportSettings,
		resetToDefaults
	};
}
