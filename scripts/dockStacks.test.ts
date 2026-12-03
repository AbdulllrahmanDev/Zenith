import { describe, expect, test } from "bun:test";
import {
	addAppToStack,
	deleteDockStack,
	parseDockSpacers,
	parseDockStacks,
	removeAppFromStack,
	serializeDockSpacers,
	serializeDockStacks,
	toggleDockSpacer
} from "../src/dock/dockStacks";

describe("dockStacks", () => {
	test("parses and serializes stacks while dropping invalid entries", () => {
		const raw = JSON.stringify([
			{ id: "s1", name: "Dev", appKeys: ["code.exe", "code.exe", ""] },
			{ id: "s2", name: "Empty", appKeys: [] },
			{ bad: true }
		]);
		const parsed = parseDockStacks(raw);
		expect(parsed).toEqual([{ id: "s1", name: "Dev", appKeys: ["code.exe"] }]);
		expect(JSON.parse(serializeDockStacks(parsed))).toEqual(parsed);
	});

	test("adds, removes, and deletes stacks cleanly", () => {
		let stacks = addAppToStack([], "a.exe", null, "Stack");
		expect(stacks.length).toBe(1);
		const id = stacks[0].id;
		stacks = addAppToStack(stacks, "b.exe", id, "Stack");
		expect(stacks[0].appKeys).toEqual(["a.exe", "b.exe"]);
		stacks = removeAppFromStack(stacks, "a.exe");
		expect(stacks[0].appKeys).toEqual(["b.exe"]);
		stacks = deleteDockStack(stacks, id);
		expect(stacks).toEqual([]);
	});

	test("toggles, parses, and serializes spacers", () => {
		let spacers = parseDockSpacers('["a.exe","a.exe"]');
		expect(spacers).toEqual(["a.exe"]);
		spacers = toggleDockSpacer(spacers, "b.exe");
		expect(spacers).toEqual(["a.exe", "b.exe"]);
		spacers = toggleDockSpacer(spacers, "a.exe");
		expect(JSON.parse(serializeDockSpacers(spacers))).toEqual(["b.exe"]);
	});
});
