import { AlertCircle, Download, Loader2, RefreshCw, Trash2 } from "lucide-react";
import type {
	ConverterRuntimeStatus,
	EngineInstallProgressEvent,
	EnginePackInfo
} from "../../converter/types";
import { useI18n } from "../../i18n";
import { formatPackSize, formatTransferAmount } from "./converterHelpers";

export interface ConverterPacksSubTabProps {
	runtimeStatus: ConverterRuntimeStatus | null;
	coreActionRunning: boolean;
	engines: EnginePackInfo[];
	enginesLoading: boolean;
	enginesError: string | null;
	activeEngineOp: Record<string, "installing" | "removing">;
	engineProgress: Record<string, EngineInstallProgressEvent>;
	packErrors: Record<string, string>;
	onRefresh: () => void;
	onInstallPack: (id: string) => void;
	onRemovePack: (id: string) => void;
}

export function ConverterPacksSubTab({
	runtimeStatus,
	coreActionRunning,
	engines,
	enginesLoading,
	enginesError,
	activeEngineOp,
	engineProgress,
	packErrors,
	onRefresh,
	onInstallPack,
	onRemovePack
}: ConverterPacksSubTabProps) {
	const { t } = useI18n();
	const c = t.converter;
	const isCoreInstalling = coreActionRunning || Boolean(runtimeStatus?.installing);

	return (
		<div key="packs" className="zn-converter-panel">
			<div className="zn-packs-header-row">
				<div className="setting-group-label" style={{ margin: 0 }}>
					{c.packs.groupLabel}
				</div>
				<button
					type="button"
					className="settings-btn zn-packs-refresh-btn"
					onClick={onRefresh}
					disabled={enginesLoading}
				>
					<RefreshCw size={12} className={enginesLoading ? "zn-spin" : undefined} />
					<span>{enginesLoading ? c.packs.refreshing : c.packs.refresh}</span>
				</button>
			</div>

			<div className="zn-packs-intro-card">
				<div>{c.packs.intro}</div>
				{!runtimeStatus?.core_installed && (
					<div className="zn-packs-intro-hint">{c.packs.coreRequiredHint}</div>
				)}
			</div>

			{enginesError && (
				<div className="zn-converter-error-banner" role="alert">
					<AlertCircle size={13} />
					<span>{enginesError || c.packs.loadError}</span>
				</div>
			)}

			<div className="zn-packs-list">
				{engines.map((pack) => {
					const meta = c.packs.catalog[pack.id];
					const displayName = meta?.name ?? pack.id;
					const formatsLabel = meta?.formats ?? pack.converters.join(" · ").toUpperCase();
					const descText = meta?.desc ?? pack.unavailable_reason ?? "";
					const op = activeEngineOp[pack.id];
					const progress = engineProgress[pack.id];
					const errorMsg = packErrors[pack.id];

					let badgeLabel = c.packs.statusNotInstalled;
					let badgeClass = "notinstalled";
					if (pack.status === "installed") {
						if (pack.outdated) {
							badgeLabel = c.packs.statusOutdated;
							badgeClass = "outdated";
						} else {
							badgeLabel = c.packs.statusInstalled;
							badgeClass = "installed";
						}
					} else if (pack.status === "owncopy") {
						badgeLabel = pack.from_system
							? c.packs.statusSystemCopy
							: c.packs.statusCustomCopy;
						badgeClass = "owncopy";
					}

					const progressPct = Math.max(
						0,
						Math.min(100, Math.round((progress?.fraction ?? 0) * 100))
					);
					const progressStageText =
						progress?.stage === "downloading"
							? c.packs.stageDownloading
							: progress?.stage === "copying"
								? c.packs.stageCopying
								: progress?.stage === "unpacking"
									? c.packs.stageUnpacking
									: c.packs.stageWorking;

					return (
						<div key={pack.id} className={`zn-pack-card status-${badgeClass}`}>
							<div className="zn-pack-card-main">
								<div className="zn-pack-card-info">
									<div className="zn-pack-card-header">
										<span className="zn-pack-name">{displayName}</span>
										{pack.version && pack.status !== "owncopy" && (
											<span className="zn-pack-version">v{pack.version}</span>
										)}
										<span className={`zn-pack-badge ${badgeClass}`}>{badgeLabel}</span>
									</div>
									{formatsLabel && <div className="zn-pack-formats">{formatsLabel}</div>}
									{descText && <div className="zn-pack-desc">{descText}</div>}
									<div className="zn-pack-meta">
										{pack.status === "owncopy" && pack.folder ? (
											<span className="zn-pack-folder" dir="ltr">
												{pack.folder}
											</span>
										) : pack.status === "installed" ? (
											<span>
												{c.packs.installedSize(formatPackSize(pack.installed_size))}
											</span>
										) : pack.downloadable ? (
											<span>
												{c.packs.downloadSize(formatPackSize(pack.download_size))} ·{" "}
												{c.packs.installedSize(formatPackSize(pack.installed_size))}
											</span>
										) : (
											<span>{pack.unavailable_reason || c.packs.unavailable}</span>
										)}
									</div>
								</div>

								<div className="zn-pack-actions">
									{op ? (
										<button type="button" className="settings-btn zn-pack-btn" disabled>
											<Loader2 size={12} className="zn-spin" />
											<span>
												{op === "removing" ? c.packs.removing : c.packs.installing}
											</span>
										</button>
									) : pack.status === "installed" ? (
										<>
											{pack.outdated && pack.downloadable && (
												<button
													type="button"
													className="settings-btn zn-converter-primary-btn zn-pack-btn"
													onClick={() => onInstallPack(pack.id)}
													disabled={isCoreInstalling}
												>
													<Download size={12} />
													<span>{c.packs.update}</span>
												</button>
											)}
											<button
												type="button"
												className="settings-btn zn-pack-btn zn-pack-remove-btn"
												onClick={() => onRemovePack(pack.id)}
											>
												<Trash2 size={12} />
												<span>{c.packs.remove}</span>
											</button>
										</>
									) : pack.status === "owncopy" ? null : pack.downloadable ? (
										<button
											type="button"
											className="settings-btn zn-converter-primary-btn zn-pack-btn"
											onClick={() => onInstallPack(pack.id)}
											disabled={isCoreInstalling}
										>
											<Download size={12} />
											<span>{c.packs.install}</span>
										</button>
									) : (
										<button type="button" className="settings-btn zn-pack-btn" disabled>
											<span>{c.packs.unavailable}</span>
										</button>
									)}
								</div>
							</div>

							{op === "installing" && (
								<div className="zn-pack-progress">
									<div className="zn-pack-progress-meta">
										<span>
											{progressStageText}
											{progress?.component && progress.component !== pack.id
												? ` · ${progress.component}`
												: ""}
										</span>
										<span className="zn-pack-progress-nums">
											{progress && progress.bytes_total > 0
												? `${formatTransferAmount(progress.bytes_done)} / ${formatTransferAmount(progress.bytes_total)} · `
												: ""}
											{progressPct}%
										</span>
									</div>
									<div className="zn-converter-progress-track">
										<div
											className="zn-converter-progress-fill"
											style={{ width: `${Math.max(progress ? progressPct : 6, 0)}%` }}
										/>
									</div>
								</div>
							)}

							{errorMsg && (
								<div className="zn-converter-error-banner" role="alert">
									<AlertCircle size={13} />
									<span>{errorMsg}</span>
								</div>
							)}
						</div>
					);
				})}
			</div>
		</div>
	);
}
