import {
	Archive,
	ArrowRightLeft,
	BookOpen,
	Box,
	Braces,
	Compass,
	Crop,
	FileCode2,
	FileSpreadsheet,
	FileText,
	Film,
	FlipHorizontal2,
	Folder,
	FolderArchive,
	FolderOpen,
	Image,
	Languages,
	Layers,
	MapPin,
	Minimize2,
	Music,
	PenTool,
	Presentation,
	RotateCw,
	ScanText,
	Scissors,
	ShieldOff,
	Sparkles,
	Subtitles,
	Type,
	Wand2
} from "lucide-react";
import { normalizeHoverColor } from "../radial/radialLayout";
import { sectorIndexForDelta } from "../radial/radialSectors";
import { EXTENSION_CATEGORY, extractExtension } from "./formats";
import type {
	CoreInstallProgressEvent,
	CropBox,
	DonutSides,
	EngineInstallProgressEvent,
	EnginePackInfo,
	FileCategory,
	TargetOption
} from "./types";

export type ConverterPhase = "idle" | "donut" | "checking" | "install" | "crop" | "progress";

export interface DonutOpenPayload {
	x: number;
	y: number;
	paths: string[];
	virtualNames?: string[];
	urls: string[];
	isBrowserDrag: boolean;
	fromCli?: boolean;
}

export interface DonutDropPayload {
	x: number;
	y: number;
	paths: string[];
	urls: string[];
	isBrowserDrag: boolean;
}

export interface ConverterProgressPayload {
	job_id: string;
	kind: string;
	source: string;
	fraction?: number;
	state?: string;
	outputs?: string[];
	error?: string;
	error_key?: string;
	missing_engine?: string;
}

export interface WheelSession {
	openX: number;
	openY: number;
	paths: string[];
	virtualNames: string[];
	urls: string[];
	isBrowserDrag: boolean;
	fromCli?: boolean;
	sides: DonutSides;
	side: 0 | 1;
	flipKey: number;
	notice?: string | null;
}

export interface CropBatch {
	option: TargetOption;
	inputs: string[];
	crop: CropBox;
}

export interface CropBatchGroupState {
	cropGroupId: string;
	allInputs: string[];
	totalInputs: number;
	completedInputs: number;
	accumulatedOutputs: string[];
	remainingBatches: CropBatch[];
	isLast: boolean;
}

export interface CropSessionState {
	option: TargetOption;
	inputs: string[];
	dropPoint: { x: number; y: number };
}

export interface InstallPromptState {
	option: TargetOption;
	inputs: string[];
	dropPoint: { x: number; y: number };
	crop?: CropBox | null;
	cropBatchGroup?: CropBatchGroupState;
	needsCore: boolean;
	engineId: string | null;
	enginePack: EnginePackInfo | null;
	installing: boolean;
	coreProgress: CoreInstallProgressEvent | null;
	engineProgress: EngineInstallProgressEvent | null;
	error: string | null;
}

export interface JobState {
	jobId: string;
	cropGroupId?: string;
	option: TargetOption;
	inputs: string[];
	dropPoint: { x: number; y: number };
	status: "checking" | "downloading" | "converting" | "done" | "error" | "cancelled";
	fraction: number;
	outputs: string[];
	error: string | null;
}

export const PROGRESS_RING_RADIUS = 15;
export const PROGRESS_RING_CIRCUMFERENCE = 2 * Math.PI * PROGRESS_RING_RADIUS;
export const INSTALL_CARD_WIDTH = 320;
export const INSTALL_CARD_HEIGHT_EST = 220;
export const PROGRESS_PILL_WIDTH_EST = 276;
export const PROGRESS_PILL_HEIGHT_EST = 64;

