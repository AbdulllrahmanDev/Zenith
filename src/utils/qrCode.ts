/**
 * Minimal ISO/IEC 18004 QR Code encoder (Byte mode, Error Correction Level M, Versions 1..10).
 * Zero external dependencies; renders a single combined SVG path for crisp Notch display.
 */

// Total data codewords & EC codewords per block for EC Level M (Versions 1..10).
// Format: [totalDataCodewords, ecCodewordsPerBlock, group1Blocks, group1DataCodewords, group2Blocks, group2DataCodewords]
const VERSION_M_TABLE: ReadonlyArray<
	readonly [number, number, number, number, number, number]
> = [
	[0, 0, 0, 0, 0, 0], // 0 unused
	[16, 10, 1, 16, 0, 0], // V1 (21x21)
	[28, 16, 1, 28, 0, 0], // V2 (25x25)
	[44, 26, 1, 44, 0, 0], // V3 (29x29)
	[64, 18, 2, 32, 0, 0], // V4 (33x33)
	[86, 24, 2, 43, 0, 0], // V5 (37x37)
	[108, 16, 4, 27, 0, 0], // V6 (41x41)
	[124, 18, 4, 31, 0, 0], // V7 (45x45)
	[154, 22, 2, 38, 2, 39], // V8 (49x49)
	[182, 22, 3, 36, 2, 37], // V9 (53x53)
	[216, 26, 4, 43, 1, 44] // V10 (57x57)
];

const ALIGNMENT_POSITIONS: ReadonlyArray<readonly number[]> = [
	[],
	[], // V1
	[6, 18],
	[6, 22],
	[6, 26],
	[6, 30],
	[6, 34],
	[6, 22, 38],
	[6, 24, 42],
	[6, 26, 46],
	[6, 28, 50]
];

// GF(256) with primitive polynomial 0x11d (285)
const GF_EXP = new Uint8Array(512);
const GF_LOG = new Uint8Array(256);
(() => {
	let x = 1;
	for (let i = 0; i < 255; i++) {
		GF_EXP[i] = x;
		GF_LOG[x] = i;
		x <<= 1;
		if (x & 0x100) x ^= 0x11d;
	}
	for (let i = 255; i < 512; i++) {
		GF_EXP[i] = GF_EXP[i - 255];
	}
})();

function gfMul(a: number, b: number): number {
	if (a === 0 || b === 0) return 0;
	return GF_EXP[GF_LOG[a] + GF_LOG[b]];
}

function rsGeneratorPoly(degree: number): Uint8Array {
	let poly = new Uint8Array([1]);
	for (let i = 0; i < degree; i++) {
		const next = new Uint8Array(poly.length + 1);
		const factor = GF_EXP[i];
		for (let j = 0; j < poly.length; j++) {
			next[j] ^= poly[j];
			next[j + 1] ^= gfMul(poly[j], factor);
		}
		poly = next;
	}
	return poly;
}

function rsRemainder(data: Uint8Array, ecCount: number): Uint8Array {
	const gen = rsGeneratorPoly(ecCount);
	const res = new Uint8Array(data.length + ecCount);
	res.set(data);
	for (let i = 0; i < data.length; i++) {
		const coef = res[i];
		if (coef !== 0) {
			for (let j = 0; j < gen.length; j++) {
				res[i + j] ^= gfMul(gen[j], coef);
			}
		}
	}
	return res.slice(data.length);
}

function pickVersion(byteLen: number): number {
	for (let v = 1; v <= 10; v++) {
		const charCountBits = v <= 9 ? 8 : 16;
		const headerBits = 4 + charCountBits;
		const capacityBytes = VERSION_M_TABLE[v][0];
		if (headerBits + byteLen * 8 <= capacityBytes * 8) {
			return v;
		}
	}
	throw new Error("QR payload exceeds Version 10-M capacity");
}

