import type { ConverterPhase } from "../converter/donutHelpers";
import { useConverterSession } from "../converter/useConverterSession";
import { useDonutPointer } from "../converter/useDonutPointer";
import { getReadableForeground } from "../radial/radialLayout";
import { ConverterCropModal } from "./ConverterCropModal";
import { DonutWheel } from "./converter/DonutWheel";
import { InstallPromptCard } from "./converter/InstallPromptCard";
import { ProgressRing } from "./converter/ProgressRing";
import "./ConverterDonut.css";

export type { ConverterPhase };

export interface ConverterDonutProps {
	enabled: boolean;
	browserDragEnabled?: boolean;
	outputMode: "next-to-source" | "folder";
	outputFolder: string;
	suppressed: boolean;
	onPhaseChange?: (phase: ConverterPhase) => void;
	onRegionInvalidate?: (force?: boolean) => void;
}

export function ConverterDonut({
	enabled,
	browserDragEnabled = true,
	outputMode,
	outputFolder,
	suppressed,
	onPhaseChange,
	onRegionInvalidate
}: ConverterDonutProps) {
	const session = useConverterSession({
		enabled,
		browserDragEnabled,
		outputMode,
		outputFolder,
		suppressed,
		onPhaseChange,
		onRegionInvalidate
	});

	useDonutPointer({
		hasWheel: Boolean(session.wheelSession),
		hasInstallPrompt: Boolean(session.installPrompt),
		hasCheckingJob: Boolean(session.checkingJob),
		wheelSession: session.wheelSession,
		currentSlices: session.currentSlices,
		centerPos: session.centerPos,
		deadZoneRadius: session.deadZoneRadius,
		activeIndex: session.activeIndex,
		isCenterActive: session.isCenterActive,
		lastPointerRef: session.lastPointerRef,
		setActiveIndex: session.setActiveIndex,
		setIsCenterActive: session.setIsCenterActive,
		flipSide: session.flipSide,
		dismissWheelOrInstall: session.dismissWheelOrInstall,
		commitWheelAction: session.commitWheelAction
	});

	const accentColor = session.themeSnap.accent;
	const accentForeground = getReadableForeground(accentColor);
	const handleInvalidate = () => session.onRegionInvalidateRef.current?.();

	return (
		<div className="zn-conv-root" dir={session.dir}>
			{/* Two-Sided Converter Donut Wheel */}
			{session.wheelSession && !suppressed && (
				<DonutWheel
					wheelSession={session.wheelSession}
					currentSlices={session.currentSlices}
					activeIndex={session.activeIndex}
					isCenterActive={session.isCenterActive}
					revealed={session.revealed}
					centerPos={session.centerPos}
					viewportSize={session.viewportSize}
					actualMenuRadius={session.actualMenuRadius}
					actualIconSize={session.actualIconSize}
					hubDiameter={session.hubDiameter}
					deadZoneRadius={session.deadZoneRadius}
					accentColor={accentColor}
					accentForeground={accentForeground}
					isLightTheme={session.themeSnap.isLight}
					lastPointerRef={session.lastPointerRef}
					onDismiss={session.dismissWheelOrInstall}
					onFlipSide={session.flipSide}
					onCommitAction={session.commitWheelAction}
				/>
			)}

			{/* Image Crop-Before-Convert Modal */}
			{session.cropSession && !suppressed && (
				<ConverterCropModal
					inputs={session.cropSession.inputs}
					accentColor={accentColor}
					accentForeground={accentForeground}
					onConfirm={session.handleCropConfirm}
					onCancel={session.handleCropCancel}
				/>
			)}

			{/* Inline Missing Core / Optional Engine Pack Card */}
			<InstallPromptCard
				installPrompt={session.installPrompt}
				suppressed={suppressed}
				viewportSize={session.viewportSize}
				accentColor={accentColor}
				accentForeground={accentForeground}
				installCardRef={session.installCardRef}
				onRegionInvalidate={handleInvalidate}
				onDismiss={session.dismissWheelOrInstall}
				onConfirmInstall={session.handleConfirmInstall}
			/>

			{/* Compact Floating Progress Ring */}
			<ProgressRing
				activeRingJob={session.activeRingJob}
				suppressed={suppressed}
				progressRingShown={session.progressRingShown}
				viewportSize={session.viewportSize}
				accentColor={accentColor}
				progressRingRef={session.progressRingRef}
				setRingHovered={session.setRingHovered}
				reportProgressBounds={session.reportProgressBounds}
				onRegionInvalidate={handleInvalidate}
				onRevealOutput={session.handleRevealOutput}
				onDismiss={session.dismissWheelOrInstall}
				onCancelJob={session.handleCancelJob}
			/>
		</div>
	);
}

export default ConverterDonut;