export function readZenithAccentHex(): { accent: string; isLight: boolean } {
	if (typeof document === "undefined") {
		return { accent: "#007AFF", isLight: false };
	}
	const root = document.documentElement;
	const isLight = root.classList.contains("light-mode");
	const raw = getComputedStyle(root).getPropertyValue("--zenith-accent").trim();
	if (!raw) return { accent: "#007AFF", isLight };

	if (/^#[0-9a-f]{6}$/i.test(raw)) {
		return { accent: normalizeHoverColor(raw), isLight };
	}
	if (/^#[0-9a-f]{3}$/i.test(raw)) {
		const expanded = `#${raw[1]}${raw[1]}${raw[2]}${raw[2]}${raw[3]}${raw[3]}`;
		return { accent: normalizeHoverColor(expanded), isLight };
	}
	const rgb = raw.match(/^rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)/i);
	if (rgb) {
		const toHex = (n: string) =>
			Math.max(0, Math.min(255, Number(n) || 0))
				.toString(16)
				.padStart(2, "0");
		return { accent: `#${toHex(rgb[1])}${toHex(rgb[2])}${toHex(rgb[3])}`.toUpperCase(), isLight };
	}
	return { accent: "#007AFF", isLight };
}

export function cleanErrorMessage(err: unknown): string {
	const raw = err instanceof Error ? err.message : String(err);
	return raw.replace(/^[A-Z0-9_]+:\s*/, "").trim() || raw;
}

export function formatPackSize(bytes: number): string {
	if (!Number.isFinite(bytes) || bytes <= 0) return "0 MB";
	if (bytes >= 1_000_000_000) {
		return `${(bytes / 1_000_000_000).toFixed(1)} GB`;
	}
	if (bytes >= 1_000_000) {
		return `${Math.max(1, Math.round(bytes / 1_000_000))} MB`;
	}
	return `${Math.max(1, Math.round(bytes / 1000))} KB`;
}

export function formatTransferAmount(bytes: number): string {
	if (!Number.isFinite(bytes) || bytes <= 0) return "0 KB";
	if (bytes >= 1_000_000_000) {
		return `${(bytes / 1_000_000_000).toFixed(2)} GB`;
	}
	if (bytes >= 100_000_000) {
		return `${(bytes / 1_000_000).toFixed(0)} MB`;
	}
	if (bytes >= 1_000_000) {
		return `${(bytes / 1_000_000).toFixed(1)} MB`;
	}
	return `${Math.max(0, Math.round(bytes / 1000))} KB`;
}

export function isBrowserAssetUrl(value: string): boolean {
	const trimmed = value.trim();
	return /^https?:\/\//i.test(trimmed) || /^data:image\//i.test(trimmed);
}

export function dataImageMimeToExt(raw: string): string {
	const m = raw.trim().match(/^data:(image\/[a-z0-9.+-]+)/i);
	const mime = m ? m[1].toLowerCase() : "image/png";
	switch (mime) {
		case "image/jpeg":
		case "image/jpg":
		case "image/pjpeg":
			return "jpg";
		case "image/webp":
			return "webp";
		case "image/gif":
			return "gif";
		case "image/bmp":
		case "image/x-ms-bmp":
			return "bmp";
		case "image/x-icon":
		case "image/vnd.microsoft.icon":
			return "ico";
		case "image/tiff":
			return "tiff";
		case "image/avif":
			return "avif";
		case "image/heic":
			return "heic";
		case "image/heif":
			return "heif";
		case "image/svg+xml":
			return "svg";
		default:
			return "png";
	}
}

export function formatBrowserFetchError(
	err: unknown,
	donutCopy: {
		invalidRemoteUrl: string;
		blockedFileType: string;
		downloadFailed: string;
	}
): string {
	const raw = err instanceof Error ? err.message : String(err);
	if (raw.startsWith("UNSAFE_URL:") || raw.startsWith("INVALID_URL:")) {
		return donutCopy.invalidRemoteUrl;
	}
	if (raw.startsWith("BLOCKED_FILE_TYPE:")) {
		return donutCopy.blockedFileType;
	}
	return cleanErrorMessage(raw) || donutCopy.downloadFailed;
}

