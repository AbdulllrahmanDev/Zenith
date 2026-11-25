import { memo, useEffect, useRef } from "react";
import { listen } from "@tauri-apps/api/event";

export const Visualizer = memo(function Visualizer({
	isPlaying,
	bars = 5,
	height = 20
}: {
	isPlaying: boolean;
	bars?: number;
	height?: number;
}) {
	const barRefs = useRef<(HTMLDivElement | null)[]>([]);

	useEffect(() => {
		if (!isPlaying) {
			for (let i = 0; i < bars; i++) {
				const el = barRefs.current[i];
				if (el) {
					el.style.transform = "scaleY(0.1)";
					el.style.opacity = "0.5";
				}
			}
			return;
		}

		let disposed = false;
		let unlistenFn: (() => void) | undefined;

		listen<{ frequencies: number[] }>("audio-visualization", (event) => {
			if (disposed) return;
			const data = event.payload.frequencies;
			for (let i = 0; i < bars; i++) {
				const el = barRefs.current[i];
				if (el) {
					const val = data[i] ?? 0.18;
					el.style.transform = `scaleY(${Math.max(0.2, val)})`;
					el.style.opacity = "0.95";
				}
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
	}, [isPlaying, bars]);

	return (
		<div
			className="visualizer-horizontal"
			style={{ height: `${height}px`, width: `${bars * 6}px` }}
		>
			{Array.from({ length: bars }).map((_, i) => (
				<div
					key={i}
					ref={(el) => {
						barRefs.current[i] = el;
					}}
					className="bar-horizontal"
					style={{
						transform: isPlaying ? "scaleY(0.2)" : "scaleY(0.1)",
						transformOrigin: "center",
						opacity: isPlaying ? 0.95 : 0.5,
						transition: "transform 0.08s ease-out, opacity 0.2s ease"
					}}
				/>
			))}
		</div>
	);
});
