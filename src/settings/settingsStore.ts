import { useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { reloadIfMirrorWasStale } from "../hooks/settingsMirror";
import { parseSetting, type SettingKey, type SettingValue } from "./schema";

export type StorageLike = Pick<Storage, "getItem" | "setItem" | "removeItem">;

export interface SettingsStore {
	get(key: string): string | null;
	setLocal(key: string, value: string | null, opts?: { persist?: boolean }): void;
	hydrate(entries: Record<string, unknown>): void;
	subscribe(key: string, listener: () => void): () => void;
	resetCache(): void;
}

const TRANSIENT_STORAGE_KEYS = new Set(["zenith-weather-lat", "zenith-weather-lon"]);

export function createSettingsStore(storage?: StorageLike): SettingsStore {
	const cache = new Map<string, string | null>();
	const listeners = new Map<string, Set<() => void>>();

	function notify(key: string) {
		const keyListeners = listeners.get(key);
		if (!keyListeners) return;
		for (const listener of keyListeners) {
			listener();
		}
	}

	function persistToStorage(key: string, value: string | null) {
		if (!storage) return;
		try {
			if (TRANSIENT_STORAGE_KEYS.has(key) || value === null) {
				storage.removeItem(key);
			} else {
				storage.setItem(key, value);
			}
		} catch {
			// Ignore storage quota or private-mode failures.
		}
	}

	function get(key: string): string | null {
		if (cache.has(key)) {
			return cache.get(key) ?? null;
		}
		let raw: string | null = null;
		if (storage) {
			try {
				raw = storage.getItem(key);
			} catch {
				raw = null;
			}
		}
		cache.set(key, raw);
		return raw;
	}

	function setLocal(key: string, value: string | null, opts?: { persist?: boolean }) {
		const prev = get(key);
		if (Object.is(prev, value)) {
			if (opts?.persist) {
				persistToStorage(key, value);
			}
			return;
		}
		cache.set(key, value);
		if (opts?.persist !== false) {
			persistToStorage(key, value);
		}
		notify(key);
	}

	function hydrate(entries: Record<string, unknown>) {
		for (const [key, raw] of Object.entries(entries)) {
			const next = raw === null || raw === undefined ? null : String(raw);
			setLocal(key, next, { persist: false });
		}
	}

	function subscribe(key: string, listener: () => void): () => void {
		let keyListeners = listeners.get(key);
		if (!keyListeners) {
			keyListeners = new Set();
			listeners.set(key, keyListeners);
		}
		keyListeners.add(listener);
		return () => {
			const current = listeners.get(key);
			if (!current) return;
			current.delete(listener);
			if (current.size === 0) {
				listeners.delete(key);
			}
		};
	}

	function resetCache() {
		cache.clear();
	}

	return {
		get,
		setLocal,
		hydrate,
		subscribe,
		resetCache
	};
}

export const settingsStore: SettingsStore = createSettingsStore(
	typeof localStorage !== "undefined" ? localStorage : undefined
);

const syncRefCounts = new WeakMap<SettingsStore, { count: number; teardown: () => void }>();

/**
 * Shares a single pair of Tauri `settings-changed` and `settings-external-changed`
 * listeners per store across all mounted consumers, with race-free cleanup.
 */
export function subscribeTauriSettingsSync(store: SettingsStore = settingsStore): () => void {
	const existing = syncRefCounts.get(store);
	if (existing) {
		existing.count += 1;
		return () => {
			existing.count -= 1;
			if (existing.count <= 0) {
				syncRefCounts.delete(store);
				existing.teardown();
			}
		};
	}

	let cancelled = false;
	let unlistenChanged: (() => void) | undefined;
	let unlistenExternal: (() => void) | undefined;

	listen<{ key: string; value: unknown }>("settings-changed", (event) => {
		if (cancelled) return;
		const { key, value } = event.payload;
		const next = value === null || value === undefined ? null : String(value);
		store.setLocal(key, next, { persist: false });
	})
		.then((fn) => {
			if (cancelled) fn();
			else unlistenChanged = fn;
		})
		.catch(() => {});

	listen<{ key: string; value: unknown }>("settings-external-changed", (event) => {
		if (cancelled) return;
		const { key, value } = event.payload;
		const next = value === null || value === undefined ? null : String(value);
		store.setLocal(key, next, { persist: true });
	})
		.then((fn) => {
			if (cancelled) fn();
			else unlistenExternal = fn;
		})
		.catch(() => {});

	const entry = {
		count: 1,
		teardown: () => {
			cancelled = true;
			unlistenChanged?.();
			unlistenExternal?.();
		}
	};
	syncRefCounts.set(store, entry);

	return () => {
		entry.count -= 1;
		if (entry.count <= 0) {
			syncRefCounts.delete(store);
			entry.teardown();
		}
	};
}

export function useSettingRaw(key: string, store: SettingsStore = settingsStore): string | null {
	return useSyncExternalStore(
		(onStoreChange) => store.subscribe(key, onStoreChange),
		() => store.get(key)
	);
}

export function useSettingString(
	key: string,
	fallback: string,
	store: SettingsStore = settingsStore
): string {
	const raw = useSettingRaw(key, store);
	return raw ?? fallback;
}

export function useSettingBool(
	key: string,
	defaultValue: boolean,
	store: SettingsStore = settingsStore
): boolean {
	const raw = useSettingRaw(key, store);
	return defaultValue ? raw !== "false" : raw === "true";
}

export function useSettingNumber(
	key: string,
	fallback: number,
	store: SettingsStore = settingsStore
): number {
	const raw = useSettingRaw(key, store);
	if (raw === null || raw.trim() === "") return fallback;
	const parsed = Number(raw);
	return Number.isFinite(parsed) ? parsed : fallback;
}

export function readSetting<K extends SettingKey>(
	key: K,
	store: SettingsStore = settingsStore
): SettingValue<K> {
	return parseSetting(key, store.get(key));
}

export function useSetting<K extends SettingKey>(
	key: K,
	store: SettingsStore = settingsStore
): SettingValue<K> {
	const raw = useSettingRaw(key, store);
	return parseSetting(key, raw);
}

export async function hydrateSettingsFromBackend(
	store: SettingsStore = settingsStore
): Promise<Record<string, string> | null> {
	try {
		const settings = await invoke<Record<string, string>>("load_settings");
		if (await reloadIfMirrorWasStale(settings)) return null;
		if (settings) {
			store.hydrate(settings);
		}
		return settings ?? null;
	} catch {
		return null;
	}
}
