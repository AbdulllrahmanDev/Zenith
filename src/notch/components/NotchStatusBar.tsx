import { type ComponentType, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import {
	ArrowUpDown,
	BellRing,
	ChevronLeft,
	ChevronRight,
	Cpu,
	HardDrive,
	MemoryStick,
	type LucideProps
} from "lucide-react";
import { useI18n } from "../../i18n";
import { batteryTooltip, type BatteryDetails } from "../../batteryTooltip";
import type { WidgetConfig } from "../../components/StatusWidgetConfig";
import { MusicNoteIcon } from "../../icons";
import type { NotchPanelMode } from "../types";
import { formatTimerTime } from "../hooks/useNotchTimer";
import { BatteryIcon, GreenDownArrowIcon } from "./NotchIcons";
import { Visualizer } from "./Visualizer";

const formatBytes = (bytes: number) => {
	if (bytes < 1024) return `${bytes}B`;
	if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)}K`;
	return `${(bytes / (1024 * 1024)).toFixed(1)}M`;
};

const statusTooltipMotion = (side: "below" | "left" | "right", offset: number) => {
	if (side === "below") {
		return {
			style: { top: `calc(100% + ${offset}px)`, left: "50%" },
			hidden: { opacity: 0, x: "-50%", y: -4 },
			shown: { opacity: 1, x: "-50%", y: 0 }
		};
	}
	const nudge = side === "right" ? -4 : 4;
	return {
		style: { top: -8, [side === "right" ? "left" : "right"]: `calc(100% + ${offset}px)` },
		hidden: { opacity: 0, x: nudge, y: 0 },
		shown: { opacity: 1, x: 0, y: 0 }
	};
};

export interface NotchStatusBarProps {
	notchRef: React.RefObject<HTMLDivElement | null>;
	scale: number;
	isOpen: boolean;
	isHovered: boolean;
	notchMode: string;
	notchPanelMode: NotchPanelMode;
	settings: {
		statusWidgets: WidgetConfig;
		showUpdateIndicator: boolean;
		lowBatteryThreshold: number;
		settingsWeatherEnabled: boolean;
		settingsVisualizerEnabled: boolean;
		settingsAlbumArtEnabled: boolean;
		settingsCompactGlowEnabled: boolean;
	};
	telemetry: {
		time: string;
		showPowerPulse: boolean;
		showLowBatteryPulse: boolean;
		showUpdatePulse: boolean;
		updateAvailable: boolean;
		isCharging: boolean;
		batteryLevel: number;
		batteryDetails: BatteryDetails | null;
		batterySaverEnabled: boolean;
		refreshBatteryDetails: () => void;
		cpuUsage: number;
		ramUsage: number;
		diskSpace: number;
		netUpSpeed: number;
		netDownSpeed: number;
	};
	weather: {
		temperature: number | null;
		weatherCondition: string;
		weatherIcon: ComponentType<LucideProps>;
		cityName: string;
		tempUnit: string;
	};
	media: {
		isPlaying: boolean;
		albumArtUrl: string | null;
		albumArtKey: number;
		skipPrevious: () => void;
	};
	timer: {
		timerSeconds: number;
		isTimerFinished: boolean;
	};
	showCompactMusicIcons: boolean;
	showMusicOnStatusHover: boolean;
	showPanelArrows: boolean;
	onCyclePanel: (direction: 1 | -1) => void;
	onToggleCalendarMode: (e: React.MouseEvent) => void;
	onOpenMusic: () => void;
	onStatusFitWidthChange: (width: number) => void;
	onStatusTooltipIdChange: (id?: string) => void;
}

export function NotchStatusBar({
	notchRef,
	scale,
	isOpen,
	isHovered,
	notchMode,
	notchPanelMode,
	settings,
	telemetry,
	weather,
	media,
	timer,
	showCompactMusicIcons,
	showMusicOnStatusHover,
	showPanelArrows,
	onCyclePanel,
	onToggleCalendarMode,
	onOpenMusic,
	onStatusFitWidthChange,
	onStatusTooltipIdChange
}: NotchStatusBarProps) {
	const { t, lang } = useI18n();
	const nu = t.notchUi;
	const WeatherIcon = weather.weatherIcon;

	const [statusTooltip, setStatusTooltip] = useState<{
		id: string;
		side: "below" | "left" | "right";
		offset: number;
	} | null>(null);
	const statusTooltipTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const leftWidgetsRef = useRef<HTMLDivElement>(null);
	const rightWidgetsRef = useRef<HTMLDivElement>(null);
	const timeCenterRef = useRef<HTMLDivElement>(null);
	const statusFitWidthRef = useRef(0);

	useEffect(() => {
		onStatusTooltipIdChange(statusTooltip?.id);
	}, [statusTooltip?.id, onStatusTooltipIdChange]);

	useEffect(() => {
		return () => {
			if (statusTooltipTimerRef.current) clearTimeout(statusTooltipTimerRef.current);
			onStatusFitWidthChange(0);
			onStatusTooltipIdChange(undefined);
		};
	}, [onStatusFitWidthChange, onStatusTooltipIdChange]);

	const showStatusTooltip = useCallback(
		(id: string, widget: HTMLElement) => {
			if (statusTooltipTimerRef.current) clearTimeout(statusTooltipTimerRef.current);
			statusTooltipTimerRef.current = setTimeout(() => {
				const pill = notchRef.current?.getBoundingClientRect();
				const own = widget.getBoundingClientRect();
				if (!pill) {
					setStatusTooltip({ id, side: "below", offset: 8 });
				} else if (!isOpen) {
					const gap = (pill.bottom - own.bottom) / scale;
					setStatusTooltip({ id, side: "below", offset: Math.max(0, gap) + 8 });
				} else if (own.left + own.width / 2 >= pill.left + pill.width / 2) {
					const gap = (pill.right - own.right) / scale;
					setStatusTooltip({ id, side: "right", offset: Math.max(0, gap) + 10 });
				} else {
					const gap = (own.left - pill.left) / scale;
					setStatusTooltip({ id, side: "left", offset: Math.max(0, gap) + 10 });
				}
			}, 400);
		},
		[notchRef, scale, isOpen]
	);

	const hideStatusTooltip = useCallback(() => {
		if (statusTooltipTimerRef.current) clearTimeout(statusTooltipTimerRef.current);
		statusTooltipTimerRef.current = null;
		setStatusTooltip(null);
	}, []);

	useEffect(() => {
		hideStatusTooltip();
	}, [isHovered, isOpen, hideStatusTooltip]);

	useLayoutEffect(() => {
		if (!isHovered || notchPanelMode !== "status") {
			if (statusFitWidthRef.current !== 0) {
				statusFitWidthRef.current = 0;
				onStatusFitWidthChange(0);
			}
			return;
		}
		const side = Math.max(
			leftWidgetsRef.current?.offsetWidth ?? 0,
			rightWidgetsRef.current?.offsetWidth ?? 0
		);
		const clock = timeCenterRef.current?.offsetWidth ?? 0;
		const needed = Math.ceil(clock + 2 * (side + 10) + 24);
		if (side > 0 && needed > statusFitWidthRef.current) {
			statusFitWidthRef.current = needed;
			onStatusFitWidthChange(needed);
		}
	}, [
		isHovered,
		notchPanelMode,
		settings.statusWidgets,
		telemetry.cpuUsage,
		telemetry.ramUsage,
		telemetry.diskSpace,
		telemetry.netUpSpeed,
		telemetry.netDownSpeed,
		weather.temperature,
		telemetry.batteryLevel,
		telemetry.time,
		lang,
		onStatusFitWidthChange
	]);

	const statusWidget = (
		id: string,
		tooltip: string,
		content: React.ReactNode,
		onEnter?: () => void
	) => (
		<div
			className="passive-feature"
			key={id}
			onMouseEnter={(e) => {
				onEnter?.();
				showStatusTooltip(id, e.currentTarget);
			}}
			onMouseLeave={hideStatusTooltip}
		>
			{content}
			<AnimatePresence>
				{statusTooltip?.id === id &&
					(() => {
						const placed = statusTooltipMotion(statusTooltip.side, statusTooltip.offset);
						return (
							<motion.div
								className="status-tooltip"
								style={placed.style}
								initial={placed.hidden}
								animate={placed.shown}
								exit={placed.hidden}
								transition={{ duration: 0.15 }}
							>
								{tooltip}
							</motion.div>
						);
					})()}
			</AnimatePresence>
		</div>
	);

	const renderStatusWidget = (id: string) => {
		switch (id) {
			case "weather": {
				if (!settings.settingsWeatherEnabled || weather.temperature === null) return null;
				const localizedCondition =
					t.weather.codes[weather.weatherCondition] ?? weather.weatherCondition;
				return statusWidget(
					"weather",
					weather.cityName ? `${localizedCondition} — ${weather.cityName}` : localizedCondition,
					<>
						<WeatherIcon size={12} strokeWidth={2.2} />
						<span className="label">
							{weather.temperature}°{weather.tempUnit === "fahrenheit" ? "F" : "C"}
						</span>
					</>
				);
			}
			case "battery":
				return statusWidget(
					"battery",
					batteryTooltip(
						telemetry.batteryDetails,
						{ level: telemetry.batteryLevel, charging: telemetry.isCharging },
						telemetry.batterySaverEnabled,
						lang
					),
					<>
						<BatteryIcon
							charging={telemetry.isCharging}
							level={telemetry.batteryLevel}
							threshold={settings.lowBatteryThreshold}
						/>
						<span className="label">{telemetry.batteryLevel}%</span>
					</>,
					telemetry.refreshBatteryDetails
				);
			case "cpu":
				return statusWidget(
					"cpu",
					nu.statusTooltips.cpu,
					<>
						<Cpu size={12} strokeWidth={2} />
						<span className="label">{telemetry.cpuUsage}%</span>
					</>
				);
			case "ram":
				return statusWidget(
					"ram",
					nu.statusTooltips.ram,
					<>
						<MemoryStick size={12} strokeWidth={2} />
						<span className="label">{Math.round(telemetry.ramUsage)}%</span>
					</>
				);
			case "disk":
				return statusWidget(
					"disk",
					nu.statusTooltips.disk,
					<>
						<HardDrive size={12} strokeWidth={2} />
						<span className="label">{telemetry.diskSpace}GB</span>
					</>
				);
			case "net":
				return statusWidget(
					"net",
					nu.statusTooltips.net,
					<>
						<ArrowUpDown size={12} strokeWidth={2} />
						<span className="label">
							↑{formatBytes(telemetry.netUpSpeed)} ↓{formatBytes(telemetry.netDownSpeed)}
						</span>
					</>
				);
			default:
				return null;
		}
	};

	return (
		<motion.div
			key="standard-view-group"
			initial={{ opacity: 0, y: -5 }}
			animate={{ opacity: 1, y: 0 }}
			exit={{ opacity: 0, y: 5, transition: { duration: 0.1 } }}
			transition={{ duration: 0.2 }}
			style={{ width: "100%" }}
		>
			<div className="main-row">
				<AnimatePresence mode="wait">
					{(telemetry.showPowerPulse || telemetry.showLowBatteryPulse || telemetry.showUpdatePulse) &&
					!isHovered &&
					notchMode !== "peek" ? (
						telemetry.showUpdatePulse ? (
							<motion.div
								key="update-pulse-view"
								initial={{ opacity: 0, scale: 0.95, filter: "blur(4px)" }}
								animate={{ opacity: 1, scale: 1, filter: "blur(0px)" }}
								exit={{ opacity: 0, scale: 1.05, filter: "blur(4px)" }}
								className="power-pulse-content"
							>
								<GreenDownArrowIcon />
								<span className="label" style={{ color: "#32D74B" }}>
									{nu.updateAvailable}
								</span>
							</motion.div>
						) : (
							<motion.div
								key="pulse-view"
								initial={{ opacity: 0, scale: 0.95, filter: "blur(4px)" }}
								animate={{ opacity: 1, scale: 1, filter: "blur(0px)" }}
								exit={{ opacity: 0, scale: 1.05, filter: "blur(4px)" }}
								className="power-pulse-content"
							>
								{telemetry.updateAvailable && <GreenDownArrowIcon />}
								<BatteryIcon
									charging={telemetry.isCharging}
									level={telemetry.batteryLevel}
									threshold={settings.lowBatteryThreshold}
								/>
								<span
									className="label"
									style={{ color: telemetry.showLowBatteryPulse ? "#FF453A" : "inherit" }}
								>
									{telemetry.showLowBatteryPulse
										? nu.lowBattery
										: telemetry.isCharging
											? nu.charging
											: nu.onBattery}{" "}
									• {telemetry.batteryLevel}%
								</span>
							</motion.div>
						)
					) : (
						<motion.div
							key="standard-view"
							className="main-row-inner"
							initial={{ opacity: 0 }}
							animate={{ opacity: 1 }}
							exit={{ opacity: 0 }}
						>
							<div className="side-content left">
								{showCompactMusicIcons && settings.settingsVisualizerEnabled ? (
									<AnimatePresence>
										{settings.settingsVisualizerEnabled && (
											<motion.div
												key="visualizer"
												initial={{ scale: 0.8, opacity: 0 }}
												animate={{ scale: 1, opacity: 1 }}
												exit={{ scale: 0.8, opacity: 0 }}
											>
												<Visualizer isPlaying={media.isPlaying} />
											</motion.div>
										)}
									</AnimatePresence>
								) : !showCompactMusicIcons && isHovered && settings.statusWidgets.left.length > 0 ? (
									<motion.div
										key="left-widgets"
										ref={leftWidgetsRef}
										className="passive-features-group"
										initial={{ opacity: 0 }}
										animate={{ opacity: 1 }}
										exit={{ opacity: 0 }}
										transition={{ duration: 0.2 }}
									>
										{settings.statusWidgets.left.map(renderStatusWidget)}
									</motion.div>
								) : null}
							</div>

							<div className="time-center" ref={timeCenterRef}>
								<AnimatePresence>
									{showPanelArrows && (
										<motion.button
											key="panel-prev"
											type="button"
											className="panel-arrow prev"
											aria-label="Previous panel"
											initial={{ opacity: 0, x: 4 }}
											animate={{ opacity: 1, x: 0 }}
											exit={{ opacity: 0, x: 4 }}
											transition={{ duration: 0.15 }}
											onClick={(e) => {
												e.stopPropagation();
												onCyclePanel(-1);
											}}
										>
											<ChevronLeft size={12} strokeWidth={2.5} />
										</motion.button>
									)}
								</AnimatePresence>
								<div className="time-flip-container" onClick={onToggleCalendarMode}>
									<AnimatePresence initial={false}>
										{timer.timerSeconds > 0 || timer.isTimerFinished ? (
											<motion.span
												key="timer"
												className={`time compact-timer ${timer.isTimerFinished ? "timer-finished" : ""}`}
												initial={{ rotateX: -90, opacity: 0 }}
												animate={{ rotateX: 0, opacity: 1 }}
												exit={{ rotateX: 90, opacity: 0 }}
												transition={{ type: "spring", stiffness: 600, damping: 30 }}
											>
												{timer.isTimerFinished && (
													<BellRing size={13} strokeWidth={2.5} className="timer-bell" />
												)}
												{formatTimerTime(timer.timerSeconds)}
											</motion.span>
										) : (
											<motion.span
												key="clock"
												className="time"
												initial={{ rotateX: -90, opacity: 0 }}
												animate={{ rotateX: 0, opacity: 1 }}
												exit={{ rotateX: 90, opacity: 0 }}
												transition={{ type: "spring", stiffness: 600, damping: 30 }}
											>
												{telemetry.time}
											</motion.span>
										)}
									</AnimatePresence>
								</div>
								<AnimatePresence>
									{showPanelArrows && (
										<motion.button
											key="panel-next"
											type="button"
											className="panel-arrow next"
											aria-label="Next panel"
											initial={{ opacity: 0, x: -4 }}
											animate={{ opacity: 1, x: 0 }}
											exit={{ opacity: 0, x: -4 }}
											transition={{ duration: 0.15 }}
											onClick={(e) => {
												e.stopPropagation();
												onCyclePanel(1);
											}}
										>
											<ChevronRight size={12} strokeWidth={2.5} />
										</motion.button>
									)}
								</AnimatePresence>
								{telemetry.updateAvailable && settings.showUpdateIndicator && (
									<div className="update-dot" />
								)}
							</div>

							<div className="side-content right">
								{showCompactMusicIcons &&
								(settings.settingsAlbumArtEnabled || showMusicOnStatusHover) ? (
									<AnimatePresence mode="wait">
										<motion.div
											key="album-art"
											className="album-art-glow-wrapper"
											initial={{ opacity: 0, scale: 0.8 }}
											animate={{ opacity: 1, scale: 1 }}
											exit={{ opacity: 0, y: -20, scale: 0.8, filter: "blur(8px)" }}
											transition={{ duration: 0.12 }}
										>
											{settings.settingsAlbumArtEnabled &&
												media.albumArtUrl &&
												settings.settingsCompactGlowEnabled && (
													<img
														src={media.albumArtUrl}
														alt=""
														className="album-art-glow-bg"
														draggable={false}
													/>
												)}
											<button
												className={`album-art album-art-activity${!media.isPlaying ? " paused" : ""}`}
												aria-label={nu.musicBubbleAria()}
												onClick={(e) => {
													e.stopPropagation();
													onOpenMusic();
												}}
												onContextMenu={(e) => {
													e.preventDefault();
													e.stopPropagation();
													media.skipPrevious();
												}}
											>
												<div className="album-art-inner">
													<AnimatePresence mode="wait" initial={false}>
														{settings.settingsAlbumArtEnabled && media.albumArtUrl ? (
															<motion.img
																key={`compact-art-${media.albumArtKey}`}
																src={media.albumArtUrl}
																alt="Art"
																draggable={false}
																initial={{ rotateY: 90, opacity: 0 }}
																animate={{ rotateY: 0, opacity: 1 }}
																exit={{ rotateY: -90, opacity: 0 }}
																transition={{ duration: 0.25, ease: "easeInOut" }}
																style={{
																	width: "100%",
																	height: "100%",
																	objectFit: "cover"
																}}
															/>
														) : (
															<motion.div
																key="compact-placeholder"
																className="album-art-placeholder"
																initial={{ rotateY: 90, opacity: 0 }}
																animate={{ rotateY: 0, opacity: 1 }}
																exit={{ rotateY: -90, opacity: 0 }}
																transition={{ duration: 0.25, ease: "easeInOut" }}
															>
																<MusicNoteIcon className="music-placeholder-svg-small" />
															</motion.div>
														)}
													</AnimatePresence>
												</div>
											</button>
										</motion.div>
									</AnimatePresence>
								) : !showCompactMusicIcons &&
								  isHovered &&
								  settings.statusWidgets.right.length > 0 ? (
									<motion.div
										key="right-widgets"
										ref={rightWidgetsRef}
										className="passive-features-group"
										initial={{ opacity: 0 }}
										animate={{ opacity: 1 }}
										exit={{ opacity: 0 }}
										transition={{ duration: 0.2 }}
									>
										{settings.statusWidgets.right.map(renderStatusWidget)}
									</motion.div>
								) : null}
							</div>
						</motion.div>
					)}
				</AnimatePresence>
			</div>
		</motion.div>
	);
}
