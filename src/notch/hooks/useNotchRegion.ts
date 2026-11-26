import { useCallback, useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
	createRegionSender,
	measureElements,
	notchPillBox,
	type NotchPosition,
	type RegionRect,
	type RegionSender
} from "../../windowRegion";
import {
	NOTCH_EDGE_INSET,
	NOTCH_FLOAT_GAP,
	type NotchConverterToastState,
	type NotchPanelMode,
	type NotchTranslationState
} from "../types";
import type { WindowsNotificationItem } from "./useWindowsNotifications";

export interface UseNotchRegionOptions {
	windowLabel: string;
	isOpen: boolean;
	notchPanelMode: NotchPanelMode;
	statusFitWidth: number;
	statusTooltipId?: string;
	isMusicMode: boolean;
	showMusicOnStatusHover: boolean;
	showAthanBanner: boolean;
	isNotificationBanner?: boolean;
	activeNotificationBanner?: WindowsNotificationItem | null;
	calendarMonthRows: number;
	settings: {
		scale: number;
		notchMode: string;
		notchPosition: NotchPosition;
		notchFloating: boolean;
		settingsCornersEnabled: boolean;
		timeFormat24h: boolean;
		statusWidgets: { left: unknown[]; right: unknown[] };
		mediaLayout: "classic" | "compact";
		settingsVisualizerEnabled: boolean;
		settingsAlbumArtEnabled: boolean;
	};
	visibility: {
		isReady: boolean;
		isVisible: boolean;
		isHidden: boolean;
		isExpanded: boolean;
		isImpacted: boolean;
		isHovered: boolean;
	};
	telemetry: {
		showPowerPulse: boolean;
		showLowBatteryPulse: boolean;
		showUpdatePulse: boolean;
	};
	media: {
		isPlaying: boolean;
		mediaInfo: { has_media: boolean; duration_ms?: number };
		compactVolumeExpanded: boolean;
	};
	shelf: {
		shelfItems: unknown[];
		shelfOverflowing: boolean;
	};
	toasts: {
		notchTranslation: NotchTranslationState | null;
		notchConverterToast: NotchConverterToastState | null;
	};
}