function encodeDataCodewords(bytes: Uint8Array, version: number): Uint8Array {
	const totalData = VERSION_M_TABLE[version][0];
	const bits: number[] = [];
	const pushBits = (val: number, len: number) => {
		for (let i = len - 1; i >= 0; i--) {
			bits.push((val >>> i) & 1);
		}
	};

	// Byte mode (0100)
	pushBits(0b0100, 4);
	pushBits(bytes.length, version <= 9 ? 8 : 16);
	for (let i = 0; i < bytes.length; i++) {
		pushBits(bytes[i], 8);
	}

	const maxBits = totalData * 8;
	const termLen = Math.min(4, maxBits - bits.length);
	pushBits(0, termLen);
	while (bits.length % 8 !== 0) bits.push(0);

	const out = new Uint8Array(totalData);
	let byteIdx = 0;
	for (let i = 0; i < bits.length; i += 8) {
		let b = 0;
		for (let j = 0; j < 8; j++) b = (b << 1) | bits[i + j];
		out[byteIdx++] = b;
	}
	const pads = [0xec, 0x11];
	let p = 0;
	while (byteIdx < totalData) {
		out[byteIdx++] = pads[p++ & 1];
	}
	return out;
}

function interleaveBlocks(data: Uint8Array, version: number): number[] {
	const [, ecLen, g1Count, g1Data, g2Count, g2Data] = VERSION_M_TABLE[version];
	const blocks: Uint8Array[] = [];
	const ecBlocks: Uint8Array[] = [];
	let offset = 0;
	for (let i = 0; i < g1Count; i++) {
		const blk = data.slice(offset, offset + g1Data);
		offset += g1Data;
		blocks.push(blk);
		ecBlocks.push(rsRemainder(blk, ecLen));
	}
	for (let i = 0; i < g2Count; i++) {
		const blk = data.slice(offset, offset + g2Data);
		offset += g2Data;
		blocks.push(blk);
		ecBlocks.push(rsRemainder(blk, ecLen));
	}

	const result: number[] = [];
	const maxDataLen = Math.max(g1Data, g2Data);
	for (let i = 0; i < maxDataLen; i++) {
		for (const blk of blocks) {
			if (i < blk.length) result.push(blk[i]);
		}
	}
	for (let i = 0; i < ecLen; i++) {
		for (const ec of ecBlocks) {
			result.push(ec[i]);
		}
	}
	return result;
}

function createMatrix(size: number): { modules: boolean[][]; isFunc: boolean[][] } {
	return {
		modules: Array.from({ length: size }, () => Array(size).fill(false)),
		isFunc: Array.from({ length: size }, () => Array(size).fill(false))
	};
}

function setFunc(
	modules: boolean[][],
	isFunc: boolean[][],
	r: number,
	c: number,
	val: boolean
) {
	modules[r][c] = val;
	isFunc[r][c] = true;
}

function drawFinder(modules: boolean[][], isFunc: boolean[][], r0: number, c0: number) {
	const size = modules.length;
	for (let dr = -1; dr <= 7; dr++) {
		for (let dc = -1; dc <= 7; dc++) {
			const r = r0 + dr;
			const c = c0 + dc;
			if (r < 0 || r >= size || c < 0 || c >= size) continue;
			const inOuter = dr >= 0 && dr <= 6 && dc >= 0 && dc <= 6;
			const onBorder = dr === 0 || dr === 6 || dc === 0 || dc === 6;
			const inCenter = dr >= 2 && dr <= 4 && dc >= 2 && dc <= 4;
			setFunc(modules, isFunc, r, c, inOuter && (onBorder || inCenter));
		}
	}
}

function drawAlignment(modules: boolean[][], isFunc: boolean[][], cr: number, cc: number) {
	for (let dr = -2; dr <= 2; dr++) {
		for (let dc = -2; dc <= 2; dc++) {
			const dark = Math.max(Math.abs(dr), Math.abs(dc)) !== 1;
			setFunc(modules, isFunc, cr + dr, cc + dc, dark);
		}
	}
}

