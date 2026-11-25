import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion, useAnimation } from "framer-motion";
import { invoke } from "@tauri-apps/api/core";
import { useI18n } from "../../i18n";
import { CompactMediaPlayer } from "../../CompactMediaPlayer";
import {
	HeadphonesIcon,
	MusicNoteIcon,
	PauseIcon,
	PlayIcon,
	SkipBackIcon,
	SkipForwardIcon,
	VolumeHighIcon,
	VolumeLowIcon
} from "../../icons";
import type { MediaInfo } from "../types";
import { Visualizer } from "./Visualizer";

const MARQUEE_SPEED = 30; // px/s — constant for all titles
const MARQUEE_MIN_DURATION = 5; // floor so short titles don't flicker

const TitleMarquee = ({ title }: { title: string }) => {
	const textRef = useRef<HTMLSpanElement>(null);
	const containerRef = useRef<HTMLDivElement>(null);
	const [isOverflowing, setIsOverflowing] = useState(false);
	const [scrollDistance, setScrollDistance] = useState(0);
	const [scrollDuration, setScrollDuration] = useState(8);

	useEffect(() => {
		const check = () => {
			if (textRef.current && containerRef.current) {
				const textWidth = textRef.current.scrollWidth;
				const containerWidth = containerRef.current.clientWidth;
				const overflow = textWidth > containerWidth;
				setIsOverflowing(overflow);
				if (overflow) {
					const distance = textWidth - containerWidth;
					setScrollDistance(distance);
					setScrollDuration(Math.max(distance / MARQUEE_SPEED, MARQUEE_MIN_DURATION));
				}
			}
		};
		check();
		const observer = new ResizeObserver(check);
		if (containerRef.current) observer.observe(containerRef.current);
		return () => observer.disconnect();
	}, [title]);

	return (
		<div
			ref={containerRef}
			className="premium-title-wrap"
			style={{ width: "100%", overflow: "hidden" }}
		>
			<span
				ref={textRef}
				className={`premium-title ${isOverflowing ? "marquee" : ""}`}
				style={
					{
						"--scroll-distance": isOverflowing ? `-${scrollDistance}px` : undefined,
						"--scroll-duration": `${scrollDuration}s`
					} as React.CSSProperties
				}
			>
				{title}
			</span>
		</div>
	);
};

export interface NotchMediaPanelProps {
	mediaLayout: "classic" | "compact";
	media: {
		mediaInfo: MediaInfo;
		albumArtUrl: string | null;
		albumArtKey: number;
		isPlaying: boolean;
		compactVolumeExpanded: boolean;
		setCompactVolumeExpanded: (expanded: boolean) => void;
		togglePlayPause: () => void;
		prevFront: ReturnType<typeof useAnimation>;
		prevBack: ReturnType<typeof useAnimation>;
		nextFront: ReturnType<typeof useAnimation>;
		nextBack: ReturnType<typeof useAnimation>;
		animatePrev: () => void;
		animateNext: () => void;
	};
	volume: number;
	onVolumeChange: (vol: number) => void;
	onLayoutChange: (layout: "classic" | "compact") => void;
}

