import { AnimatePresence, motion } from "framer-motion";
import { invoke } from "@tauri-apps/api/core";
import { AlertCircle, Check, CheckCircle2, Copy, FolderOpen, Inbox, Music, X } from "lucide-react";
import { useI18n } from "../../i18n";
import type { NotchPosition } from "../../windowRegion";
import type { NotchConverterToastState, NotchTranslationState } from "../types";

function converterBaseName(rawPath: string): string {
	const trimmed = rawPath.trim().replace(/[\\/]+$/, "");
	if (!trimmed) return rawPath.trim();
	const parts = trimmed.split(/[\\/]/);
	return parts[parts.length - 1] || trimmed;
}

export interface NotchActivityBubblesProps {
	settings: {
		notchPosition: NotchPosition;
		notchFloating: boolean;
		settingsAlbumArtEnabled: boolean;
	};
	visibility: {
		isHovered: boolean;
	};
	media: {
		mediaInfo: { title: string };
		albumArtUrl: string | null;
	};
	shelf: {
		shelfItems: unknown[];
	};
	region: {
		shelfBubbleRef: React.RefObject<HTMLButtonElement | null>;
		musicBubbleRef: React.RefObject<HTMLButtonElement | null>;
		reportNotchRect: React.MutableRefObject<() => void>;
	};
	showShelfBubble: boolean;
	showMusicBubble: boolean;
	onOpenView: (view: "shelf" | "music") => void;
}

export function NotchActivityBubbles({
	settings,
	visibility,
	media,
	shelf,
	region,
	showShelfBubble,
	showMusicBubble,
	onOpenView
}: NotchActivityBubblesProps) {
	const { notchPosition, notchFloating, settingsAlbumArtEnabled } = settings;
	const { isHovered } = visibility;
	const shelfItemsCount = shelf.shelfItems.length;
	const musicTitle = media.mediaInfo.title;
	const albumArtUrl = media.albumArtUrl;
	const { shelfBubbleRef, musicBubbleRef } = region;
	const onOpenShelf = () => onOpenView("shelf");
	const onOpenMusic = () => onOpenView("music");
	const onAnimationSettled = () => region.reportNotchRect.current();
	const { t } = useI18n();
	const nu = t.notchUi;

	const renderShelfBubble = (clustered: boolean) =>
		showShelfBubble ? (
			<motion.button
				key="shelf-bubble"
				ref={shelfBubbleRef}
				type="button"
				className={`activity-bubble shelf-bubble ${isHovered ? "expanded" : ""} ${notchFloating ? "is-floating" : ""}`}
				aria-label={nu.shelfBubbleAria(shelfItemsCount)}
				style={clustered ? undefined : { right: "100%", marginRight: 8 }}
				initial={
					clustered
						? { opacity: 0, scale: 0.4, x: notchPosition === "left" ? -16 : 16 }
						: { opacity: 0, scale: 0.4, x: 28 }
				}
				animate={{ opacity: 1, scale: 1, x: 0 }}
				exit={
					clustered
						? { opacity: 0, scale: 0.4, x: notchPosition === "left" ? -16 : 16 }
						: { opacity: 0, scale: 0.4, x: 28 }
				}
				transition={{
					type: "spring",
					stiffness: 400,
					damping: 31,
					opacity: { duration: 0.15 }
				}}
				onAnimationComplete={onAnimationSettled}
				onClick={(e) => {
					e.stopPropagation();
					onOpenShelf();
				}}
			>
				<Inbox size={notchFloating ? 13 : 12} strokeWidth={2.4} />
				<span>{shelfItemsCount}</span>
			</motion.button>
		) : null;

	const renderMusicBubble = (clustered: boolean) =>
		showMusicBubble ? (
			<motion.button
				key="music-bubble"
				ref={musicBubbleRef}
				type="button"
				className={`activity-bubble ${isHovered ? "expanded" : ""} ${notchFloating ? "is-floating" : ""}`}
				aria-label={nu.musicBubbleAria(musicTitle)}
				style={clustered ? undefined : { left: "100%", marginLeft: 8 }}
				initial={
					clustered
						? { opacity: 0, scale: 0.4, x: notchPosition === "left" ? -16 : 16 }
						: { opacity: 0, scale: 0.4, x: -28 }
				}
				animate={{ opacity: 1, scale: 1, x: 0 }}
				exit={
					clustered
						? { opacity: 0, scale: 0.4, x: notchPosition === "left" ? -16 : 16 }
						: { opacity: 0, scale: 0.4, x: -28 }
				}
				transition={{
					type: "spring",
					stiffness: 400,
					damping: 31,
					opacity: { duration: 0.15 }
				}}
				onAnimationComplete={onAnimationSettled}
				onClick={(e) => {
					e.stopPropagation();
					onOpenMusic();
				}}
			>
				{settingsAlbumArtEnabled && albumArtUrl ? (
					<img src={albumArtUrl} alt="" draggable={false} />
				) : (
					<Music size={14} strokeWidth={2.2} />
				)}
			</motion.button>
		) : null;

	if (notchPosition === "center") {
		return (
			<>
				{/* The shelf's items, as a bubble on the left of the collapsed pill */}
				<AnimatePresence onExitComplete={onAnimationSettled}>
					{renderShelfBubble(false)}
				</AnimatePresence>
				{/* Music in its own bubble while a timer holds the collapsed pill */}
				<AnimatePresence onExitComplete={onAnimationSettled}>
					{renderMusicBubble(false)}
				</AnimatePresence>
			</>
		);
	}

	return (
		<div
			className={`activity-bubble-cluster ${
				notchPosition === "left" ? "is-right" : "is-left"
			} ${notchFloating ? "is-floating" : ""}`}
		>
			<AnimatePresence onExitComplete={onAnimationSettled}>
				{renderShelfBubble(true)}
				{renderMusicBubble(true)}
			</AnimatePresence>
		</div>
	);
}

