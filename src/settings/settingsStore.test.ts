// @ts-expect-error -- bun:test is provided by Bun's test runner (@types/bun is not installed)
import { describe, expect, test } from "bun:test";
import { createSettingsStore, type StorageLike } from "./settingsStore";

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

describe("settingsStore", () => {
	test("reads lazily from storage and keeps Object.is stability", () => {
		const storage = createMemoryStorage({ "zenith-time-format-24h": "true" });
		const store = createSettingsStore(storage);

		const first = store.get("zenith-time-format-24h");
		const second = store.get("zenith-time-format-24h");
		expect(first).toBe("true");
		expect(Object.is(first, second)).toBe(true);
		expect(store.get("zenith-missing-key")).toBeNull();
	});

	test("setLocal notifies only subscribers for the modified key and skips no-op updates", () => {
		const storage = createMemoryStorage({ "zenith-a": "1", "zenith-b": "2" });
		const store = createSettingsStore(storage);

		let aCalls = 0;
		let bCalls = 0;
		store.subscribe("zenith-a", () => {
			aCalls += 1;
		});
		store.subscribe("zenith-b", () => {
			bCalls += 1;
		});

		store.setLocal("zenith-a", "1");
		expect(aCalls).toBe(0);
		expect(bCalls).toBe(0);

		store.setLocal("zenith-a", "next");
		expect(aCalls).toBe(1);
		expect(bCalls).toBe(0);
		expect(store.get("zenith-a")).toBe("next");
		expect(storage.getItem("zenith-a")).toBe("next");
	});

	test("setLocal(key, null) removes from storage and returns null", () => {
		const storage = createMemoryStorage({ "zenith-a": "1" });
		const store = createSettingsStore(storage);

		let calls = 0;
		store.subscribe("zenith-a", () => {
			calls += 1;
		});

		store.setLocal("zenith-a", null);
		expect(calls).toBe(1);
		expect(store.get("zenith-a")).toBeNull();
		expect(storage.getItem("zenith-a")).toBeNull();
	});

	test("hydrate notifies only changed keys and preserves unchanged keys", () => {
		const storage = createMemoryStorage({
			"zenith-same": "yes",
			"zenith-changed": "old"
		});
		const store = createSettingsStore(storage);

		let sameCalls = 0;
		let changedCalls = 0;
		store.subscribe("zenith-same", () => {
			sameCalls += 1;
		});
		store.subscribe("zenith-changed", () => {
			changedCalls += 1;
		});

		store.hydrate({
			"zenith-same": "yes",
			"zenith-changed": "new",
			"zenith-added": 42
		});

		expect(sameCalls).toBe(0);
		expect(changedCalls).toBe(1);
		expect(store.get("zenith-changed")).toBe("new");
		expect(store.get("zenith-added")).toBe("42");
	});

	test("unsubscribe stops further notifications", () => {
		const store = createSettingsStore(createMemoryStorage());
		let calls = 0;
		const unsub = store.subscribe("zenith-k", () => {
			calls += 1;
		});

		store.setLocal("zenith-k", "1");
		expect(calls).toBe(1);
		unsub();
		store.setLocal("zenith-k", "2");
		expect(calls).toBe(1);
	});
});