function drawFunctionPatterns(modules: boolean[][], isFunc: boolean[][], version: number) {
	const size = modules.length;
	drawFinder(modules, isFunc, 0, 0);
	drawFinder(modules, isFunc, 0, size - 7);
	drawFinder(modules, isFunc, size - 7, 0);

	// Timing patterns
	for (let i = 8; i < size - 8; i++) {
		setFunc(modules, isFunc, 6, i, i % 2 === 0);
		setFunc(modules, isFunc, i, 6, i % 2 === 0);
	}

	// Alignment patterns
	const pos = ALIGNMENT_POSITIONS[version];
	for (const r of pos) {
		for (const c of pos) {
			if (isFunc[r][c]) continue;
			drawAlignment(modules, isFunc, r, c);
		}
	}

	// Dark module
	setFunc(modules, isFunc, size - 8, 8, true);

	// Reserve format info cells
	for (let i = 0; i < 9; i++) {
		if (i !== 6) {
			isFunc[8][i] = true;
			isFunc[i][8] = true;
		}
	}
	for (let i = 0; i < 8; i++) {
		isFunc[8][size - 1 - i] = true;
		isFunc[size - 1 - i][8] = true;
	}

	// Version info (V7+)
	if (version >= 7) {
		let rem = version;
		for (let i = 0; i < 12; i++) rem = (rem << 1) ^ ((rem >>> 11) * 0x1f25);
		const bits = (version << 12) | rem;
		for (let i = 0; i < 18; i++) {
			const bit = ((bits >>> i) & 1) === 1;
			const a = size - 11 + (i % 3);
			const b = Math.floor(i / 3);
			setFunc(modules, isFunc, a, b, bit);
			setFunc(modules, isFunc, b, a, bit);
		}
	}
}

function drawCodewords(modules: boolean[][], isFunc: boolean[][], codewords: number[]) {
	const size = modules.length;
	let bitIdx = 0;
	const totalBits = codewords.length * 8;
	let upward = true;

	for (let right = size - 1; right >= 1; right -= 2) {
		if (right === 6) right = 5;
		for (let vert = 0; vert < size; vert++) {
			const r = upward ? size - 1 - vert : vert;
			for (let j = 0; j < 2; j++) {
				const c = right - j;
				if (!isFunc[r][c]) {
					let dark = false;
					if (bitIdx < totalBits) {
						dark = ((codewords[bitIdx >>> 3] >>> (7 - (bitIdx & 7))) & 1) === 1;
						bitIdx++;
					}
					modules[r][c] = dark;
				}
			}
		}
		upward = !upward;
	}
}

