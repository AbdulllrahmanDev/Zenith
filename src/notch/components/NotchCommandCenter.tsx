import { motion } from "framer-motion";
import { invoke } from "@tauri-apps/api/core";
import { ChevronRight } from "lucide-react";
import { useI18n } from "../../i18n";
import { VolumeLowIcon } from "../../icons";
import type { WifiStatus } from "../types";
import {
	BatterySaverIcon,
	BellIcon,
	BluetoothIcon,
	BrightnessLowIcon,
	DockIcon,
	MoonIcon,
	NotchIcon,
	ReloadIcon,
	SettingsIcon,
	TrayIcon,
	WifiIcon
} from "./NotchIcons";

export interface NotchCommandCenterProps {
	settings: {
		dockMode: string;
		toggleDockModeSetting: (e: React.MouseEvent) => void;
		notchMode: string;
		toggleNotchModeSetting: (e: React.MouseEvent) => void;
	};
	telemetry: {
		wifiStatus: WifiStatus | null;
		wifiEnabled: boolean;
		wifiConnected: boolean;
		toggleWifi: () => void;
		bluetoothEnabled: boolean;
		btConnectedNames: string[];
		toggleBluetooth: () => void;
		batterySaverEnabled: boolean;
		openBatterySaverSettings: () => void;
		displayVolume: number;
		handleVolumeChange: (val: number) => void;
		currentBrightness: number;
		handleBrightnessChange: (val: number) => void;
	};
	dndActive: boolean;
	onToggleDnd: () => void;
	onOpenPanel: (panel: "wifi" | "bluetooth" | "notifications") => void;
	onOpenSystemTray: (e: React.MouseEvent) => void;
	onOpenSettingsWindow: () => void;
}

