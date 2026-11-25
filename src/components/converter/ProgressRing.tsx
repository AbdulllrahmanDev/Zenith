import { useLayoutEffect, useMemo } from "react";
import { invoke } from "@tauri-apps/api/core";
import { AnimatePresence, motion } from "framer-motion";
import { AlertCircle, Check, Download, FolderOpen, X } from "lucide-react";
import {
	clampBoxPosition,
	extractBaseName,
	PROGRESS_PILL_HEIGHT_EST,
	PROGRESS_PILL_WIDTH_EST,
	PROGRESS_RING_CIRCUMFERENCE,
	PROGRESS_RING_RADIUS,
	type JobState
} from "../../converter/donutHelpers";
import { useI18n } from "../../i18n";

export interface ProgressRingProps {
	activeRingJob: JobState | null;
	suppressed: boolean;
	progressRingShown: boolean;
	viewportSize: { width: number; height: number };
	accentColor: string;
	progressRingRef: React.RefObject<HTMLDivElement | null>;
	setRingHovered: (hovered: boolean) => void;
	reportProgressBounds: () => void;
	onRegionInvalidate: () => void;
	onRevealOutput: () => void;
	onDismiss: () => void;
	onCancelJob: () => void;
}

export function ProgressRing({
	activeRingJob,
	suppressed,
	progressRingShown,
	viewportSize,
	accentColor,
	progressRingRef,
	setRingHovered,
	reportProgressBounds,
	onRegionInvalidate,
	onRevealOutput,
	onDismiss,
	onCancelJob
}: ProgressRingProps) {
	const { t } = useI18n();
	const c = t.converter;

	const progressRingPos = useMemo(() => {
		if (!activeRingJob) return { left: 0, top: 0 };
		return clampBoxPosition(
			activeRingJob.dropPoint,
			PROGRESS_PILL_WIDTH_EST,
			PROGRESS_PILL_HEIGHT_EST,
			viewportSize
		);
	}, [activeRingJob, viewportSize]);

	useLayoutEffect(() => {
		if (!progressRingShown) return;
		reportProgressBounds();
		const el = progressRingRef.current;
		const observer =
			el && typeof ResizeObserver !== "undefined"
				? new ResizeObserver(reportProgressBounds)
				: null;
		if (el && observer) observer.observe(el);
		return () => {
			observer?.disconnect();
			invoke("converter_clear_progress_rect").catch(() => {});
		};
	}, [
		progressRingShown,
		progressRingPos.left,
		progressRingPos.top,
		progressRingRef,
		reportProgressBounds
	]);

	return (
		<AnimatePresence onExitComplete={onRegionInvalidate}>
			{activeRingJob && !suppressed && (
				<motion.div
					ref={progressRingRef}
					key="converter-progress-ring"
					className={`converter-progress-ring is-${activeRingJob.status}`}
					style={{ left: progressRingPos.left, top: progressRingPos.top }}
					initial={{ opacity: 0, scale: 0.9 }}
					animate={{ opacity: 1, scale: 1 }}
					exit={{ opacity: 0, scale: 0.9 }}
					transition={{ type: "spring", stiffness: 440, damping: 32 }}
					onAnimationComplete={() => {
						if (progressRingShown) reportProgressBounds();
					}}
					onMouseEnter={() => setRingHovered(true)}
					onMouseLeave={() => setRingHovered(false)}
					onClick={activeRingJob.status === "done" ? onRevealOutput : undefined}
					title={activeRingJob.status === "done" ? c.donut.clickToReveal : undefined}
				>
					<div className="zn-conv-ring-visual">
						<svg
							className={`zn-conv-ring-svg${
								activeRingJob.status === "checking" ||
								((activeRingJob.status === "converting" ||
									activeRingJob.status === "downloading") &&
									activeRingJob.fraction <= 0.01)
									? " is-indeterminate"
									: ""
							}`}
							viewBox="0 0 38 38"
							aria-hidden
						>
							<circle
								cx="19"
								cy="19"
								r={PROGRESS_RING_RADIUS}
								className="zn-conv-ring-track"
							/>
							<circle
								cx="19"
								cy="19"
								r={PROGRESS_RING_RADIUS}
								className="zn-conv-ring-arc"
								strokeDasharray={PROGRESS_RING_CIRCUMFERENCE}
								strokeDashoffset={
									activeRingJob.status === "done"
										? 0
										: activeRingJob.status === "checking" ||
											  ((activeRingJob.status === "converting" ||
													activeRingJob.status === "downloading") &&
													activeRingJob.fraction <= 0.01)
											? PROGRESS_RING_CIRCUMFERENCE * 0.72
											: PROGRESS_RING_CIRCUMFERENCE *
												(1 - Math.max(0.04, Math.min(1, activeRingJob.fraction)))
								}
								style={
									activeRingJob.status === "converting" ||
									activeRingJob.status === "checking" ||
									activeRingJob.status === "downloading"
										? { stroke: accentColor }
										: undefined
								}
							/>
						</svg>
						<div className="zn-conv-ring-center">
							{activeRingJob.status === "done" ? (
								<Check size={14} strokeWidth={2.5} />
							) : activeRingJob.status === "error" ? (
								<AlertCircle size={14} strokeWidth={2.3} />
							) : activeRingJob.status === "cancelled" ? (
								<X size={13} strokeWidth={2.3} />
							) : activeRingJob.status === "checking" ? (
								"..."
							) : activeRingJob.status === "downloading" &&
								  activeRingJob.fraction <= 0.01 ? (
								<Download size={13} strokeWidth={2.2} />
							) : (
								`${Math.round(activeRingJob.fraction * 100)}%`
							)}
						</div>
					</div>

					<div className="zn-conv-ring-body">
						<div className="zn-conv-ring-title">
							{activeRingJob.inputs.length === 1
								? `${extractBaseName(activeRingJob.inputs[0])} → ${activeRingJob.option.label}`
								: `${c.donut.fileCount(activeRingJob.inputs.length)} → ${activeRingJob.option.label}`}
						</div>
						<div className="zn-conv-ring-sub">
							{activeRingJob.status === "checking"
								? c.donut.checkingRuntime
								: activeRingJob.status === "downloading"
									? c.donut.downloadingAsset
									: activeRingJob.status === "converting"
										? c.donut.convertingTitle
										: activeRingJob.status === "done"
											? `✓ ${c.donut.doneTitle} · ${c.donut.doneOutputsCount(
													Math.max(1, activeRingJob.outputs.length)
												)}`
											: activeRingJob.status === "cancelled"
												? c.donut.cancelledTitle
												: activeRingJob.error || c.donut.failedTitle}
						</div>
					</div>

					<div className="zn-conv-ring-actions">
						{activeRingJob.status === "done" && (
							<button
								type="button"
								className="zn-conv-ring-btn"
								onClick={(e) => {
									e.stopPropagation();
									onRevealOutput();
								}}
								title={c.donut.openFolder}
								aria-label={c.donut.openFolder}
							>
								<FolderOpen size={12} />
							</button>
						)}
						<button
							type="button"
							className="zn-conv-ring-btn"
							onClick={(e) => {
								e.stopPropagation();
								if (activeRingJob.status === "checking") {
									onDismiss();
								} else {
									onCancelJob();
								}
							}}
							title={
								activeRingJob.status === "converting" ||
								activeRingJob.status === "checking" ||
								activeRingJob.status === "downloading"
									? c.donut.cancelJob
									: c.donut.dismiss
							}
							aria-label={
								activeRingJob.status === "converting" ||
								activeRingJob.status === "checking" ||
								activeRingJob.status === "downloading"
									? c.donut.cancelJob
									: c.donut.dismiss
							}
						>
							<X size={12} />
						</button>
					</div>
				</motion.div>
			)}
		</AnimatePresence>
	);
}