export function extractBaseName(path: string): string {
	const trimmed = path.trim();
	if (/^data:image\//i.test(trimmed)) {
		return `image.${dataImageMimeToExt(trimmed)}`;
	}
	if (/^https?:\/\//i.test(trimmed)) {
		try {
			const parsed = new URL(trimmed);
			const seg = parsed.pathname
				.split("/")
				.filter((s) => s.length > 0)
				.pop();
			if (seg) {
				try {
					return decodeURIComponent(seg);
				} catch {
					return seg;
				}
			}
			return parsed.hostname || trimmed;
		} catch {
			// Fall through to path parsing below.
		}
	}
	const withoutQuery = trimmed.split(/[?#]/)[0];
	const clean =
		/^[A-Za-z]:[\\/]$/.test(withoutQuery) || withoutQuery === "/" || withoutQuery === "\\"
			? withoutQuery
			: withoutQuery.replace(/[\\/]+$/, "") || withoutQuery;
	const idx = Math.max(clean.lastIndexOf("/"), clean.lastIndexOf("\\"));
	const base = idx >= 0 ? clean.slice(idx + 1) : clean;
	return base || clean;
}

export function parentDirectory(path: string): string {
	const clean =
		/^[A-Za-z]:[\\/]$/.test(path) || path === "/" || path === "\\"
			? path
			: path.replace(/[\\/]+$/, "") || path;
	const idx = Math.max(clean.lastIndexOf("/"), clean.lastIndexOf("\\"));
	if (idx <= 0) return clean;
	if (idx === 2 && /^[A-Za-z]:/.test(clean)) return clean.slice(0, 3);
	return clean.slice(0, idx);
}

export function resolveMatchInputs(
	paths: string[],
	virtualNames: string[],
	urls: string[],
	isBrowserDrag = false
): string[] {
	if (paths.length > 0) return paths;
	if (urls.length === 0) {
		return virtualNames.filter((s) => s.trim().length > 0);
	}
	return urls
		.map((raw, idx) => {
			const trimmed = raw.trim();
			if (/^data:image\//i.test(trimmed)) {
				return `browser-image.${dataImageMimeToExt(trimmed)}`;
			}
			try {
				const parsed = new URL(trimmed);
				const pathname = parsed.pathname && parsed.pathname !== "/" ? parsed.pathname : "";
				const pathExt = pathname ? extractExtension(pathname) : "";
				if (pathExt && pathExt in EXTENSION_CATEGORY) {
					return pathname;
				}
				for (const paramKey of ["format", "fm", "ext", "type"]) {
					const paramVal = parsed.searchParams.get(paramKey)?.trim().toLowerCase();
					if (
						paramVal &&
						paramVal !== "html" &&
						paramVal !== "htm" &&
						paramVal in EXTENSION_CATEGORY
					) {
						return `browser-asset.${paramVal}`;
					}
				}
				const virtualFallback = virtualNames[idx]?.trim();
				const virtualExt = virtualFallback ? extractExtension(virtualFallback) : "";
				if (virtualExt && virtualExt in EXTENSION_CATEGORY) {
					return virtualFallback;
				}
				if (isBrowserDrag) {
					return "browser-image.png";
				}
				return pathname || trimmed.split(/[?#]/)[0];
			} catch {
				return trimmed.split(/[?#]/)[0];
			}
		})
		.filter((s) => s.trim().length > 0);
}

export function clampBoxPosition(
	point: { x: number; y: number },
	boxWidth: number,
	boxHeight: number,
	viewport: { width: number; height: number }
): { left: number; top: number } {
	const margin = 16;
	const maxLeft = Math.max(margin, viewport.width - boxWidth - margin);
	const maxTop = Math.max(margin, viewport.height - boxHeight - margin);
	const left = Math.round(Math.max(margin, Math.min(maxLeft, point.x - boxWidth / 2)));
	const top = Math.round(Math.max(margin, Math.min(maxTop, point.y - boxHeight / 2)));
	return { left, top };
}

export function computeAimAtPoint(
	point: { x: number; y: number } | null,
	slices: TargetOption[],
	center: { x: number; y: number },
	deadZoneRadius: number
): { isCenter: boolean; index: number | null } {
	if (!point) return { isCenter: true, index: null };
	const dx = point.x - center.x;
	const dy = point.y - center.y;
	if (dx * dx + dy * dy < deadZoneRadius * deadZoneRadius) {
		return { isCenter: true, index: null };
	}
	if (slices.length === 0) return { isCenter: false, index: null };
	return { isCenter: false, index: sectorIndexForDelta(dx, dy, slices.length) };
}

export function shortSliceBadge(option: TargetOption): string {
	switch (option.presetId) {
		case "tool-crop":
		case "crop-video":
		case "tool-pdf-crop":
			return "CROP";
		case "rotate":
		case "rotate-left":
		case "rotate-right":
		case "rotate-180":
		case "pdf-rotate-left":
		case "pdf-rotate-right":
			return "ROT";
		case "flip":
		case "flip-horizontal":
		case "flip-vertical":
			return "FLIP";
		case "remove-background":
			return "NO BG";
		case "tool-background":
			return "BG";
		case "trim-transparent":
			return "TRIM";
		case "half-size":
			return "50%";
		case "grayscale":
			return "GRAY";
		case "compress-image":
		case "compress-pdf":
		case "compress-video":
		case "compress-audio":
			return "MINI";
		case "merge-images":
		case "merge-pdf":
		case "merge-videos":
		case "merge-audio":
			return "MERGE";
		case "pdf-split":
			return "SPLIT";
		case "searchable-pdf":
			return "OCR";
		case "tool-upscale":
			return "AI 4×";
		case "tool-clip":
			return "CLIP";
		case "remove-metadata":
		case "tool-metadata":
			return "META";
		case "zip-all":
			return "1 ZIP";
		case "extract":
			return "UNZIP";
		case "same-audio":
		case "extract-audio":
			return "AUDIO";
		case "caption-video":
			return "AI SRT";
		case "translate":
			return "TRANS";
		case "pdf-long-image":
			return "LONG";
		default:
			break;
	}
	if (option.format === "*" || option.format === "*audio") {
		return option.label.slice(0, 6).toUpperCase();
	}
	if (option.label.length <= 7) {
		return option.label.toUpperCase();
	}
	return option.format.toUpperCase();
}

export function iconForOption(option: TargetOption) {
	switch (option.actionKind) {
		case "crop":
			return Crop;
		case "pack-zip":
			return FolderArchive;
		case "extract":
			return FolderOpen;
		case "same-audio":
			return Music;
		case "merge-pdf":
			return Layers;
		case "split-pdf":
			return Scissors;
		case "compress-pdf":
			return Minimize2;
		case "ocr":
			return ScanText;
		case "upscale":
			return Sparkles;
		default:
			break;
	}

	switch (option.presetId) {
		case "remove-background":
		case "tool-background":
			return Wand2;
		case "rotate":
		case "rotate-left":
		case "rotate-right":
		case "rotate-180":
		case "pdf-rotate-left":
		case "pdf-rotate-right":
			return RotateCw;
		case "flip":
		case "flip-horizontal":
		case "flip-vertical":
			return FlipHorizontal2;
		case "compress-image":
		case "compress-video":
		case "compress-audio":
			return Minimize2;
		case "tool-clip":
		case "crop-video":
		case "tool-pdf-crop":
			return Scissors;
		case "translate":
			return Languages;
		case "remove-metadata":
		case "tool-metadata":
			return ShieldOff;
		case "caption-video":
		case "extract-subtitles":
			return Subtitles;
		default:
			break;
	}

	const map: Record<FileCategory, typeof Image> = {
		image: Image,
		vector: PenTool,
		pdf: FileText,
		document: FileText,
		spreadsheet: FileSpreadsheet,
		presentation: Presentation,
		hwp: FileText,
		text: FileCode2,
		ebook: BookOpen,
		video: Film,
		audio: Music,
		subtitle: Subtitles,
		archive: Archive,
		cad: Compass,
		font: Type,
		data: Braces,
		model3d: Box,
		geospatial: MapPin,
		folder: Folder,
		mixed: ArrowRightLeft
	};
	return map[option.category] ?? ArrowRightLeft;
}

export function lightModeScrim(position: { x: number; y: number }, backdropRadius: number): string {
	const scrimRadius = Math.round(backdropRadius * 2);
	const peak = 0.24;
	const stops = [0, 0.25, 0.5, 0.75, 1]
		.map((t) => {
			const falloff = 1 - (3 * t * t - 2 * t * t * t);
			return `rgba(15, 23, 42, ${(peak * falloff).toFixed(3)}) ${Math.round(t * scrimRadius)}px`;
		})
		.join(", ");
	return `radial-gradient(circle at ${Math.round(position.x)}px ${Math.round(position.y)}px, ${stops})`;
}
