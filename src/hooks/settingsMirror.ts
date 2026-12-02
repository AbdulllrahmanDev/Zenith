import { invoke } from "@tauri-apps/api/core";

// Keys that live only in localStorage by design and never in settings.json.
const LOCAL_ONLY_KEYS = new Set([
	"zenith-first-run",
	"zenith-app-version",
	"zenith-timer-last-duration",
	"zenith-announcement-cache",
	"zenith-announcement-cache-at",
	// Notch shelf contents; persisted only when zenith-shelf-persist is on.
	"zenith-shelf-items",
	// Legacy name, only read as a fallback for zenith-media-visualizer-enabled.
	"zenith-visualizer-enabled",
	"zenith-prayer-date-cache",
	"zenith-prayer-hijri-cache",
	"zenith-prayer-timings-cache",
	"zenith-prayer-cache-key",
	"zenith-prayer-resolved-location",
	"zenith-prayer-fired",
	"zenith-last-resolved-location",
	"zenith-prayer-lat",
	"zenith-prayer-lon",
	"zenith-language"
]);

// What this window's first render saw: useState initializers read localStorage.
const mirroredAtStartup =
	typeof localStorage !== "undefined"
		? Object.keys(localStorage).filter(
				(key) => key.startsWith("bloom-") || key.startsWith("zenith-")
			)
		: [];

function getAlternateKey(key: string): string | null {
	if (key.startsWith("zenith-")) return "bloom-" + key.slice("zenith-".length);
	if (key.startsWith("bloom-")) return "zenith-" + key.slice("bloom-".length);
	return null;
}

/**
 * localStorage mirrors settings.json so windows can paint before settings
 * load. A key that settings.json no longer has (edited while Zenith was closed,
 * or dropped by an import) would otherwise keep coming back from the mirror.
 * If this window started from such a stale value, the stale keys are removed
 * and the window reloads once, so it starts from the defaults. Resolves to
 * true when a reload was triggered.
 */
export async function reloadIfMirrorWasStale(settings: Record<string, unknown> | null | undefined) {
	if (settings) {
		for (const [k, v] of Object.entries(settings)) {
			if (!LOCAL_ONLY_KEYS.has(k) && v !== null && v !== undefined) {
				try {
					localStorage.setItem(k, String(v));
					const alt = getAlternateKey(k);
					if (alt) localStorage.setItem(alt, String(v));
				} catch {}
			}
		}
	}
	const fileKeys = new Set(
		Object.keys(settings ?? {}).filter(
			(key) => key.startsWith("bloom-") || key.startsWith("zenith-")
		)
	);
	const stale = mirroredAtStartup.filter((key) => {
		if (LOCAL_ONLY_KEYS.has(key)) return false;
		if (fileKeys.has(key)) return false;
		const alt = getAlternateKey(key);
		if (alt && fileKeys.has(alt)) return false;
		return true;
	});
	if (stale.length === 0) return false;
	// A missing or unreadable settings.json also loads as {}. Then localStorage
	// is still the only copy (installs from before settings.json), so keep it.
	if (
		fileKeys.size === 0 &&
		!(await invoke<boolean>("settings_file_readable").catch(() => false))
	) {
		return false;
	}
	stale.forEach((key) => localStorage.removeItem(key));
	location.reload();
	return true;
}