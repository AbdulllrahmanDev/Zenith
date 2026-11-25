import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { AppInfo } from "../../dockApps";
import { isBrowserHost, resolveIconCacheKey } from "../utils";

export interface UseDockIconsOptions {
	onErrorToast: (message: string) => void;
	failedSetIconMessage: string;
}

export function useDockIcons({ onErrorToast, failedSetIconMessage }: UseDockIconsOptions) {
	const iconsRef = useRef<Record<string, string>>({});
	const [, setIconsTick] = useState(0);
	const [customIcons, setCustomIcons] = useState<Record<string, string>>({});
	const iconPickerTargetRef = useRef<string | null>(null);
	const inFlightIconsRef = useRef<Set<string>>(new Set());
	const iconRetryTimersRef = useRef<Set<ReturnType<typeof setTimeout>>>(new Set());
	const isMountedRef = useRef(true);

	const onErrorToastRef = useRef(onErrorToast);
	onErrorToastRef.current = onErrorToast;
	const failedSetIconMessageRef = useRef(failedSetIconMessage);
	failedSetIconMessageRef.current = failedSetIconMessage;

	useEffect(() => {
		isMountedRef.current = true;
		let disposed = false;

		invoke<Record<string, string>>("get_custom_icons")
			.then((icons) => {
				if (!disposed) setCustomIcons(icons);
			})
			.catch(() => {});

		return () => {
			disposed = true;
			isMountedRef.current = false;
			for (const timer of iconRetryTimersRef.current) clearTimeout(timer);
			iconRetryTimersRef.current.clear();
		};
	}, []);

	const fetchIcon = useCallback(async (path: string, name?: string, hwnd?: number, retryCount = 0) => {
		const isHost = isBrowserHost(path);
		const cacheKey = resolveIconCacheKey(path, name, hwnd);

		if (iconsRef.current[cacheKey] || inFlightIconsRef.current.has(cacheKey)) return;
		inFlightIconsRef.current.add(cacheKey);
		try {
			const icon = await invoke<string | null>("get_app_icon", {
				path,
				name: name || null,
				hwnd: hwnd || null
			});
			if (!isMountedRef.current) return;
			if (icon) {
				iconsRef.current[cacheKey] = icon;
				if (!isHost) iconsRef.current[path] = icon;
				setIconsTick((t) => t + 1);
			} else if (retryCount < 3 && !hwnd) {
				const timer = setTimeout(() => {
					iconRetryTimersRef.current.delete(timer);
					if (isMountedRef.current) void fetchIcon(path, name, undefined, retryCount + 1);
				}, 3000 * (retryCount + 1));
				iconRetryTimersRef.current.add(timer);
			}
		} catch (e) {
			console.error(`Failed to fetch icon for ${path}:`, e);
			if (isMountedRef.current && retryCount < 3 && !hwnd) {
				const timer = setTimeout(() => {
					iconRetryTimersRef.current.delete(timer);
					if (isMountedRef.current) void fetchIcon(path, name, undefined, retryCount + 1);
				}, 3000 * (retryCount + 1));
				iconRetryTimersRef.current.add(timer);
			}
		} finally {
			inFlightIconsRef.current.delete(cacheKey);
		}
	}, []);

	const handleClearIconCache = useCallback(
		async (pinnedApps: AppInfo[]) => {
			try {
				await invoke("clear_icon_cache");
				iconsRef.current = {};
				setIconsTick((t) => t + 1);
				pinnedApps.forEach((app) => void fetchIcon(app.path));
			} catch (e) {
				console.error("Failed to clear icon cache:", e);
			}
		},
		[fetchIcon]
	);

	const handleIconFileSelect = useCallback((e: React.ChangeEvent<HTMLInputElement>) => {
		const file = e.target.files?.[0];
		const target = iconPickerTargetRef.current;
		if (!file || !target) return;

		const reader = new FileReader();
		reader.onload = async () => {
			const dataUri = reader.result as string;
			try {
				const newIcon = await invoke<string>("set_custom_icon", {
					cacheKey: target,
					iconData: dataUri
				});
				if (!isMountedRef.current) return;
				setCustomIcons((prev) => ({ ...prev, [target]: newIcon }));
			} catch (err) {
				if (!isMountedRef.current) return;
				const msg = typeof err === "string" ? err : failedSetIconMessageRef.current;
				onErrorToastRef.current(msg);
			}
		};
		reader.readAsDataURL(file);
		e.target.value = "";
	}, []);

	const handleRemoveCustomIcon = useCallback(
		async (app: AppInfo) => {
			try {
				await invoke("remove_custom_icon", { path: app.path, name: app.name || null });
				if (!isMountedRef.current) return;
				const ck = resolveIconCacheKey(app.path, app.name, app.hwnd);
				setCustomIcons((prev) => {
					const next = { ...prev };
					delete next[ck];
					delete next[app.path];
					return next;
				});
				// Invalidate only this app's cached icon and re-fetch only this app
				delete iconsRef.current[ck];
				delete iconsRef.current[app.path];
				if (app.hwnd) delete iconsRef.current[`${app.path}-${app.hwnd}`];
				setIconsTick((t) => t + 1);
				void fetchIcon(app.path, app.name, app.hwnd);
			} catch (err) {
				console.error("Failed to remove custom icon:", err);
			}
		},
		[fetchIcon]
	);

	return {
		iconsRef,
		customIcons,
		iconPickerTargetRef,
		fetchIcon,
		handleClearIconCache,
		handleIconFileSelect,
		handleRemoveCustomIcon
	};
}