export interface NotchTranslatorToastProps {
	notchTranslation: NotchTranslationState;
	copied: boolean;
	isPaused: boolean;
	onDismiss: () => void;
	onCopied: () => void;
}

export function NotchTranslatorToast({
	notchTranslation,
	copied,
	isPaused,
	onDismiss,
	onCopied
}: NotchTranslatorToastProps) {
	const { t } = useI18n();

	return (
		<motion.div
			key="translator-notch-view"
			className={`translator-notch-content ${notchTranslation.error ? "is-error" : ""}`}
			dir="rtl"
			onClick={(e) => e.stopPropagation()}
			initial={{ opacity: 0, y: -4 }}
			animate={{ opacity: 1, y: 0 }}
			exit={{
				opacity: 0,
				filter: "blur(4px)",
				transition: { duration: 0.1 }
			}}
			transition={{ type: "spring", stiffness: 420, damping: 32 }}
		>
			{notchTranslation.status === "loading" ? (
				<div className="translator-notch-loading">
					<span className="translator-notch-spinner" />
					<span>{notchTranslation.title}</span>
				</div>
			) : (
				<>
					<div
						className={`translator-notch-body ${notchTranslation.error ? "error" : ""}`}
						style={{ fontSize: `${notchTranslation.fontSize}px` }}
						dir="auto"
					>
						{notchTranslation.text}
					</div>
					<div className="translator-notch-footer">
						<div className="translator-notch-title-wrap">
							<span className="translator-notch-dot" />
							<span className="translator-notch-title">{notchTranslation.title}</span>
						</div>
						<div className="translator-notch-actions">
							<button
								type="button"
								className="translator-notch-ghost-btn"
								onClick={onDismiss}
								title={t.common.dismiss}
								aria-label={t.common.dismiss}
							>
								<X size={13} strokeWidth={2.2} />
							</button>
							<button
								type="button"
								className={`translator-notch-copy-btn ${copied ? "copied" : ""}`}
								onClick={() => {
									if (!notchTranslation.text) return;
									invoke("translator_copy_text", { text: notchTranslation.text }).catch(() => {});
									onCopied();
								}}
							>
								{copied ? <Check size={12} strokeWidth={2.5} /> : <Copy size={11} />}
								<span>{copied ? "تم النسخ" : "نسخ"}</span>
							</button>
						</div>
					</div>
					<div className="translator-notch-progress">
						<div
							key={notchTranslation.id}
							className="translator-notch-progress-fill"
							style={{
								animationDuration: `${Math.max(3, notchTranslation.timeoutSec)}s`,
								animationPlayState: isPaused ? "paused" : "running"
							}}
						/>
					</div>
				</>
			)}
		</motion.div>
	);
}

