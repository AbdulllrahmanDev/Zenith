import type { PrayerKey } from "./prayerSchedule";

export type AthanSoundId =
	| "default"
	| "nasser-al-qatami"
	| "mohammad-jazi"
	| "mohammad-marwan";

export interface AthanSoundOption {
	id: AthanSoundId;
	src: string;
	labelAr: string;
	labelEn: string;
}

export const ATHAN_SOUNDS: readonly AthanSoundOption[] = [
	{
		id: "default",
		src: "/sounds/athan.mp3",
		labelAr: "الأذان الأساسي",
		labelEn: "Classic Athan"
	},
	{
		id: "nasser-al-qatami",
		src: "/sounds/athan-nasser-al-qatami.mp3",
		labelAr: "ناصر القطامي",
		labelEn: "Nasser Al Qatami"
	},
	{
		id: "mohammad-jazi",
		src: "/sounds/athan-mohammad-jazi.mp3",
		labelAr: "محمد جازي عبدالله",
		labelEn: "Mohammad Jazi"
	},
	{
		id: "mohammad-marwan",
		src: "/sounds/athan-mohammad-marwan.mp3",
		labelAr: "محمد مروان القصاص",
		labelEn: "Mohammad Marwan"
	}
];

export const ATHAN_DEFAULT_SETTING_KEY = "zenith-prayer-athan-default";
export const ATHAN_OVERRIDES_SETTING_KEY = "zenith-prayer-athan-overrides";

const VALID_SOUND_IDS = new Set<AthanSoundId>(ATHAN_SOUNDS.map((s) => s.id));

export function isValidAthanSoundId(value: unknown): value is AthanSoundId {
	return typeof value === "string" && VALID_SOUND_IDS.has(value as AthanSoundId);
}

export function getDefaultAthanSoundId(): AthanSoundId {
	const raw = localStorage.getItem(ATHAN_DEFAULT_SETTING_KEY);
	return isValidAthanSoundId(raw) ? raw : "default";
}

export function getAthanOverrides(): Partial<Record<PrayerKey, AthanSoundId>> {
	try {
		const raw = localStorage.getItem(ATHAN_OVERRIDES_SETTING_KEY);
		if (!raw) return {};
		const parsed = JSON.parse(raw) as Record<string, unknown>;
		const out: Partial<Record<PrayerKey, AthanSoundId>> = {};
		for (const key of ["Fajr", "Dhuhr", "Asr", "Maghrib", "Isha"] as PrayerKey[]) {
			const val = parsed?.[key];
			if (isValidAthanSoundId(val)) {
				out[key] = val;
			}
		}
		return out;
	} catch {
		return {};
	}
}

export function resolveAthanSoundId(prayerKey?: PrayerKey): AthanSoundId {
	if (prayerKey) {
		const overrides = getAthanOverrides();
		const custom = overrides[prayerKey];
		if (custom) return custom;
	}
	return getDefaultAthanSoundId();
}

export function resolveAthanSoundUrl(prayerKey?: PrayerKey, explicitId?: AthanSoundId): string {
	const id = explicitId ?? resolveAthanSoundId(prayerKey);
	return ATHAN_SOUNDS.find((s) => s.id === id)?.src ?? "/sounds/athan.mp3";
}

export function nextPerPrayerOverride(current: AthanSoundId | undefined): AthanSoundId | undefined {
	const order: Array<AthanSoundId | undefined> = [
		undefined,
		"default",
		"nasser-al-qatami",
		"mohammad-jazi",
		"mohammad-marwan"
	];
	const idx = order.indexOf(current);
	return order[(idx + 1) % order.length];
}