export function useNotchRegion(opts: UseNotchRegionOptions) {
	const {
		windowLabel,
		isOpen,
		notchPanelMode,
		statusFitWidth,
		statusTooltipId,
		isMusicMode,
		showMusicOnStatusHover,
		showAthanBanner,
		isNotificationBanner = false,
		activeNotificationBanner = null,
		calendarMonthRows,
		settings,
		visibility,
		telemetry,
		media,
		shelf,
		toasts
	} = opts;
	const {
		scale,
		notchMode,
		notchPosition,
		notchFloating,
		settingsCornersEnabled,
		timeFormat24h,
		mediaLayout,
		settingsVisualizerEnabled,
		settingsAlbumArtEnabled
	} = settings;
	const statusWidgetsLeftCount = settings.statusWidgets.left.length;
	const statusWidgetsRightCount = settings.statusWidgets.right.length;
	const { isReady, isVisible, isHidden, isExpanded, isImpacted, isHovered } = visibility;
	const { showPowerPulse, showLowBatteryPulse, showUpdatePulse } = telemetry;
	const { isPlaying, compactVolumeExpanded } = media;
	const hasMedia = media.mediaInfo.has_media;
	const mediaDurationMs = media.mediaInfo.duration_ms;
	const shelfItemsCount = shelf.shelfItems.length;
	const shelfOverflowing = shelf.shelfOverflowing;
	const { notchTranslation, notchConverterToast } = toasts;

	const notchRef = useRef<HTMLDivElement>(null);
	const musicBubbleRef = useRef<HTMLButtonElement>(null);
	const shelfBubbleRef = useRef<HTMLButtonElement>(null);
	const reportNotchRect = useRef<() => void>(() => {});
	const lastReportedNotchRectRef = useRef("");
	const targetBoxRef = useRef({ width: 34, height: 34, y: 250, visible: false });
	const pillTargetRef = useRef<RegionRect | null>(null);
	const sendNotchRegionRef = useRef<RegionSender | null>(null);

	const getNotchRegionSender = useCallback((): RegionSender => {
		if (!sendNotchRegionRef.current) {
			sendNotchRegionRef.current = createRegionSender((rects) => {
				invoke("set_window_region", { rects }).catch(() => {});
			});
		}
		return sendNotchRegionRef.current;
	}, []);

	useEffect(() => {
		getNotchRegionSender();
		return () => {
			sendNotchRegionRef.current?.dispose();
			sendNotchRegionRef.current = null;
		};
	}, [getNotchRegionSender]);

	const updateNotchRegion = useCallback(() => {
		const wanted: RegionRect[] = [];
		if (pillTargetRef.current) wanted.push(pillTargetRef.current);
		if (targetBoxRef.current.visible && targetBoxRef.current.y >= 0 && notchRef.current) {
			const r = notchRef.current.getBoundingClientRect();
			if (r.width > 0 && r.height > 0) {
				const pad = 24 * scale;
				wanted.push({
					x: r.left - pad,
					y: Math.max(0, r.top),
					width: r.width + pad * 2,
					height: r.height + pad
				});
			}
		}
		wanted.push(
			...measureElements([
				[".activity-bubble", 16],
				[".status-tooltip", 28],
				[".screen-corner", 0]
			])
		);
		getNotchRegionSender()(wanted);
	}, [scale, getNotchRegionSender]);

	useEffect(() => {
		let disposed = false;
		let rafId: number | null = null;
		let throttleTimer: ReturnType<typeof setTimeout> | null = null;
		let lastRunAt = 0;
		const THROTTLE_MS = 58;

		const flushUpdateRect = () => {
			if (disposed) return;
			lastRunAt = performance.now();
			if (notchRef.current && windowLabel) {
				const rects = [notchRef.current, musicBubbleRef.current, shelfBubbleRef.current]
					.filter((el): el is NonNullable<typeof el> => el !== null)
					.map((el) => el.getBoundingClientRect());
				let left = Math.min(...rects.map((r) => r.left));
				let top = Math.min(...rects.map((r) => r.top));
				let right = Math.max(...rects.map((r) => r.right));
				let bottom = Math.max(...rects.map((r) => r.bottom));

				const tb = targetBoxRef.current;
				if (tb.visible && tb.y >= 0) {
					const targetW = tb.width * scale;
					const targetH = tb.height * scale;
					const targetLeft =
						notchPosition === "left"
							? NOTCH_EDGE_INSET * scale
							: notchPosition === "right"
								? window.innerWidth - targetW - NOTCH_EDGE_INSET * scale
								: (window.innerWidth - targetW) / 2;
					const targetTop = tb.y * scale;
					left = Math.min(left, targetLeft);
					top = Math.min(Math.max(0, top), targetTop);
					right = Math.max(right, targetLeft + targetW);
					bottom = Math.max(bottom, targetTop + targetH);
				}

				const payload = {
					x: Math.round(left),
					y: Math.round(top),
					width: Math.round(right - left),
					height: Math.round(bottom - top)
				};
				const key = `${payload.x},${payload.y},${payload.width},${payload.height}`;
				if (key !== lastReportedNotchRectRef.current) {
					lastReportedNotchRectRef.current = key;
					invoke("update_notch_rect", { rect: payload }).catch(() => {});
				}
				updateNotchRegion();
			}
		};

		const scheduleFrame = () => {
			if (disposed || rafId !== null) return;
			rafId = requestAnimationFrame(() => {
				rafId = null;
				flushUpdateRect();
			});
		};

		const scheduleThrottled = () => {
			if (disposed) return;
			const elapsed = performance.now() - lastRunAt;
			if (elapsed >= THROTTLE_MS) {
				if (throttleTimer !== null) {
					clearTimeout(throttleTimer);
					throttleTimer = null;
				}
				scheduleFrame();
			} else if (throttleTimer === null) {
				throttleTimer = setTimeout(() => {
					throttleTimer = null;
					scheduleFrame();
				}, THROTTLE_MS - elapsed);
			}
		};

		reportNotchRect.current = scheduleFrame;

		flushUpdateRect();
		window.addEventListener("resize", scheduleThrottled);
		const observer = new ResizeObserver(scheduleThrottled);
		if (notchRef.current) observer.observe(notchRef.current);

		return () => {
			disposed = true;
			if (rafId !== null) cancelAnimationFrame(rafId);
			if (throttleTimer !== null) clearTimeout(throttleTimer);
			window.removeEventListener("resize", scheduleThrottled);
			observer.disconnect();
		};
	}, [isExpanded, isHidden, windowLabel, scale, notchPosition, updateNotchRegion]);

	const isCalendarMode = notchPanelMode === "calendar";
	const clock24hTrim = timeFormat24h ? 16 : 0;

	const getDynamicWidth = () => {
		if (showAthanBanner) return isOpen ? 420 : 260;
		if (notchPanelMode === "translator" && notchTranslation) {
			if (notchTranslation.status === "loading") return 260;
			return notchTranslation.text.length > 260 ? 480 : 420;
		}
		if (notchPanelMode === "converter" && notchConverterToast) return 360;
		if (isNotificationBanner && activeNotificationBanner) return 420;
		if (isCalendarMode) return 480;
		if (notchPanelMode === "prayer" && isOpen) return 480;
		if (notchPanelMode === "tasks" && isOpen) return 480;
		if (notchPanelMode === "ai-chat" && isOpen) return 480;
		if (notchPanelMode === "shelf") return 380;
		if (notchPanelMode === "command-center" && isOpen) return 350;
		if (notchPanelMode === "notifications") return 370;
		if (
			notchPanelMode === "wifi" ||
			notchPanelMode === "bluetooth"
		)
			return 350;
		if (showMusicOnStatusHover) {
			return 170 + (settingsVisualizerEnabled ? 30 : 0);
		}
		if (notchPanelMode === "status" && isHovered) {
			const totalWidgets = statusWidgetsLeftCount + statusWidgetsRightCount;
			return Math.max(Math.min(200 + totalWidgets * 50, 380) - clock24hTrim, statusFitWidth);
		}
		if (isMusicMode && isOpen) return mediaLayout === "compact" ? 300 : 340;
		if ((showPowerPulse || showLowBatteryPulse || showUpdatePulse) && !isHovered && notchMode !== "peek")
			return 200;

		let w = 140 - clock24hTrim;
		if (isMusicMode) {
			if (settingsVisualizerEnabled && isPlaying) w += 30;
			if (settingsAlbumArtEnabled) w += 30;
		}

		return w;
	};

	const getDynamicHeight = () => {
		if (showAthanBanner) return isOpen ? 116 : 36;
		if (!isExpanded || !isVisible || isHidden) {
			return isImpacted ? 28.9 : 44.2;
		}
		if (notchPanelMode === "translator" && notchTranslation) {
			if (notchTranslation.status === "loading") return 88;
			const lineChars = notchTranslation.text.length > 260 ? 50 : 42;
			const explicitLines = notchTranslation.text.split("\n").length;
			const wrappedLines = Math.ceil(notchTranslation.text.length / lineChars);
			const estLines = Math.max(2, Math.min(8, Math.max(explicitLines, wrappedLines)));
			const bodyH = estLines * ((notchTranslation.fontSize || 15) + 8);
			return Math.min(268, Math.max(146, 36 + 56 + bodyH));
		}
		if (notchPanelMode === "converter" && notchConverterToast) {
			return notchConverterToast.status === "failed" && notchConverterToast.error ? 114 : 102;
		}
		if (isNotificationBanner && activeNotificationBanner) {
			const bodyText = activeNotificationBanner.body.trim();
			const bodyLines = bodyText
				? Math.min(3, Math.max(bodyText.split("\n").length, Math.ceil(bodyText.length / 46)))
				: 0;
			const actionsH = activeNotificationBanner.actions.length > 0 ? 34 : 0;
			const bodyH = bodyLines * 17;
			return Math.min(196, Math.max(106, 36 + 52 + bodyH + actionsH));
		}
		if (notchPanelMode === "calendar") return calendarMonthRows >= 6 ? 305 : 273;
		if (notchPanelMode === "prayer") return isOpen ? 273 : 36;
		if (notchPanelMode === "tasks") return isOpen ? 284 : 36;
		if (notchPanelMode === "ai-chat") return isOpen ? 310 : 36;
		if (notchPanelMode === "shelf") {
			if (shelfItemsCount === 0) return 130;
			return shelfOverflowing ? 190 : 176;
		}
		if (notchPanelMode === "command-center") return isOpen ? 230 : 36;
		if (notchPanelMode === "wifi" || notchPanelMode === "bluetooth") return 300;
		if (notchPanelMode === "notifications") return 310;
		if (notchPanelMode === "status") return 36;
		if (isMusicMode && isOpen) {
			const hasProgressBar = (mediaDurationMs ?? 0) > 0;
			let h = mediaLayout === "compact" ? (hasProgressBar ? 132 : 116) : 120;
			if (mediaLayout === "compact") {
				if (compactVolumeExpanded) h += 36;
			}
			return h;
		}
		return 36;
	};

	const pillTargetY = !isReady
		? 250
		: isVisible
			? isHidden
				? -100
				: notchFloating && isImpacted
					? NOTCH_FLOAT_GAP
					: 0
			: -150;
	const pillTargetWidth = !isReady
		? 34
		: (isExpanded && isVisible && !isHidden) || showAthanBanner
			? getDynamicWidth()
			: isImpacted
				? 39.1
				: 30.6;
	const pillTargetHeight = !isReady ? 34 : getDynamicHeight();
	const pillBottomRadius =
		isCalendarMode ||
		notchPanelMode === "prayer" ||
		notchPanelMode === "tasks" ||
		notchPanelMode === "ai-chat" ||
		notchPanelMode === "translator" ||
		(showAthanBanner && isOpen)
			? 26
			: notchPanelMode === "converter" || isNotificationBanner
				? 22
				: 18;

	targetBoxRef.current = {
		width: pillTargetWidth,
		height: pillTargetHeight,
		y: pillTargetY,
		visible: isVisible && !isHidden
	};

	pillTargetRef.current = notchPillBox(
		window.innerWidth,
		scale,
		pillTargetY,
		pillTargetWidth,
		pillTargetHeight,
		24,
		notchPosition,
		NOTCH_EDGE_INSET
	);

	// Sync window region whenever target geometry or floating chrome changes.
	useEffect(() => {
		if (windowLabel) reportNotchRect.current();
	}, [
		windowLabel,
		isReady,
		isVisible,
		isHidden,
		isExpanded,
		isImpacted,
		isHovered,
		isOpen,
		notchPanelMode,
		notchPosition,
		pillTargetY,
		pillTargetWidth,
		pillTargetHeight,
		scale,
		notchFloating,
		settingsCornersEnabled,
		statusTooltipId,
		hasMedia,
		shelfItemsCount,
		showAthanBanner,
		isNotificationBanner,
		activeNotificationBanner?.id,
		activeNotificationBanner?.actions.length,
		notchTranslation?.id,
		notchTranslation?.status,
		notchTranslation?.text,
		notchConverterToast?.id,
		notchConverterToast?.status
	]);

	return {
		notchRef,
		musicBubbleRef,
		shelfBubbleRef,
		reportNotchRect,
		pillTargetY,
		pillTargetWidth,
		pillTargetHeight,
		pillBottomRadius
	};
}
