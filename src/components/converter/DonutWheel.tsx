import React, { useMemo } from "react";
import { motion } from "framer-motion";
import { ArrowLeftRight, X } from "lucide-react";
import {
	extractBaseName,
	iconForOption,
	lightModeScrim,
	shortSliceBadge,
	type WheelSession
} from "../../converter/donutHelpers";
import type { TargetOption } from "../../converter/types";
import { useI18n } from "../../i18n";
import { getLabelPlacement, getSlicePresence, RadialSectors, snapToDevicePixel } from "../../radial/radialLayout";
import { radialScrimGradient } from "../../radial/radialScrim";

interface DonutSliceProps {
	option: TargetOption;
	index: number;
	total: number;
	isActive: boolean;
	angularDistance: number | null;
	actualMenuRadius: number;
	actualIconSize: number;
	accentColor: string;
	accentForeground: string;
	revealed: boolean;
	onClick: (option: TargetOption) => void;
}

const DonutSlice = React.memo(
	({
		option,
		index,
		total,
		isActive,
		angularDistance,
		actualMenuRadius,
		actualIconSize,
		accentColor,
		accentForeground,
		revealed,
		onClick
	}: DonutSliceProps) => {
		const sliceAngle = 360 / Math.max(total, 1);
		const angleDeg = index * sliceAngle - 90;
		const angleRad = angleDeg * (Math.PI / 180);
		const pos = {
			x: actualMenuRadius * Math.cos(angleRad),
			y: actualMenuRadius * Math.sin(angleRad)
		};

		const labelPlacement = useMemo(
			() => getLabelPlacement(angleDeg, actualIconSize),
			[angleDeg, actualIconSize]
		);
		const presence = getSlicePresence(angularDistance);
		const Icon = iconForOption(option);
		const shortBadge = shortSliceBadge(option);

		return (
			<div
				className="zn-conv-slice"
				style={{
					["--zn-tf" as string]: revealed
						? `translate3d(${snapToDevicePixel(pos.x)}px, ${snapToDevicePixel(pos.y)}px, 0) scale(${presence.scale})`
						: "translate3d(0px, 0px, 0) scale(0.24)",
					["--zn-op" as string]: revealed ? presence.opacity : 0,
					zIndex: isActive ? 200 : 100
				}}
			>
				<div className="zn-conv-slice-inner">
					<div
						className={`zn-conv-plate${isActive ? " is-active" : ""}`}
						style={{
							width: `${actualIconSize}px`,
							height: `${actualIconSize}px`,
							pointerEvents: revealed ? "auto" : "none",
							...(isActive
								? {
										backgroundColor: accentColor,
										borderColor: accentColor,
										color: accentForeground,
										boxShadow: `0 0 0 1px rgba(0,0,0,0.35), 0 0 0 4px ${accentColor}30, 0 0 22px ${accentColor}40, 0 12px 26px rgba(0,0,0,0.42)`
									}
								: null)
						}}
						onMouseDown={(e) => e.stopPropagation()}
						onMouseUp={(e) => e.stopPropagation()}
						onClick={(e) => {
							e.stopPropagation();
							onClick(option);
						}}
					>
						<Icon size={Math.max(15, Math.round(actualIconSize * 0.3))} strokeWidth={1.9} />
						<span className="zn-conv-plate-badge">{shortBadge}</span>
						{option.requiredEngine && <span className="zn-conv-engine-dot" aria-hidden />}
					</div>

					{/* Ray-Aligned Outer Label Pill */}
					<div
						className="zn-conv-label"
						style={{
							["--zn-tf" as string]:
								`translate(${labelPlacement.originX}, ${labelPlacement.originY})` +
								` translate3d(${snapToDevicePixel(labelPlacement.x)}px, ${snapToDevicePixel(labelPlacement.y)}px, 0)` +
								` scale(${isActive ? 1 : 0.9})`,
							["--zn-op" as string]: isActive ? 1 : 0
						}}
					>
						<div
							className="zn-conv-label-pill"
							style={
								isActive
									? {
											background: accentColor,
											borderColor: accentColor,
											color: accentForeground
										}
									: undefined
							}
						>
							<span>{option.label}</span>
							{option.requiredEngine && (
								<span className="zn-conv-label-engine">+{option.requiredEngine}</span>
							)}
						</div>
					</div>
				</div>
			</div>
		);
	}
);
DonutSlice.displayName = "DonutSlice";

