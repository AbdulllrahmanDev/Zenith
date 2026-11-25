import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type {
	NotchConverterToastState,
	NotchPanelMode,
	NotchTranslationState
} from "../types";

export interface UseNotchToastsOptions {
	windowLabel: string;
	notchMode: string;
	isVisible: boolean;
	isVisibleRef: React.MutableRefObject<boolean>;
	isHovered: boolean;
	isNotchHovered: boolean;
	notchPanelMode: NotchPanelMode;
	setIsOpen: React.Dispatch<React.SetStateAction<boolean>>;
	setNotchPanelMode: React.Dispatch<React.SetStateAction<NotchPanelMode>>;
	restingModeRef: React.MutableRefObject<NotchPanelMode>;
	triggerEventPeek: (duration?: number) => void;
	notchTranslationOpenRef: React.MutableRefObject<boolean>;
	notchConverterOpenRef: React.MutableRefObject<boolean>;
}

export function useNotchToasts({
	windowLabel,
	notchMode,
	isVisible,
	isVisibleRef,
	isHovered,
	isNotchHovered,
	notchPanelMode,
	setIsOpen,
	setNotchPanelMode,
	restingModeRef,
	triggerEventPeek,
	notchTranslationOpenRef,
	notchConverterOpenRef
}: UseNotchToastsOptions) {
	const [notchTranslation, setNotchTranslation] = useState<NotchTranslationState | null>(null);
	const [notchTranslationCopied, setNotchTranslationCopied] = useState(false);
	const copiedTimerRef = useRef<number | null>(null);
	const translationRemainingMsRef = useRef<number>(12000);
	const notchTranslationOpen = notchTranslation !== null;
	notchTranslationOpenRef.current = notchTranslationOpen;

	useEffect(() => {
		return () => {
			if (copiedTimerRef.current !== null) window.clearTimeout(copiedTimerRef.current);
		};
	}, []);

	const markNotchTranslationCopied = useCallback(() => {
		setNotchTranslationCopied(true);
		if (copiedTimerRef.current !== null) window.clearTimeout(copiedTimerRef.current);
		copiedTimerRef.current = window.setTimeout(() => {
			copiedTimerRef.current = null;
			setNotchTranslationCopied(false);
		}, 1600);
	}, []);

	const [notchConverterToast, setNotchConverterToast] = useState<NotchConverterToastState | null>(
		null
	);
	const converterRemainingMsRef = useRef<number>(5000);
	const notchConverterOpen = notchConverterToast !== null;
	notchConverterOpenRef.current = notchConverterOpen;
	const seenConverterJobIdsRef = useRef<Set<string>>(new Set());

	const dismissNotchTranslation = useCallback(() => {
		setNotchTranslation(null);
		setNotchTranslationCopied(false);
		translationRemainingMsRef.current = 12000;
		setIsOpen(false);
		setNotchPanelMode(restingModeRef.current);
	}, [restingModeRef, setIsOpen, setNotchPanelMode]);

	// Listen for translator results routed to the notch.
	useEffect(() => {
		if (windowLabel && windowLabel !== "main") return;
		let disposed = false;
		let unlisten: (() => void) | undefined;
		listen<{
			status: "idle" | "loading" | "result";
			title?: string;
			text?: string;
			error?: boolean;
			font_size?: number;
			timeout_sec?: number;
		}>("translator-notch-state", (ev) => {
			if (disposed) return;
			const p = ev.payload;
			if (!p || p.status === "idle") {
				dismissNotchTranslation();
				return;
			}
			const nextTimeout = Math.max(3, p.timeout_sec ?? 12);
			translationRemainingMsRef.current = nextTimeout * 1000;
			setNotchTranslation({
				id: Date.now(),
				status: p.status === "loading" ? "loading" : "result",
				title: p.title || "المترجم الفوري",
				text: p.text || "",
				error: Boolean(p.error),
				fontSize: p.font_size ?? 15,
				timeoutSec: nextTimeout
			});
			setNotchTranslationCopied(false);
			setIsOpen(true);
			setNotchPanelMode("translator");
			if (notchMode === "peek" || notchMode === "smart" || notchMode === "work") {
				triggerEventPeek(p.status === "loading" ? 15000 : nextTimeout * 1000);
			}
		})
			.then((fn) => {
				if (disposed) fn();
				else unlisten = fn;
			})
			.catch(() => {});

		return () => {
			disposed = true;
			unlisten?.();
		};
	}, [windowLabel, notchMode, triggerEventPeek, dismissNotchTranslation, setIsOpen, setNotchPanelMode]);

	// Auto-dismiss notch translation after timeoutSec (paused while hovering the notch).
	useEffect(() => {
		if (!notchTranslation || notchTranslation.status !== "result" || isHovered || isNotchHovered) {
			return;
		}
		const remaining = Math.max(0, translationRemainingMsRef.current);
		const startedAt = Date.now();
		const timer = window.setTimeout(() => {
			translationRemainingMsRef.current = 0;
			dismissNotchTranslation();
		}, remaining);

		return () => {
			window.clearTimeout(timer);
			translationRemainingMsRef.current = Math.max(0, remaining - (Date.now() - startedAt));
		};
	}, [notchTranslation?.id, notchTranslation?.status, isHovered, isNotchHovered, dismissNotchTranslation]);

	// Return to the resting view if another panel replaced "translator".
	useEffect(() => {
		if (notchTranslation && notchPanelMode !== "translator") {
			setNotchTranslation(null);
		}
	}, [notchTranslation, notchPanelMode]);

	const dismissNotchConverterToast = useCallback(() => {
		setNotchConverterToast(null);
		converterRemainingMsRef.current = 5000;
		setIsOpen(false);
		setNotchPanelMode(restingModeRef.current);
	}, [restingModeRef, setIsOpen, setNotchPanelMode]);

	// Listen for finished file conversions and show a concise Notch toast.
	useEffect(() => {
		if (windowLabel && windowLabel !== "main") return;
		let cancelled = false;
		let unlisten: (() => void) | undefined;

		listen<{
			jobId?: string;
			status?: string;
			targetFormat?: string;
			targetLabel?: string;
			inputs?: string[];
			outputs?: string[];
			error?: string;
		}>("converter-job-finished", (ev) => {
			if (cancelled || !isVisibleRef.current) return;
			const p = ev.payload;
			if (!p || p.status === "cancelled") return;

			const isSuccess = p.status === "completed" || p.status === "done";
			const isFailure = p.status === "failed" || p.status === "error";
			if (!isSuccess && !isFailure) return;

			const jobId = typeof p.jobId === "string" ? p.jobId.trim() : "";
			if (jobId) {
				if (seenConverterJobIdsRef.current.has(jobId)) return;
				seenConverterJobIdsRef.current.add(jobId);
				if (seenConverterJobIdsRef.current.size > 32) {
					const oldest = seenConverterJobIdsRef.current.values().next().value;
					if (oldest !== undefined) seenConverterJobIdsRef.current.delete(oldest);
				}
			}

			const fmt = (p.targetFormat || "").trim();
			const label = (p.targetLabel || "").trim() || (fmt ? fmt.toUpperCase() : "");

			converterRemainingMsRef.current = 5000;
			setNotchConverterToast({
				id: Date.now(),
				status: isSuccess ? "completed" : "failed",
				targetFormat: fmt,
				targetLabel: label,
				inputs: Array.isArray(p.inputs) ? p.inputs : [],
				outputs: Array.isArray(p.outputs) ? p.outputs : [],
				error: typeof p.error === "string" && p.error.trim() ? p.error.trim() : undefined
			});
			setIsOpen(true);
			setNotchPanelMode("converter");
			if (notchMode === "peek" || notchMode === "smart") {
				triggerEventPeek(5000);
			}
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
	}, [windowLabel, notchMode, triggerEventPeek, isVisibleRef, setIsOpen, setNotchPanelMode]);

	// Auto-dismiss converter toast after ~5s (paused while hovering the notch).
	useEffect(() => {
		if (!notchConverterToast || isHovered || isNotchHovered) {
			return;
		}
		const remaining = Math.max(0, converterRemainingMsRef.current);
		const startedAt = Date.now();
		const timer = window.setTimeout(() => {
			converterRemainingMsRef.current = 0;
			dismissNotchConverterToast();
		}, remaining);

		return () => {
			window.clearTimeout(timer);
			converterRemainingMsRef.current = Math.max(0, remaining - (Date.now() - startedAt));
		};
	}, [notchConverterToast?.id, isHovered, isNotchHovered, dismissNotchConverterToast]);

	// Dismiss converter toast if fullscreen activates or another panel replaces "converter".
	useEffect(() => {
		if (!isVisible && notchConverterToast) {
			dismissNotchConverterToast();
		}
	}, [isVisible, notchConverterToast, dismissNotchConverterToast]);

	useEffect(() => {
		if (notchConverterToast && notchPanelMode !== "converter") {
			setNotchConverterToast(null);
		}
	}, [notchConverterToast, notchPanelMode]);

	return {
		notchTranslation,
		notchTranslationCopied,
		markNotchTranslationCopied,
		dismissNotchTranslation,
		notchConverterToast,
		dismissNotchConverterToast
	};
}