function applyMask(modules: boolean[][], isFunc: boolean[][], mask: number) {
	const size = modules.length;
	for (let r = 0; r < size; r++) {
		for (let c = 0; c < size; c++) {
			if (isFunc[r][c]) continue;
			let invert = false;
			switch (mask) {
				case 0: invert = (r + c) % 2 === 0; break;
				case 1: invert = r % 2 === 0; break;
				case 2: invert = c % 3 === 0; break;
				case 3: invert = (r + c) % 3 === 0; break;
				case 4: invert = (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0; break;
				case 5: invert = ((r * c) % 2) + ((r * c) % 3) === 0; break;
				case 6: invert = (((r * c) % 2) + ((r * c) % 3)) % 2 === 0; break;
				case 7: invert = (((r + c) % 2) + ((r * c) % 3)) % 2 === 0; break;
			}
			if (invert) modules[r][c] = !modules[r][c];
		}
	}
}

function drawFormatBits(modules: boolean[][], mask: number) {
	const size = modules.length;
	// EC Level M = 00
	const data = (0b00 << 3) | mask;
	let rem = data;
	for (let i = 0; i < 10; i++) rem = (rem << 1) ^ ((rem >>> 9) * 0x537);
	const bits = ((data << 10) | rem) ^ 0x5412;

	// First copy around top-left finder: MSB (bit 14) at (8,0) -> LSB (bit 0) at (0,8)
	for (let i = 0; i <= 5; i++) modules[8][i] = ((bits >>> (14 - i)) & 1) === 1;
	modules[8][7] = ((bits >>> 8) & 1) === 1;
	modules[8][8] = ((bits >>> 7) & 1) === 1;
	modules[7][8] = ((bits >>> 6) & 1) === 1;
	for (let i = 0; i <= 5; i++) modules[5 - i][8] = ((bits >>> (5 - i)) & 1) === 1;

	// Second copy: bottom-left col 8 gets bits 14..8; top-right row 8 gets bits 7..0
	for (let i = 0; i < 7; i++) modules[size - 1 - i][8] = ((bits >>> (14 - i)) & 1) === 1;
	for (let i = 0; i < 8; i++) modules[8][size - 8 + i] = ((bits >>> (7 - i)) & 1) === 1;
}

function penaltyScore(modules: boolean[][]): number {
	const size = modules.length;
	let score = 0;

	// 1. Runs in rows and columns
	for (let r = 0; r < size; r++) {
		let runColor = modules[r][0];
		let runLen = 1;
		for (let c = 1; c < size; c++) {
			if (modules[r][c] === runColor) {
				runLen++;
			} else {
				if (runLen >= 5) score += 3 + (runLen - 5);
				runColor = modules[r][c];
				runLen = 1;
			}
		}
		if (runLen >= 5) score += 3 + (runLen - 5);
	}
	for (let c = 0; c < size; c++) {
		let runColor = modules[0][c];
		let runLen = 1;
		for (let r = 1; r < size; r++) {
			if (modules[r][c] === runColor) {
				runLen++;
			} else {
				if (runLen >= 5) score += 3 + (runLen - 5);
				runColor = modules[r][c];
				runLen = 1;
			}
		}
		if (runLen >= 5) score += 3 + (runLen - 5);
	}

	// 2. 2x2 blocks
	for (let r = 0; r < size - 1; r++) {
		for (let c = 0; c < size - 1; c++) {
			const v = modules[r][c];
			if (v === modules[r][c + 1] && v === modules[r + 1][c] && v === modules[r + 1][c + 1]) {
				score += 3;
			}
		}
	}

	// 3. Dark ratio
	let dark = 0;
	for (let r = 0; r < size; r++) {
		for (let c = 0; c < size; c++) {
			if (modules[r][c]) dark++;
		}
	}
	const pct = (dark * 100) / (size * size);
	score += Math.floor(Math.abs(pct - 50) / 5) * 10;

	return score;
}

export function generateQrMatrix(text: string): { size: number; modules: boolean[][] } {
	const bytes = new TextEncoder().encode(text);
	const version = pickVersion(bytes.length);
	const size = version * 4 + 17;
	const data = encodeDataCodewords(bytes, version);
	const codewords = interleaveBlocks(data, version);

	let bestMask = 0;
	let bestScore = Infinity;
	let bestModules: boolean[][] | null = null;

	for (let mask = 0; mask < 8; mask++) {
		const { modules, isFunc } = createMatrix(size);
		drawFunctionPatterns(modules, isFunc, version);
		drawCodewords(modules, isFunc, codewords);
		applyMask(modules, isFunc, mask);
		drawFormatBits(modules, mask);
		const score = penaltyScore(modules);
		if (score < bestScore) {
			bestScore = score;
			bestMask = mask;
			bestModules = modules;
		}
	}

	void bestMask;
	return { size, modules: bestModules! };
}

export function qrToSvgPaths(text: string, quietZone = 4): { viewBoxSize: number; path: string } {
	const { size, modules } = generateQrMatrix(text);
	const parts: string[] = [];
	for (let r = 0; r < size; r++) {
		for (let c = 0; c < size; c++) {
			if (modules[r][c]) {
				parts.push(`M${c + quietZone},${r + quietZone}h1v1h-1z`);
			}
		}
	}
	return {
		viewBoxSize: size + quietZone * 2,
		path: parts.join("")
	};
}
