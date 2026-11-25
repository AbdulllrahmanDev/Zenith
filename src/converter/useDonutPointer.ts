import { useCallback, useEffect, useLayoutEffect, useRef } from "react";
import { computeAimAtPoint, type WheelSession } from "./donutHelpers";
import type { TargetOption } from "./types";

const WHEEL_FLIP_DEBOUNCE_MS = 140;

export interface UseDonutPointerParams {
	hasWheel: boolean;
	hasInstallPrompt: boolean;
	hasCheckingJob: boolean;
	wheelSession: WheelSession | null;
	currentSlices: TargetOption[];
	centerPos: { x: number; y: number };
	deadZoneRadius: number;
	activeIndex: number | null;
	isCenterActive: boolean;
	lastPointerRef: React.MutableRefObject<{ x: number; y: number } | null>;
	setActiveIndex: React.Dispatch<React.SetStateAction<number | null>>;
	setIsCenterActive: React.Dispatch<React.SetStateAction<boolean>>;
	flipSide: () => void;
	dismissWheelOrInstall: () => void;
	commitWheelAction: (
		option: TargetOption,
		ws: WheelSession,
		point: { x: number; y: number }
	) => void;
}

export function useDonutPointer({
	hasWheel,
	hasInstallPrompt,
	hasCheckingJob,
	wheelSession,
	currentSlices,
	centerPos,
	deadZoneRadius,
	activeIndex,
	isCenterActive,
	lastPointerRef,
	setActiveIndex,
	setIsCenterActive,
	flipSide,
	dismissWheelOrInstall,
	commitWheelAction
}: UseDonutPointerParams) {
	const lastWheelFlipRef = useRef(0);

	const ptrStateRef = useRef({
		wheelSession,
		currentSlices,
		centerPos,
		deadZoneRadius,
		activeIndex,
		isCenterActive
	});
	useLayoutEffect(() => {
		ptrStateRef.current = {
			wheelSession,
			currentSlices,
			centerPos,
			deadZoneRadius,
			activeIndex,
			isCenterActive
		};
	});

	const aimAtPoint = useCallback(
		(point: { x: number; y: number } | null): { isCenter: boolean; index: number | null } => {
			const { currentSlices: slices, centerPos: center, deadZoneRadius: deadZone } =
				ptrStateRef.current;
			return computeAimAtPoint(point, slices, center, deadZone);
		},
		[]
	);

	// Pointer, Wheel, and Keyboard handlers while Donut, Preflight Check, or Install Prompt is open.
	useEffect(() => {
		if (!hasWheel && !hasInstallPrompt && !hasCheckingJob) return;
		let rafId: number | null = null;

		const onMouseMove = (e: MouseEvent) => {
			if (!ptrStateRef.current.wheelSession) return;
			const pt = { x: e.clientX, y: e.clientY };
			lastPointerRef.current = pt;
			if (rafId !== null) return;
			rafId = requestAnimationFrame(() => {
				rafId = null;
				const current = lastPointerRef.current;
				if (!current || !ptrStateRef.current.wheelSession) return;
				const aim = aimAtPoint(current);
				if (aim.isCenter) {
					if (ptrStateRef.current.activeIndex !== null) setActiveIndex(null);
					if (!ptrStateRef.current.isCenterActive) setIsCenterActive(true);
				} else {
					if (ptrStateRef.current.isCenterActive) setIsCenterActive(false);
					if (ptrStateRef.current.activeIndex !== aim.index) setActiveIndex(aim.index);
				}
			});
		};

		const onWheel = (e: WheelEvent) => {
			if (!ptrStateRef.current.wheelSession) return;
			if (ptrStateRef.current.wheelSession.sides.secondary.length === 0) return;
			e.preventDefault();
			const now = performance.now();
			if (now - lastWheelFlipRef.current < WHEEL_FLIP_DEBOUNCE_MS) return;
			lastWheelFlipRef.current = now;
			flipSide();
		};

		const onKeyDown = (e: KeyboardEvent) => {
			if (e.key === "Escape") {
				e.preventDefault();
				dismissWheelOrInstall();
				return;
			}
			if (!ptrStateRef.current.wheelSession) return;
			if (e.key === "Tab") {
				e.preventDefault();
				flipSide();
				return;
			}
			if (e.key === "Enter" || e.key === " ") {
				const {
					activeIndex: idx,
					currentSlices: slices,
					wheelSession: ws,
					centerPos: center
				} = ptrStateRef.current;
				if (ws && idx !== null && slices[idx]) {
					e.preventDefault();
					commitWheelAction(slices[idx], ws, lastPointerRef.current ?? center);
				}
			}
		};

		window.addEventListener("mousemove", onMouseMove, { passive: true });
		window.addEventListener("wheel", onWheel, { passive: false });
		window.addEventListener("keydown", onKeyDown, { capture: true });

		return () => {
			if (rafId !== null) cancelAnimationFrame(rafId);
			window.removeEventListener("mousemove", onMouseMove);
			window.removeEventListener("wheel", onWheel);
			window.removeEventListener("keydown", onKeyDown, { capture: true });
		};
	}, [
		hasWheel,
		hasInstallPrompt,
		hasCheckingJob,
		aimAtPoint,
		commitWheelAction,
		dismissWheelOrInstall,
		flipSide,
		lastPointerRef,
		setActiveIndex,
		setIsCenterActive
	]);

	return { aimAtPoint };
}
