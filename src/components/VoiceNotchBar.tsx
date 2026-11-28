import { AlertCircle, Check, CheckSquare, FileText, Inbox } from "lucide-react";
import "./VoiceNotchBar.css";

export interface VoiceStateEvent {
	status: "idle" | "starting" | "recording" | "transcribing" | "done" | "error";
	target: string;
	partial_text: string;
	final_text: string;
	level: number;
	elapsed_ms: number;
	error: string | null;
}

interface VoiceNotchBarProps {
	state: VoiceStateEvent;
	level: number;
	onDismissError: () => void;
}

const BAR_WEIGHTS = [0.35, 0.58, 0.85, 0.72, 1.0, 0.9, 1.0, 0.72, 0.85, 0.58, 0.35];

export function VoiceNotchBar({ state, level, onDismissError }: VoiceNotchBarProps) {
	if (state.status === "error") {
		return (
			<div
				className="voice-pill is-error"
				dir="auto"
				onClick={(e) => {
					e.stopPropagation();
					onDismissError();
				}}
			>
				<AlertCircle size={14} className="voice-pill-err-icon" />
				<span className="voice-pill-err-text">{state.error || "Voice error"}</span>
			</div>
		);
	}

	if (state.status === "done") {
		const preview = state.final_text.trim();
		const isRichDest =
			preview.length > 0 &&
			(state.target === "shelf" || state.target === "note" || state.target === "task");
		if (isRichDest) {
			const DestIcon =
				state.target === "note"
					? FileText
					: state.target === "task"
						? CheckSquare
						: Inbox;
			return (
				<div
					className="voice-pill is-done-preview"
					dir="auto"
					onClick={(e) => {
						e.stopPropagation();
						onDismissError();
					}}
				>
					<span className="voice-pill-done-icons">
						<Check size={13} strokeWidth={2.75} />
						<DestIcon size={12} strokeWidth={2.2} />
					</span>
					<span className="voice-pill-done-text">{preview}</span>
				</div>
			);
		}
		return (
			<div className="voice-pill is-done" onClick={(e) => e.stopPropagation()}>
				<div className="voice-pill-check">
					<Check size={14} strokeWidth={2.75} />
				</div>
			</div>
		);
	}

	if (state.status === "starting" || state.status === "transcribing") {
		return (
			<div className="voice-pill is-loading" onClick={(e) => e.stopPropagation()}>
				<span className="voice-pill-spinner" aria-hidden="true" />
			</div>
		);
	}

	return (
		<div className="voice-pill is-recording" onClick={(e) => e.stopPropagation()}>
			<div className="voice-pill-wave" aria-hidden="true">
				{BAR_WEIGHTS.map((w, idx) => {
					const reactive = Math.pow(Math.max(0, Math.min(1, level)), 0.75);
					const h = Math.max(4, Math.min(22, Math.round(4 + reactive * 18 * w)));
					return (
						<span
							key={idx}
							className="voice-pill-bar"
							style={{ height: `${h}px` }}
						/>
					);
				})}
			</div>
		</div>
	);
}
