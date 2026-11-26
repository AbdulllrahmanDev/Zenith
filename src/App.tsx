import { AnimatePresence, motion } from "framer-motion";
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import "./App.css";
import { initTheme } from "./theme";
import { useI18n } from "./i18n";
import { useWeather } from "./hooks/useWeather";
import { EdgeSurface } from "./components/EdgeSurface";
import { WifiPanel } from "./components/WifiPanel";
import { BluetoothPanel } from "./components/BluetoothPanel";
import { PrayerTimesPanel } from "./components/PrayerTimesPanel";
import { TasksNotchPanel } from "./components/TasksNotchPanel";
import { AiChatNotchPanel } from "./components/AiChatNotchPanel";
import { AthanNotchBanner } from "./components/AthanNotchBanner";
import { NotificationPanel } from "./components/NotificationPanel";
import { formatPrayerTime, usePrayerTimes } from "./hooks/usePrayerTimes";
import { NOTCH_EDGE_INSET, NOTCH_PANELS, asNotchPanel, type NotchPanel, type NotchPanelMode } from "./notch/types";
import { useNotchSettings } from "./notch/hooks/useNotchSettings";
import { useNotchVisibility } from "./notch/hooks/useNotchVisibility";
import { useNotchToasts } from "./notch/hooks/useNotchToasts";
import { useSystemTelemetry } from "./notch/hooks/useSystemTelemetry";
import { useMediaState } from "./notch/hooks/useMediaState";
import { useNotchTimer } from "./notch/hooks/useNotchTimer";
import { useNotchShelf } from "./notch/hooks/useNotchShelf";
import { useNotchRegion } from "./notch/hooks/useNotchRegion";
import { NotchStatusBar } from "./notch/components/NotchStatusBar";
import { NotchMediaPanel } from "./notch/components/NotchMediaPanel";
import { NotchCommandCenter } from "./notch/components/NotchCommandCenter";
import { NotchCalendarPanel, calendarMonthRows } from "./notch/components/NotchCalendarPanel";
import { NotchShelfPanel } from "./notch/components/NotchShelfPanel";
import { NotchActivityBubbles, NotchConverterToast, NotchTranslatorToast } from "./notch/components/NotchActivityBubbles";
import { NotchNotificationBanner } from "./notch/components/NotchNotificationBanner";
import { useWindowsNotifications } from "./notch/hooks/useWindowsNotifications";

export { Visualizer } from "./notch/components/Visualizer";

const PANEL_TRANSITION = { type: "spring" as const, stiffness: 400, damping: 30 };
const PANEL_EXIT = { opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } };
const WHEEL_PASSTHROUGH =
	".calendar-grid, .timer-column, .shelf-content, .qp-list, .prayer-split-view, .tasks-content-pane, .ai-chat-messages, .ai-chat-history-list, .ai-chat-staged-row, .ai-chat-input, .translator-notch-content, .converter-notch-content, .notification-notch-body, .notif-inbox-list";
const NOTCH_INITIAL = {
	y: 250, width: 30.6, height: 44.2,
	borderTopLeftRadius: 18, borderTopRightRadius: 18, borderBottomLeftRadius: 18, borderBottomRightRadius: 18,
	scaleX: 1, scaleY: 1, opacity: 0
};
const NOTCH_TRANSITION = {
	width: { type: "spring" as const, stiffness: 400, damping: 31 },
	height: { type: "spring" as const, stiffness: 450, damping: 29 },
	y: { type: "spring" as const, stiffness: 550, damping: 45, mass: 0.8, restDelta: 0.001 },
	opacity: { duration: 0.2 },
	borderTopLeftRadius: { type: "spring" as const, stiffness: 1000, damping: 40 },
	borderTopRightRadius: { type: "spring" as const, stiffness: 1000, damping: 40 },
	borderBottomLeftRadius: { type: "spring" as const, stiffness: 1000, damping: 40 },
	borderBottomRightRadius: { type: "spring" as const, stiffness: 1000, damping: 40 },
	default: { type: "spring" as const, stiffness: 500, damping: 30, mass: 1 }
};

