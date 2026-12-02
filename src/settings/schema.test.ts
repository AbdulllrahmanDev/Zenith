// @ts-expect-error -- bun:test is provided by Bun's test runner (@types/bun is not installed)
import { describe, expect, test } from "bun:test";
import { parseSetting, serializeSetting } from "./schema";
import { createSettingsStore, readSetting, type StorageLike } from "./settingsStore";

function createMemoryStorage(initial: Record<string, string> = {}): StorageLike {
	const data = new Map<string, string>(Object.entries(initial));
	return {
		getItem: (key) => data.get(key) ?? null,
		setItem: (key, value) => {
			data.set(key, value);
		},
		removeItem: (key) => {
			data.delete(key);
		}
	};
}

describe("SETTINGS_SCHEMA", () => {
	test("boolean settings respect default true vs default false", () => {
		expect(parseSetting("zenith-volume-overlay-enabled", null)).toBe(true);
		expect(parseSetting("zenith-volume-overlay-enabled", "false")).toBe(false);
		expect(parseSetting("zenith-corners-enabled", null)).toBe(false);
		expect(parseSetting("zenith-corners-enabled", "true")).toBe(true);
	});

	test("number settings clamp, parse ints, and fall back on invalid input", () => {
		expect(parseSetting("zenith-scale", null)).toBe(1.0);
		expect(parseSetting("zenith-scale", "0.1")).toBe(0.5);
		expect(parseSetting("zenith-scale", "5.0")).toBe(2.0);
		expect(parseSetting("zenith-scale", "not-a-number")).toBe(1.0);
		expect(parseSetting("zenith-low-battery-threshold", "15.8")).toBe(15);
	});

	test("enum settings resolve aliases and reject unknown values", () => {
		expect(parseSetting("zenith-dock-mode", null)).toBe("smart");
		expect(parseSetting("zenith-dock-mode", "auto-hide")).toBe("smart");
		expect(parseSetting("zenith-dock-mode", "fixed")).toBe("fixed");
		expect(parseSetting("zenith-dock-mode", "bogus")).toBe("smart");
	});

	test("serializeSetting and readSetting round-trip through settingsStore", () => {
		const store = createSettingsStore(
			createMemoryStorage({
				"zenith-dock-mode": "peek",
				"zenith-scale": "1.25"
			})
		);
		expect(readSetting("zenith-dock-mode", store)).toBe("peek");
		expect(readSetting("zenith-scale", store)).toBe(1.25);
		expect(serializeSetting("zenith-dock-mode", "fixed")).toBe("fixed");
		expect(serializeSetting("zenith-volume-overlay-enabled", false)).toBe("false");
	});
});
