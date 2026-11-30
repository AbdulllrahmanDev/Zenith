import { describe, expect, test } from "bun:test";
import { generateQrMatrix, qrToSvgPaths } from "../src/utils/qrCode";

describe("QR Code encoder", () => {
	test("generates valid 21x21 Version 1 matrix with finder, timing, and dark modules", () => {
		const { size, modules } = generateQrMatrix("HELLO");
		expect(size).toBe(21);
		expect(modules.length).toBe(21);

		// Top-left finder pattern corners
		expect(modules[0][0]).toBe(true);
		expect(modules[0][6]).toBe(true);
		expect(modules[6][0]).toBe(true);
		expect(modules[3][3]).toBe(true);
		expect(modules[1][1]).toBe(false);

		// Top-right & bottom-left finder centers
		expect(modules[3][size - 4]).toBe(true);
		expect(modules[size - 4][3]).toBe(true);

		// Dark module at (size - 8, 8)
		expect(modules[size - 8][8]).toBe(true);

		// Timing pattern alternating on row 6
		expect(modules[6][8]).toBe(true);
		expect(modules[6][9]).toBe(false);
		expect(modules[6][10]).toBe(true);
	});

	test("encodes typical LAN Drop URLs into crisp SVG path", () => {
		const url = "http://192.168.1.105:54321/a1b2c3d4e5f67890";
		const { viewBoxSize, path } = qrToSvgPaths(url, 4);
		// 45 bytes + header -> Version 4-M (33x33) + 4*2 quiet zone = 41
		expect(viewBoxSize).toBe(41);
		expect(path.startsWith("M")).toBe(true);
		expect(path.length).toBeGreaterThan(200);
	});

	test("writes valid ISO/IEC 18004 EC-Level-M BCH format bits in both copies", () => {
		const validMFormats = new Set([0x5412, 0x5125, 0x5e7c, 0x5b4b, 0x45f9, 0x40ce, 0x4f97, 0x4aa0]);
		const { size, modules } = generateQrMatrix("http://192.168.1.105:54321/a1b2c3d4e5f67890");

		let copy1 = 0;
		for (let i = 0; i <= 5; i++) copy1 = (copy1 << 1) | (modules[8][i] ? 1 : 0);
		copy1 = (copy1 << 1) | (modules[8][7] ? 1 : 0);
		copy1 = (copy1 << 1) | (modules[8][8] ? 1 : 0);
		copy1 = (copy1 << 1) | (modules[7][8] ? 1 : 0);
		for (let i = 5; i >= 0; i--) copy1 = (copy1 << 1) | (modules[i][8] ? 1 : 0);

		let copy2 = 0;
		for (let i = 0; i < 7; i++) copy2 = (copy2 << 1) | (modules[size - 1 - i][8] ? 1 : 0);
		for (let i = 0; i < 8; i++) copy2 = (copy2 << 1) | (modules[8][size - 8 + i] ? 1 : 0);

		expect(copy1).toBe(copy2);
		expect(validMFormats.has(copy1)).toBe(true);
	});

	test("scales across larger payloads up to Version 6+", () => {
		const longText = "https://example.local/drop/" + "a".repeat(80);
		const { size } = generateQrMatrix(longText);
		expect(size).toBeGreaterThanOrEqual(41);
	});
});
