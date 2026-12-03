import { useState, useEffect, useCallback } from "react";
import { Download, RefreshCw, FileDown, Upload, Activity, Copy, RotateCcw, History } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { GithubIcon } from "../icons";
import { SettingRow } from "./SettingRow";
import { useI18n } from "../i18n";

interface SystemDiagnostics {
	version: string;
	autostart_enabled: boolean;
	notifications_enabled: boolean;
	mouse_hook_active: boolean;
	local_ai_installed: boolean;
	recent_logs: string[];
}

interface BackupEntry {
	file_name: string;
	slot: number;
	modified_ms: number;
	size_bytes: number;
}

interface AboutTabProps {
	appVersion: string;
	autoUpdate: boolean;
	toggleAutoUpdate: () => void;
	updateStatus: string;
	updateVersion: string;
	checkForUpdates: () => void;
	installUpdate: () => void;
	exportStatus: string;
	importStatus: string;
	handleExportSettings: () => void;
	handleImportSettings: () => void;
}

export function AboutTab({
	appVersion,
	autoUpdate,
	toggleAutoUpdate,
	updateStatus,
	updateVersion,
	checkForUpdates,
	installUpdate,
	exportStatus,
	importStatus,
	handleExportSettings,
	handleImportSettings
}: AboutTabProps) {
	const { t } = useI18n();
	const ab = t.about;
	const [diag, setDiag] = useState<SystemDiagnostics | null>(null);
	const [backups, setBackups] = useState<BackupEntry[]>([]);
	const [hooksResetDone, setHooksResetDone] = useState(false);
	const [diagCopied, setDiagCopied] = useState(false);
	const [restoredKey, setRestoredKey] = useState<string | null>(null);

	const refreshDiagAndBackups = useCallback(() => {
		invoke<SystemDiagnostics>("get_system_diagnostics")
			.then(setDiag)
			.catch(() => {});
		invoke<BackupEntry[]>("list_auto_backups")
			.then(setBackups)
			.catch(() => {});
	}, []);

	useEffect(() => {
		refreshDiagAndBackups();
	}, [refreshDiagAndBackups]);

	const handleResetHooks = useCallback(() => {
		invoke("reset_system_hooks")
			.then(() => {
				setHooksResetDone(true);
				setTimeout(() => setHooksResetDone(false), 2000);
				refreshDiagAndBackups();
			})
			.catch(() => {});
	}, [refreshDiagAndBackups]);

	const handleCopyDiagReport = useCallback(() => {
		if (!diag) return;
		const report = [
			`Zenith v${diag.version}`,
			`Autostart: ${diag.autostart_enabled}`,
			`Notifications: ${diag.notifications_enabled}`,
			`MouseHook: ${diag.mouse_hook_active}`,
			`LocalAI: ${diag.local_ai_installed}`,
			"",
			"--- Recent Logs ---",
			...diag.recent_logs
		].join("\n");
		navigator.clipboard
			.writeText(report)
			.then(() => {
				setDiagCopied(true);
				setTimeout(() => setDiagCopied(false), 2000);
			})
			.catch(() => {});
	}, [diag]);

	const handleRestoreBackup = useCallback(
		(fileName: string, slot: number) => {
			invoke("restore_auto_backup", { fileName, slot })
				.then(() => {
					setRestoredKey(`${fileName}:${slot}`);
					setTimeout(() => setRestoredKey(null), 2000);
				})
				.catch(() => {});
		},
		[]
	);

	const getUpdateLabel = () => {
		switch (updateStatus) {
			case "checking":
				return ab.checking;
			case "available":
				return ab.updateAvailable(updateVersion);
			case "uptodate":
				return ab.upToDate;
			case "downloading":
				return ab.downloadingUpdate;
			case "installing":
				return ab.installing;
			case "error":
				return ab.noUpdatesFound;
			default:
				return ab.checkForUpdates;
		}
	};

	const getUpdateDesc = () =>
		updateStatus === "available"
			? ab.clickToInstall
			: ab.currentlyRunning(appVersion);

	const getExportLabel = () => {
		if (exportStatus === "exporting") return ab.exporting;
		if (exportStatus === "success") return ab.exported;
		if (exportStatus === "error") return ab.exportFailed;
		return ab.exportSettings;
	};

	const getImportLabel = () => {
		if (importStatus === "importing") return ab.importing;
		if (importStatus === "success") return ab.imported;
		if (importStatus === "error") return ab.importFailed;
		return ab.importSettings;
	};

	return (
		<div className="about-tab-container">
			<div className="about-header">
				<img src="/zenith-white-no-bg-nosmile.svg" className="about-logo" alt="Zenith Logo" draggable={false} />
				<h1 className="about-title">{ab.title}</h1>
				<p className="about-version">{ab.version(appVersion)}</p>
				<p className="about-credit">
					{ab.madeWith} <span className="about-heart">❤️</span> {ab.by}{" "}
					<button
						className="about-author"
						onClick={() => openUrl("https://github.com/AbdulllrahmanDev")}
						title="AbdulllrahmanDev on GitHub"
					>
						<GithubIcon size={12} />
						<span>AbdulllrahmanDev</span>
					</button>
				</p>
			</div>

			<div className="setting-group-label">{ab.updatesGroup}</div>
			<div className="setting-group">
				<SettingRow icon={Download} label={ab.autoUpdate} desc={ab.autoUpdateDesc}>
					<label className="toggle-switch">
						<input type="checkbox" checked={autoUpdate} onChange={toggleAutoUpdate} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				<SettingRow
					icon={RefreshCw}
					label={getUpdateLabel()}
					desc={getUpdateDesc()}
					action
					divider={false}
					onClick={() => (updateStatus === "available" ? installUpdate() : checkForUpdates())}
				/>
			</div>

			<div className="setting-group-label setting-group-label--spaced">{ab.dataGroup}</div>
			<div className="setting-group">
				<SettingRow
					icon={FileDown}
					label={getExportLabel()}
					desc={ab.exportSettingsDesc}
					action
					onClick={handleExportSettings}
				/>
				<SettingRow
					icon={Upload}
					label={getImportLabel()}
					desc={ab.importSettingsDesc}
					action
					divider={false}
					onClick={handleImportSettings}
				/>
			</div>

			<div className="setting-group-label setting-group-label--spaced">{ab.diagnosticsGroup}</div>
			<div className="setting-group">
				{diag && (
					<>
						{(
							[
								[ab.diagAutostart, diag.autostart_enabled],
								[ab.diagNotifications, diag.notifications_enabled],
								[ab.diagMouseHook, diag.mouse_hook_active],
								[ab.diagLocalAi, diag.local_ai_installed]
							] as const
						).map(([label, ok]) => (
							<SettingRow
								key={label}
								icon={Activity}
								label={label}
								desc={ok ? ab.diagActive : ab.diagInactive}
							>
								<span
									style={{
										width: 8,
										height: 8,
										borderRadius: "50%",
										background: ok ? "#22c55e" : "#ef4444",
										display: "inline-block"
									}}
								/>
							</SettingRow>
						))}
					</>
				)}
				<SettingRow
					icon={RotateCcw}
					label={hooksResetDone ? ab.hooksResetDone : ab.resetHooks}
					desc={ab.resetHooksDesc}
					action
					onClick={handleResetHooks}
				/>
				<SettingRow
					icon={Copy}
					label={diagCopied ? ab.diagCopied : ab.copyDiagReport}
					desc={ab.copyDiagReportDesc}
					action
					divider={false}
					onClick={handleCopyDiagReport}
				/>
			</div>

			<div className="setting-group-label setting-group-label--spaced">{ab.backupsGroup}</div>
			<div className="setting-group">
				{backups.length === 0 ? (
					<SettingRow icon={History} label={ab.noBackups} divider={false} />
				) : (
					backups.map((b, idx) => {
						const key = `${b.file_name}:${b.slot}`;
						const dateStr = b.modified_ms
							? new Date(b.modified_ms).toLocaleString()
							: "";
						return (
							<SettingRow
								key={key}
								icon={History}
								label={`${b.file_name} — ${ab.backupSlot(b.slot)}`}
								desc={dateStr}
								action
								divider={idx < backups.length - 1}
								onClick={() => handleRestoreBackup(b.file_name, b.slot)}
							>
								<span style={{ fontSize: 11, opacity: 0.8 }}>
									{restoredKey === key ? ab.backupRestored : ab.restoreBackup}
								</span>
							</SettingRow>
						);
					})
				)}
			</div>
		</div>
	);
}