export interface DonutWheelProps {
	wheelSession: WheelSession;
	currentSlices: TargetOption[];
	activeIndex: number | null;
	isCenterActive: boolean;
	revealed: boolean;
	centerPos: { x: number; y: number };
	viewportSize: { width: number; height: number };
	actualMenuRadius: number;
	actualIconSize: number;
	hubDiameter: number;
	deadZoneRadius: number;
	accentColor: string;
	accentForeground: string;
	isLightTheme: boolean;
	lastPointerRef: React.MutableRefObject<{ x: number; y: number } | null>;
	onDismiss: () => void;
	onFlipSide: () => void;
	onCommitAction: (option: TargetOption, ws: WheelSession, point: { x: number; y: number }) => void;
}

export function DonutWheel({
	wheelSession,
	currentSlices,
	activeIndex,
	isCenterActive,
	revealed,
	centerPos,
	viewportSize,
	actualMenuRadius,
	actualIconSize,
	hubDiameter,
	deadZoneRadius,
	accentColor,
	accentForeground,
	isLightTheme,
	lastPointerRef,
	onDismiss,
	onFlipSide,
	onCommitAction
}: DonutWheelProps) {
	const { t } = useI18n();
	const c = t.converter;

	const backdropRadius = Math.ceil(actualMenuRadius + actualIconSize * 0.75 + 32);
	const sectorOuterRadius = Math.max(
		Math.round(actualMenuRadius + actualIconSize * 0.65),
		Math.floor(
			Math.min(
				centerPos.x,
				centerPos.y,
				viewportSize.width - centerPos.x,
				viewportSize.height - centerPos.y
			)
		)
	);

	const scrimBg = useMemo(() => {
		return isLightTheme
			? lightModeScrim(centerPos, backdropRadius)
			: radialScrimGradient(centerPos, 0.66, backdropRadius);
	}, [isLightTheme, centerPos, backdropRadius]);

	const hasSecondSide = wheelSession.sides.secondary.length > 0;
	const totalSides = hasSecondSide ? 2 : 1;
	const currentSideNum = wheelSession.side + 1;

	const sourceSummary = useMemo(() => {
		const fileCount = wheelSession.paths.length;
		if (fileCount === 1) return extractBaseName(wheelSession.paths[0]);
		if (fileCount > 1) return c.donut.fileCount(fileCount);
		const virtualCount = wheelSession.virtualNames.length;
		if (virtualCount === 1) return extractBaseName(wheelSession.virtualNames[0]);
		if (virtualCount > 1) return c.donut.fileCount(virtualCount);
		if (wheelSession.urls.length === 1) return extractBaseName(wheelSession.urls[0]);
		return c.donut.urlCount(wheelSession.urls.length);
	}, [wheelSession, c.donut]);

	const hubCountLabel = useMemo(() => {
		const count =
			wheelSession.paths.length > 0
				? wheelSession.paths.length
				: wheelSession.virtualNames.length;
		if (count > 0) return c.donut.fileCount(count);
		return c.donut.urlCount(wheelSession.urls.length);
	}, [wheelSession, c.donut]);

	const categoryLabel =
		c.donut.categories[wheelSession.sides.detectedCategory] ??
		wheelSession.sides.detectedCategory;

	return (
		<div
			className="converter-donut-region"
			onContextMenu={(e) => {
				e.preventDefault();
				onDismiss();
			}}
		>
			<div
				className="zn-conv-scrim"
				style={{
					background: scrimBg,
					["--zn-op" as string]: revealed ? 1 : 0
				}}
				onClick={onDismiss}
			/>

			<div
				className="zn-conv-wheel-origin"
				style={{
					left: Math.round(centerPos.x),
					top: Math.round(centerPos.y)
				}}
			>
				{currentSlices.length > 0 && (
					<RadialSectors
						count={currentSlices.length}
						activeIndex={activeIndex}
						radiusInner={Math.max(deadZoneRadius, hubDiameter / 2 + 6)}
						radiusOuter={sectorOuterRadius}
						falloffRadius={backdropRadius}
						hoverColor={accentColor}
						visible={revealed}
						dimmed={false}
					/>
				)}

				{/* Center Hub */}
				<motion.div
					key={`hub-${wheelSession.flipKey}`}
					className="zn-conv-hub"
					initial={{ scale: 0.88, rotateY: wheelSession.flipKey > 0 ? 90 : 0 }}
					animate={{ scale: isCenterActive ? 1.04 : 1, rotateY: 0 }}
					transition={{ type: "spring", stiffness: 420, damping: 28 }}
					style={{
						width: `${hubDiameter}px`,
						height: `${hubDiameter}px`,
						marginLeft: `${-Math.round(hubDiameter / 2)}px`,
						marginTop: `${-Math.round(hubDiameter / 2)}px`,
						["--zn-op" as string]: revealed ? 1 : 0
					}}
					onMouseDown={(e) => e.stopPropagation()}
					onMouseUp={(e) => e.stopPropagation()}
					onClick={(e) => {
						e.stopPropagation();
						if (hasSecondSide) {
							onFlipSide();
						} else {
							onDismiss();
						}
					}}
					title={hasSecondSide ? c.donut.flipAction : c.donut.dropPrompt}
				>
					<svg
						className="zn-conv-hub-ring"
						width={hubDiameter}
						height={hubDiameter}
						viewBox={`0 0 ${hubDiameter} ${hubDiameter}`}
						shapeRendering="geometricPrecision"
						aria-hidden
					>
						<circle
							cx={hubDiameter / 2}
							cy={hubDiameter / 2}
							r={(hubDiameter - 2) / 2}
							fill="none"
							stroke={
								isCenterActive
									? accentColor
									: "var(--zenith-border, rgba(255,255,255,0.22))"
							}
							strokeWidth={1.6}
						/>
					</svg>

					<span className="zn-conv-hub-count">{hubCountLabel}</span>
					<span className="zn-conv-hub-cat">{categoryLabel}</span>
					<span
						className="zn-conv-hub-side"
						style={
							hasSecondSide && wheelSession.side === 1
								? {
										backgroundColor: accentColor,
										borderColor: accentColor,
										color: accentForeground
									}
								: undefined
						}
					>
						{c.donut.sideIndicator(currentSideNum, totalSides)}
					</span>
				</motion.div>

				{/* Target Slices */}
				{currentSlices.length === 0 ? (
					<div
						className="zn-conv-context-pill"
						style={{
							["--zn-tf" as string]: "translate(-50%, -50%)",
							["--zn-op" as string]: 1
						}}
					>
						<div className="zn-conv-context-inner">
							<span>{c.donut.noTargets}</span>
						</div>
					</div>
				) : (
					currentSlices.map((option, index) => {
						const isActive = index === activeIndex;
						let angularDistance: number | null = null;
						if (activeIndex !== null) {
							const raw = Math.abs(index - activeIndex);
							angularDistance = Math.min(raw, currentSlices.length - raw);
						}
						return (
							<DonutSlice
								key={`${wheelSession.side}-${option.presetId ?? option.format}-${index}`}
								option={option}
								index={index}
								total={currentSlices.length}
								isActive={isActive}
								angularDistance={angularDistance}
								actualMenuRadius={actualMenuRadius}
								actualIconSize={actualIconSize}
								accentColor={accentColor}
								accentForeground={accentForeground}
								revealed={revealed}
								onClick={(opt) => {
									onCommitAction(
										opt,
										wheelSession,
										lastPointerRef.current ?? centerPos
									);
								}}
							/>
						);
					})
				)}

				{/* Bottom Context & Side Flip Pill */}
				<div
					className="zn-conv-context-pill"
					style={{
						["--zn-tf" as string]: `translate(-50%, 0) translate3d(0, ${Math.round(
							actualMenuRadius + actualIconSize * 0.75 + 26
						)}px, 0)`,
						["--zn-op" as string]: revealed ? 1 : 0
					}}
					onMouseDown={(e) => e.stopPropagation()}
					onMouseUp={(e) => e.stopPropagation()}
				>
					<div className="zn-conv-context-inner">
						<span className="zn-conv-context-source">
							{wheelSession.notice
								? wheelSession.notice
								: activeIndex !== null && currentSlices[activeIndex]
									? currentSlices[activeIndex].label
									: sourceSummary || c.donut.dropPrompt}
						</span>

						{hasSecondSide && (
							<button
								type="button"
								className="zn-conv-flip-btn"
								onClick={(e) => {
									e.stopPropagation();
									onFlipSide();
								}}
							>
								<ArrowLeftRight size={11} />
								<span>{c.donut.sideIndicator(currentSideNum, totalSides)}</span>
								<span className="zn-conv-flip-kbd">{c.donut.flipHint}</span>
							</button>
						)}

						<button
							type="button"
							className="zn-conv-close-mini"
							onClick={(e) => {
								e.stopPropagation();
								onDismiss();
							}}
							title={c.donut.escToCancel}
							aria-label={c.donut.dismiss}
						>
							<X size={12} />
						</button>
					</div>
				</div>
			</div>
		</div>
	);
}
