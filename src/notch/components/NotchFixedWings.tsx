import { useEffect, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Bluetooth, PanelLeft, PanelRight, Pin, Power, Volume2, Wifi } from "lucide-react";
import "./NotchFixedWings.css";

interface ActiveWindowInfo {
	hwnd: number;
	app_name: string;
	title: string;
	is_topmost: boolean;
}

interface NotchFixedWingsProps {
	notchPosition: "left" | "center" | "right";
	showActiveApp: boolean;
	showWindowControls: boolean;
	showStatus: boolean;
	statusContent: ReactNode;
	showCenterClock: boolean;
	centerClockText: string;
	onOpenCenter: () => void;
	onToggleRightControls: () => void;
	isRightControlsOpen: boolean;
	wifiEnabled: boolean;
	bluetoothEnabled: boolean;
	controlsAriaLabel: string;
	labels: {
		pinTitle: string;
		unpinTitle: string;
		snapLeft: string;
		snapRight: string;
	};
	onMouseEnter?: () => void;
	onMouseLeave?: () => void;
}

export function NotchFixedWings({
	notchPosition,
	showActiveApp,
	showWindowControls,
	showStatus,
	statusContent,
	showCenterClock,
	centerClockText,
	onOpenCenter,
	onToggleRightControls,
	isRightControlsOpen,
	wifiEnabled,
	bluetoothEnabled,
	controlsAriaLabel,
	labels,
	onMouseEnter,
	onMouseLeave
}: NotchFixedWingsProps) {
	const [activeWin, setActiveWin] = useState<ActiveWindowInfo | null>(null);

	useEffect(() => {
		if (!showActiveApp) {
			setActiveWin(null);
			return;
		}
		let cancelled = false;
		const poll = () => {
			invoke<ActiveWindowInfo | null>("get_active_window_info")
				.then((info) => {
					if (!cancelled) setActiveWin(info);
				})
				.catch(() => {});
		};
		poll();
		const id = window.setInterval(poll, 900);
		return () => {
			cancelled = true;
			window.clearInterval(id);
		};
	}, [showActiveApp]);

	const handleTogglePin = async (e: React.MouseEvent) => {
		e.stopPropagation();
		if (!activeWin) return;
		try {
			const nextTopmost = await invoke<boolean>("toggle_window_topmost", {
				hwnd: activeWin.hwnd
			});
			setActiveWin((prev) => (prev ? { ...prev, is_topmost: nextTopmost } : prev));
		} catch (err) {
			console.error("Failed to toggle topmost:", err);
		}
	};

	const handleSnap = async (e: React.MouseEvent, side: "left" | "right") => {
		e.stopPropagation();
		if (!activeWin) return;
		try {
			await invoke("snap_active_window", { hwnd: activeWin.hwnd, side });
		} catch (err) {
			console.error("Failed to snap window:", err);
		}
	};

	return (
		<div
			className="notch-fixed-topbar"
			onMouseEnter={onMouseEnter}
			onMouseLeave={onMouseLeave}
			onClick={(e) => e.stopPropagation()}
		>
			<div className="notch-fixed-wing notch-fixed-wing--left">
				{showActiveApp && notchPosition !== "left" && activeWin && (
					<>
						<span
							className="notch-wing-app-name"
							title={activeWin.title || activeWin.app_name}
						>
							{activeWin.app_name}
						</span>
						{showWindowControls && (
							<div className="notch-wing-actions">
								<button
									type="button"
									className={`notch-wing-btn${activeWin.is_topmost ? " is-active" : ""}`}
									title={activeWin.is_topmost ? labels.unpinTitle : labels.pinTitle}
									aria-label={activeWin.is_topmost ? labels.unpinTitle : labels.pinTitle}
									onClick={handleTogglePin}
								>
									<Pin size={11} strokeWidth={2} />
								</button>
								<button
									type="button"
									className="notch-wing-btn"
									title={labels.snapLeft}
									aria-label={labels.snapLeft}
									onClick={(e) => handleSnap(e, "left")}
								>
									<PanelLeft size={11} strokeWidth={2} />
								</button>
								<button
									type="button"
									className="notch-wing-btn"
									title={labels.snapRight}
									aria-label={labels.snapRight}
									onClick={(e) => handleSnap(e, "right")}
								>
									<PanelRight size={11} strokeWidth={2} />
								</button>
							</div>
						)}
					</>
				)}
			</div>

			{showCenterClock && (
				<button
					type="button"
					className="notch-topbar-center-clock"
					onClick={(e) => {
						e.stopPropagation();
						onOpenCenter();
					}}
				>
					{centerClockText}
				</button>
			)}

			<div className="notch-fixed-wing notch-fixed-wing--right">
				{showStatus && notchPosition !== "right" && statusContent && (
					<div className="notch-wing-status-group">{statusContent}</div>
				)}
				<button
					type="button"
					className={`notch-wing-controls-trigger${isRightControlsOpen ? " is-active" : ""}`}
					title={controlsAriaLabel}
					aria-label={controlsAriaLabel}
					aria-expanded={isRightControlsOpen}
					onClick={(e) => {
						e.stopPropagation();
						onToggleRightControls();
					}}
				>
					<Wifi size={12} strokeWidth={2} style={{ opacity: wifiEnabled ? 0.95 : 0.35 }} />
					<Bluetooth
						size={12}
						strokeWidth={2}
						style={{ opacity: bluetoothEnabled ? 0.95 : 0.35 }}
					/>
					<Volume2 size={12} strokeWidth={2} />
					<Power size={11} strokeWidth={2} />
				</button>
			</div>
		</div>
	);
}
