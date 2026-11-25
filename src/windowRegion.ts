/** A rectangle in a window's CSS pixels, as `set_window_region` takes it. */
export interface RegionRect {
	x: number;
	y: number;
	width: number;
	height: number;
}

/** An earlier region kept until an animation away from it has settled. */
export interface HeldRegion {
	rects: RegionRect[];
	until: number;
}

export interface RegionState {
	key: string;
	current: RegionRect[];
	held: HeldRegion[];
}

export function padRect(rect: RegionRect, pad: number): RegionRect {
	return {
		x: rect.x - pad,
		y: rect.y - pad,
		width: rect.width + pad * 2,
		height: rect.height + pad * 2
	};
}

/** Whole pixels, rounded outwards; null if nothing of it is inside the window. */
export function clipToWindow(rect: RegionRect, width: number, height: number): RegionRect | null {
	const left = Math.max(0, Math.floor(rect.x));
	const top = Math.max(0, Math.floor(rect.y));
	const right = Math.min(width, Math.ceil(rect.x + rect.width));
	const bottom = Math.min(height, Math.ceil(rect.y + rect.height));
	if (right <= left || bottom <= top) return null;
	return { x: left, y: top, width: right - left, height: bottom - top };
}

export type NotchPosition = "left" | "center" | "right";

/**
 * The notch pill's box in window CSS px, from the size and offset it is
 * animating toward. The pill hangs from the top edge horizontally aligned by
 * `position` (centered by default, or inset `edgeInset` CSS px from the left/right
 * monitor edges); `pad` covers its shadow and the edge flares beside it.
 */
export function notchPillBox(
	windowWidth: number,
	scale: number,
	targetY: number,
	targetWidth: number,
	targetHeight: number,
	pad: number,
	position: NotchPosition = "center",
	edgeInset = 24
): RegionRect {
	const width = targetWidth * scale;
	const baseX =
		position === "left"
			? edgeInset * scale
			: position === "right"
				? windowWidth - width - edgeInset * scale
				: (windowWidth - width) / 2;
	return {
		x: baseX - pad * scale,
		y: targetY * scale,
		width: width + pad * 2 * scale,
		height: targetHeight * scale + pad * scale
	};
}

/**
 * Calls `callback` whenever the window's device pixel ratio (the display
 * scale) changes. Returns a function that stops listening.
 */
export function onPixelRatioChange(callback: () => void): () => void {
	let query: MediaQueryList | null = null;
	const changed = () => {
		watch();
		callback();
	};
	// A resolution query only matches the ratio it was made for, so each
	// change re-arms it for the new one.
	const watch = () => {
		query?.removeEventListener("change", changed);
		query = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
		query.addEventListener("change", changed);
	};
	watch();
	return () => query?.removeEventListener("change", changed);
}

/**
 * Boxes for elements matching each selector, padded per selector for the
 * shadow or glow they paint outside themselves.
 */
export function measureElements(selectors: [string, number][]): RegionRect[] {
	return selectors.flatMap(([selector, pad]) =>
		Array.from(document.querySelectorAll(selector)).map((el) => {
			const r = el.getBoundingClientRect();
			return padRect({ x: r.left, y: r.top, width: r.width, height: r.height }, pad);
		})
	);
}

export interface RegionSender {
	(wanted: RegionRect[], force?: boolean): void;
	dispose: () => void;
}

const MAX_HELD_SNAPSHOTS = 4;

function unionRects(rects: RegionRect[]): RegionRect | null {
	let left = Infinity;
	let top = Infinity;
	let right = -Infinity;
	let bottom = -Infinity;
	for (const r of rects) {
		if (r.width <= 0 || r.height <= 0) continue;
		if (r.x < left) left = r.x;
		if (r.y < top) top = r.y;
		if (r.x + r.width > right) right = r.x + r.width;
		if (r.y + r.height > bottom) bottom = r.y + r.height;
	}
	if (!Number.isFinite(left) || right <= left || bottom <= top) return null;
	return { x: left, y: top, width: right - left, height: bottom - top };
}

/**
 * Feeds the rectangles a window needs into `nextRegion` and calls `send` with
 * the region whenever it changes, recomputing on its own when a held region
 * expires or the display scale changes. Rectangles are clipped to the window
 * first. Call `dispose()` on unmount to stop timers and listeners.
 */
export function createRegionSender(send: (rects: RegionRect[]) => void, holdMs = 700): RegionSender {
	let state: RegionState = { key: "", current: [], held: [] };
	let latest: RegionRect[] = [];
	let timer: ReturnType<typeof setTimeout> | null = null;
	let disposed = false;

	const update = (wanted: RegionRect[], force = false) => {
		if (disposed) return;
		latest = wanted;
		const current = wanted
			.map((r) => clipToWindow(r, window.innerWidth, window.innerHeight))
			.filter((r): r is RegionRect => r !== null);
		const next = nextRegion(state, current, performance.now(), holdMs, window.devicePixelRatio);
		state = next.state;
		if (next.changed || force) send(next.rects);
		if (timer) clearTimeout(timer);
		timer =
			next.nextExpiry === null
				? null
				: setTimeout(() => update(latest), Math.max(0, next.nextExpiry - performance.now()) + 5);
	};

	const stopPixelRatio = onPixelRatioChange(() => update(latest));
	const dispose = () => {
		if (disposed) return;
		disposed = true;
		if (timer) {
			clearTimeout(timer);
			timer = null;
		}
		stopPixelRatio();
	};

	return Object.assign(update, { dispose });
}

function regionKey(rects: RegionRect[]): string {
	return rects.map((r) => `${r.x},${r.y},${r.width},${r.height}`).join(";");
}

/**
 * Folds the rectangles the window needs now into its region. A region that
 * grows takes effect at once; when it shrinks, the previous rectangles are
 * held for `holdMs` so an animation leaving them isn't clipped. `changed` says
 * whether the region to send differs from the last one, and `nextExpiry` when
 * a held region runs out and the region should be recomputed. The backend
 * turns the rectangles into physical pixels, so a change of `pixelRatio`
 * (the display scale) also counts as a change.
 */
export function nextRegion(
	state: RegionState,
	current: RegionRect[],
	now: number,
	holdMs: number,
	pixelRatio = 1
): { state: RegionState; rects: RegionRect[]; changed: boolean; nextExpiry: number | null } {
	let held = state.held;
	if (state.current.length > 0 && regionKey(current) !== regionKey(state.current)) {
		held = [...held, { rects: state.current, until: now + holdMs }];
	}
	held = held.filter((h) => h.until > now);
	if (held.length > MAX_HELD_SNAPSHOTS) {
		const overflow = held.slice(0, held.length - (MAX_HELD_SNAPSHOTS - 1));
		const recent = held.slice(-(MAX_HELD_SNAPSHOTS - 1));
		const merged = unionRects(overflow.flatMap((h) => h.rects));
		held = merged
			? [{ rects: [merged], until: Math.max(...overflow.map((h) => h.until)) }, ...recent]
			: recent;
	}
	const rects = [...current, ...held.flatMap((h) => h.rects)];
	const key = `${pixelRatio}|${regionKey(rects)}`;
	const nextExpiry = held.length > 0 ? Math.min(...held.map((h) => h.until)) : null;
	return {
		state: { key, current, held },
		rects,
		changed: key !== state.key,
		nextExpiry
	};
}
