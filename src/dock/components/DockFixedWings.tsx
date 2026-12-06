import { useEffect, useRef, useState, type CSSProperties } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Battery, BatteryCharging, Bell, ChevronUp, Pause, Play, SkipForward, Volume2, VolumeX } from "lucide-react";
import { useSetting } from "../../settings/settingsStore";
import type { TrayApp } from "../../dockApps";
import "./DockFixedWings.css";

interface MediaPayload {
	has_media?: boolean;
	is_playing?: boolean;
	title?: string;
	artist?: string;
}

interface DockFixedWingsProps {
	showTray: boolean;
	showMedia: boolean;
	fullWidth: boolean;
	scale: number;
	lang: string;
	trayOpen: boolean;
	volumeOpen: boolean;
	initialTrayApps?: TrayApp[];
	sharedIcons?: Record<string, string>;
	onToggleTray: () => void;
	onCloseTray: () => void;
	onToggleVolume: () => void;
	onCloseVolume: () => void;
	labels: {
		sound: string;
		mute: string;
		notifications: string;
		tray: string;
		trayLoading: string;
		trayEmpty: string;
		trayOpenWindows: string;
		trayTitle: string;
		trayOpen: string;
		trayMenu: string;
		trayQuit: string;
		playPause: string;
		next: string;
	};
	onMouseEnter: () => void;
	onMouseLeave: () => void;
}

