import {
	Archive,
	ArrowRightLeft,
	BookOpen,
	Box,
	Braces,
	Compass,
	FileCode2,
	FileSpreadsheet,
	FileText,
	Film,
	Folder,
	Image,
	MapPin,
	Music,
	PenTool,
	Presentation,
	Subtitles,
	Type
} from "lucide-react";
import { DEFAULT_PRESET_CATALOG } from "../../converter/formats";
import type {
	ConverterPresetConfig,
	ConverterState,
	EnginePackInfo,
	FileCategory,
	TargetOption,
	WatchRule
} from "../../converter/types";

export {
	cleanErrorMessage,
	extractBaseName,
	formatPackSize,
	formatTransferAmount
} from "../../converter/donutHelpers";

export type ConverterTriggerKey = "ctrl" | "alt" | "shift" | "right-drag";
export type ConverterOutputMode = "next-to-source" | "folder";
export type ConverterSubTab = "general" | "donut" | "packs" | "history";

export interface DropJobState {
	jobId: string;
	targetLabel: string;
	status: "converting" | "done" | "error" | "cancelled";
	fraction: number;
	outputs: string[];
	error: string | null;
}

export interface PendingDropInstall {
	option: TargetOption;
	inputs: string[];
	needsCore: boolean;
	engineId: string | null;
	enginePack: EnginePackInfo | null;
	installing: boolean;
	error: string | null;
}

export interface ConverterProgressPayload {
	job_id: string;
	kind: string;
	source: string;
	fraction?: number;
}

export const EMPTY_CONVERTER_STATE: ConverterState = {
	profiles: [],
	presets: [],
	recent: [],
	watch_rules: []
};

export const WATCH_UNSUPPORTED_PRESET_IDS = new Set([
	"pdf-edit",
	"crop-video",
	"pdf-nup",
	"rotate",
	"flip",
	"extract",
	"zip-all",
	"merge-pdf",
	"merge-images",
	"merge-videos",
	"merge-audio",
	"translate"
]);

export function isWatchSupportedPresetId(id: string): boolean {
	return !id.startsWith("tool-") && !WATCH_UNSUPPORTED_PRESET_IDS.has(id);
}

export function createEmptyWatchDraft(): WatchRule {
	return {
		id: `watch-${Date.now()}`,
		folder: "",
		target_format: "pdf",
		preset_id: "to-pdf",
		output_folder: "",
		recursive: false,
		move_originals: false,
		keep_dates: false,
		enabled: true
	};
}

export function arraysEqual(a: string[], b: string[]): boolean {
	if (a.length !== b.length) return false;
	for (let i = 0; i < a.length; i++) {
		if (a[i] !== b[i]) return false;
	}
	return true;
}

export function iconForCategory(category: FileCategory) {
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
	return map[category] ?? ArrowRightLeft;
}

export function buildDraftForPresetId(
	id: string,
	savedPresets: ConverterPresetConfig[]
): ConverterPresetConfig {
	const existing = savedPresets.find((p) => p.id === id);
	if (existing) {
		return { ...existing };
	}
	const builtIn = DEFAULT_PRESET_CATALOG[id];
	if (builtIn) {
		return {
			id,
			name: builtIn.label,
			target_format: builtIn.format,
			quality: builtIn.quality ?? null,
			pages: null,
			split_every: null,
			split_parts: null,
			conflict: "rename",
			keep_dates: false,
			zip: false,
			iso_filesystem: null,
			iso_label: null
		};
	}
	return {
		id,
		name: "",
		target_format: "webp",
		quality: 85,
		pages: null,
		split_every: null,
		split_parts: null,
		conflict: "rename",
		keep_dates: false,
		zip: false,
		iso_filesystem: null,
		iso_label: null
	};
}

export function formatConverterTimestamp(
	timestampMs: number,
	historyCopy: {
		justNow: string;
		minutesAgo: (n: number) => string;
		hoursAgo: (n: number) => string;
		daysAgo: (n: number) => string;
	}
): string {
	if (!timestampMs) return "";
	const diffSec = Math.max(0, Math.floor((Date.now() - timestampMs) / 1000));
	if (diffSec < 60) return historyCopy.justNow;
	if (diffSec < 3600) return historyCopy.minutesAgo(Math.floor(diffSec / 60));
	if (diffSec < 86400) return historyCopy.hoursAgo(Math.floor(diffSec / 3600));
	if (diffSec < 7 * 86400) return historyCopy.daysAgo(Math.floor(diffSec / 86400));
	try {
		return new Date(timestampMs).toLocaleDateString();
	} catch {
		return "";
	}
}