export function NotchMediaPanel({
	mediaLayout,
	media,
	volume,
	onVolumeChange,
	onLayoutChange
}: NotchMediaPanelProps) {
	const {
		mediaInfo,
		albumArtUrl,
		albumArtKey,
		isPlaying,
		compactVolumeExpanded: volumeExpanded,
		setCompactVolumeExpanded: onVolumeExpandedChange,
		togglePlayPause: onTogglePlayPause,
		prevFront,
		prevBack,
		nextFront,
		nextBack,
		animatePrev: onAnimatePrev,
		animateNext: onAnimateNext
	} = media;
	const { t } = useI18n();
	const nu = t.notchUi;

	return (
		<motion.div
			key="expanded-music"
			className="expanded-music-container"
			initial={{ opacity: 0, scale: 0.98 }}
			animate={{ opacity: 1, scale: 1 }}
			exit={{ opacity: 0, scale: 0.98, transition: { duration: 0.1 } }}
			transition={{ type: "spring", stiffness: 500, damping: 30 }}
		>
			{mediaLayout === "compact" ? (
				<CompactMediaPlayer
					mediaInfo={mediaInfo}
					albumArtUrl={albumArtUrl}
					albumArtKey={albumArtKey}
					isPlaying={isPlaying}
					volume={volume}
					volumeExpanded={volumeExpanded}
					onVolumeExpandedChange={onVolumeExpandedChange}
					onTogglePlayPause={onTogglePlayPause}
					onVolumeChange={onVolumeChange}
					prevFront={prevFront}
					prevBack={prevBack}
					nextFront={nextFront}
					nextBack={nextBack}
					onAnimatePrev={onAnimatePrev}
					onAnimateNext={onAnimateNext}
					onLayoutChange={onLayoutChange}
				/>
			) : (
				<div className="compact-premium-layout">
					<div className="album-art-section">
						<motion.div
							className="premium-album-art"
							whileHover={{ scale: 1.05 }}
							whileTap={{ scale: 0.95 }}
							onClick={(e) => {
								e.stopPropagation();
								onLayoutChange("compact");
							}}
							style={{ cursor: "pointer" }}
						>
							<AnimatePresence mode="wait" initial={false}>
								{albumArtUrl ? (
									<motion.img
										key={`art-${albumArtKey}`}
										src={albumArtUrl}
										alt="Art"
										initial={{ rotateY: 90, opacity: 0 }}
										animate={{ rotateY: 0, opacity: 1 }}
										exit={{ rotateY: -90, opacity: 0 }}
										transition={{ duration: 0.3, ease: "easeInOut" }}
										style={{ width: "100%", height: "100%", objectFit: "cover" }}
									/>
								) : (
									<motion.div
										key="placeholder"
										className="art-placeholder-mini"
										initial={{ rotateY: 90, opacity: 0 }}
										animate={{ rotateY: 0, opacity: 1 }}
										exit={{ rotateY: -90, opacity: 0 }}
										transition={{ duration: 0.3, ease: "easeInOut" }}
									>
										<MusicNoteIcon size={32} className="music-placeholder-svg" />
									</motion.div>
								)}
							</AnimatePresence>
						</motion.div>
					</div>

					<div className="metadata-controls-section-middle">
						<div className="track-header-row">
							<div className="track-info-middle">
								<TitleMarquee title={mediaInfo.title} />
								<span className="premium-artist">{mediaInfo.artist}</span>
							</div>
							<div className="header-visualizer-wrap">
								<div className="header-visualizer">
									<Visualizer isPlaying={isPlaying} bars={5} height={18} />
								</div>
								<motion.button
									className="classic-audio-output-btn"
									onClick={(e) => {
										e.stopPropagation();
										invoke("open_sound_settings").catch(() => {});
									}}
									whileTap={{ scale: 0.9 }}
									title={nu.audioOutput}
								>
									<HeadphonesIcon size={20} style={{ opacity: 0.5 }} />
								</motion.button>
							</div>
						</div>

						<div className="controls-row-sleek">
							<motion.button
								className="sleek-btn previous-btn"
								onClick={(e) => {
									e.stopPropagation();
									onAnimatePrev();
								}}
								whileHover={{ scale: 1.2 }}
								whileTap={{ scale: 0.9 }}
								transition={{ type: "spring", stiffness: 400, damping: 25 }}
							>
								<div
									style={{
										position: "relative",
										width: 32,
										height: 16,
										overflow: "hidden"
									}}
								>
									<motion.div
										animate={prevBack}
										style={{
											position: "absolute",
											inset: 0,
											display: "flex",
											alignItems: "center",
											justifyContent: "center"
										}}
									>
										<SkipBackIcon size={32} />
									</motion.div>
									<motion.div
										animate={prevFront}
										style={{
											position: "absolute",
											inset: 0,
											display: "flex",
											alignItems: "center",
											justifyContent: "center"
										}}
									>
										<SkipBackIcon size={32} />
									</motion.div>
								</div>
							</motion.button>

							<motion.button
								className="sleek-btn play-pause-btn-floating"
								onClick={(e) => {
									e.stopPropagation();
									onTogglePlayPause();
								}}
								whileHover={{ scale: 1.2 }}
								whileTap={{ scale: 0.95 }}
								transition={{ type: "spring", stiffness: 400, damping: 25 }}
							>
								<AnimatePresence mode="wait" initial={false}>
									<motion.div
										key={isPlaying ? "pause" : "play"}
										initial={{ opacity: 0, scale: 0.8 }}
										animate={{ opacity: 1, scale: 1 }}
										exit={{ opacity: 0, scale: 0.8 }}
										transition={{ duration: 0.15 }}
										style={{
											display: "flex",
											alignItems: "center",
											justifyContent: "center"
										}}
									>
										{isPlaying ? <PauseIcon size={26} /> : <PlayIcon size={26} />}
									</motion.div>
								</AnimatePresence>
							</motion.button>

							<motion.button
								className="sleek-btn next-btn"
								onClick={(e) => {
									e.stopPropagation();
									onAnimateNext();
								}}
								whileHover={{ scale: 1.2 }}
								whileTap={{ scale: 0.9 }}
								transition={{ type: "spring", stiffness: 400, damping: 25 }}
							>
								<div
									style={{
										position: "relative",
										width: 32,
										height: 16,
										overflow: "hidden"
									}}
								>
									<motion.div
										animate={nextBack}
										style={{
											position: "absolute",
											inset: 0,
											display: "flex",
											alignItems: "center",
											justifyContent: "center"
										}}
									>
										<SkipForwardIcon size={32} />
									</motion.div>
									<motion.div
										animate={nextFront}
										style={{
											position: "absolute",
											inset: 0,
											display: "flex",
											alignItems: "center",
											justifyContent: "center"
										}}
									>
										<SkipForwardIcon size={32} />
									</motion.div>
								</div>
							</motion.button>
						</div>

						<div className="volume-slider-container">
							<VolumeLowIcon size={12} style={{ opacity: 0.5 }} />
							<div className="slider-track-premium">
								<input
									type="range"
									min="0"
									max="1"
									step="0.01"
									value={volume}
									onChange={(e) => onVolumeChange(parseFloat(e.target.value))}
									onPointerDown={(e) => e.stopPropagation()}
									onClick={(e) => e.stopPropagation()}
									className="premium-slider"
								/>
								<div
									className="slider-progress-fill"
									style={{ width: `${volume * 100}%` }}
								/>
							</div>
							<VolumeHighIcon size={14} style={{ opacity: 0.5 }} />
						</div>
					</div>
				</div>
			)}
		</motion.div>
	);
}