export function DockFixedWings({
	showTray,
	showMedia,
	fullWidth,
	scale,
	lang,
	trayOpen,
	volumeOpen,
	initialTrayApps,
	sharedIcons,
	onToggleTray,
	onCloseTray,
	onToggleVolume,
	onCloseVolume,
	labels,
	onMouseEnter,
	onMouseLeave
}: DockFixedWingsProps) {
	const timeFormat24h = useSetting("zenith-time-format-24h");
	const [now, setNow] = useState(() => new Date());
	const [battery, setBattery] = useState<{ level: number; charging: boolean } | null>(null);
	const [media, setMedia] = useState<MediaPayload | null>(null);
	const [trayApps, setTrayApps] = useState<TrayApp[]>(() => initialTrayApps ?? []);
	const [trayIcons, setTrayIcons] = useState<Record<string, string>>({});
	const [trayLoading, setTrayLoading] = useState(false);
	const [hoveredTrayApp, setHoveredTrayApp] = useState<TrayApp | null>(null);
	const [selectedMenuApp, setSelectedMenuApp] = useState<TrayApp | null>(null);
	const [volumeState, setVolumeState] = useState<{ volume: number; isMuted: boolean }>({
		volume: 0.5,
		isMuted: false
	});
	const lastNonZeroVolumeRef = useRef(0.5);

	useEffect(() => {
		if (initialTrayApps) {
			setTrayApps(initialTrayApps);
		}
	}, [initialTrayApps]);

	useEffect(() => {
		if (!showTray) return;
		let cancelled = false;
		invoke<{ volume: number; is_muted: boolean }>("get_volume_state")
			.then((state) => {
				if (cancelled) return;
				setVolumeState({ volume: state.volume, isMuted: state.is_muted });
				if (state.volume > 0.01) lastNonZeroVolumeRef.current = state.volume;
			})
			.catch(() => {});
		let unlisten: (() => void) | undefined;
		listen<{ volume: number; is_muted: boolean }>("volume-change", (event) => {
			if (cancelled) return;
			const { volume, is_muted } = event.payload;
			setVolumeState({ volume, isMuted: is_muted });
			if (volume > 0.01) lastNonZeroVolumeRef.current = volume;
		})
			.then((fn) => {
				if (cancelled) fn();
				else unlisten = fn;
			})
			.catch(() => {});
		return () => {
			cancelled = true;
			unlisten?.();
		};
	}, [showTray]);

	useEffect(() => {
		if (!showTray) return;
		const id = window.setInterval(() => setNow(new Date()), 10000);
		return () => window.clearInterval(id);
	}, [showTray]);

	useEffect(() => {
		if (!showTray) return;
		const nav = navigator as Navigator & {
			getBattery?: () => Promise<{
				level: number;
				charging: boolean;
				addEventListener: (type: string, cb: () => void) => void;
				removeEventListener: (type: string, cb: () => void) => void;
			}>;
		};
		if (!nav.getBattery) return;
		let cancelled = false;
		let manager: Awaited<ReturnType<NonNullable<typeof nav.getBattery>>> | null = null;
		const update = () => {
			if (!manager || cancelled) return;
			setBattery({ level: Math.round(manager.level * 100), charging: manager.charging });
		};
		nav.getBattery()
			.then((bm) => {
				if (cancelled) return;
				manager = bm;
				update();
				bm.addEventListener("levelchange", update);
				bm.addEventListener("chargingchange", update);
			})
			.catch(() => {});
		return () => {
			cancelled = true;
			if (manager) {
				manager.removeEventListener("levelchange", update);
				manager.removeEventListener("chargingchange", update);
			}
		};
	}, [showTray]);

	useEffect(() => {
		if (!showMedia) {
			setMedia(null);
			return;
		}
		let cancelled = false;
		let unlisten: (() => void) | undefined;
		listen<MediaPayload>("media-update", (event) => {
			if (!cancelled) setMedia(event.payload);
		})
			.then((fn) => {
				if (cancelled) fn();
				else unlisten = fn;
			})
			.catch(() => {});
		return () => {
			cancelled = true;
			unlisten?.();
		};
	}, [showMedia]);

	useEffect(() => {
		if (!trayOpen) {
			setHoveredTrayApp(null);
			setSelectedMenuApp(null);
			return;
		}
		let cancelled = false;
		if (trayApps.length === 0) setTrayLoading(true);
		invoke<TrayApp[]>("get_tray_apps")
			.then(async (apps) => {
				if (cancelled) return;
				setTrayApps(apps);
				setTrayLoading(false);
				const missing = apps.filter((a) => a.path && !trayIcons[a.path] && !sharedIcons?.[a.path]);
				if (missing.length === 0) return;
				const loaded: Record<string, string> = {};
				await Promise.all(
					missing.map(async (app) => {
						try {
							const icon = await invoke<string | null>("get_app_icon", {
								path: app.path
							});
							if (icon) loaded[app.path] = icon;
						} catch {}
					})
				);
				if (!cancelled && Object.keys(loaded).length > 0) {
					setTrayIcons((prev) => ({ ...prev, ...loaded }));
				}
			})
			.catch(() => {
				if (!cancelled) {
					setTrayLoading(false);
				}
			});
		return () => {
			cancelled = true;
		};
	}, [trayOpen]);

	const openTrayApp = async (app: TrayApp) => {
		const trayId = app.tray_ids[0];
		onCloseTray();
		if (app.window_handles.length > 0) {
			try {
				await invoke("focus_window", {
					hwnd: app.window_handles[0]
				});
				return;
			} catch {}
		}
		if (trayId) {
			invoke("activate_tray_icon", { trayId }).catch(() => {});
		}
	};

	const applyVolume = (next: number) => {
		const clamped = Math.max(0, Math.min(1, Number(next.toFixed(2))));
		if (clamped > 0.01) lastNonZeroVolumeRef.current = clamped;
		setVolumeState({ volume: clamped, isMuted: clamped <= 0.01 });
		invoke("set_volume", { volume: clamped }).catch(() => {});
	};

	const toggleMute = () => {
		const next =
			volumeState.isMuted || volumeState.volume <= 0.01
				? lastNonZeroVolumeRef.current || 0.5
				: 0;
		applyVolume(next);
	};

	const displayPct =
		volumeState.isMuted || volumeState.volume <= 0.01
			? 0
			: Math.round(volumeState.volume * 100);

	const locale = lang === "ar" ? "ar-EG" : "en-US";
	const timeStr = now.toLocaleTimeString(locale, {
		hour: "2-digit",
		minute: "2-digit",
		hour12: !timeFormat24h
	});
	const dateStr = now.toLocaleDateString(locale, {
		month: "short",
		day: "numeric"
	});

	const wingClass = `dock-fixed-wing${fullWidth ? " is-full-width" : ""}`;

	return (
		<>
			{showMedia && media?.has_media && media.title && (
				<div
					className={`${wingClass} dock-fixed-wing--media`}
					style={{ transform: `scale(${scale})`, transformOrigin: "left bottom" }}
					onMouseEnter={onMouseEnter}
					onMouseLeave={onMouseLeave}
					onClick={(e) => e.stopPropagation()}
				>
					<span className="dock-wing-media-title" title={media.artist ? `${media.title} — ${media.artist}` : media.title}>
						{media.title}
					</span>
					<div className="dock-wing-actions">
						<button
							type="button"
							className="dock-wing-btn"
							title={labels.playPause}
							aria-label={labels.playPause}
							onClick={() => invoke("media_play_pause").catch(() => {})}
						>
							{media.is_playing ? <Pause size={12} strokeWidth={2} /> : <Play size={12} strokeWidth={2} />}
						</button>
						<button
							type="button"
							className="dock-wing-btn"
							title={labels.next}
							aria-label={labels.next}
							onClick={() => invoke("media_next").catch(() => {})}
						>
							<SkipForward size={12} strokeWidth={2} />
						</button>
					</div>
				</div>
			)}

			{showTray && (
				<div
					className={`${wingClass} dock-fixed-wing--tray`}
					style={{ transform: `scale(${scale})`, transformOrigin: "right bottom" }}
					onMouseEnter={onMouseEnter}
					onMouseLeave={onMouseLeave}
					onClick={(e) => e.stopPropagation()}
				>
					<div className="dock-wing-actions">
						<button
							type="button"
							className={`dock-wing-btn${trayOpen ? " is-open" : ""}`}
							title={labels.tray}
							aria-label={labels.tray}
							aria-expanded={trayOpen}
							onClick={onToggleTray}
						>
							<ChevronUp size={13} strokeWidth={2} />
						</button>
						<button
							type="button"
							className={`dock-wing-btn${volumeOpen ? " is-open" : ""}`}
							title={`${labels.sound} (${displayPct}%)`}
							aria-label={labels.sound}
							aria-expanded={volumeOpen}
							onClick={onToggleVolume}
							onContextMenu={(e) => {
								e.preventDefault();
								e.stopPropagation();
								onCloseVolume();
								invoke("open_sound_settings").catch(() => {});
							}}
							onAuxClick={(e) => {
								if (e.button !== 1) return;
								e.preventDefault();
								e.stopPropagation();
								toggleMute();
							}}
							onWheel={(e) => {
								e.preventDefault();
								e.stopPropagation();
								applyVolume(volumeState.volume + (e.deltaY < 0 ? 0.05 : -0.05));
							}}
						>
							{displayPct === 0 ? (
								<VolumeX size={13} strokeWidth={1.9} />
							) : (
								<Volume2 size={13} strokeWidth={1.9} />
							)}
						</button>
						<button
							type="button"
							className="dock-wing-btn"
							title={labels.notifications}
							aria-label={labels.notifications}
							onClick={() => invoke("open_notification_center").catch(() => {})}
						>
							<Bell size={13} strokeWidth={1.9} />
						</button>
					</div>

					{battery && (battery.charging || battery.level < 100) && (
						<div className="dock-wing-battery" title={`${battery.level}%`}>
							{battery.charging ? (
								<BatteryCharging size={12} strokeWidth={2} />
							) : (
								<Battery size={12} strokeWidth={2} />
							)}
							<span>{battery.level}%</span>
						</div>
					)}

					<div className="dock-wing-clock">
						<span className="dock-wing-time">{timeStr}</span>
						<span className="dock-wing-date">{dateStr}</span>
					</div>
				</div>
			)}

			{showTray && volumeOpen && (
				<div
					className="dock-volume-popover"
					style={{ transform: `scale(${scale})`, transformOrigin: "right bottom" }}
					onMouseEnter={onMouseEnter}
					onMouseLeave={onMouseLeave}
					onClick={(e) => e.stopPropagation()}
					onWheel={(e) => {
						e.preventDefault();
						e.stopPropagation();
						applyVolume(volumeState.volume + (e.deltaY < 0 ? 0.05 : -0.05));
					}}
				>
					<div className="dock-volume-row">
						<button
							type="button"
							className="dock-volume-mute-btn"
							aria-label={labels.mute}
							onClick={toggleMute}
						>
							{displayPct === 0 ? (
								<VolumeX size={15} strokeWidth={2} />
							) : (
								<Volume2 size={15} strokeWidth={2} />
							)}
						</button>
						<input
							type="range"
							min={0}
							max={100}
							value={displayPct}
							className="dock-volume-slider"
							aria-label={labels.sound}
							style={{ "--vol-pct": `${displayPct}%` } as CSSProperties}
							onChange={(e) => applyVolume(Number(e.target.value) / 100)}
						/>
						<span className="dock-volume-pct">{displayPct}%</span>
					</div>
					<button
						type="button"
						className="dock-volume-settings-btn"
						onClick={() => {
							onCloseVolume();
							invoke("open_sound_settings").catch(() => {});
						}}
					>
						{labels.sound}
					</button>
				</div>
			)}

			{showTray && trayOpen && (
				<div
					className="dock-tray-popover"
					style={{ transform: `scale(${scale})`, transformOrigin: "right bottom" }}
					onMouseEnter={onMouseEnter}
					onMouseLeave={onMouseLeave}
					onClick={(e) => e.stopPropagation()}
				>
					{trayLoading ? (
						<div className="dock-tray-empty">{labels.trayLoading}</div>
					) : trayApps.length === 0 ? (
						<div className="dock-tray-empty">
							<span>{labels.trayEmpty}</span>
							<button
								type="button"
								className="dock-tray-fallback-btn"
								onClick={() => {
									onCloseTray();
									invoke("open_system_tray").catch(() => {});
								}}
							>
								{labels.trayOpenWindows}
							</button>
						</div>
					) : (
						<>
							<div
								className="dock-tray-header"
								onClick={() => setSelectedMenuApp(null)}
							>
								{selectedMenuApp?.name ?? hoveredTrayApp?.name ?? labels.trayTitle}
							</div>
							<div className="dock-tray-grid">
								{trayApps.map((app) => {
									const trayId = app.tray_ids[0];
									const icon = trayIcons[app.path] || sharedIcons?.[app.path];
									const isSelected = selectedMenuApp?.path === app.path;
									return (
										<button
											key={trayId || app.path || app.name}
											type="button"
											className={`dock-tray-item${isSelected ? " is-selected" : ""}`}
											aria-label={app.name}
											onMouseEnter={() => setHoveredTrayApp(app)}
											onMouseLeave={() =>
												setHoveredTrayApp((prev) =>
													prev?.path === app.path ? null : prev
												)
											}
											onClick={() => openTrayApp(app)}
											onContextMenu={(e) => {
												e.preventDefault();
												e.stopPropagation();
												setSelectedMenuApp((prev) =>
													prev?.path === app.path ? null : app
												);
											}}
										>
											{icon ? (
												<img src={icon} alt={app.name} draggable={false} />
											) : (
												<span className="dock-tray-fallback-glyph">
													{(app.name.trim()[0] || "?").toUpperCase()}
												</span>
											)}
										</button>
									);
								})}
							</div>
							{selectedMenuApp && (
								<div className="dock-tray-actions">
									<button
										type="button"
										className="dock-tray-action-btn"
										onClick={() => openTrayApp(selectedMenuApp)}
									>
										{labels.trayOpen}
									</button>
									{selectedMenuApp.tray_ids[0] && (
										<button
											type="button"
											className="dock-tray-action-btn"
											onClick={() => {
												const trayId = selectedMenuApp.tray_ids[0];
												onCloseTray();
												if (trayId) {
													invoke("show_tray_context_menu", {
														trayId
													}).catch(() => {});
												}
											}}
										>
											{labels.trayMenu}
										</button>
									)}
									<button
										type="button"
										className="dock-tray-action-btn danger"
										onClick={async () => {
											const target = selectedMenuApp;
											setTrayApps((prev) =>
												prev.filter((a) => a.path !== target.path)
											);
											setSelectedMenuApp(null);
											await invoke("quit_tray_app", {
												path: target.path,
												windowHandles: target.window_handles
											}).catch(() => {});
										}}
									>
										{labels.trayQuit}
									</button>
								</div>
							)}
						</>
					)}
				</div>
			)}
		</>
	);
}