function NotchPanelSlot({
	show, slotKey, className, stopClick, children
}: {
	show: boolean; slotKey: string; className?: string; stopClick?: boolean; children: React.ReactNode;
}) {
	return (
		<AnimatePresence>
			{show && (
				<motion.div
					key={slotKey} className={className} onClick={stopClick ? (e) => e.stopPropagation() : undefined}
					initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={PANEL_EXIT} transition={PANEL_TRANSITION}
				>
					{children}
				</motion.div>
			)}
		</AnimatePresence>
	);
}

function App() {
	const { t, lang } = useI18n();
	const nu = t.notchUi;

	useEffect(() => initTheme(), []);

	const [windowLabel, setWindowLabel] = useState<string>("");
	const [isOpen, setIsOpen] = useState(false);
	const isOpenRef = useRef(false);
	isOpenRef.current = isOpen;
	const [notchPanelMode, setNotchPanelMode] = useState<NotchPanelMode>("status");
	const notchPanelModeRef = useRef<NotchPanelMode>("status");
	notchPanelModeRef.current = notchPanelMode;
	const restingModeRef = useRef<NotchPanelMode>("status");

	const isOverlappedRef = useRef(false);
	const notchTranslationOpenRef = useRef(false);
	const notchConverterOpenRef = useRef(false);
	const [notificationBannerOpen, setNotificationBannerOpen] = useState(false);
	const triggerEventPeekRef = useRef<(duration?: number) => void>(() => {});
	const triggerEventPeek = useCallback((d?: number) => triggerEventPeekRef.current(d), []);

	const settings = useNotchSettings({ windowLabel, isOverlappedRef, triggerEventPeek });
	const weather = useWeather(settings.settingsWeatherEnabled);
	const prayerTimes = usePrayerTimes({ owner: windowLabel === "main" || windowLabel === "" });
	const showAthanBanner = prayerTimes.athanBannerVisible;

	const visibility = useNotchVisibility({
		windowLabel, setWindowLabel, notchMode: settings.notchMode, notchWorkDelay: settings.notchWorkDelay,
		showAthanBanner, setIsOpen, isOpenRef, notchPanelModeRef, restingModeRef,
		rememberPanelEnabledRef: settings.rememberPanelEnabledRef, rememberPanelRef: settings.rememberPanelRef,
		setNotchPanelMode, isOverlappedRef,
		notchTranslationOpen: notchPanelMode === "translator", notchConverterOpen: notchPanelMode === "converter",
		notificationBannerOpen,
		notchTranslationOpenRef, notchConverterOpenRef
	});
	triggerEventPeekRef.current = visibility.triggerEventPeek;

	const toasts = useNotchToasts({
		windowLabel, notchMode: settings.notchMode, isVisible: visibility.isVisible, isVisibleRef: visibility.isVisibleRef,
		isHovered: visibility.isHovered, isNotchHovered: visibility.isNotchHovered, notchPanelMode, setIsOpen,
		setNotchPanelMode, restingModeRef, triggerEventPeek: visibility.triggerEventPeek,
		notchTranslationOpenRef, notchConverterOpenRef
	});

	const canShowNotificationBanner =
		!showAthanBanner && !isOpen && (notchPanelMode === "status" || notchPanelMode === "music");
	const winNotifications = useWindowsNotifications({
		windowLabel,
		notificationsEnabled: settings.notificationsEnabled,
		notificationsNotchEnabled: settings.notificationsNotchEnabled,
		notificationsSilent: settings.notificationsSilent,
		isHovered: visibility.isHovered,
		isNotchHovered: visibility.isNotchHovered,
		isVisible: visibility.isVisible,
		canShowBanner: canShowNotificationBanner,
		triggerEventPeek: visibility.triggerEventPeek
	});
	const showNotificationBanner = Boolean(winNotifications.activeBanner) && canShowNotificationBanner;

	useEffect(() => {
		setNotificationBannerOpen(showNotificationBanner);
	}, [showNotificationBanner]);

	const telemetry = useSystemTelemetry({
		windowLabel, isNativeVisible: visibility.isNativeVisible, isVisible: visibility.isVisible,
		isHidden: visibility.isHidden, isReady: visibility.isReady, isOpen, notchPanelMode,
		notchMode: settings.notchMode, timeFormat24h: settings.timeFormat24h,
		lowBatteryThreshold: settings.lowBatteryThreshold, statusWidgets: settings.statusWidgets,
		triggerEventPeek: visibility.triggerEventPeek
	});

	const media = useMediaState({
		settingsMusicModeEnabled: settings.settingsMusicModeEnabled, notchMode: settings.notchMode,
		mediaLayout: settings.mediaLayout, isHovered: visibility.isHovered, notchPanelMode,
		triggerEventPeek: visibility.triggerEventPeek
	});

	const timer = useNotchTimer({
		settingsTimerSoundEnabled: settings.settingsTimerSoundEnabled, notchMode: settings.notchMode,
		timeFormat24h: settings.timeFormat24h, lang, triggerEventPeek: visibility.triggerEventPeek
	});

	const [dndActive, setDndActive] = useState(false);
	const [statusFitWidth, setStatusFitWidth] = useState(0);
	const [statusTooltipId, setStatusTooltipId] = useState<string | undefined>(undefined);

	const panelAvailable = (panel: NotchPanel) => {
		if (panel === "calendar") return settings.settingsCalendarEnabled;
		if (panel === "prayer") return settings.settingsPrayerEnabled;
		if (panel === "tasks") return settings.tasksConfig.enabled;
		if (panel === "ai-chat") return settings.aiChatConfig.enabled;
		return true;
	};

	const openingPanel = (): NotchPanel => {
		const preferred = settings.rememberPanelEnabled
			? settings.lastPanel ?? settings.defaultPanel
			: settings.defaultPanel;
		return panelAvailable(preferred) ? preferred : "command-center";
	};

	const openNotch = (view: NotchPanel | "music" | "shelf") => {
		if (notchPanelMode === "translator" || notchPanelMode === "converter") return;
		setIsOpen(true);
		setNotchPanelMode(view);
	};

	const shelf = useNotchShelf({
		shelfPersist: settings.shelfPersist, isOpen, isOpenRef, setIsOpen, notchPanelMode, notchPanelModeRef,
		setNotchPanelMode, restingModeRef, lastPanelRef: settings.lastPanelRef,
		aiChatEnabledRef: settings.aiChatEnabledRef, openingPanel, releaseNotchHover: visibility.releaseNotchHover,
		shelfLabels: { shelfCopied: nu.shelfCopied, shelfPruned: nu.shelfPruned, shelfOpenError: nu.shelfOpenError }
	});

	const lastScrollTime = useRef(0);
	const cycleNotchPanelMode = (direction: 1 | -1) => {
		if (notchPanelMode === "translator" || notchPanelMode === "converter") return false;
		const panels = NOTCH_PANELS.filter(panelAvailable);
		const idx = panels.indexOf(notchPanelMode as NotchPanel);
		const nextMode = idx === -1 ? openingPanel() : panels[(idx + direction + panels.length) % panels.length];
		setIsOpen(true);
		setNotchPanelMode(nextMode);
		return true;
	};

	const cyclePanel = (direction: 1 | -1) => {
		const panels = NOTCH_PANELS.filter(panelAvailable);
		const index = panels.indexOf(notchPanelMode as NotchPanel);
		if (index === -1 || panels.length < 2) return;
		setNotchPanelMode(panels[(index + direction + panels.length) % panels.length]);
	};

	const handleWheel = (e: React.WheelEvent) => {
		if ((e.target as HTMLElement).closest(WHEEL_PASSTHROUGH)) return;
		const now = Date.now();
		if (now - lastScrollTime.current < 250) return;
		const delta = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
		if (Math.abs(delta) < 5) return;
		if (cycleNotchPanelMode(delta > 0 ? 1 : -1)) lastScrollTime.current = now;
	};

	const peekMuted = settings.notchMode === "peek" && !visibility.isHovered;
	const musicActivity =
		!peekMuted && settings.settingsMusicModeEnabled && settings.settingsMusicCompactNotch &&
		media.mediaInfo.has_media && media.musicActivityVisible;
	const collapsedMode = musicActivity && !timer.timerActive ? "music" : "status";
	const showMusicBubble =
		musicActivity && timer.timerActive && !isOpen && visibility.isVisible && !visibility.isHidden && !showAthanBanner;
	const showShelfBubble =
		shelf.shelfItems.length > 0 && !isOpen && visibility.isVisible && !visibility.isHidden && !showAthanBanner;
	restingModeRef.current = collapsedMode;

	const wasAthanBannerVisibleRef = useRef(false);
	useEffect(() => {
		if (!wasAthanBannerVisibleRef.current && showAthanBanner) {
			setIsOpen(true);
			visibility.triggerEventPeek(15000);
		}
		if (wasAthanBannerVisibleRef.current && !showAthanBanner) {
			setIsOpen(false);
			setNotchPanelMode(collapsedMode);
		}
		wasAthanBannerVisibleRef.current = showAthanBanner;
	}, [showAthanBanner, collapsedMode, visibility.triggerEventPeek]);

	useEffect(() => {
		const unavailable =
			(notchPanelMode === "calendar" && !settings.settingsCalendarEnabled) ||
			(notchPanelMode === "tasks" && !settings.tasksConfig.enabled) ||
			(notchPanelMode === "ai-chat" && !settings.aiChatConfig.enabled) ||
			(notchPanelMode === "prayer" && !settings.settingsPrayerEnabled) ||
			(notchPanelMode === "music" && !(settings.settingsMusicModeEnabled && media.mediaInfo.has_media));
		if (unavailable) setNotchPanelMode(isOpen ? openingPanel() : collapsedMode);
	}, [
		settings.settingsCalendarEnabled, settings.tasksConfig.enabled, settings.aiChatConfig.enabled,
		settings.settingsPrayerEnabled, settings.settingsMusicModeEnabled, media.mediaInfo.has_media,
		notchPanelMode, isOpen
	]);

	useEffect(() => {
		if (isOpen || notchTranslationOpenRef.current || notchConverterOpenRef.current) return;
		if (notchPanelMode !== collapsedMode && notchPanelMode !== "shelf") setNotchPanelMode(collapsedMode);
	}, [collapsedMode, notchPanelMode, isOpen]);

	const openSystemTray = useCallback(async (e: React.MouseEvent) => {
		e.stopPropagation();
		try { await invoke("open_system_tray"); } catch (err) { console.error("Failed to open system tray:", err); }
	}, []);

	const openSettingsWindow = useCallback(async () => {
		try { await invoke("open_settings_window"); } catch (err) { console.error("Failed to open settings window:", err); }
	}, []);

	const toggleCalendarMode = (e: React.MouseEvent) => {
		e.stopPropagation();
		if (timer.isTimerFinished) { timer.resetTimer(); return; }
		if (!isOpen) openNotch(openingPanel());
		else if (settings.settingsCalendarEnabled) setNotchPanelMode("calendar");
	};

	const isMusicMode = media.mediaInfo.has_media && notchPanelMode === "music" && settings.settingsMusicModeEnabled;
	const showMusicOnStatusHover =
		!isOpen && visibility.isHovered && notchPanelMode === "status" && settings.settingsMusicModeEnabled &&
		media.mediaInfo.has_media && (!media.musicActivityVisible || !settings.settingsMusicCompactNotch);
	const showCompactMusicIcons = isMusicMode || showMusicOnStatusHover;
	const isCalendarMode = notchPanelMode === "calendar";
	const showPanelArrows =
		isOpen && asNotchPanel(notchPanelMode) !== null && NOTCH_PANELS.filter(panelAvailable).length > 1;

	const region = useNotchRegion({
		windowLabel, isOpen, notchPanelMode, statusFitWidth, statusTooltipId, isMusicMode,
		showMusicOnStatusHover, showAthanBanner,
		isNotificationBanner: showNotificationBanner,
		activeNotificationBanner: winNotifications.activeBanner,
		calendarMonthRows, settings, visibility,
		telemetry, media, shelf, toasts
	});

	return (
		<div className="screen" style={{ overflow: "hidden" }}>
			<AnimatePresence>
				{visibility.isVisible && settings.settingsCornersEnabled && (
					<>
						<motion.div className="screen-corner top-left" initial={{ opacity: 0 }} animate={{ opacity: 1, filter: "blur(0px)" }} exit={{ opacity: 0, filter: "blur(10px)" }} />
						<motion.div className="screen-corner top-right" initial={{ opacity: 0 }} animate={{ opacity: 1, filter: "blur(0px)" }} exit={{ opacity: 0, filter: "blur(10px)" }} />
					</>
				)}
			</AnimatePresence>

			<div style={{ zoom: settings.scale, width: "100%", display: "flex", position: "relative" }}>
				<div
					className="notch-anchor"
					style={{
						marginLeft: settings.notchPosition === "left" ? NOTCH_EDGE_INSET : "auto",
						marginRight: settings.notchPosition === "right" ? NOTCH_EDGE_INSET : "auto"
					}}
				>
					<motion.div
						ref={region.notchRef}
						className={`zenith-notch ${visibility.isHovered ? "expanded" : ""} ${visibility.isImpacted ? "is-impacted" : ""} ${shelf.isDragHovering ? "drag-hover" : ""} ${notchPanelMode === "translator" && toasts.notchTranslation ? "is-translator" : ""} ${notchPanelMode === "converter" && toasts.notchConverterToast ? `is-converter is-converter-${toasts.notchConverterToast.status}` : ""} ${showNotificationBanner ? "is-notification-banner" : ""}`}
						onMouseEnter={() => { if (!(settings.notchMode === "work" && visibility.isHidden)) visibility.setIsNotchHovered(true); }}
						onMouseLeave={() => visibility.setIsNotchHovered(false)}
						onWheel={handleWheel}
						initial={NOTCH_INITIAL}
						animate={{
							y: region.pillTargetY, width: region.pillTargetWidth, height: region.pillTargetHeight,
							opacity: visibility.isVisible ? 1 : 0, scaleX: 1, scaleY: 1,
							borderTopLeftRadius: visibility.isImpacted && !settings.notchFloating ? 0 : region.pillBottomRadius,
							borderTopRightRadius: visibility.isImpacted && !settings.notchFloating ? 0 : region.pillBottomRadius,
							borderBottomLeftRadius: region.pillBottomRadius, borderBottomRightRadius: region.pillBottomRadius,
							filter: visibility.isVisible ? "blur(0px)" : "blur(8px)",
							pointerEvents: visibility.isVisible ? "auto" : "none"
						}}
						onClick={(e) => {
							e.stopPropagation();
							if (showAthanBanner) { if (!isOpen) setIsOpen(true); return; }
							if (!isOpen) openNotch(openingPanel());
						}}
						onHoverStart={() => {
							visibility.releaseDeferredRef.current = false;
							visibility.setIsHovered(true);
							if (notchPanelMode === "shelf") shelf.clearShelfCollapse();
						}}
						onHoverEnd={() => { if (!visibility.isEdgeHoveredRef.current) visibility.releaseNotchHover(); }}
						style={{ originY: 0 }}
						transition={NOTCH_TRANSITION}
					>
						<EdgeSurface edge="top" flares={visibility.isImpacted && !settings.notchFloating} />
						<AnimatePresence>
							{isMusicMode && settings.settingsAmbienceEnabled && media.albumArtUrl && isOpen && !isCalendarMode && (
								<motion.div className="notch-ambient-glow" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.15 }}>
									<AnimatePresence mode="wait">
										<motion.img key={media.albumArtUrl} src={media.albumArtUrl} alt="" draggable={false} initial={{ opacity: 0, scale: 1.1 }} animate={{ opacity: 1, scale: 1.8 }} exit={{ opacity: 0 }} transition={{ duration: 0.3 }} />
									</AnimatePresence>
								</motion.div>
							)}
						</AnimatePresence>
						<AnimatePresence mode="wait">
							{visibility.isExpanded && (
								<motion.div
									key="zenith-content" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }}
									transition={{ duration: 0.1 }}
									style={{ width: "100%", height: "100%", display: "flex", flexDirection: "column", alignItems: "center", position: "relative", borderRadius: "inherit" }}
								>
									<AnimatePresence>
										{showAthanBanner && (
											<motion.div
												key="athan-notch-banner"
												className={`athan-banner-wrapper ${isOpen ? "is-expanded" : "is-collapsed"}`}
												initial={{ opacity: 0, scale: 0.96 }} animate={{ opacity: 1, scale: 1 }}
												exit={{ opacity: 0, scale: 0.96, transition: { duration: 0.15 } }}
												transition={{ type: "spring", stiffness: 450, damping: 32 }}
											>
												<AthanNotchBanner
													isExpanded={isOpen} onExpand={() => setIsOpen(true)}
													prayerKey={prayerTimes.athanPrayerKey || prayerTimes.activePrayer || "Asr"}
													prayerNameAr={prayerTimes.athanPrayerName || "الصلاة"}
													variant={prayerTimes.athanVariant}
													formattedTime={
														prayerTimes.timings
															? formatPrayerTime(prayerTimes.timings[prayerTimes.athanPrayerKey || prayerTimes.activePrayer || "Asr"], settings.timeFormat24h, prayerTimes.timeOffset)
															: "--:--"
													}
													isPlaying={prayerTimes.isPlayingAthan} onStopAthan={prayerTimes.stopAthan}
													onClose={() => { prayerTimes.stopAthan(); prayerTimes.setAthanBannerVisible(false); setIsOpen(false); }}
												/>
											</motion.div>
										)}
									</AnimatePresence>

									<AnimatePresence mode="wait">
										{!showAthanBanner && (isOpen && isMusicMode && !isCalendarMode ? (
											<NotchMediaPanel key="expanded-music" mediaLayout={settings.mediaLayout} media={media} volume={telemetry.displayVolume} onVolumeChange={telemetry.handleVolumeChange} onLayoutChange={settings.updateMediaLayout} />
										) : (
											<NotchStatusBar
												key="standard-view-group"
												notchRef={region.notchRef} scale={settings.scale} isOpen={isOpen} isHovered={visibility.isHovered}
												notchMode={settings.notchMode} notchPanelMode={notchPanelMode}
												settings={settings} telemetry={telemetry} weather={weather} media={media} timer={timer}
												showCompactMusicIcons={showCompactMusicIcons} showMusicOnStatusHover={showMusicOnStatusHover}
												showPanelArrows={showPanelArrows} onCyclePanel={cyclePanel}
												onToggleCalendarMode={toggleCalendarMode} onOpenMusic={() => openNotch("music")}
												onStatusFitWidthChange={setStatusFitWidth} onStatusTooltipIdChange={setStatusTooltipId}
											/>
										))}
									</AnimatePresence>

									<NotchPanelSlot show={!showAthanBanner && notchPanelMode === "wifi"} slotKey="wifi-view">
										<WifiPanel enabled={telemetry.wifiEnabled} onToggle={telemetry.toggleWifi} onBack={() => setNotchPanelMode("command-center")} onPinChange={visibility.setNotchPinned} />
									</NotchPanelSlot>
									<NotchPanelSlot show={!showAthanBanner && notchPanelMode === "bluetooth"} slotKey="bluetooth-view">
										<BluetoothPanel enabled={telemetry.bluetoothEnabled} onToggle={telemetry.toggleBluetooth} onBack={() => setNotchPanelMode("command-center")} onPinChange={visibility.setNotchPinned} />
									</NotchPanelSlot>
									<NotchPanelSlot show={!showAthanBanner && notchPanelMode === "notifications"} slotKey="notifications-view">
										<NotificationPanel
											onBack={() => setNotchPanelMode("command-center")} openSettingsWindow={openSettingsWindow}
											notificationsEnabled={settings.notificationsEnabled} onToggleNotifications={settings.toggleNotificationsSetting}
											notificationsSilent={settings.notificationsSilent} onToggleSilent={settings.toggleNotificationsSilentSetting}
											notificationsNotchEnabled={settings.notificationsNotchEnabled} onToggleNotchDelivery={settings.toggleNotificationsNotchSetting}
											notifications={winNotifications.notifications}
											onDismissNotification={winNotifications.dismissNotification}
											onClearAllNotifications={winNotifications.clearAllNotifications}
											onActivateNotification={winNotifications.activateNotification}
										/>
									</NotchPanelSlot>
									<AnimatePresence>
										{showNotificationBanner && winNotifications.activeBanner && (
											<NotchNotificationBanner
												key={`notif-slot-${winNotifications.activeBanner.id}`}
												item={winNotifications.activeBanner}
												durationMs={winNotifications.bannerDurationMs}
												isPaused={visibility.isHovered || visibility.isNotchHovered}
												onDismiss={winNotifications.dismissBanner}
												onActivate={winNotifications.activateNotification}
											/>
										)}
									</AnimatePresence>
									<AnimatePresence>
										{!showAthanBanner && notchPanelMode === "command-center" && (
											<NotchCommandCenter
												key="command-center-view"
												settings={settings} telemetry={telemetry} dndActive={dndActive}
												onToggleDnd={() => setDndActive((prev) => !prev)} onOpenPanel={setNotchPanelMode}
												onOpenSystemTray={openSystemTray} onOpenSettingsWindow={openSettingsWindow}
											/>
										)}
									</AnimatePresence>
									<AnimatePresence>
										{!showAthanBanner && notchPanelMode === "translator" && toasts.notchTranslation && (
											<NotchTranslatorToast
												key="translator-notch-view"
												notchTranslation={toasts.notchTranslation} copied={toasts.notchTranslationCopied}
												isPaused={visibility.isHovered || visibility.isNotchHovered}
												onDismiss={toasts.dismissNotchTranslation} onCopied={toasts.markNotchTranslationCopied}
											/>
										)}
									</AnimatePresence>
									<AnimatePresence>
										{!showAthanBanner && notchPanelMode === "converter" && toasts.notchConverterToast && (
											<NotchConverterToast key="converter-notch-view" toast={toasts.notchConverterToast} onDismiss={toasts.dismissNotchConverterToast} />
										)}
									</AnimatePresence>
									<AnimatePresence>
										{!showAthanBanner && settings.settingsCalendarEnabled && isCalendarMode && <NotchCalendarPanel key="calendar-timer-view" timer={timer} />}
									</AnimatePresence>
									<NotchPanelSlot show={settings.settingsPrayerEnabled && notchPanelMode === "prayer" && !showAthanBanner} slotKey="prayer-view" className="prayer-content-wrapper" stopClick>
										<PrayerTimesPanel timeFormat24h={settings.timeFormat24h} prayerData={prayerTimes} />
									</NotchPanelSlot>
									<NotchPanelSlot show={settings.tasksConfig.enabled && notchPanelMode === "tasks" && !showAthanBanner} slotKey="tasks-view" className="tasks-notch-wrapper" stopClick>
										<TasksNotchPanel config={settings.tasksConfig} onPinChange={visibility.setNotchPinned} onRememberSubTab={settings.rememberTasksSubTab} />
									</NotchPanelSlot>
									<NotchPanelSlot show={settings.aiChatConfig.enabled && notchPanelMode === "ai-chat" && !showAthanBanner} slotKey="ai-chat-view" className="ai-chat-notch-wrapper" stopClick>
										<AiChatNotchPanel config={settings.aiChatConfig} pendingDropPaths={shelf.pendingAiDropPaths} onConsumePendingDrop={shelf.consumePendingAiDrop} isDragHovering={shelf.isDragHovering} onPinChange={visibility.setNotchPinned} />
									</NotchPanelSlot>
									<AnimatePresence>
										{!showAthanBanner && notchPanelMode === "shelf" && <NotchShelfPanel key="shelf-view" shelf={shelf} />}
									</AnimatePresence>
								</motion.div>
							)}
						</AnimatePresence>
					</motion.div>

					<NotchActivityBubbles
						settings={settings} visibility={visibility} media={media} shelf={shelf} region={region}
						showShelfBubble={showShelfBubble} showMusicBubble={showMusicBubble}
						onOpenView={(view) => { visibility.setIsHovered(true); openNotch(view); }}
					/>
				</div>
			</div>
		</div>
	);
}

export default App;
