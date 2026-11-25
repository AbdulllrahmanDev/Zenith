// @ts-expect-error -- bun:test is provided by Bun's test runner (@types/bun is not installed)
import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { createRegionSender, nextRegion, type RegionRect, type RegionState } from "./windowRegion";

describe("createRegionSender", () => {
	const originalWindowDescriptor = Object.getOwnPropertyDescriptor(globalThis, "window");
	let addedListeners: Array<{ type: string; listener: () => void }>;
	let removedListeners: Array<{ type: string; listener: () => void }>;

	beforeEach(() => {
		addedListeners = [];
		removedListeners = [];
		Object.defineProperty(globalThis, "window", {
			configurable: true,
			writable: true,
			value: {
				innerWidth: 1920,
				innerHeight: 1080,
				devicePixelRatio: 1,
				matchMedia: () => ({
					addEventListener: (type: string, listener: () => void) => {
						addedListeners.push({ type, listener });
					},
					removeEventListener: (type: string, listener: () => void) => {
						removedListeners.push({ type, listener });
					}
				})
			}
		});
	});

	afterEach(() => {
		if (originalWindowDescriptor) {
			Object.defineProperty(globalThis, "window", originalWindowDescriptor);
		} else {
			delete (globalThis as { window?: unknown }).window;
		}
	});

	test("re-sends identical rects and active held rects when force is true", async () => {
		const sent: RegionRect[][] = [];
		const sender = createRegionSender((rects) => {
			sent.push(rects);
		}, 40);

		const leftZone: RegionRect = { x: 0, y: 400, width: 66, height: 244 };
		const ringRect: RegionRect = { x: 700, y: 500, width: 300, height: 88 };

		// Initial two rects trigger a send; identical unforced send is deduplicated.
		sender([leftZone, ringRect]);
		sender([leftZone, ringRect]);
		expect(sent).toHaveLength(1);
		expect(sent[0]).toEqual([leftZone, ringRect]);

		// Forced send with identical rects re-sends even though key did not change.
		sender([leftZone, ringRect], true);
		expect(sent).toHaveLength(2);
		expect(sent[1]).toEqual([leftZone, ringRect]);

		// Shrink from [leftZone, ringRect] -> [leftZone]: creates an active held entry.
		sender([leftZone]);
		expect(sent).toHaveLength(3);
		expect(sent[2]).toEqual([leftZone, leftZone, ringRect]);

		// Forced re-send during hold window preserves both current and active held rects.
		sender([leftZone], true);
		expect(sent).toHaveLength(4);
		expect(sent[3]).toEqual([leftZone, leftZone, ringRect]);

		// Once holdMs elapses, scheduled expiry emits the shrunk current region cleanly.
		await new Promise((resolve) => setTimeout(resolve, 65));
		expect(sent).toHaveLength(5);
		expect(sent[4]).toEqual([leftZone]);

		sender.dispose();
	});

	test("bounds held snapshots under rapid shrink animations", () => {
		let state: RegionState = { key: "", current: [], held: [] };

		// Simulate 60 rapid shrink frames within holdMs (700ms).
		for (let i = 0; i < 60; i++) {
			const width = 480 - i * 4;
			const height = 280 - i * 3;
			const res = nextRegion(state, [{ x: 700, y: 0, width, height }], i * 8, 700);
			state = res.state;
			expect(state.held.length).toBeLessThanOrEqual(4);
			expect(res.rects.length).toBeLessThanOrEqual(5);
		}

		// Union of overflow preserves the initial 480x280 envelope until expiry.
		expect(state.held[0].rects[0]).toEqual({ x: 700, y: 0, width: 480, height: 280 });

		// Once all held snapshots expire, only the final current rect remains.
		const settled = nextRegion(state, state.current, 2000, 700);
		expect(settled.state.held).toHaveLength(0);
		expect(settled.rects).toEqual(state.current);
	});

	test("dispose removes matchMedia listener and cancels pending expiry timer", async () => {
		const sent: RegionRect[][] = [];
		const sender = createRegionSender((rects) => {
			sent.push(rects);
		}, 40);

		expect(addedListeners).toHaveLength(1);
		expect(removedListeners).toHaveLength(0);

		sender([{ x: 0, y: 0, width: 200, height: 100 }]);
		sender([{ x: 0, y: 0, width: 100, height: 50 }]);
		expect(sent).toHaveLength(2);

		sender.dispose();
		expect(removedListeners).toHaveLength(1);
		expect(removedListeners[0].listener).toBe(addedListeners[0].listener);

		// Pending expiry timer must not fire after dispose; later calls are no-ops.
		await new Promise((resolve) => setTimeout(resolve, 65));
		sender([{ x: 0, y: 0, width: 300, height: 100 }]);
		expect(sent).toHaveLength(2);
	});
});
