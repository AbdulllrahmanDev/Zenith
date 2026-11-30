import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type { VoiceStateEvent } from "../components/VoiceNotchBar";

interface UseVoiceNotchParams<TMode extends string> {
	windowLabel: string;
	getRestingMode: () => TMode;
	addShelfTextRef: React.MutableRefObject<(text: string) => void>;
	onExpand: () => void;
	onSetPanelMode: React.Dispatch<React.SetStateAction<TMode>>;
}

export function useVoiceNotch<TMode extends string>({
	windowLabel,
	getRestingMode,
	addShelfTextRef,
	onExpand,
	onSetPanelMode
}: UseVoiceNotchParams<TMode>) {
	const [voiceState, setVoiceState] = useState<VoiceStateEvent | null>(null);
	const [voiceLevel, setVoiceLevel] = useState(0);
	const voiceOpen =
		voiceState !== null &&
		voiceState.status !== "idle" &&
		(voiceState.target !== "ai-chat" || voiceState.status === "error");
	const voiceOpenRef = useRef(false);
	voiceOpenRef.current = voiceOpen;
	const callbacksRef = useRef({ windowLabel, getRestingMode, onExpand, onSetPanelMode });
	callbacksRef.current = { windowLabel, getRestingMode, onExpand, onSetPanelMode };

	useEffect(() => {
		let cancelled = false;
		let unState: (() => void) | undefined;
		let unLevel: (() => void) | undefined;
		let doneTimer: number | undefined;
		let errTimer: number | undefined;
		listen<VoiceStateEvent>("voice-state", (ev) => {
			if (cancelled) return;
			const { getRestingMode: resting, onExpand: expand, onSetPanelMode: setMode } =
				callbacksRef.current;
			const p = ev.payload;
			if (doneTimer) window.clearTimeout(doneTimer);
			if (errTimer) window.clearTimeout(errTimer);
			if (p.status === "idle") {
				setVoiceState(null);
				setVoiceLevel(0);
				setMode((prev) => (prev === "voice" ? resting() : prev));
			} else if (p.status === "done") {
				setVoiceLevel(0);
				if (p.target !== "ai-chat") {
					const trimmed = p.final_text?.trim() || "";
					if (p.target === "shelf" && trimmed && callbacksRef.current.windowLabel === "main") {
						addShelfTextRef.current(trimmed);
					}
					const isRichDest =
						trimmed.length > 0 &&
						(p.target === "shelf" || p.target === "note" || p.target === "task");
					setVoiceState(p);
					expand();
					setMode("voice" as TMode);
					doneTimer = window.setTimeout(() => {
						if (cancelled) return;
						setVoiceState(null);
						setMode((prev) => (prev === "voice" ? callbacksRef.current.getRestingMode() : prev));
					}, isRichDest ? 2400 : 750);
				} else {
					setVoiceState(null);
					setMode((prev) => (prev === "voice" ? resting() : prev));
				}
			} else {
				setVoiceState(p);
				if (p.target !== "ai-chat" || p.status === "error") {
					expand();
					setMode("voice" as TMode);
				}
				if (p.status === "error") {
					errTimer = window.setTimeout(() => {
						if (cancelled) return;
						setVoiceState(null);
						setMode((prev) => (prev === "voice" ? callbacksRef.current.getRestingMode() : prev));
					}, 4500);
				}
			}
		})
			.then((fn) => {
				if (cancelled) fn();
				else unState = fn;
			})
			.catch(() => {});
		listen<{ target: string; level: number; elapsed_ms: number }>("voice-level", (ev) => {
			if (!cancelled) {
				setVoiceLevel(ev.payload.level);
			}
		})
			.then((fn) => {
				if (cancelled) fn();
				else unLevel = fn;
			})
			.catch(() => {});
		return () => {
			cancelled = true;
			if (doneTimer) window.clearTimeout(doneTimer);
			if (errTimer) window.clearTimeout(errTimer);
			unState?.();
			unLevel?.();
		};
	}, [addShelfTextRef]);

	return { voiceState, setVoiceState, voiceLevel, voiceOpen, voiceOpenRef };
}
