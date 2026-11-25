import { useCallback, useEffect, useRef, useState } from "react";
import { useAnimation } from "framer-motion";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import type { MediaInfo, NotchPanelMode } from "../types";

export interface UseMediaStateOptions {
	settingsMusicModeEnabled: boolean;
	notchMode: string;
	mediaLayout: "classic" | "compact";
	isHovered: boolean;
	notchPanelMode: NotchPanelMode;
	triggerEventPeek: (duration?: number) => void;
}

export function useMediaState({
	settingsMusicModeEnabled,
	notchMode,
	mediaLayout,
	isHovered,
	notchPanelMode,
	triggerEventPeek
}: UseMediaStateOptions) {
	const [isPlaying, setIsPlaying] = useState(false);
	const [mediaInfo, setMediaInfo] = useState<MediaInfo>({
		title: "",
		artist: "",
		is_playing: false,
		has_media: false
	});
	const [albumArtUrl, setAlbumArtUrl] = useState<string | null>(null);
	const [albumArtKey, setAlbumArtKey] = useState(0);
	const [musicActivityVisible, setMusicActivityVisible] = useState(false);
	const [compactVolumeExpanded, setCompactVolumeExpanded] = useState(false);

	const mediaInfoRef = useRef(mediaInfo);
	mediaInfoRef.current = mediaInfo;
	const albumArtUrlRef = useRef(albumArtUrl);
	albumArtUrlRef.current = albumArtUrl;
	const lastTrackRef = useRef<string | null>(null);
	const lastPlayingRef = useRef<boolean>(false);

	// Native Windows Media Controls - Listen for updates from background worker
	useEffect(() => {
		let disposed = false;
		let unlistenFn: (() => void) | undefined;
		listen<MediaInfo>("media-update", (event) => {
			if (disposed) return;
			const info = event.payload;
			if (!info) return;

			// Ignore Zenith's internal sounds (e.g. Athan audio from webview)
			const titleLower = (info.title || "").toLowerCase();
			const artistLower = (info.artist || "").toLowerCase();
			if (
				titleLower.includes("zenith") ||
				titleLower.includes("athan") ||
				artistLower.includes("zenith")
			) {
				return;
			}

			const prev = mediaInfoRef.current;
			const prevArt = prev.artwork?.[0];
			const nextArt = info.artwork?.[0];
			const artChanged = prevArt !== nextArt;

			if (
				prev.title === info.title &&
				prev.artist === info.artist &&
				prev.is_playing === info.is_playing &&
				prev.has_media === info.has_media &&
				!artChanged &&
				prev.position_ms === info.position_ms &&
				prev.duration_ms === info.duration_ms
			) {
				return;
			}

			mediaInfoRef.current = info;
			setMediaInfo(info);
			setIsPlaying(info.is_playing);

			if (info.artwork && info.artwork.length > 0) {
				const newArt = info.artwork[0];
				if (albumArtUrlRef.current !== newArt) {
					albumArtUrlRef.current = newArt;
					setAlbumArtUrl(newArt);
					setAlbumArtKey((k) => k + 1);
				}
			} else if (albumArtUrlRef.current !== null) {
				albumArtUrlRef.current = null;
				setAlbumArtUrl(null);
			}
		})
			.then((fn) => {
				if (disposed) fn();
				else unlistenFn = fn;
			})
			.catch(() => {});

		return () => {
			disposed = true;
			unlistenFn?.();
		};
	}, []);

	// Keep a paused media session visible briefly so it can be resumed, then
	// clear its compact activity even if Windows retains the media session.
	useEffect(() => {
		if (!settingsMusicModeEnabled || !mediaInfo.has_media) {
			setMusicActivityVisible(false);
			return;
		}
		setMusicActivityVisible(true);
		if (isPlaying) return;
		const timeout = window.setTimeout(() => setMusicActivityVisible(false), 5000);
		return () => window.clearTimeout(timeout);
	}, [settingsMusicModeEnabled, mediaInfo.has_media, isPlaying]);

	// In peek mode, briefly show the notch when a new track starts or playback resumes.
	useEffect(() => {
		const isNewTrackWhilePlaying = mediaInfo.title !== lastTrackRef.current && isPlaying;
		const justStartedPlaying = isPlaying && !lastPlayingRef.current;

		if (notchMode === "peek" && (isNewTrackWhilePlaying || justStartedPlaying)) {
			triggerEventPeek(3000);
		}

		lastTrackRef.current = mediaInfo.title;
		lastPlayingRef.current = isPlaying;
	}, [isPlaying, mediaInfo.title, notchMode, triggerEventPeek]);

	// Close compact media player expansions when notch is unhovered or mode changes
	useEffect(() => {
		if (mediaLayout === "compact") {
			setCompactVolumeExpanded(false);
		}
	}, [isHovered, mediaLayout, notchPanelMode]);

	const togglePlayPause = useCallback(async () => {
		try {
			await invoke("media_play_pause");
			setIsPlaying((prev) => !prev);
		} catch (e) {
			console.error("Failed to toggle play/pause:", e);
		}
	}, []);

	const skipNext = useCallback(async () => {
		try {
			await invoke("media_next");
		} catch (e) {
			console.error("Failed to skip next:", e);
		}
	}, []);

	const skipPrevious = useCallback(async () => {
		try {
			await invoke("media_previous");
		} catch (e) {
			console.error("Failed to skip previous:", e);
		}
	}, []);

	// Slide-push animation for prev/next buttons
	const prevFront = useAnimation();
	const prevBack = useAnimation();
	const nextFront = useAnimation();
	const nextBack = useAnimation();

	const animatePrev = useCallback(async () => {
		prevFront.set({ x: 0 });
		prevBack.set({ x: 30 });
		prevFront.start({ x: -30, transition: { duration: 0.18, ease: [0.4, 0, 0.2, 1] } });
		await prevBack.start({ x: 0, transition: { duration: 0.18, ease: [0.4, 0, 0.2, 1] } });
		skipPrevious();
	}, [skipPrevious, prevFront, prevBack]);

	const animateNext = useCallback(async () => {
		nextFront.set({ x: 0 });
		nextBack.set({ x: -30 });
		nextFront.start({ x: 30, transition: { duration: 0.18, ease: [0.4, 0, 0.2, 1] } });
		await nextBack.start({ x: 0, transition: { duration: 0.18, ease: [0.4, 0, 0.2, 1] } });
		skipNext();
	}, [skipNext, nextFront, nextBack]);

	return {
		isPlaying,
		mediaInfo,
		albumArtUrl,
		albumArtKey,
		musicActivityVisible,
		compactVolumeExpanded,
		setCompactVolumeExpanded,
		togglePlayPause,
		skipPrevious,
		prevFront,
		prevBack,
		nextFront,
		nextBack,
		animatePrev,
		animateNext
	};
}
