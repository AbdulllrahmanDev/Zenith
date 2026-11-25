import { StrictMode, useCallback, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { AnimatePresence } from "framer-motion";
import { invoke } from "@tauri-apps/api/core";
import "./Overlay.css";
import { ConverterDonut } from "./components/ConverterDonut";
import { RadialMenu } from "./components/RadialMenu";
import { LanguageProvider } from "./i18n";
import { initTheme } from "./theme";
import { createRegionSender, measureElements, type RegionRect, type RegionSender } from "./windowRegion";
import { BrightnessNotch } from "./overlay/components/BrightnessNotch";
import { SplashScreen } from "./overlay/components/SplashScreen";
import { UpdateSplash } from "./overlay/components/UpdateSplash";
import { VolumeNotch } from "./overlay/components/VolumeNotch";
import { useOverlayMode } from "./overlay/hooks/useOverlayMode";
import { useOverlaySettings } from "./overlay/hooks/useOverlaySettings";
import { HUD_CARD_HEIGHT, HUD_CARD_WIDTH, MIXER_MAX_PANEL_WIDTH } from "./overlay/types";

function OverlayApp() {
	useEffect(() => {
		return initTheme();
	}, []);

	const settings = useOverlaySettings();
	const {
		mode,
		setMode,
		updateStatus,
		updateProgress,
		radialPosition,
		volume,
		isMuted,
		mixerExpanded,
		mixerExpandedRef,
		brightness,
		converterPhase,
		converterForceRegionRef,
		onSplashComplete,
		handleVolumeChange,
		handleMixerExpandedChange,
		collapseMixer,
		handleBrightnessChange,
		handleConverterPhaseChange
	} = useOverlayMode({
		volumeOverlayEnabled: settings.volumeOverlayEnabled,
		brightnessOverlayEnabled: settings.brightnessOverlayEnabled,
		volumeOverlayEnabledRef: settings.volumeOverlayEnabledRef,
		volumeEdgeEnabledRef: settings.volumeEdgeEnabledRef,
		brightnessOverlayEnabledRef: settings.brightnessOverlayEnabledRef,
		brightnessEdgeEnabledRef: settings.brightnessEdgeEnabledRef,
		mouseRadialEnabledRef: settings.mouseRadialEnabledRef
	});

	const [audioSessionsCount, setAudioSessionsCount] = useState(0);
	const isLeft = mode === "volume";

	const sendOverlayRegionRef = useRef<RegionSender | null>(null);
	const getOverlayRegionSender = useCallback((): RegionSender => {
		if (!sendOverlayRegionRef.current) {
			sendOverlayRegionRef.current = createRegionSender((rects) => {
				invoke("set_window_region", { rects }).catch(() => {});
			});
		}
		return sendOverlayRegionRef.current;
	}, []);

	useEffect(() => {
		getOverlayRegionSender();
		return () => {
			sendOverlayRegionRef.current?.dispose();
			sendOverlayRegionRef.current = null;
		};
	}, [getOverlayRegionSender]);

	// Clip the full-screen overlay to what it draws (see window_region.rs).
	// The splashes cover the screen. Idle mode sends empty rects (holding any
	// closing HUD animation until holdMs expires); edge hover is tracked in
	// Rust via GetCursorPos so idle windows need no hit-test region.
	const computeOverlayRegionRects = useCallback((): RegionRect[] => {
		const width = window.innerWidth;
		const height = window.innerHeight;
		if (
			mode === "splash" ||
			mode === "updating" ||
			mode === "radial" ||
			converterPhase === "donut" ||
			converterPhase === "crop"
		) {
			return [{ x: 0, y: 0, width, height }];
		}
		if (mode === "idle" && converterPhase === "idle") {
			return [];
		}
		const pad = 24 * settings.scale;
		const cardWidth = HUD_CARD_WIDTH * settings.scale;
		const cardHeight = HUD_CARD_HEIGHT * settings.scale;
		const leftWidth =
			(mixerExpanded ? HUD_CARD_WIDTH + MIXER_MAX_PANEL_WIDTH : HUD_CARD_WIDTH) * settings.scale;
		const zone = (x: number, w: number): RegionRect => ({
			x,
			y: (height - cardHeight) / 2 - pad,
			width: w,
			height: cardHeight + pad * 2
		});
		const rects: RegionRect[] = [];
		if (mode === "volume") {
			rects.push(zone(0, leftWidth + pad));
		} else if (mode === "brightness") {
			rects.push(zone(width - cardWidth - pad, cardWidth + pad));
		}
		rects.push(
			...measureElements([
				[".volume-notch-wrapper", 24],
				[".volume-mixer-panel", 24],
				[".brightness-notch-wrapper", 24],
				[".converter-progress-ring", 24],
				[".converter-install-card", 24],
				[".converter-crop-modal", 24]
			])
		);
		return rects;
	}, [mode, converterPhase, settings.scale, mixerExpanded, audioSessionsCount]);

	const handleConverterRegionInvalidate = useCallback(
		(force = false) => {
			getOverlayRegionSender()(computeOverlayRegionRects(), force);
		},
		[computeOverlayRegionRects, getOverlayRegionSender]
	);

	useEffect(() => {
		let rafId: number | null = null;
		let pendingForce = converterForceRegionRef.current;
		converterForceRegionRef.current = false;

		const flush = () => {
			rafId = null;
			const force = pendingForce;
			pendingForce = false;
			getOverlayRegionSender()(computeOverlayRegionRects(), force);
		};

		const schedule = () => {
			if (rafId !== null) cancelAnimationFrame(rafId);
			rafId = requestAnimationFrame(flush);
		};

		schedule();
		window.addEventListener("resize", schedule);
		return () => {
			window.removeEventListener("resize", schedule);
			if (rafId !== null) {
				cancelAnimationFrame(rafId);
				if (pendingForce) converterForceRegionRef.current = true;
			}
		};
	}, [
		mode,
		converterPhase,
		settings.scale,
		mixerExpanded,
		audioSessionsCount,
		converterForceRegionRef,
		computeOverlayRegionRects,
		getOverlayRegionSender
	]);

	return (
		<div className="overlay-container">
			{/* Splash Screen */}
			<AnimatePresence>
				{mode === "splash" && <SplashScreen key="splash-screen" onComplete={onSplashComplete} />}
			</AnimatePresence>

			{/* Auto-Update Splash */}
			<AnimatePresence>
				{mode === "updating" && (
					<UpdateSplash key="update-splash" status={updateStatus} progress={updateProgress} />
				)}
			</AnimatePresence>

			{/* Mouse Radial Wheel Launcher */}
			{mode === "radial" && (
				<RadialMenu
					openX={radialPosition.x}
					openY={radialPosition.y}
					viewportWidth={radialPosition.width}
					viewportHeight={radialPosition.height}
					workspacesJson={settings.mouseWorkspacesJson}
					activeWorkspaceId={settings.mouseActiveWorkspaceId}
					wheelConfig={settings.mouseWheelConfig}
					onClose={() => {
						setMode("idle");
						invoke("close_radial_menu").catch(() => {});
					}}
					onLaunchVolumeMixer={() => {
						setMode("volume");
						handleMixerExpandedChange(true);
					}}
					triggerMode={settings.mouseTriggerMode}
					placement={settings.mousePlacement}
					selectionMode={settings.mouseSelectionMode}
					areaWedges={settings.mouseAreaWedges}
					instantActivate={settings.mouseInstantActivate}
					instantDwellMs={settings.mouseInstantDwellMs}
					instantSensitivity={settings.mouseInstantSensitivity}
					numberLaunch={settings.mouseNumberLaunch}
					numberLabels={settings.mouseNumberLabels}
					workspacePeek={settings.mouseWorkspacePeek}
					workspacePeekStyle={settings.mouseWorkspacePeekStyle}
					workspacePeekDelayMs={settings.mouseWorkspacePeekDelayMs}
					soundEnabled={settings.mouseSoundEnabled}
					soundVolume={settings.mouseSoundVolume}
				/>
			)}

			{/* Drag-to-Donut File Converter Overlay */}
			<ConverterDonut
				enabled={settings.converterEnabled}
				browserDragEnabled={settings.converterBrowserDrag}
				outputMode={settings.converterOutputMode}
				outputFolder={settings.converterOutputFolder}
				suppressed={mode === "splash" || mode === "updating" || mode === "radial"}
				onPhaseChange={handleConverterPhaseChange}
				onRegionInvalidate={handleConverterRegionInvalidate}
			/>

			{/* Volume / Brightness Overlay */}
			{mode !== "splash" && mode !== "updating" && mode !== "radial" && mode !== "converter" && (
				<div
					style={{
						zoom: settings.scale,
						height: "100%",
						display: "flex",
						alignItems: "center",
						justifyContent: isLeft ? "flex-start" : "flex-end",
						width: "100%"
					}}
				>
					<AnimatePresence
						mode="wait"
						onExitComplete={() => {
							if (mixerExpandedRef.current) collapseMixer();
						}}
					>
						{mode === "volume" && (
							<VolumeNotch
								key="volume-island"
								volume={volume}
								isMuted={isMuted}
								onVolumeChange={handleVolumeChange}
								mixerExpanded={mixerExpanded}
								onMixerExpandedChange={handleMixerExpandedChange}
								onSessionsCountChange={setAudioSessionsCount}
							/>
						)}
						{mode === "brightness" && (
							<BrightnessNotch
								key="brightness-island"
								brightness={brightness}
								onBrightnessChange={handleBrightnessChange}
							/>
						)}
					</AnimatePresence>
				</div>
			)}
		</div>
	);
}

createRoot(document.getElementById("root")!).render(
	<StrictMode>
		<LanguageProvider>
			<OverlayApp />
		</LanguageProvider>
	</StrictMode>
);
