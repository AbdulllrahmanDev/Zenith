import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Battery, BatteryCharging, Bell, ChevronUp, Pause, Play, SkipForward, Volume2 } from "lucide-react";
import { useSetting } from "../../settings/settingsStore";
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
	labels: {
		sound: string;
		notifications: string;
		tray: string;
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
	labels,
	onMouseEnter,
	onMouseLeave
}: DockFixedWingsProps) {
	const timeFormat24h = useSetting("zenith-time-format-24h");
	const [now, setNow] = useState(() => new Date());
	const [battery, setBattery] = useState<{ level: number; charging: boolean } | null>(null);
	const [media, setMedia] = useState<MediaPayload | null>(null);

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
							className="dock-wing-btn"
							title={labels.tray}
							aria-label={labels.tray}
							onClick={() => invoke("open_system_tray").catch(() => {})}
						>
							<ChevronUp size={13} strokeWidth={2} />
						</button>
						<button
							type="button"
							className="dock-wing-btn"
							title={labels.sound}
							aria-label={labels.sound}
							onClick={() => invoke("open_sound_settings").catch(() => {})}
						>
							<Volume2 size={13} strokeWidth={1.9} />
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
		</>
	);
}
