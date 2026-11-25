import { useMemo } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { AlertCircle, Download, Loader2, Package, X } from "lucide-react";
import {
	clampBoxPosition,
	formatPackSize,
	formatTransferAmount,
	INSTALL_CARD_HEIGHT_EST,
	INSTALL_CARD_WIDTH,
	type InstallPromptState
} from "../../converter/donutHelpers";
import { useI18n } from "../../i18n";

export interface InstallPromptCardProps {
	installPrompt: InstallPromptState | null;
	suppressed: boolean;
	viewportSize: { width: number; height: number };
	accentColor: string;
	accentForeground: string;
	installCardRef: React.RefObject<HTMLDivElement | null>;
	onRegionInvalidate: () => void;
	onDismiss: () => void;
	onConfirmInstall: () => void;
}

export function InstallPromptCard({
	installPrompt,
	suppressed,
	viewportSize,
	accentColor,
	accentForeground,
	installCardRef,
	onRegionInvalidate,
	onDismiss,
	onConfirmInstall
}: InstallPromptCardProps) {
	const { t } = useI18n();
	const c = t.converter;

	const installCardPos = useMemo(() => {
		if (!installPrompt) return { left: 0, top: 0 };
		return clampBoxPosition(
			installPrompt.dropPoint,
			INSTALL_CARD_WIDTH,
			INSTALL_CARD_HEIGHT_EST,
			viewportSize
		);
	}, [installPrompt, viewportSize]);

	const installPackMeta = useMemo(() => {
		if (!installPrompt) return null;
		const engineId = installPrompt.engineId;
		const catalogEntry = engineId ? c.packs.catalog[engineId] : undefined;
		const packName = catalogEntry?.name ?? engineId ?? "";
		const downloadBytes = installPrompt.enginePack?.download_size ?? 0;

		let title = c.donut.coreRequiredTitle;
		let desc = c.donut.coreRequiredDesc(installPrompt.option.label);
		if (engineId) {
			title = c.donut.packRequiredTitle;
			desc = installPrompt.needsCore
				? c.donut.coreAndPackRequiredDesc(packName, installPrompt.option.label)
				: c.donut.packRequiredDesc(packName, installPrompt.option.label);
		}

		let progressPct = 0;
		let progressLabel = "";
		if (installPrompt.installing) {
			if (installPrompt.engineProgress) {
				progressPct = Math.max(
					0,
					Math.min(100, Math.round(installPrompt.engineProgress.fraction * 100))
				);
				const ep = installPrompt.engineProgress;
				const stageName =
					ep.stage === "downloading"
						? c.packs.stageDownloading
						: ep.stage === "copying"
							? c.packs.stageCopying
							: ep.stage === "unpacking"
								? c.packs.stageUnpacking
								: c.packs.stageWorking;
				const bytesMeta =
					ep.bytes_total > 0
						? `${formatTransferAmount(ep.bytes_done)} / ${formatTransferAmount(ep.bytes_total)} · `
						: "";
				progressLabel = `${stageName}${bytesMeta ? ` · ${bytesMeta}` : " "}${progressPct}%`;
			} else if (installPrompt.coreProgress) {
				progressPct = Math.max(
					0,
					Math.min(100, Math.round(installPrompt.coreProgress.fraction * 100))
				);
				progressLabel = `${c.donut.installingCore} (${progressPct}%)`;
			} else {
				progressLabel = installPrompt.needsCore
					? c.donut.installingCore
					: c.donut.installingPack(packName);
			}
		}

		return {
			packName,
			downloadBytes,
			title,
			desc,
			progressPct,
			progressLabel
		};
	}, [installPrompt, c.donut, c.packs]);

	return (
		<AnimatePresence onExitComplete={onRegionInvalidate}>
			{installPrompt && installPackMeta && !suppressed && (
				<motion.div
					ref={installCardRef}
					key="converter-install-card"
					className="converter-install-card"
					role="dialog"
					aria-label={installPackMeta.title}
					style={{ left: installCardPos.left, top: installCardPos.top }}
					initial={{ opacity: 0, scale: 0.92, y: 6 }}
					animate={{ opacity: 1, scale: 1, y: 0 }}
					exit={{ opacity: 0, scale: 0.94, y: 4 }}
					transition={{ type: "spring", stiffness: 420, damping: 30 }}
					onMouseDown={(e) => e.stopPropagation()}
				>
					<div className="zn-conv-card-header">
						<div className="zn-conv-card-title-group">
							<div className="zn-conv-card-icon">
								<Package size={16} />
							</div>
							<div className="zn-conv-card-title">{installPackMeta.title}</div>
						</div>
						<button
							type="button"
							className="zn-conv-close-mini"
							onClick={onDismiss}
							disabled={installPrompt.installing}
							title={t.common.cancel}
							aria-label={t.common.cancel}
						>
							<X size={13} />
						</button>
					</div>

					<div className="zn-conv-card-desc">{installPackMeta.desc}</div>

					<div className="zn-conv-card-badges">
						{installPackMeta.packName && (
							<span className="zn-conv-card-pill">{installPackMeta.packName}</span>
						)}
						{installPackMeta.downloadBytes > 0 && (
							<span className="zn-conv-card-pill">
								{c.donut.packSizeBadge(formatPackSize(installPackMeta.downloadBytes))}
							</span>
						)}
						<span className="zn-conv-card-pill" dir="ltr">
							→ {installPrompt.option.label}
						</span>
					</div>

					{installPrompt.needsCore && installPrompt.engineId && !installPrompt.installing && (
						<div className="zn-conv-card-note">{c.donut.installCoreNote}</div>
					)}

					{installPrompt.installing && (
						<div className="zn-conv-card-progress">
							<div className="zn-conv-card-progress-meta">
								<span>{installPackMeta.progressLabel}</span>
								<span>{installPackMeta.progressPct}%</span>
							</div>
							<div className="zn-conv-card-track">
								<div
									className="zn-conv-card-fill"
									style={{
										width: `${Math.max(installPackMeta.progressPct, 6)}%`,
										backgroundColor: accentColor
									}}
								/>
							</div>
						</div>
					)}

					{installPrompt.enginePack &&
						!installPrompt.enginePack.downloadable &&
						!installPrompt.error && (
							<div className="zn-conv-card-error" role="status">
								<AlertCircle size={13} style={{ flexShrink: 0, marginTop: 1 }} />
								<span>
									{installPrompt.enginePack.unavailable_reason ||
										c.donut.unavailablePack}
								</span>
							</div>
						)}

					{installPrompt.error && (
						<div className="zn-conv-card-error" role="alert">
							<AlertCircle size={13} style={{ flexShrink: 0, marginTop: 1 }} />
							<span>{installPrompt.error}</span>
						</div>
					)}

					<div className="zn-conv-card-actions">
						<button
							type="button"
							className="zn-conv-btn"
							onClick={onDismiss}
							disabled={installPrompt.installing}
						>
							{t.common.cancel}
						</button>
						<button
							type="button"
							className="zn-conv-btn zn-conv-btn-primary"
							style={{
								backgroundColor: accentColor,
								color: accentForeground
							}}
							onClick={onConfirmInstall}
							disabled={
								installPrompt.installing ||
								Boolean(
									installPrompt.enginePack &&
										!installPrompt.enginePack.downloadable
								)
							}
						>
							{installPrompt.installing ? (
								<Loader2 size={13} className="zn-conv-spin" />
							) : (
								<Download size={13} />
							)}
							<span>
								{installPrompt.installing
									? c.packs.installing
									: installPrompt.error
										? c.donut.retryInstallAndConvert
										: c.donut.installAndConvert}
							</span>
						</button>
					</div>
				</motion.div>
			)}
		</AnimatePresence>
	);
}
