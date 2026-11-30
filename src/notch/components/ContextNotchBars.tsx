import {
	BookmarkPlus,
	Code2,
	FileText,
	Image as ImageIcon,
	Languages,
	Loader2,
	Mic,
	MicOff,
	RefreshCw,
	Sparkles,
	Square,
	Video,
	VideoOff,
	X
} from "lucide-react";

export interface MeetingContextState {
	active: boolean;
	app_name: string;
	mic_active: boolean;
	mic_muted: boolean;
	cam_active: boolean;
}

export interface ClipboardPulseEvent {
	id: string;
	kind: "foreign-text" | "image" | "code-or-long-url";
	preview: string;
	text?: string | null;
	image_path?: string | null;
}

interface ContextMeetingBarProps {
	meeting: MeetingContextState;
	recording: boolean;
	onToggleMute: () => void;
	onToggleRecord: () => void;
	labels: {
		mute: string;
		unmute: string;
		camOn: string;
		camOff: string;
		record: string;
		stopRecord: string;
	};
}

export function ContextMeetingBar({
	meeting,
	recording,
	onToggleMute,
	onToggleRecord,
	labels
}: ContextMeetingBarProps) {
	return (
		<div
			className="context-meeting-bar"
			onClick={(e) => e.stopPropagation()}
		>
			<div className="context-meeting-badge">
				<span className="context-meeting-dot" aria-hidden="true" />
				<span className="context-meeting-app">{meeting.app_name}</span>
				<span
					className={`context-meeting-cam ${meeting.cam_active ? "is-on" : ""}`}
					title={meeting.cam_active ? labels.camOn : labels.camOff}
				>
					{meeting.cam_active ? <Video size={13} /> : <VideoOff size={13} />}
				</span>
			</div>
			<div className="context-meeting-actions">
				<button
					type="button"
					className={`context-meeting-btn ${meeting.mic_muted ? "is-muted" : ""}`}
					title={meeting.mic_muted ? labels.unmute : labels.mute}
					onClick={(e) => {
						e.stopPropagation();
						onToggleMute();
					}}
				>
					{meeting.mic_muted ? <MicOff size={13} /> : <Mic size={13} />}
				</button>
				<button
					type="button"
					className={`context-meeting-btn is-ai ${recording ? "is-recording" : ""}`}
					title={recording ? labels.stopRecord : labels.record}
					onClick={(e) => {
						e.stopPropagation();
						onToggleRecord();
					}}
				>
					{recording ? <Square size={11} fill="currentColor" /> : <Sparkles size={13} />}
				</button>
			</div>
		</div>
	);
}

interface ContextClipboardPulseBarProps {
	pulse: ClipboardPulseEvent;
	ocrBusy: boolean;
	onTranslate: () => void;
	onOcr: () => void;
	onConvert: () => void;
	onSummarize: () => void;
	onSaveShelf: () => void;
	onDismiss: () => void;
	labels: {
		translate: string;
		ocr: string;
		convert: string;
		summarizeAi: string;
		saveShelf: string;
	};
}

export function ContextClipboardPulseBar({
	pulse,
	ocrBusy,
	onTranslate,
	onOcr,
	onConvert,
	onSummarize,
	onSaveShelf,
	onDismiss,
	labels
}: ContextClipboardPulseBarProps) {
	return (
		<div
			className="context-pulse-bar"
			onClick={(e) => e.stopPropagation()}
		>
			<span className="context-pulse-kind" aria-hidden="true">
				{pulse.kind === "foreign-text" ? (
					<Languages size={13} />
				) : pulse.kind === "image" ? (
					<ImageIcon size={13} />
				) : (
					<Code2 size={13} />
				)}
			</span>
			<div className="context-pulse-actions">
				{pulse.kind === "foreign-text" && (
					<button
						type="button"
						className="context-pulse-btn is-primary"
						onClick={(e) => {
							e.stopPropagation();
							onTranslate();
						}}
					>
						<Languages size={12} />
						<span>{labels.translate}</span>
					</button>
				)}
				{pulse.kind === "image" && (
					<>
						<button
							type="button"
							className="context-pulse-btn is-primary"
							disabled={ocrBusy}
							onClick={(e) => {
								e.stopPropagation();
								onOcr();
							}}
						>
							{ocrBusy ? <Loader2 size={12} className="spin" /> : <FileText size={12} />}
							<span>{labels.ocr}</span>
						</button>
						<button
							type="button"
							className="context-pulse-btn"
							onClick={(e) => {
								e.stopPropagation();
								onConvert();
							}}
						>
							<RefreshCw size={12} />
							<span>{labels.convert}</span>
						</button>
					</>
				)}
				{pulse.kind === "code-or-long-url" && (
					<>
						<button
							type="button"
							className="context-pulse-btn is-primary"
							onClick={(e) => {
								e.stopPropagation();
								onSummarize();
							}}
						>
							<Sparkles size={12} />
							<span>{labels.summarizeAi}</span>
						</button>
						<button
							type="button"
							className="context-pulse-btn"
							onClick={(e) => {
								e.stopPropagation();
								onSaveShelf();
							}}
						>
							<BookmarkPlus size={12} />
							<span>{labels.saveShelf}</span>
						</button>
					</>
				)}
			</div>
			<button
				type="button"
				className="context-pulse-dismiss"
				aria-label="Dismiss"
				onClick={(e) => {
					e.stopPropagation();
					onDismiss();
				}}
			>
				<X size={11} />
			</button>
		</div>
	);
}
