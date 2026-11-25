import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { startDrag } from "@crabnebula/tauri-plugin-drag";
import {
	SHELF_MAX_ITEMS,
	type NotchPanel,
	type NotchPanelMode,
	type ShelfItem,
	type ShelfPreview
} from "../types";

export interface UseNotchShelfOptions {
	shelfPersist: boolean;
	isOpen: boolean;
	isOpenRef: React.MutableRefObject<boolean>;
	setIsOpen: React.Dispatch<React.SetStateAction<boolean>>;
	notchPanelMode: NotchPanelMode;
	notchPanelModeRef: React.MutableRefObject<NotchPanelMode>;
	setNotchPanelMode: React.Dispatch<React.SetStateAction<NotchPanelMode>>;
	restingModeRef: React.MutableRefObject<NotchPanelMode>;
	lastPanelRef: React.MutableRefObject<NotchPanel | null>;
	aiChatEnabledRef: React.MutableRefObject<boolean>;
	openingPanel: () => NotchPanel;
	releaseNotchHover: () => void;
	shelfLabels: {
		shelfCopied: string;
		shelfPruned: string;
		shelfOpenError: string;
	};
}

export function useNotchShelf({
	shelfPersist,
	isOpen,
	isOpenRef,
	setIsOpen,
	notchPanelMode,
	notchPanelModeRef,
	setNotchPanelMode,
	restingModeRef,
	lastPanelRef,
	aiChatEnabledRef,
	openingPanel,
	releaseNotchHover,
	shelfLabels
}: UseNotchShelfOptions) {
	const openingPanelRef = useRef(openingPanel);
	openingPanelRef.current = openingPanel;
	const releaseNotchHoverRef = useRef(releaseNotchHover);
	releaseNotchHoverRef.current = releaseNotchHover;
	const shelfLabelsRef = useRef(shelfLabels);
	shelfLabelsRef.current = shelfLabels;

	const [shelfItems, setShelfItems] = useState<ShelfItem[]>(() => {
		if (localStorage.getItem("zenith-shelf-persist") !== "true") return [];
		try {
			const saved = localStorage.getItem("zenith-shelf-items");
			const parsed = saved ? JSON.parse(saved) : [];
			if (!Array.isArray(parsed)) return [];
			return parsed
				.filter((i): i is ShelfItem => {
					if (typeof i?.id !== "string" || typeof i?.name !== "string") return false;
					if (i.type === "text") return typeof i.text === "string";
					return typeof i.path === "string";
				})
				.map((i) => ({ ...i, type: i.type === "text" ? "text" : "file" }));
		} catch {
			return [];
		}
	});

	useEffect(() => {
		try {
			if (shelfPersist) {
				localStorage.setItem("zenith-shelf-items", JSON.stringify(shelfItems));
			} else {
				localStorage.removeItem("zenith-shelf-items");
			}
		} catch {
			/* storage full or unavailable — shelf just won't persist */
		}
	}, [shelfItems, shelfPersist]);

	// Drop file references whose files are gone once at startup
	const shelfPrunedRef = useRef(false);
	useEffect(() => {
		if (shelfPrunedRef.current) return;
		shelfPrunedRef.current = true;
		const filePaths = shelfItems
			.filter((i) => i.type === "file" && i.path)
			.map((i) => i.path as string);
		if (filePaths.length === 0) return;
		invoke<string[]>("shelf_prune", { paths: filePaths })
			.then((existing) => {
				const alive = new Set(existing);
				setShelfItems((prev) => {
					const kept = prev.filter(
						(i) => i.type !== "file" || (i.path !== undefined && alive.has(i.path))
					);
					return kept.length === prev.length ? prev : kept;
				});
			})
			.catch(() => {});
		// eslint-disable-next-line react-hooks/exhaustive-deps
	}, []);

	const shelfItemsRef = useRef<ShelfItem[]>(shelfItems);
	shelfItemsRef.current = shelfItems;

	const [shelfThumbs, setShelfThumbs] = useState<Record<string, ShelfPreview>>({});
	const shelfThumbPending = useRef<Set<string>>(new Set());
	useEffect(() => {
		for (const item of shelfItems) {
			if (item.type !== "file" || !item.path) continue;
			const path = item.path;
			if (shelfThumbs[path] !== undefined || shelfThumbPending.current.has(path)) continue;
			shelfThumbPending.current.add(path);
			const storeThumb = (preview: ShelfPreview) =>
				setShelfThumbs((prev) => {
					if (!shelfItemsRef.current.some((i) => i.path === path)) return prev;
					return { ...prev, [path]: preview };
				});
			invoke<ShelfPreview>("shelf_thumbnail", { path })
				.then(storeThumb)
				.catch(() => storeThumb({ thumb: null, text: null, folder: false }))
				.finally(() => shelfThumbPending.current.delete(path));
		}
	}, [shelfItems, shelfThumbs]);

	// Drop cached thumbnails for items that left the shelf
	useEffect(() => {
		const current = new Set(shelfItems.filter((i) => i.path).map((i) => i.path as string));
		setShelfThumbs((prev) => {
			const keys = Object.keys(prev);
			if (keys.every((k) => current.has(k))) return prev;
			const next: Record<string, ShelfPreview> = {};
			for (const k of keys) {
				if (current.has(k)) next[k] = prev[k];
			}
			return next;
		});
	}, [shelfItems]);

	const [shelfDragIcon, setShelfDragIcon] = useState<string | null>(null);
	useEffect(() => {
		invoke<string | null>("shelf_drag_icon")
			.then(setShelfDragIcon)
			.catch(() => {});
	}, []);

	const shelfPointerRef = useRef<{ id: string; x: number; y: number; dragging: boolean } | null>(
		null
	);
	const shelfSelfDropAtRef = useRef(0);
	const shelfSelfDragRef = useRef(false);
	const shelfCollapseTimer = useRef<number | null>(null);
	const shelfNewIdsRef = useRef<Set<string>>(new Set());
	const shelfNewTimersRef = useRef<Set<number>>(new Set());
	const [shelfNotice, setShelfNotice] = useState<string | null>(null);
	const shelfNoticeTimer = useRef<number | null>(null);
	const shelfScrollTargetRef = useRef<number | null>(null);
	const shelfGridRef = useRef<HTMLDivElement>(null);
	const [shelfOverflowing, setShelfOverflowing] = useState(false);
	const shelfScrollRafRef = useRef<number | null>(null);

	useEffect(() => {
		return () => {
			if (shelfCollapseTimer.current !== null) window.clearTimeout(shelfCollapseTimer.current);
			if (shelfNoticeTimer.current !== null) window.clearTimeout(shelfNoticeTimer.current);
			if (shelfScrollRafRef.current !== null) cancelAnimationFrame(shelfScrollRafRef.current);
			for (const t of shelfNewTimersRef.current) window.clearTimeout(t);
			shelfNewTimersRef.current.clear();
		};
	}, []);

	const clearShelfCollapse = useCallback(() => {
		if (shelfCollapseTimer.current !== null) {
			window.clearTimeout(shelfCollapseTimer.current);
			shelfCollapseTimer.current = null;
		}
	}, []);

	const collapseShelfSoon = useCallback((delay = 1800) => {
		clearShelfCollapse();
		shelfCollapseTimer.current = window.setTimeout(() => {
			shelfCollapseTimer.current = null;
			if (notchPanelModeRef.current !== "shelf") return;
			setIsOpen(false);
			setNotchPanelMode(restingModeRef.current);
		}, delay);
	}, [clearShelfCollapse, notchPanelModeRef, setIsOpen, setNotchPanelMode, restingModeRef]);

	const showShelfNotice = useCallback((message: string) => {
		setShelfNotice(message);
		if (shelfNoticeTimer.current !== null) window.clearTimeout(shelfNoticeTimer.current);
		shelfNoticeTimer.current = window.setTimeout(() => {
			shelfNoticeTimer.current = null;
			setShelfNotice(null);
		}, 2600);
	}, []);

	const markShelfNew = useCallback((ids: string[]) => {
		for (const id of ids) shelfNewIdsRef.current.add(id);
		const timer = window.setTimeout(() => {
			shelfNewTimersRef.current.delete(timer);
			for (const id of ids) shelfNewIdsRef.current.delete(id);
		}, 900);
		shelfNewTimersRef.current.add(timer);
	}, []);

	const removeShelfItem = useCallback(
		(id: string) => {
			const next = shelfItemsRef.current.filter((i) => i.id !== id);
			setShelfItems(next);
			if (next.length === 0 && notchPanelModeRef.current === "shelf") {
				clearShelfCollapse();
				setNotchPanelMode(isOpen ? openingPanelRef.current() : restingModeRef.current);
			}
		},
		[clearShelfCollapse, isOpen, notchPanelModeRef, restingModeRef, setNotchPanelMode]
	);

	const addShelfItems = useCallback(
		(paths: string[]) => {
			if (paths.length === 0) return;
			const prev = shelfItemsRef.current;
			const existing = new Set(prev.filter((i) => i.path).map((i) => i.path));
			const fresh: ShelfItem[] = [];
			for (const p of paths) {
				if (existing.has(p)) continue;
				existing.add(p);
				fresh.push({
					id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
					type: "file",
					name: p.split("\\").pop()?.split("/").pop() || p,
					path: p,
					timestamp: Date.now()
				});
			}
			if (fresh.length === 0) return;

			const room = Math.max(0, SHELF_MAX_ITEMS - prev.length);
			if (room === 0) {
				showShelfNotice(`Shelf is full (${SHELF_MAX_ITEMS}) — remove an item first`);
				return;
			}
			if (fresh.length > room) {
				showShelfNotice(`Shelf is full — added ${room} of ${fresh.length} items`);
			}
			const added = fresh.slice(0, room);
			markShelfNew(added.map((i) => i.id));
			setShelfItems([...added, ...prev]);
		},
		[markShelfNew, showShelfNotice]
	);

	const addShelfText = useCallback(
		(text: string) => {
			const prev = shelfItemsRef.current;
			if (prev.some((i) => i.type === "text" && i.text === text)) return;
			if (prev.length >= SHELF_MAX_ITEMS) {
				showShelfNotice(`Shelf is full (${SHELF_MAX_ITEMS}) — remove an item first`);
				return;
			}
			const item: ShelfItem = {
				id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
				type: "text",
				name: text.trim().replace(/\s+/g, " ").slice(0, 48),
				text,
				timestamp: Date.now()
			};
			markShelfNew([item.id]);
			setShelfItems([item, ...prev]);
		},
		[markShelfNew, showShelfNotice]
	);

	const openShelfItem = useCallback(
		(item: ShelfItem) => {
			if (item.type === "text") {
				if (!item.text) return;
				writeText(item.text)
					.then(() => showShelfNotice(shelfLabelsRef.current.shelfCopied))
					.catch((e) => console.error("[shelf] copy failed:", e));
				return;
			}
			if (item.path) {
				const path = item.path;
				invoke("shelf_open", { path }).catch(async (e) => {
					console.error("[shelf] open failed:", path, e);
					const alive = await invoke<string[]>("shelf_prune", { paths: [path] }).catch(() => null);
					if (alive && alive.length === 0) {
						showShelfNotice(shelfLabelsRef.current.shelfPruned);
						removeShelfItem(item.id);
					} else {
						showShelfNotice(shelfLabelsRef.current.shelfOpenError);
					}
				});
			}
		},
		[removeShelfItem, showShelfNotice]
	);

	const handleShelfPointerDown = useCallback(
		(e: React.PointerEvent<HTMLDivElement>, item: ShelfItem) => {
			if (e.button !== 0) return;
			if (item.type !== "file" || !item.path) return;
			if ((e.target as HTMLElement).closest(".shelf-tile-remove")) return;
			e.stopPropagation();
			e.currentTarget.setPointerCapture(e.pointerId);
			shelfPointerRef.current = { id: item.id, x: e.clientX, y: e.clientY, dragging: false };
		},
		[]
	);

	const handleShelfPointerMove = useCallback(
		(e: React.PointerEvent<HTMLDivElement>, item: ShelfItem) => {
			const st = shelfPointerRef.current;
			if (!st || st.id !== item.id || st.dragging) return;
			if (Math.hypot(e.clientX - st.x, e.clientY - st.y) < 6) return;
			if (!item.path) return;
			const path = item.path;
			const icon = shelfThumbs[path]?.thumb ?? shelfDragIcon;
			if (!icon) return;
			st.dragging = true;
			clearShelfCollapse();
			shelfSelfDragRef.current = true;
			const dragStartedAt = Date.now();
			startDrag({ item: [path], icon })
				.catch((err) => console.error("[shelf] drag out failed:", path, err))
				.finally(() => {
					shelfSelfDragRef.current = false;
					const droppedOnSelf = shelfSelfDropAtRef.current >= dragStartedAt;
					if (!droppedOnSelf) {
						releaseNotchHoverRef.current();
						invoke("set_notch_hovered", { hovered: false }).catch(() => {});
					}
				});
		},
		[clearShelfCollapse, shelfDragIcon, shelfThumbs]
	);

	const handleShelfTileClick = useCallback(
		(e: React.MouseEvent<HTMLDivElement>, item: ShelfItem) => {
			e.stopPropagation();
			const st = shelfPointerRef.current;
			shelfPointerRef.current = null;
			if (st && st.id === item.id && st.dragging) return;
			openShelfItem(item);
		},
		[openShelfItem]
	);

	const measureShelfOverflow = useCallback(() => {
		const el = shelfGridRef.current;
		setShelfOverflowing(!!el && el.scrollWidth > 380 - 28 + 1);
	}, []);
	useLayoutEffect(measureShelfOverflow, [shelfItems, notchPanelMode, measureShelfOverflow]);

	const handleShelfWheel = useCallback((e: React.WheelEvent<HTMLDivElement>) => {
		const el = shelfGridRef.current;
		if (!el) return;
		const max = el.scrollWidth - el.clientWidth;
		if (max <= 0) return;
		const unit = e.deltaMode === 1 ? 40 : e.deltaMode === 2 ? el.clientWidth : 1;
		const base = shelfScrollTargetRef.current ?? el.scrollLeft;
		shelfScrollTargetRef.current = Math.max(0, Math.min(max, base + (e.deltaY + e.deltaX) * unit));
		if (shelfScrollRafRef.current !== null) return;
		const step = () => {
			const target = shelfScrollTargetRef.current;
			if (target === null) {
				shelfScrollRafRef.current = null;
				return;
			}
			const diff = target - el.scrollLeft;
			if (Math.abs(diff) < 0.5) {
				el.scrollLeft = target;
				shelfScrollTargetRef.current = null;
				shelfScrollRafRef.current = null;
				return;
			}
			const before = el.scrollLeft;
			el.scrollLeft += diff * 0.22;
			if (el.scrollLeft === before) {
				el.scrollLeft = target;
				shelfScrollTargetRef.current = null;
				shelfScrollRafRef.current = null;
				return;
			}
			shelfScrollRafRef.current = requestAnimationFrame(step);
		};
		shelfScrollRafRef.current = requestAnimationFrame(step);
	}, []);

	// Shelf drag-and-drop plumbing
	const [isDragHovering, setIsDragHovering] = useState(false);
	const [pendingAiDropPaths, setPendingAiDropPaths] = useState<string[]>([]);
	const consumePendingAiDrop = useCallback(() => setPendingAiDropPaths([]), []);

	const shelfPrevModeRef = useRef<NotchPanelMode>("status");
	const shelfPrevOpenRef = useRef(false);
	const shelfDragActiveRef = useRef(false);
	const aiDragPrevModeRef = useRef<NotchPanelMode>("status");
	const aiDragPrevOpenRef = useRef(false);
	const aiDragActiveRef = useRef(false);

	useEffect(() => {
		let unlisteners: (() => void)[] = [];
		let cancelled = false;

		const shouldRouteDropToAi = () =>
			aiChatEnabledRef.current &&
			(notchPanelModeRef.current === "ai-chat" ||
				(!isOpenRef.current && lastPanelRef.current === "ai-chat"));

		const enter = (event: { payload: { paths?: string[]; text?: string } }) => {
			if (cancelled || shelfSelfDragRef.current) return;
			console.info("[shelf] drag-enter:", event.payload.paths ?? event.payload.text);
			setIsDragHovering(true);
			const prev = notchPanelModeRef.current;
			const hasPaths = (event.payload.paths?.length ?? 0) > 0;
			if (hasPaths && shouldRouteDropToAi()) {
				if (!isOpenRef.current || prev !== "ai-chat") {
					aiDragPrevModeRef.current = prev;
					aiDragPrevOpenRef.current = isOpenRef.current;
					aiDragActiveRef.current = true;
					setIsOpen(true);
					setNotchPanelMode("ai-chat");
				}
				return;
			}
			if (prev === "shelf") return;
			shelfPrevModeRef.current = prev;
			shelfPrevOpenRef.current = isOpenRef.current;
			shelfDragActiveRef.current = true;
			setIsOpen(true);
			setNotchPanelMode("shelf");
		};
		const leave = () => {
			if (cancelled) return;
			setIsDragHovering(false);
			if (aiDragActiveRef.current) {
				aiDragActiveRef.current = false;
				if (notchPanelModeRef.current === "ai-chat") {
					setIsOpen(aiDragPrevOpenRef.current);
					setNotchPanelMode(aiDragPrevModeRef.current);
				}
			}
			if (shelfDragActiveRef.current) {
				shelfDragActiveRef.current = false;
				if (notchPanelModeRef.current === "shelf") {
					setIsOpen(shelfPrevOpenRef.current);
					setNotchPanelMode(shelfPrevModeRef.current);
				}
			}
		};
		const drop = (event: { payload: { paths?: string[]; text?: string } }) => {
			if (cancelled) return;
			setIsDragHovering(false);
			const wasAiDrag = aiDragActiveRef.current;
			aiDragActiveRef.current = false;
			shelfDragActiveRef.current = false;
			shelfSelfDropAtRef.current = Date.now();
			const paths = event.payload.paths ?? [];
			const text = event.payload.text;
			if (paths.length > 0 && (wasAiDrag || shouldRouteDropToAi())) {
				setIsOpen(true);
				setNotchPanelMode("ai-chat");
				setPendingAiDropPaths(paths);
				return;
			}
			console.info("[shelf] drop:", paths.length > 0 ? paths : text);
			if (paths.length === 0 && !text) return;
			if (paths.length > 0) addShelfItems(paths);
			if (text) addShelfText(text);
			setIsOpen(true);
			setNotchPanelMode("shelf");
			collapseShelfSoon();
		};

		Promise.all([
			listen<{ paths?: string[]; text?: string }>("shelf-drag-enter", enter),
			listen("shelf-drag-leave", leave),
			listen<{ paths?: string[]; text?: string }>("shelf-drag-drop", drop)
		])
			.then((fns) => {
				if (cancelled) {
					fns.forEach((fn) => fn());
				} else {
					unlisteners = fns;
				}
			})
			.catch((e) => console.error("[shelf] drag-drop listener failed:", e));

		invoke("setup_shelf_drop").catch((e) => console.error("[shelf] drop target setup failed:", e));

		return () => {
			cancelled = true;
			unlisteners.forEach((fn) => fn());
		};
		// eslint-disable-next-line react-hooks/exhaustive-deps
	}, []);

	return {
		shelfItems,
		shelfThumbs,
		shelfNotice,
		shelfOverflowing,
		shelfGridRef,
		shelfNewIdsRef,
		isDragHovering,
		pendingAiDropPaths,
		consumePendingAiDrop,
		clearShelfCollapse,
		measureShelfOverflow,
		handleShelfWheel,
		handleShelfPointerDown,
		handleShelfPointerMove,
		handleShelfTileClick,
		removeShelfItem
	};
}
