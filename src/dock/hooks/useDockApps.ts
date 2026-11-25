import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
	mergeTrayApps,
	selectDockTrayApps,
	type AppInfo,
	type TrayApp
} from "../../dockApps";
import type { DockExtra } from "../../dockExtras";
import {
	appIdentity,
	fileOf,
	isIdentifier,
	isSameApp,
	itemKey,
	sameRunningApps
} from "../utils";

export interface UseDockAppsOptions {
	isReady: boolean;
	isVisible: boolean;
	isDragging: boolean;
	dockIsolation: boolean;
	currentMonitorId: string | null;
	dockExtrasPosition: string;
	dockExtrasRevision: number;
	startLabel: string;
	fetchIcon: (path: string, name?: string, hwnd?: number, retryCount?: number) => Promise<void>;
}

export function useDockApps({
	isReady,
	isVisible,
	isDragging,
	dockIsolation,
	currentMonitorId,
	dockExtrasPosition,
	dockExtrasRevision,
	startLabel,
	fetchIcon
}: UseDockAppsOptions) {
	const [pinnedApps, setPinnedApps] = useState<AppInfo[]>([]);
	const [activeApps, setActiveApps] = useState<AppInfo[]>([]);
	const [activeOrder, setActiveOrder] = useState<string[]>([]);
	const [dockExtras, setDockExtras] = useState<DockExtra[]>([]);
	const observedTrayPathsRef = useRef(new Set<string>());

	useEffect(() => {
		let disposed = false;
		const unlisteners: Array<() => void> = [];
		const track = (promise: Promise<() => void>) => {
			promise
				.then((fn) => {
					if (disposed) fn();
					else unlisteners.push(fn);
				})
				.catch(() => {});
		};

		const loadPinned = async () => {
			try {
				const pinned = await invoke<AppInfo[]>("load_pinned_apps");
				if (disposed) return;
				setPinnedApps(pinned.map((a) => ({ ...a, is_pinned: true })));
				pinned.forEach((app) => void fetchIcon(app.path));
			} catch (_) {}

			// Warm the installed-apps cache in the background so the add-app
			// popup opens with data ready instead of waiting on the scan.
			invoke<AppInfo[]>("get_installed_apps").catch(() => {});
		};
		void loadPinned();

		// The installed-apps scan finishes after the first load; pins saved under
		// their executable's name then get their Start menu name.
		track(
			listen("installed-apps-updated", async () => {
				try {
					const refreshed = await invoke<AppInfo[]>("load_pinned_apps");
					if (disposed) return;
					const names = new Map(refreshed.map((a) => [a.path, a.name]));
					setPinnedApps((prev) => {
						const next = prev.map((a) => ({ ...a, name: names.get(a.path) ?? a.name }));
						if (!next.some((a, i) => a.name !== prev[i].name)) return prev;
						// Pins are otherwise saved only when they change; keep the names.
						queueMicrotask(() => {
							invoke("save_pinned_apps", { apps: next }).catch(console.error);
						});
						return next;
					});
				} catch (_) {}
			})
		);

		return () => {
			disposed = true;
			for (const unlisten of unlisteners) unlisten();
		};
	}, [fetchIcon]);

	useEffect(() => {
		if (!isReady || !isVisible || dockExtrasPosition === "off") {
			if (dockExtrasPosition === "off") setDockExtras([]);
			return;
		}
		let stopped = false;
		let loadSeq = 0;
		const load = async () => {
			const seq = ++loadSeq;
			try {
				const extras = await invoke<DockExtra[]>("get_dock_extras");
				// A slow load must never overwrite a newer one that already landed.
				if (!stopped && seq === loadSeq) setDockExtras(extras);
			} catch (e) {
				console.error("Failed to load dock extras:", e);
			}
		};
		void load();

		// Drives can be plugged in or removed at any time; converge like the
		// window list does instead of trusting a one-shot fetch.
		const interval = setInterval(load, 10000);
		return () => {
			stopped = true;
			clearInterval(interval);
		};
	}, [isReady, isVisible, dockExtrasPosition, dockExtrasRevision]);

	useEffect(() => {
		if (!isReady || !isVisible) return;
		let pollSeq = 0;
		let stopped = false;
		let unlistenFn: (() => void) | undefined;

		const poll = async () => {
			if (isDragging) return;
			const seq = ++pollSeq;
			let windows: AppInfo[];
			let tray: TrayApp[];
			try {
				[windows, tray] = await Promise.all([
					invoke<AppInfo[]>("get_active_windows"),
					invoke<TrayApp[]>("get_tray_apps").catch(() => [])
				]);
			} catch (error) {
				console.error("Failed to refresh dock apps:", error);
				return;
			}
			// Ignore responses that arrive out of order: an older poll must never
			// overwrite a newer state, which would resurrect closed apps.
			if (stopped || seq !== pollSeq) return;
			const selected = selectDockTrayApps(windows, tray, observedTrayPathsRef.current, (app) =>
				pinnedApps.some((pinned) =>
					isSameApp(pinned, {
						name: app.name,
						path: app.path,
						icon: null,
						is_running: true,
						executable: fileOf(app.path)
					})
				)
			);
			observedTrayPathsRef.current = selected.observed;
			const running = mergeTrayApps(windows, selected.visible);
			setActiveApps((prev) => (sameRunningApps(prev, running) ? prev : running));

			setActiveOrder((prev) => {
				const newPaths = running.map((r) => appIdentity(r.path, r.executable, r.name));
				const existingPaths = prev.filter((p) => newPaths.includes(p));
				const addedPaths = newPaths.filter((p) => !prev.includes(p));
				const next = [...existingPaths, ...addedPaths];
				return next.length === prev.length && next.every((path, i) => path === prev[i])
					? prev
					: next;
			});

			running.forEach((app) => void fetchIcon(app.path, app.name, app.hwnd));
		};

		void poll();

		listen("windows-changed", () => {
			void poll();
		})
			.then((f) => {
				if (stopped) f();
				else unlistenFn = f;
			})
			.catch(() => {});

		// Safety net: even if a window event is missed, converge on the real state
		const interval = setInterval(poll, 10000);

		return () => {
			stopped = true;
			clearInterval(interval);
			unlistenFn?.();
		};
	}, [isReady, isVisible, isDragging, pinnedApps, fetchIcon]);

	const dockItems = useMemo(() => {
		const runningMap = new Map<string, AppInfo>();
		activeApps.forEach((a) => {
			const id = appIdentity(a.path, a.executable, a.name);
			if (!runningMap.has(id)) runningMap.set(id, a);
		});

		const matchedRunningKeys = new Set<string>();

		const findRunningApp = (p: AppInfo) => {
			// 1. Try exact match by identity
			const id = appIdentity(p.path, p.executable, p.name);
			let running = runningMap.get(id);
			if (running) {
				matchedRunningKeys.add(appIdentity(running.path, running.executable, running.name));
				return running;
			}

			// 2. Try match by path (without executable)
			const pathId = appIdentity(p.path);
			running = runningMap.get(pathId);
			if (running) {
				matchedRunningKeys.add(appIdentity(running.path, running.executable, running.name));
				return running;
			}

			// 3. Try fallback match by executable name if defined
			if (p.executable) {
				const targetExe = p.executable.toLowerCase();
				const found = activeApps.find(
					(a) => !isIdentifier(a.path) && a.executable?.toLowerCase() === targetExe
				);
				if (found) {
					matchedRunningKeys.add(appIdentity(found.path, found.executable, found.name));
					return found;
				}
			}

			// 4. Try fallback match by path's file name (e.g., if path is "msedge" and running app's executable is "msedge.exe")
			const pinFilename = p.path.split("/").pop()?.split("\\").pop()?.toLowerCase() || "";
			if (pinFilename) {
				const found = activeApps.find((a) => {
					if (isIdentifier(a.path)) return false;
					const runExe =
						a.executable?.toLowerCase() ||
						a.path.split("/").pop()?.split("\\").pop()?.toLowerCase() ||
						"";
					return (
						runExe === pinFilename ||
						runExe === `${pinFilename}.exe` ||
						`${runExe}.exe` === pinFilename
					);
				});
				if (found) {
					matchedRunningKeys.add(appIdentity(found.path, found.executable, found.name));
					return found;
				}
			}

			// A pinned shell id and a visible window can have different paths
			// (for example io.github.abdulllrahmandev.zenith and zenith.exe). Match both visible
			// and background apps so the window cannot become a second dock item.
			const equivalent = activeApps.find(
				(app) => !matchedRunningKeys.has(itemKey(app)) && isSameApp(p, app)
			);
			if (equivalent) {
				matchedRunningKeys.add(itemKey(equivalent));
				return equivalent;
			}
			return undefined;
		};

		const isAppOnCurrentMonitor = (app?: AppInfo | null) => {
			if (!dockIsolation || !currentMonitorId || !app) return true;
			if (!app.monitor_id && (!app.all_monitors || app.all_monitors.length === 0)) return true;
			if (app.monitor_id === currentMonitorId) return true;
			if (app.all_monitors && app.all_monitors.includes(currentMonitorId)) return true;
			return false;
		};

		const pinned: AppInfo[] = [
			{
				name: startLabel,
				path: "start",
				icon: null,
				is_running: false,
				is_pinned: true,
				hwnd: undefined,
				all_hwnds: undefined,
				executable: undefined
			},
			...pinnedApps.map((p) => {
				const running = findRunningApp(p);
				const isRunningOnThisMonitor = !!running && isAppOnCurrentMonitor(running);
				return {
					...p,
					is_running: isRunningOnThisMonitor,
					hwnd: isRunningOnThisMonitor ? running?.hwnd : undefined,
					all_hwnds: isRunningOnThisMonitor ? running?.all_hwnds : undefined,
					tray_ids: isRunningOnThisMonitor ? running?.tray_ids : undefined,
					is_background: isRunningOnThisMonitor ? running?.is_background : undefined
				};
			})
		];

		const unpinned = activeOrder
			.map((id) => activeApps.find((a) => appIdentity(a.path, a.executable, a.name) === id))
			.filter(
				(a): a is AppInfo =>
					!!a &&
					!matchedRunningKeys.has(appIdentity(a.path, a.executable, a.name)) &&
					isAppOnCurrentMonitor(a)
			);

		return [...pinned, ...unpinned];
	}, [pinnedApps, activeApps, activeOrder, dockIsolation, currentMonitorId, startLabel]);

	const startItem = useMemo(
		() => dockItems.find((i) => i.path === "start") as AppInfo,
		[dockItems]
	);
	const pinnedItems = useMemo(
		() => dockItems.filter((i) => i.path !== "start" && i.is_pinned),
		[dockItems]
	);
	const unpinnedItems = useMemo(() => dockItems.filter((i) => !i.is_pinned), [dockItems]);

	// Items are keyed by identity, not path: web apps running in the same
	// browser share one executable path.
	const handleReorder = useCallback(
		(newKeys: string[]) => {
			const oldKeys = pinnedApps.map(itemKey);
			if (JSON.stringify(newKeys) !== JSON.stringify(oldKeys)) {
				const reordered = newKeys
					.map((key) => pinnedApps.find((p) => itemKey(p) === key))
					.filter((p): p is AppInfo => !!p);
				setPinnedApps(reordered);
			}
		},
		[pinnedApps]
	);

	const togglePin = useCallback(
		async (app: AppInfo) => {
			let newPinned: AppInfo[];
			if (app.is_pinned) {
				newPinned = pinnedApps.filter((a) => itemKey(a) !== itemKey(app));
			} else {
				// Fuzzy guard: the same app pinned via another entry shape (running
				// window vs installed shortcut) must never create a duplicate.
				if (pinnedApps.some((a) => isSameApp(a, app))) return;
				newPinned = [...pinnedApps, { ...app, is_pinned: true, is_running: false, hwnd: undefined }];
				void fetchIcon(app.path, app.name);
			}
			setPinnedApps(newPinned);
			await invoke("save_pinned_apps", { apps: newPinned });
		},
		[pinnedApps, fetchIcon]
	);

	return {
		pinnedApps,
		activeApps,
		activeOrder,
		dockExtras,
		dockItems,
		startItem,
		pinnedItems,
		unpinnedItems,
		handleReorder,
		togglePin
	};
}
