import { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import {
	Check,
	Clipboard,
	ClipboardPaste,
	Copy,
	FileText,
	Image as ImageIcon,
	Languages,
	Link2,
	Pin,
	PinOff,
	ScanText,
	Search,
	Share2,
	ShieldCheck,
	Trash2,
	X
} from "lucide-react";
import { useI18n } from "../i18n";
import { qrToSvgPaths } from "../utils/qrCode";
import "./ClipboardNotchPanel.css";

export interface ClipboardItem {
	id: string;
	kind: "text" | "link" | "image";
	text: string;
	preview: string;
	image_path: string | null;
	image_data_url: string | null;
	pinned: boolean;
	created_at: number;
	hash: string;
}

type FilterMode = "all" | "pinned" | "link" | "image";

interface ClipboardNotchPanelProps {
	onSendToAiText: (text: string) => void;
	onSendToAiImage: (path: string) => void;
	onPinChange: (pinned: boolean) => void;
}

export function ClipboardNotchPanel({
	onSendToAiText,
	onSendToAiImage,
	onPinChange
}: ClipboardNotchPanelProps) {
	const { t, dir } = useI18n();
	const cb = t.clipboardPanel;

	const [items, setItems] = useState<ClipboardItem[]>([]);
	const [filter, setFilter] = useState<FilterMode>("all");
	const [query, setQuery] = useState("");
	const [pastedId, setPastedId] = useState<string | null>(null);
	const [translatingId, setTranslatingId] = useState<string | null>(null);
	const [ocrBusyId, setOcrBusyId] = useState<string | null>(null);
	const [ocrDoneId, setOcrDoneId] = useState<string | null>(null);
	const [sharingId, setSharingId] = useState<string | null>(null);
	const [shareResult, setShareResult] = useState<{
		url: string;
		provider: string;
		is_live_tunnel: boolean;
		expires_label: string;
	} | null>(null);
	const [shareError, setShareError] = useState<string | null>(null);
	const [shareCopied, setShareCopied] = useState(false);

	const shareQrSvg = useMemo(
		() => (shareResult ? qrToSvgPaths(shareResult.url, 3) : null),
		[shareResult]
	);

	useEffect(() => {
		let cancelled = false;
		let unlisten: (() => void) | undefined;

		invoke<ClipboardItem[]>("clipboard_get_history")
			.then((list) => {
				if (!cancelled) setItems(list);
			})
			.catch(() => {});

		listen<ClipboardItem[]>("clipboard-history-updated", (ev) => {
			if (!cancelled) setItems(ev.payload);
		})
			.then((fn) => {
				if (cancelled) fn();
				else unlisten = fn;
			})
			.catch(() => {});

		return () => {
			cancelled = true;
			unlisten?.();
			onPinChange(false);
			void invoke("set_notch_keyboard_focus", { focused: false }).catch(() => {});
		};
	}, [onPinChange]);

	const filteredItems = useMemo(() => {
		const q = query.trim().toLowerCase();
		return items.filter((item) => {
			if (filter === "pinned" && !item.pinned) return false;
			if (filter === "link" && item.kind !== "link") return false;
			if (filter === "image" && item.kind !== "image") return false;
			if (q) {
				const haystack = `${item.text} ${item.preview}`.toLowerCase();
				if (!haystack.includes(q)) return false;
			}
			return true;
		});
	}, [items, filter, query]);

	const handleFocusSearch = () => {
		onPinChange(true);
		void invoke("set_notch_keyboard_focus", { focused: true }).catch(() => {});
	};

	const handleBlurSearch = () => {
		onPinChange(false);
		void invoke("set_notch_keyboard_focus", { focused: false }).catch(() => {});
	};

	const handlePaste = useCallback(async (item: ClipboardItem) => {
		try {
			await invoke("clipboard_paste_item", { id: item.id, plainText: true });
			setPastedId(item.id);
			window.setTimeout(() => {
				setPastedId((prev) => (prev === item.id ? null : prev));
			}, 1200);
		} catch (e) {
			console.error("Clipboard paste failed:", e);
		}
	}, []);

	const handleTranslate = useCallback(async (item: ClipboardItem) => {
		setTranslatingId(item.id);
		try {
			await invoke("clipboard_translate_item", { id: item.id });
		} catch (e) {
			console.error("Clipboard translate failed:", e);
		} finally {
			window.setTimeout(() => {
				setTranslatingId((prev) => (prev === item.id ? null : prev));
			}, 700);
		}
	}, []);

	const handleOcrImage = useCallback(
		async (item: ClipboardItem) => {
			if (!item.image_path || ocrBusyId) return;
			setOcrBusyId(item.id);
			setShareError(null);
			try {
				const text = await invoke<string>("context_ocr_image", { path: item.image_path });
				await writeText(text);
				setOcrDoneId(item.id);
				window.setTimeout(() => {
					setOcrDoneId((prev) => (prev === item.id ? null : prev));
				}, 1600);
			} catch {
				setShareError(cb.extractTextEmpty);
			} finally {
				setOcrBusyId(null);
			}
		},
		[ocrBusyId, cb.extractTextEmpty]
	);

	const handleSendAi = useCallback(
		(item: ClipboardItem) => {
			if (item.kind === "image" && item.image_path) {
				onSendToAiImage(item.image_path);
			} else if (item.text) {
				onSendToAiText(item.text);
			}
		},
		[onSendToAiImage, onSendToAiText]
	);

	const handleTogglePin = useCallback(async (id: string) => {
		const next = await invoke<ClipboardItem[]>("clipboard_toggle_pin", { id }).catch(() => null);
		if (next) setItems(next);
	}, []);

	const handleDelete = useCallback(async (id: string) => {
		const next = await invoke<ClipboardItem[]>("clipboard_delete_item", { id }).catch(() => null);
		if (next) setItems(next);
	}, []);

	const handleClear = useCallback(async () => {
		const next = await invoke<ClipboardItem[]>("clipboard_clear_history").catch(() => null);
		if (next) setItems(next);
	}, []);

	const handleShareOnline = useCallback(
		async (item: ClipboardItem) => {
			if (sharingId) return;
			setSharingId(item.id);
			setShareError(null);
			try {
				const payload =
					item.kind === "image" && item.image_path
						? [{ path: item.image_path, name: "clipboard-image.png", text: null }]
						: [{ path: null, name: "clipboard-snippet.txt", text: item.text }];
				const res = await invoke<{
					url: string;
					provider: string;
					is_live_tunnel: boolean;
					expires_label: string;
				}>("online_share_items", {
					input: { items: payload }
				});
				setShareResult(res);
				const autoCopy = localStorage.getItem("zenith-share-auto-copy") !== "false";
				if (autoCopy) {
					void writeText(res.url);
					setShareCopied(true);
					window.setTimeout(() => setShareCopied(false), 1600);
				}
			} catch (e) {
				setShareError(typeof e === "string" ? e : cb.shareError);
			} finally {
				setSharingId(null);
			}
		},
		[sharingId, cb.shareError]
	);

	const handleDismissShare = useCallback(async () => {
		const wasTunnel = shareResult?.is_live_tunnel;
		setShareResult(null);
		setShareError(null);
		setShareCopied(false);
		if (wasTunnel) {
			await invoke("online_share_stop_tunnel").catch(() => {});
		}
	}, [shareResult]);

	const formatAge = (ts: number) => {
		const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
		if (diffSec < 60) return cb.justNow;
		const mins = Math.floor(diffSec / 60);
		if (mins < 60) return `${mins}m`;
		const hrs = Math.floor(mins / 60);
		if (hrs < 24) return `${hrs}h`;
		return `${Math.floor(hrs / 24)}d`;
	};

	const hasUnpinned = items.some((i) => !i.pinned);

	return (
		<div className="clipboard-panel" dir={dir} onClick={(e) => e.stopPropagation()}>
			<div className="clipboard-header">
				<div className="clipboard-title-row">
					<Clipboard size={14} />
					<span>{cb.title}</span>
					<span className="clipboard-shield" title={cb.passwordShieldTip}>
						<ShieldCheck size={12} />
					</span>
				</div>
				<div className="clipboard-search-wrap">
					<Search size={12} className="clipboard-search-icon" />
					<input
						type="text"
						className="clipboard-search-input"
						value={query}
						onChange={(e) => setQuery(e.target.value)}
						onFocus={handleFocusSearch}
						onBlur={handleBlurSearch}
						placeholder={cb.searchPlaceholder}
					/>
					{query && (
						<button
							type="button"
							className="clipboard-search-clear"
							onClick={() => setQuery("")}
							aria-label={cb.clearSearch}
						>
							<X size={11} />
						</button>
					)}
				</div>
				{hasUnpinned && (
					<button
						type="button"
						className="clipboard-clear-btn"
						onClick={handleClear}
						title={cb.clearUnpinned}
					>
						<Trash2 size={12} />
						<span>{cb.clear}</span>
					</button>
				)}
			</div>

			<div className="clipboard-filters">
				{(
					[
						{ id: "all", label: cb.filterAll },
						{ id: "pinned", label: cb.filterPinned },
						{ id: "link", label: cb.filterLinks },
						{ id: "image", label: cb.filterImages }
					] as const
				).map((tab) => (
					<button
						key={tab.id}
						type="button"
						className={`clipboard-filter-chip ${filter === tab.id ? "active" : ""}`}
						onClick={() => setFilter(tab.id)}
					>
						{tab.label}
					</button>
				))}
			</div>

			{shareError && !shareResult && (
				<div className="clipboard-share-error">
					<span>{shareError}</span>
					<button
						type="button"
						className="clipboard-share-close"
						onClick={() => setShareError(null)}
						aria-label={cb.delete}
					>
						<X size={11} />
					</button>
				</div>
			)}

			{shareResult && shareQrSvg && (
				<div className="clipboard-share-banner">
					<svg
						className="clipboard-share-qr"
						viewBox={`0 0 ${shareQrSvg.viewBoxSize} ${shareQrSvg.viewBoxSize}`}
						shapeRendering="crispEdges"
					>
						<rect
							width={shareQrSvg.viewBoxSize}
							height={shareQrSvg.viewBoxSize}
							fill="#ffffff"
						/>
						<path d={shareQrSvg.path} fill="#090b10" />
					</svg>
					<div className="clipboard-share-info">
						<div className="clipboard-share-meta">
							<span>{cb.shareReady}</span>
							<span className="clipboard-share-badge">
								{shareResult.expires_label === "live"
									? cb.shareLive
									: shareResult.expires_label}
							</span>
						</div>
						<div className="clipboard-share-url" title={shareResult.url}>
							{shareResult.url}
						</div>
					</div>
					<div className="clipboard-share-actions">
						<button
							type="button"
							className={`clipboard-act-btn ${shareCopied ? "is-done" : ""}`}
							onClick={() => {
								void writeText(shareResult.url);
								setShareCopied(true);
								window.setTimeout(() => setShareCopied(false), 1600);
							}}
							title={cb.copyShareUrl}
						>
							{shareCopied ? <Check size={12} /> : <Copy size={12} />}
						</button>
						<button
							type="button"
							className="clipboard-act-btn is-danger"
							onClick={() => void handleDismissShare()}
							title={shareResult.is_live_tunnel ? cb.stopShare : cb.closeShare}
						>
							<X size={12} />
						</button>
					</div>
				</div>
			)}

			<div className="clipboard-list">
				{filteredItems.length === 0 ? (
					<div className="clipboard-empty">
						<Clipboard size={22} className="clipboard-empty-icon" />
						<div className="clipboard-empty-title">{cb.emptyTitle}</div>
						<div className="clipboard-empty-desc">{cb.emptyDesc}</div>
					</div>
				) : (
					filteredItems.map((item) => {
						const KindIcon =
							item.kind === "link"
								? Link2
								: item.kind === "image"
									? ImageIcon
									: FileText;
						return (
							<div
								key={item.id}
								className={`clipboard-item ${item.pinned ? "is-pinned" : ""}`}
							>
								<div className="clipboard-item-top">
									<div className="clipboard-item-meta">
										<KindIcon size={12} />
										<span>{formatAge(item.created_at)}</span>
										{item.kind === "image" && item.preview && (
											<span className="clipboard-item-dims">{item.preview}</span>
										)}
										{item.pinned && <span className="clipboard-pin-tag">{cb.pinnedTag}</span>}
									</div>

									<div className="clipboard-item-actions" onClick={(e) => e.stopPropagation()}>
									<button
										type="button"
										className={`clipboard-act-btn ${pastedId === item.id ? "is-done" : ""}`}
										onClick={() => void handlePaste(item)}
										title={cb.pastePlain}
									>
										{pastedId === item.id ? <Check size={12} /> : <ClipboardPaste size={12} />}
									</button>
									{item.kind !== "image" && (
										<button
											type="button"
											className={`clipboard-act-btn ${translatingId === item.id ? "is-done" : ""}`}
											onClick={() => void handleTranslate(item)}
											title={cb.translate}
										>
											<Languages size={12} />
										</button>
									)}
									{item.kind === "image" && item.image_path && (
										<button
											type="button"
											className={`clipboard-act-btn ${ocrDoneId === item.id ? "is-done" : ""}`}
											disabled={ocrBusyId === item.id}
											onClick={() => void handleOcrImage(item)}
											title={cb.extractText}
										>
											{ocrDoneId === item.id ? <Check size={12} /> : <ScanText size={12} />}
										</button>
									)}
									<button
										type="button"
										className="clipboard-act-btn"
										onClick={() => handleSendAi(item)}
										title={cb.sendToAi}
									>
										<span className="clipboard-ai-label">Ai</span>
									</button>
									<button
										type="button"
										className={`clipboard-act-btn ${sharingId === item.id ? "is-done" : ""}`}
										disabled={Boolean(sharingId)}
										onClick={() => void handleShareOnline(item)}
										title={cb.shareOnline}
									>
										<Share2 size={12} />
									</button>
									<button
										type="button"
										className={`clipboard-act-btn ${item.pinned ? "is-active" : ""}`}
										onClick={() => void handleTogglePin(item.id)}
										title={item.pinned ? cb.unpin : cb.pin}
									>
										{item.pinned ? <PinOff size={12} /> : <Pin size={12} />}
									</button>
									<button
										type="button"
										className="clipboard-act-btn is-danger"
										onClick={() => void handleDelete(item.id)}
										title={cb.delete}
									>
										<X size={12} />
									</button>
								</div>
								</div>

								<div className="clipboard-item-body" onClick={() => void handlePaste(item)}>
									{item.kind === "image" && item.image_data_url ? (
										<img
											src={item.image_data_url}
											alt={item.preview}
											className="clipboard-item-image"
											draggable={false}
										/>
									) : (
										<div className="clipboard-item-preview" dir={dir}>
											{item.preview || item.text}
										</div>
									)}
								</div>
							</div>
						);
					})
				)}
			</div>
		</div>
	);
}