export interface NotchConverterToastProps {
	toast: NotchConverterToastState;
	isPaused: boolean;
	onDismiss: () => void;
}

export function NotchConverterToast({
	toast,
	isPaused,
	onDismiss
}: NotchConverterToastProps) {
	const { t, dir } = useI18n();
	const nu = t.notchUi;

	return (
		<motion.div
			key="converter-notch-view"
			className={`converter-notch-content is-${toast.status} ${
				toast.status === "completed" && toast.outputs.length > 0 ? "is-clickable" : ""
			}`}
			dir={dir}
			onClick={(e) => {
				e.stopPropagation();
				if (toast.status === "completed" && toast.outputs.length > 0) {
					invoke("converter_open_output", {
						path: toast.outputs[0]
					}).catch(() => {});
					onDismiss();
				}
			}}
			initial={{ opacity: 0, y: -4 }}
			animate={{ opacity: 1, y: 0 }}
			exit={{
				opacity: 0,
				filter: "blur(4px)",
				transition: { duration: 0.1 }
			}}
			transition={{ type: "spring", stiffness: 420, damping: 32 }}
		>
			<div className="converter-notch-row">
				<div className={`converter-notch-badge is-${toast.status}`}>
					{toast.status === "completed" ? (
						<CheckCircle2 size={15} strokeWidth={2.2} />
					) : (
						<AlertCircle size={15} strokeWidth={2.2} />
					)}
				</div>

				<div className="converter-notch-meta">
					<div className="converter-notch-title-row">
						<span className="converter-notch-title">
							{toast.status === "completed" ? nu.converterDone : nu.converterFailed}
						</span>
						{toast.targetLabel && (
							<span className="converter-notch-format-pill" dir="ltr">
								{toast.targetLabel}
							</span>
						)}
					</div>
					<div className="converter-notch-sub" dir="auto">
						{toast.status === "completed"
							? toast.outputs.length > 1
								? nu.converterFilesReady(toast.outputs.length)
								: converterBaseName(toast.outputs[0] ?? toast.inputs[0] ?? "") ||
									nu.converterFilesReady(1)
							: toast.error || converterBaseName(toast.inputs[0] ?? "")}
					</div>
				</div>

				<div className="converter-notch-actions">
					{toast.status === "completed" && toast.outputs.length > 0 && (
						<>
							<button
								type="button"
								className="converter-notch-open-btn"
								onClick={(e) => {
									e.stopPropagation();
									invoke("converter_open_output", {
										path: toast.outputs[0]
									}).catch(() => {});
									onDismiss();
								}}
								title={nu.converterOpen}
							>
								<span>{nu.converterOpen}</span>
							</button>
							<button
								type="button"
								className="converter-notch-ghost-btn"
								onClick={(e) => {
									e.stopPropagation();
									invoke("converter_open_output", {
										path: toast.outputs[0],
										revealInFolder: true
									}).catch(() => {});
									onDismiss();
								}}
								title={nu.converterReveal}
								aria-label={nu.converterReveal}
							>
								<FolderOpen size={13} strokeWidth={2} />
							</button>
						</>
					)}
					<button
						type="button"
						className="converter-notch-ghost-btn"
						onClick={(e) => {
							e.stopPropagation();
							onDismiss();
						}}
						title={t.common.dismiss}
						aria-label={t.common.dismiss}
					>
						<X size={13} strokeWidth={2.2} />
					</button>
				</div>
			</div>
			<div className="converter-notch-progress">
				<div
					key={toast.id}
					className="converter-notch-progress-fill"
					style={{
						animationDuration: "5s",
						animationPlayState: isPaused ? "paused" : "running"
					}}
				/>
			</div>
		</motion.div>
	);
}
