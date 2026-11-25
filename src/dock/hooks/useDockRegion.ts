import { useCallback, useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { AppInfo } from "../../dockApps";
import type { DockExtra } from "../../dockExtras";
import {
	createRegionSender,
	measureElements,
	padRect,
	type RegionRect,
	type RegionSender
} from "../../windowRegion";
import type { DockContextMenuState, DockPreviewData } from "../utils";

export interface UseDockRegionOptions {
	dockRef: React.RefObject<HTMLDivElement | null>;
	menuRef: React.RefObject<HTMLDivElement | null>;
	popupRef: React.RefObject<HTMLDivElement | null>;
	isExpanded: boolean;
	isHidden: boolean;
	isVisible: boolean;
	isAdaptive: boolean;
	isDragging: boolean;
	scale: number;
	viewportWidth: number;
	hoveredApp: string | null;
	previewData: DockPreviewData | null;
	contextMenu: DockContextMenuState | null;
	menuPos: { left: number; top: number } | null;
	activeSubmenu: string | null;
	toast: string | null;
	showAddPopup: boolean;
	popupBottom: number;
	pinnedApps: AppInfo[];
	activeApps: AppInfo[];
	activeOrder: string[];
	dockExtras: DockExtra[];
	dockExtrasPosition: string;
	dockIconOnly: boolean;
	dockSeparatorEnabled: boolean;
	dockTaskView: boolean;
}

export function useDockRegion({
	dockRef,
	menuRef,
	popupRef,
	isExpanded,
	isHidden,
	isVisible,
	isAdaptive,
	isDragging,
	scale,
	viewportWidth,
	hoveredApp,
	previewData,
	contextMenu,
	menuPos,
	activeSubmenu,
	toast,
	showAddPopup,
	popupBottom,
	pinnedApps,
	activeApps,
	activeOrder,
	dockExtras,
	dockExtrasPosition,
	dockIconOnly,
	dockSeparatorEnabled,
	dockTaskView
}: UseDockRegionOptions) {
	// The tallest the expanded bar has been, which sets the region's bottom band.
	const dockBandHeightRef = useRef(0);
	const sendDockRegionRef = useRef<RegionSender | null>(null);
	const getDockRegionSender = useCallback((): RegionSender => {
		if (!sendDockRegionRef.current) {
			sendDockRegionRef.current = createRegionSender((rects) => {
				invoke("set_window_region", { rects }).catch(() => {});
			});
		}
		return sendDockRegionRef.current;
	}, []);

	useEffect(() => {
		getDockRegionSender();
		return () => {
			sendDockRegionRef.current?.dispose();
			sendDockRegionRef.current = null;
		};
	}, [getDockRegionSender]);

	useEffect(() => {
		const updateRect = () => {
			if (dockRef.current) {
				const rect = dockRef.current.getBoundingClientRect();
				const hasPreview = !!previewData;
				invoke("update_dock_rect", {
					rect: {
						x: Math.round(rect.x) - (hasPreview ? 500 : 0),
						y: Math.round(rect.y) - (hasPreview ? 320 : 0),
						width: Math.round(rect.width) + (hasPreview ? 1000 : 0),
						height: Math.round(rect.height) + (hasPreview ? 320 : 0)
					}
				}).catch(() => {});
			}
		};

		updateRect();
		window.addEventListener("resize", updateRect);
		const observer = new ResizeObserver(updateRect);
		if (dockRef.current) observer.observe(dockRef.current);

		return () => {
			window.removeEventListener("resize", updateRect);
			observer.disconnect();
		};
	}, [dockRef, pinnedApps, activeApps, isHidden, previewData, scale]);

	// Clip the dock window to what it draws (see window_region.rs). The bar
	// gets a full-width band along the bottom, as tall as the expanded bar plus
	// room for the icons' lift and tooltips above it, so its reveal and width
	// animations are never clipped; the click-through switching still keeps
	// the band clear unless the cursor is at the dock. The floating parts are
	// measured, padded for their shadows. While an icon is dragged the whole
	// window is included so the dragged icon isn't clipped.
	useEffect(() => {
		const rafId = requestAnimationFrame(() => {
			const bar = dockRef.current?.getBoundingClientRect();
			if (bar && isExpanded && !isHidden && isVisible) {
				dockBandHeightRef.current = Math.max(dockBandHeightRef.current, bar.height);
			}
			const band = (dockBandHeightRef.current || 72 * scale) + 64 * scale;
			const wanted: RegionRect[] = [
				{ x: 0, y: window.innerHeight - band, width: window.innerWidth, height: band }
			];
			if (isDragging) {
				wanted.push({ x: 0, y: 0, width: window.innerWidth, height: window.innerHeight });
			}
			wanted.push(
				...measureElements([
					[".preview-tooltip", 40],
					[".context-menu", 34],
					[".submenu", 34],
					[".dock-toast", 20]
				])
			);
			// The Add App popup grows from scaleY 0, and that animation doesn't
			// re-render the dock, so its own box would be measured collapsed. Its
			// anchor isn't transformed and is exactly as tall as the open popup, so
			// the height comes from there and the width from the popup itself.
			const popup = popupRef.current;
			const anchor = popup?.parentElement;
			if (popup && anchor) {
				const p = popup.getBoundingClientRect();
				const a = anchor.getBoundingClientRect();
				wanted.push(padRect({ x: p.left, y: a.top, width: p.width, height: a.height }, 40));
			}
			getDockRegionSender()(wanted);
		});
		return () => cancelAnimationFrame(rafId);
	}, [
		dockRef,
		popupRef,
		isExpanded,
		isHidden,
		isVisible,
		isAdaptive,
		isDragging,
		scale,
		viewportWidth,
		hoveredApp,
		previewData,
		contextMenu,
		menuPos,
		activeSubmenu,
		toast,
		showAddPopup,
		popupBottom,
		pinnedApps,
		activeApps,
		activeOrder,
		dockExtras,
		dockExtrasPosition,
		dockIconOnly,
		dockSeparatorEnabled,
		dockTaskView,
		getDockRegionSender
	]);

	useEffect(() => {
		let open = false;
		let rect = null;

		if (contextMenu && menuRef.current) {
			const r = menuRef.current.getBoundingClientRect();
			rect = {
				x: Math.round(r.x),
				y: Math.round(r.y),
				width: Math.round(r.width + (activeSubmenu ? 160 : 0)),
				height: Math.round(r.height)
			};
			open = true;
		} else if (showAddPopup && popupRef.current) {
			const r = popupRef.current.getBoundingClientRect();
			rect = {
				x: Math.round(r.x),
				y: Math.round(r.y),
				width: Math.round(r.width),
				height: Math.round(r.height)
			};
			open = true;
		}

		invoke("set_menu_open", { open, rect }).catch(() => {});
	}, [menuRef, popupRef, contextMenu, menuPos, showAddPopup, pinnedApps, activeApps, activeSubmenu, scale]);
}
