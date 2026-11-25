import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { AppInfo } from "../../dockApps";
import { itemKey, type DockPreviewData } from "../utils";

export interface UseDockPreviewsOptions {
	hoveredApp: string | null;
	setHoveredApp: (id: string | null) => void;
	dockItems: AppInfo[];
	dockPreviewEnabled: boolean;
	isDragging: boolean;
}

export function useDockPreviews({
	hoveredApp,
	setHoveredApp,
	dockItems,
	dockPreviewEnabled,
	isDragging
}: UseDockPreviewsOptions) {
	const [previewData, setPreviewData] = useState<DockPreviewData | null>(null);
	const previewTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const isPreviewHoveredRef = useRef(false);
	const hoveredAppRef = useRef<string | null>(null);

	const hoveredAppItem = useMemo(
		() => (hoveredApp ? dockItems.find((a) => itemKey(a) === hoveredApp) ?? null : null),
		[hoveredApp, dockItems]
	);
	const hoveredHwndsKey = useMemo(() => {
		if (!hoveredAppItem || !hoveredAppItem.is_running || hoveredAppItem.is_background) return "";
		const hwndsToCapture =
			hoveredAppItem.all_hwnds ||
			(hoveredAppItem.hwnd ? [[hoveredAppItem.hwnd, hoveredAppItem.name] as [number, string]] : []);
		return hwndsToCapture.length > 0 ? JSON.stringify(hwndsToCapture) : "";
	}, [hoveredAppItem]);

	useEffect(() => {
		if (previewTimerRef.current) clearTimeout(previewTimerRef.current);
		isPreviewHoveredRef.current = false;
		hoveredAppRef.current = hoveredApp;

		if (!dockPreviewEnabled || isDragging) {
			setPreviewData(null);
			return;
		}

		if (!hoveredApp) {
			const timer = setTimeout(() => setPreviewData(null), 100);
			return () => clearTimeout(timer);
		}

		if (!hoveredHwndsKey) {
			setPreviewData(null);
			return;
		}

		let cancelled = false;
		const targetKey = hoveredApp;
		const hwndsToCapture = JSON.parse(hoveredHwndsKey) as [number, string][];

		previewTimerRef.current = setTimeout(async () => {
			try {
				const results = await Promise.all(
					hwndsToCapture.map(async ([hwnd, title]) => {
						try {
							const res = await invoke<[string, number] | null>("capture_window_thumbnail", {
								hwnd,
								maxWidth: 320,
								maxHeight: 200
							});
							if (res) {
								const [image, lastFocused] = res;
								return { hwnd, title, image, lastFocused };
							}
						} catch {}
						return null;
					})
				);

				if (cancelled) return;
				const captured = results
					.filter(
						(r): r is { hwnd: number; title: string; image: string; lastFocused: number } =>
							r !== null
					)
					.sort((a, b) => b.lastFocused - a.lastFocused)
					.map(({ hwnd, title, image }) => ({ hwnd, title, image }));

				const currentHovered = hoveredAppRef.current;
				if (captured.length > 0 && currentHovered === targetKey) {
					setPreviewData({ id: targetKey, previews: captured });
				} else if (currentHovered === targetKey) {
					setPreviewData(null);
				}
			} catch (e) {
				console.error("Failed to capture thumbnails:", e);
				if (!cancelled) setPreviewData(null);
			}
		}, 300);

		return () => {
			cancelled = true;
			if (previewTimerRef.current) clearTimeout(previewTimerRef.current);
		};
	}, [hoveredApp, isDragging, dockPreviewEnabled, hoveredHwndsKey]);

	const handleClosePreview = useCallback(
		async (e: React.MouseEvent, hwnd: number) => {
			e.stopPropagation();
			try {
				await invoke("close_window", { hwnd });
				setPreviewData((prev) => {
					if (!prev) return null;
					const remaining = prev.previews.filter((p) => p.hwnd !== hwnd);
					if (remaining.length === 0) {
						setHoveredApp(null);
						return null;
					}
					return { ...prev, previews: remaining };
				});
			} catch (err) {
				console.error("Failed to close window:", err);
			}
		},
		[setHoveredApp]
	);

	return {
		previewData,
		setPreviewData,
		isPreviewHoveredRef,
		handleClosePreview
	};
}