export function NotchCommandCenter({
	settings,
	telemetry,
	dndActive,
	onToggleDnd,
	onOpenPanel,
	onOpenSystemTray,
	onOpenSettingsWindow
}: NotchCommandCenterProps) {
	const {
		dockMode,
		toggleDockModeSetting: onToggleDockMode,
		notchMode,
		toggleNotchModeSetting: onToggleNotchMode
	} = settings;
	const {
		wifiStatus,
		wifiEnabled,
		wifiConnected,
		toggleWifi: onToggleWifi,
		bluetoothEnabled,
		btConnectedNames,
		toggleBluetooth: onToggleBluetooth,
		batterySaverEnabled,
		openBatterySaverSettings: onOpenBatterySaverSettings,
		displayVolume,
		handleVolumeChange: onVolumeChange,
		currentBrightness,
		handleBrightnessChange: onBrightnessChange
	} = telemetry;
	const onOpenWifiPanel = () => onOpenPanel("wifi");
	const onOpenBluetoothPanel = () => onOpenPanel("bluetooth");
	const onOpenNotificationsPanel = () => onOpenPanel("notifications");
	const { t, dir } = useI18n();
	const nu = t.notchUi;

	return (
		<motion.div
			className="command-center-content-minimal"
			dir={dir}
			onClick={(e) => e.stopPropagation()}
			initial={{ opacity: 0 }}
			animate={{ opacity: 1 }}
			exit={{ opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } }}
			transition={{ type: "spring", stiffness: 400, damping: 30 }}
		>
			{/* Pills Grid */}
			<div className="cc-pills-grid">
				{/* Wi-Fi Pill */}
				<div
					className={`cc-pill-tile ${wifiEnabled ? "active" : ""}`}
					onClick={(e) => {
						e.stopPropagation();
						onToggleWifi();
					}}
					onContextMenu={(e) => {
						e.preventDefault();
						e.stopPropagation();
						onOpenWifiPanel();
					}}
					title={nu.wifiTitle}
				>
					<div className="cc-pill-icon-wrapper">
						<WifiIcon enabled={wifiEnabled} connected={wifiConnected} />
					</div>
					<div className="cc-pill-info">
						<span className="cc-pill-title">{nu.wifi}</span>
						<span className="cc-pill-status">
							{wifiStatus === null
								? "…"
								: !wifiEnabled
									? t.common.off
									: wifiConnected
										? (wifiStatus?.ssid ?? t.common.connected)
										: t.common.notConnected}
						</span>
					</div>
					<button
						className="cc-pill-more"
						aria-label={nu.wifiNetworks}
						title={nu.wifiNetworks}
						onClick={(e) => {
							e.stopPropagation();
							onOpenWifiPanel();
						}}
					>
						<ChevronRight />
					</button>
				</div>

				{/* Dock Mode Pill */}
				<div
					className={`cc-pill-tile ${dockMode === "fixed" ? "active" : ""}`}
					onClick={onToggleDockMode}
					title={nu.dockModeTitle}
				>
					<div className="cc-pill-icon-wrapper">
						<DockIcon />
					</div>
					<div className="cc-pill-info">
						<span className="cc-pill-title">{nu.dockMode}</span>
						<span className="cc-pill-status">
							{dockMode === "fixed"
								? t.dock.modeFixed
								: dockMode === "smart"
									? t.dock.modeSmart
									: t.dock.modePeek}
						</span>
					</div>
				</div>

				{/* Bluetooth Pill */}
				<div
					className={`cc-pill-tile ${bluetoothEnabled ? "active" : ""}`}
					onClick={(e) => {
						e.stopPropagation();
						onToggleBluetooth();
					}}
					onContextMenu={(e) => {
						e.preventDefault();
						e.stopPropagation();
						onOpenBluetoothPanel();
					}}
					title={nu.bluetoothTitle}
				>
					<div className="cc-pill-icon-wrapper">
						<BluetoothIcon />
					</div>
					<div className="cc-pill-info">
						<span className="cc-pill-title">{nu.bluetooth}</span>
						<span className="cc-pill-status">
							{!bluetoothEnabled
								? t.common.off
								: btConnectedNames.length === 1
									? btConnectedNames[0]
									: btConnectedNames.length > 1
										? nu.bluetoothConnectedCount(btConnectedNames.length)
										: t.common.on}
						</span>
					</div>
					<button
						className="cc-pill-more"
						aria-label={nu.bluetoothDevices}
						title={nu.bluetoothDevices}
						onClick={(e) => {
							e.stopPropagation();
							onOpenBluetoothPanel();
						}}
					>
						<ChevronRight />
					</button>
				</div>

				{/* Notch Mode Pill */}
				<div
					className={`cc-pill-tile ${notchMode === "fixed" ? "active" : ""}`}
					onClick={onToggleNotchMode}
					title={nu.notchModeTitle}
				>
					<div className="cc-pill-icon-wrapper">
						<NotchIcon />
					</div>
					<div className="cc-pill-info">
						<span className="cc-pill-title">{nu.notchMode}</span>
						<span className="cc-pill-status">
							{notchMode === "fixed"
								? t.notch.modeFixed
								: notchMode === "smart"
									? t.notch.modeSmart
									: notchMode === "work"
										? t.notch.modeWork
										: t.notch.modePeek}
						</span>
					</div>
				</div>
			</div>

			{/* Circular Actions Row */}
			<div className="cc-circular-actions-row">
				<button
					className={`cc-circular-btn ${dndActive ? "active" : ""}`}
					onClick={(e) => {
						e.stopPropagation();
						onToggleDnd();
					}}
					title={nu.focusDnd(dndActive)}
				>
					<MoonIcon />
				</button>
				<button
					className={`cc-circular-btn ${batterySaverEnabled ? "active" : ""}`}
					onClick={(e) => {
						e.stopPropagation();
						onOpenBatterySaverSettings();
					}}
					title={nu.energySaver(batterySaverEnabled)}
				>
					<BatterySaverIcon />
				</button>
				<button
					className="cc-circular-btn"
					onClick={(e) => {
						e.stopPropagation();
						onOpenSystemTray(e);
					}}
					title={nu.systemTray}
				>
					<TrayIcon />
				</button>
				<button
					className="cc-circular-btn"
					onClick={(e) => {
						e.stopPropagation();
						onOpenNotificationsPanel();
					}}
					onContextMenu={(e) => {
						e.preventDefault();
						e.stopPropagation();
						invoke("open_notification_center");
					}}
					title={nu.notificationsBtnTitle}
				>
					<BellIcon />
				</button>
				<button
					className="cc-circular-btn"
					onClick={(e) => {
						e.stopPropagation();
						onOpenSettingsWindow();
					}}
					title={nu.zenithSettings}
				>
					<SettingsIcon />
				</button>
				<button
					className="cc-circular-btn"
					onClick={(e) => {
						e.stopPropagation();
						invoke("restart_zenith");
					}}
					title={nu.restartZenith}
				>
					<ReloadIcon />
				</button>
			</div>

			{/* Classic Sliders Area */}
			<div className="cc-classic-sliders-area">
				{/* Volume Slider */}
				<div className="cc-classic-slider-row">
					<div className="cc-classic-slider-label">
						<VolumeLowIcon style={{ opacity: 0.5 }} />
						<span>{nu.volume}</span>
					</div>
					<div className="cc-classic-slider-track">
						<input
							type="range"
							min="0"
							max="1"
							step="0.01"
							value={displayVolume}
							onChange={(e) => onVolumeChange(parseFloat(e.target.value))}
							onPointerDown={(e) => e.stopPropagation()}
							onClick={(e) => e.stopPropagation()}
							className="cc-classic-input"
						/>
						<div
							className="cc-classic-fill"
							style={{ width: `${displayVolume * 100}%` }}
						/>
					</div>
					<span className="cc-classic-percentage">{Math.round(displayVolume * 100)}%</span>
				</div>

				{/* Brightness Slider */}
				<div className="cc-classic-slider-row">
					<div className="cc-classic-slider-label">
						<BrightnessLowIcon />
						<span>{nu.brightness}</span>
					</div>
					<div className="cc-classic-slider-track">
						<input
							type="range"
							min="0"
							max="100"
							step="1"
							value={currentBrightness}
							onChange={(e) => onBrightnessChange(parseInt(e.target.value))}
							onPointerDown={(e) => e.stopPropagation()}
							onClick={(e) => e.stopPropagation()}
							className="cc-classic-input"
						/>
						<div className="cc-classic-fill" style={{ width: `${currentBrightness}%` }} />
					</div>
					<span className="cc-classic-percentage">{currentBrightness}%</span>
				</div>
			</div>
		</motion.div>
	);
}
