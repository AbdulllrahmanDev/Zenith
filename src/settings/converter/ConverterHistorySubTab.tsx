import {
	AlertCircle,
	Download,
	ExternalLink,
	FolderOpen,
	FolderSync,
	Loader2,
	Pencil,
	Plus,
	Save,
	Trash2,
	Upload,
	X
} from "lucide-react";
import { ZenithSelect } from "../../components/ZenithSelect";
import { DEFAULT_PRESET_CATALOG, detectInputCategory } from "../../converter/formats";
import type {
	ConverterPresetConfig,
	ConverterState,
	DonutSides,
	RecentConversion,
	TargetOption,
	WatchRule,
	WatchRuleStatus
} from "../../converter/types";
import { useI18n } from "../../i18n";
import {
	cleanErrorMessage,
	extractBaseName,
	formatConverterTimestamp,
	iconForCategory,
	type DropJobState,
	type PendingDropInstall
} from "./converterHelpers";

export interface ConverterHistorySubTabProps {
	converterState: ConverterState;
	stateError: string | null;
	historyError: string | null;
	clearingHistory: boolean;
	queuedFiles: string[];
	setQueuedFiles: React.Dispatch<React.SetStateAction<string[]>>;
	isDropOver: boolean;
	setIsDropOver: React.Dispatch<React.SetStateAction<boolean>>;
	dropJob: DropJobState | null;
	setDropJob: React.Dispatch<React.SetStateAction<DropJobState | null>>;
	pendingDropInstall: PendingDropInstall | null;
	setPendingDropInstall: React.Dispatch<React.SetStateAction<PendingDropInstall | null>>;
	dropZoneDonutSides: DonutSides | null;
	presetsById: Map<string, ConverterPresetConfig>;
	watchStatuses: Record<string, WatchRuleStatus>;
	watchSaving: boolean;
	watchError: string | null;
	setWatchError: React.Dispatch<React.SetStateAction<string | null>>;
	watchEditorOpen: boolean;
	setWatchEditorOpen: React.Dispatch<React.SetStateAction<boolean>>;
	setWatchEditingId: React.Dispatch<React.SetStateAction<string | null>>;
	watchDraft: WatchRule;
	setWatchDraft: React.Dispatch<React.SetStateAction<WatchRule>>;
	watchTargetMode: "preset" | "custom";
	setWatchTargetMode: React.Dispatch<React.SetStateAction<"preset" | "custom">>;
	watchCustomFormat: string;
	setWatchCustomFormat: React.Dispatch<React.SetStateAction<string>>;
	watchTargetGroups: {
		savedOptions: {
			id: string;
			label: string;
			targetFormat: string;
			isBuiltInOverride: boolean;
		}[];
		builtInOptions: {
			id: string;
			label: string;
			targetFormat: string;
		}[];
	};
	onBrowseDropZoneFiles: () => void;
	onDropTargetClick: (option: TargetOption) => void;
	onConfirmDropInstall: () => void;
	onCancelActiveDropJob: () => void;
	onCancelDropJob: () => void;
	onOpenOutput: (path: string, revealInFolder: boolean) => void;
	onClearHistory: () => void;
	onOpenNewWatchForm: () => void;
	onEditWatchRule: (rule: WatchRule) => void;
	onBrowseWatchFolder: (field: "folder" | "output_folder") => void;
	onSaveWatchDraft: () => void;
	onToggleWatchRule: (ruleId: string) => void;
	onDeleteWatchRule: (ruleId: string) => void;
}

export function ConverterHistorySubTab({
	converterState,
	stateError,
	historyError,
	clearingHistory,
	queuedFiles,
	setQueuedFiles,
	isDropOver,
	setIsDropOver,
	dropJob,
	setDropJob,
	pendingDropInstall,
	setPendingDropInstall,
	dropZoneDonutSides,
	presetsById,
	watchStatuses,
	watchSaving,
	watchError,
	setWatchError,
	watchEditorOpen,
	setWatchEditorOpen,
	setWatchEditingId,
	watchDraft,
	setWatchDraft,
	watchTargetMode,
	setWatchTargetMode,
	watchCustomFormat,
	setWatchCustomFormat,
	watchTargetGroups,
	onBrowseDropZoneFiles,
	onDropTargetClick,
	onConfirmDropInstall,
	onCancelActiveDropJob,
	onCancelDropJob,
	onOpenOutput,
	onClearHistory,
	onOpenNewWatchForm,
	onEditWatchRule,
	onBrowseWatchFolder,
	onSaveWatchDraft,
	onToggleWatchRule,
	onDeleteWatchRule
}: ConverterHistorySubTabProps) {
	const { t, dir } = useI18n();
	const c = t.converter;

	const dropPct = Math.max(0, Math.min(100, Math.round((dropJob?.fraction ?? 0) * 100)));
	const pendingPackName = pendingDropInstall?.engineId
		? c.packs.catalog[pendingDropInstall.engineId]?.name ?? pendingDropInstall.engineId
		: null;

	const renderRecentRow = (item: RecentConversion) => {
		const cat = detectInputCategory(item.source_ext || item.output_format);
		const Icon = iconForCategory(cat);
		const normalizedStatus = item.status.toLowerCase();
		const statusLabel =
			normalizedStatus === "skipped"
				? c.history.statusSkipped
				: normalizedStatus === "failed"
					? c.history.statusFailed
					: c.history.statusDone;
		const statusClass =
			normalizedStatus === "skipped"
				? "is-skipped"
				: normalizedStatus === "failed"
					? "is-failed"
					: "is-done";
		const srcLabel = (item.source_ext || "FILE").toUpperCase();
		const outLabel = (item.output_format || "FILE").toUpperCase();
		const canOpen = Boolean(item.output_path) && normalizedStatus !== "failed";
		const revealPath = item.output_path || item.source_path;

		return (
			<div key={item.id} className="zn-recent-item">
				<div className="zn-recent-main">
					<div className="zn-recent-thumb">
						{item.thumbnail_data_url ? (
							<img src={item.thumbnail_data_url} alt="" />
						) : (
							<Icon size={16} strokeWidth={1.7} />
						)}
					</div>
					<div className="zn-recent-info">
						<div className="zn-recent-name" title={item.source_path}>
							{item.source_name}
						</div>
						<div className="zn-recent-meta">
							<span className="zn-recent-flow-badge" dir="ltr">
								{srcLabel} → {outLabel}
							</span>
							<span className={`zn-recent-status ${statusClass}`}>{statusLabel}</span>
							<span>{formatConverterTimestamp(item.timestamp_ms, c.history)}</span>
						</div>
					</div>
				</div>

				<div className="zn-recent-actions">
					{canOpen && (
						<button
							type="button"
							className="settings-btn"
							onClick={() => onOpenOutput(item.output_path, false)}
							title={c.history.openFile}
						>
							<ExternalLink size={11} />
							<span>{c.history.openFile}</span>
						</button>
					)}
					{revealPath && (
						<button
							type="button"
							className="settings-btn"
							onClick={() => onOpenOutput(revealPath, true)}
							title={c.history.revealInFolder}
						>
							<FolderOpen size={11} />
							<span>{c.history.revealInFolder}</span>
						</button>
					)}
				</div>
			</div>
		);
	};

	return (
		<div key="history" className="zn-converter-panel">
			{/* Interactive Settings Drop Zone */}
			<div className="zn-converter-section-card">
				<div className="zn-converter-section-head">
					<div className="zn-converter-section-title-col">
						<div className="zn-converter-section-title">
							<span>{c.dropZone.groupLabel}</span>
						</div>
					</div>
					<div className="zn-converter-section-actions">
						<button
							type="button"
							className="settings-btn"
							onClick={onBrowseDropZoneFiles}
						>
							<FolderOpen size={12} />
							<span>{c.dropZone.browseFiles}</span>
						</button>
						{queuedFiles.length > 0 && (
							<button
								type="button"
								className="settings-btn"
								onClick={() => {
									onCancelActiveDropJob();
									setQueuedFiles([]);
									setPendingDropInstall(null);
									setDropJob(null);
								}}
							>
								<span>{c.dropZone.clearFiles}</span>
							</button>
						)}
					</div>
				</div>

				<div
					className={`zn-dropzone-area ${isDropOver ? "is-dragover" : ""}`}
					onDragOver={(e) => {
						e.preventDefault();
						if (!isDropOver) setIsDropOver(true);
					}}
					onDragLeave={() => setIsDropOver(false)}
					onDrop={(e) => {
						e.preventDefault();
						setIsDropOver(false);
						const files = Array.from(e.dataTransfer?.files ?? []);
						const paths = files
							.map((f) => (f as File & { path?: string }).path)
							.filter((p): p is string => Boolean(p && p.trim()));
						if (paths.length > 0) {
							setQueuedFiles((prev) => {
								const merged = [...prev];
								for (const p of paths) {
									if (!merged.includes(p)) merged.push(p);
								}
								return merged;
							});
							setPendingDropInstall(null);
						}
					}}
				>
					<div className="zn-dropzone-icon">
						<Upload size={16} strokeWidth={1.8} />
					</div>
					<div className="zn-dropzone-title">
						{isDropOver ? c.dropZone.activeTitle : c.dropZone.title}
					</div>
					<div className="zn-dropzone-desc">{c.dropZone.desc}</div>
				</div>

				{queuedFiles.length > 0 && dropZoneDonutSides && (
					<div className="zn-dropzone-queued">
						<div className="zn-dropzone-files-bar">
							<span className="zn-conv-slice-count-pill">
								{c.dropZone.queuedFiles(queuedFiles.length)} ·{" "}
								{c.donut.categories[dropZoneDonutSides.detectedCategory] ??
									dropZoneDonutSides.detectedCategory}
							</span>
						</div>

						<div className="zn-dropzone-chips">
							{queuedFiles.map((filePath) => (
								<span key={filePath} className="zn-dropzone-file-chip" title={filePath}>
									<span className="zn-dropzone-file-name">{extractBaseName(filePath)}</span>
									<button
										type="button"
										className="zn-dropzone-chip-x"
										onClick={() => {
											if (dropJob?.status === "converting") {
												onCancelActiveDropJob();
												setDropJob(null);
											}
											setPendingDropInstall(null);
											setQueuedFiles((prev) => prev.filter((p) => p !== filePath));
										}}
										aria-label={c.donutEditor.removeSlice}
									>
										<X size={11} />
									</button>
								</span>
							))}
						</div>

						{dropZoneDonutSides.primary.length > 0 && (
							<div className="zn-dropzone-targets-group">
								<div className="zn-dropzone-targets-label">{c.dropZone.primaryTargets}</div>
								<div className="zn-dropzone-pills">
									{dropZoneDonutSides.primary.map((opt, idx) => (
										<button
											key={`dz-p-${opt.presetId ?? opt.format}-${idx}`}
											type="button"
											className="zn-target-pill-btn"
											disabled={dropJob?.status === "converting"}
											onClick={() => onDropTargetClick(opt)}
										>
											<span>{opt.label}</span>
											{opt.requiredEngine && (
												<span className="zn-target-pill-engine">
													+{opt.requiredEngine}
												</span>
											)}
										</button>
									))}
								</div>
							</div>
						)}

						{dropZoneDonutSides.secondary.length > 0 && (
							<div className="zn-dropzone-targets-group">
								<div className="zn-dropzone-targets-label">{c.dropZone.secondaryTargets}</div>
								<div className="zn-dropzone-pills">
									{dropZoneDonutSides.secondary.map((opt, idx) => (
										<button
											key={`dz-s-${opt.presetId ?? opt.format}-${idx}`}
											type="button"
											className="zn-target-pill-btn"
											disabled={dropJob?.status === "converting"}
											onClick={() => onDropTargetClick(opt)}
										>
											<span>{opt.label}</span>
											{opt.requiredEngine && (
												<span className="zn-target-pill-engine">
													+{opt.requiredEngine}
												</span>
											)}
										</button>
									))}
								</div>
							</div>
						)}
					</div>
				)}

				{pendingDropInstall && (
					<div className="zn-dropzone-job-box">
						<div className="zn-dropzone-job-top">
							<span>
								{pendingPackName
									? c.dropZone.requiresPackNotice(pendingPackName)
									: c.dropZone.requiresCoreNotice}
							</span>
							<button
								type="button"
								className="zn-icon-action-btn"
								disabled={pendingDropInstall.installing}
								onClick={() => setPendingDropInstall(null)}
								aria-label={t.common.cancel}
							>
								<X size={12} />
							</button>
						</div>
						{pendingDropInstall.error && (
							<div className="zn-converter-error-banner" role="alert">
								<AlertCircle size={13} />
								<span>{pendingDropInstall.error}</span>
							</div>
						)}
						<div className="zn-dropzone-done-actions">
							<button
								type="button"
								className="settings-btn zn-converter-primary-btn"
								disabled={
									pendingDropInstall.installing ||
									Boolean(
										pendingDropInstall.enginePack &&
											!pendingDropInstall.enginePack.downloadable
									)
								}
								onClick={onConfirmDropInstall}
							>
								{pendingDropInstall.installing ? (
									<Loader2 size={12} className="zn-spin" />
								) : (
									<Download size={12} />
								)}
								<span>
									{pendingPackName
										? c.dropZone.installPackAction(pendingPackName)
										: c.dropZone.setupCoreAction}
								</span>
							</button>
						</div>
					</div>
				)}

				{dropJob && (
					<div className="zn-dropzone-job-box">
						<div className="zn-dropzone-job-top">
							<span>
								{dropJob.status === "converting"
									? `${c.dropZone.converting} (${dropJob.targetLabel}) · ${dropPct}%`
									: dropJob.status === "done"
										? `${c.dropZone.doneTitle} · ${dropJob.targetLabel}`
										: dropJob.status === "cancelled"
											? c.donut.cancelledTitle
											: c.donut.failedTitle}
							</span>
							{dropJob.status === "converting" ? (
								<button
									type="button"
									className="settings-btn"
									onClick={onCancelDropJob}
								>
									<X size={11} />
									<span>{c.dropZone.cancel}</span>
								</button>
							) : (
								<button
									type="button"
									className="zn-icon-action-btn"
									onClick={() => setDropJob(null)}
									aria-label={c.donut.dismiss}
								>
									<X size={12} />
								</button>
							)}
						</div>

						{dropJob.status === "converting" && (
							<div className="zn-converter-progress-track">
								<div
									className="zn-converter-progress-fill"
									style={{ width: `${Math.max(dropPct, 6)}%` }}
								/>
							</div>
						)}

						{dropJob.status === "error" && dropJob.error && (
							<div className="zn-converter-error-banner" role="alert">
								<AlertCircle size={13} />
								<span>{dropJob.error}</span>
							</div>
						)}

						{dropJob.status === "done" && dropJob.outputs.length > 0 && (
							<div className="zn-dropzone-done-actions">
								<button
									type="button"
									className="settings-btn"
									onClick={() => onOpenOutput(dropJob.outputs[0], false)}
								>
									<ExternalLink size={11} />
									<span>{c.dropZone.openOutput}</span>
								</button>
								<button
									type="button"
									className="settings-btn"
									onClick={() => onOpenOutput(dropJob.outputs[0], true)}
								>
									<FolderOpen size={11} />
									<span>{c.dropZone.showInFolder}</span>
								</button>
							</div>
						)}
					</div>
				)}
			</div>

			{/* Watch Folders */}
			<div className="zn-converter-section-card">
				<div className="zn-converter-section-head">
					<div className="zn-converter-section-title-col">
						<div className="zn-converter-section-title">
							<FolderSync size={15} strokeWidth={1.8} />
							<span>{c.history.watchTitle}</span>
							<span className="zn-conv-slice-count-pill">
								{converterState.watch_rules.length}
							</span>
						</div>
						<div className="zn-converter-section-desc">{c.history.watchDesc}</div>
					</div>
					<div className="zn-converter-section-actions">
						<button
							type="button"
							className="settings-btn zn-converter-primary-btn"
							disabled={watchSaving}
							onClick={onOpenNewWatchForm}
						>
							<Plus size={12} />
							<span>{c.history.watchAdd}</span>
						</button>
					</div>
				</div>

				{watchError && (
					<div className="zn-converter-error-banner" role="alert">
						<AlertCircle size={13} />
						<span>{watchError}</span>
					</div>
				)}

				{watchEditorOpen && (
					<div className="zn-watch-editor-card">
						<div className="zn-preset-form-grid">
							<div className="zn-preset-field full-span">
								<label className="zn-preset-field-label" htmlFor="zn-watch-folder-input">
									{c.history.watchFolderLabel}
								</label>
								<div className="zn-converter-folder-control">
									<input
										id="zn-watch-folder-input"
										type="text"
										dir="ltr"
										className="settings-text-input zn-watch-path-input"
										value={watchDraft.folder}
										placeholder={c.history.watchFolderPlaceholder}
										onChange={(e) =>
											setWatchDraft((prev) => ({
												...prev,
												folder: e.target.value
											}))
										}
									/>
									<button
										type="button"
										className="settings-btn"
										onClick={() => onBrowseWatchFolder("folder")}
									>
										{t.common.browseDots}
									</button>
								</div>
							</div>

							<div className="zn-preset-field">
								<span className="zn-preset-field-label">
									{c.history.watchTargetLabel}
								</span>
								<ZenithSelect
									className="settings-select"
									value={
										watchTargetMode === "custom"
											? "__custom__"
											: watchDraft.preset_id || "to-pdf"
									}
									onChange={(e) => {
										const val = e.target.value;
										if (val === "__custom__") {
											setWatchTargetMode("custom");
											setWatchCustomFormat((prev) =>
												prev ||
												(watchDraft.target_format !== "*"
													? watchDraft.target_format
													: "webp")
											);
										} else {
											setWatchTargetMode("preset");
											const savedMatch = watchTargetGroups.savedOptions.find(
												(o) => o.id === val
											);
											const builtInMatch = watchTargetGroups.builtInOptions.find(
												(o) => o.id === val
											);
											setWatchDraft((prev) => ({
												...prev,
												preset_id: val,
												target_format:
													savedMatch?.targetFormat ??
													builtInMatch?.targetFormat ??
													prev.target_format
											}));
										}
									}}
								>
									{watchTargetGroups.savedOptions.length > 0 && (
										<optgroup label={c.history.watchPresetGroupSaved}>
											{watchTargetGroups.savedOptions.map((opt) => (
												<option key={`w-s-${opt.id}`} value={opt.id}>
													{opt.label}
												</option>
											))}
										</optgroup>
									)}
									<optgroup label={c.history.watchPresetGroupBuiltIn}>
										{watchTargetGroups.builtInOptions.map((opt) => (
											<option key={`w-b-${opt.id}`} value={opt.id}>
												{opt.label}
											</option>
										))}
									</optgroup>
									<option value="__custom__">
										{c.history.watchTargetCustomOption}
									</option>
								</ZenithSelect>
							</div>

							{watchTargetMode === "custom" ? (
								<div className="zn-preset-field">
									<label
										className="zn-preset-field-label"
										htmlFor="zn-watch-custom-fmt"
									>
										{c.presets.targetFormatLabel}
									</label>
									<input
										id="zn-watch-custom-fmt"
										type="text"
										dir="ltr"
										className="settings-text-input"
										value={watchCustomFormat}
										placeholder={c.history.watchCustomFormatPlaceholder}
										onChange={(e) => setWatchCustomFormat(e.target.value)}
									/>
								</div>
							) : (
								<div className="zn-preset-field">
									<label
										className="zn-preset-field-label"
										htmlFor="zn-watch-out-input"
									>
										{c.history.watchOutputLabel}
									</label>
									<div className="zn-converter-folder-control">
										<input
											id="zn-watch-out-input"
											type="text"
											dir="ltr"
											className="settings-text-input zn-watch-path-input"
											value={watchDraft.output_folder}
											placeholder={c.history.watchOutputPlaceholder}
											onChange={(e) =>
												setWatchDraft((prev) => ({
													...prev,
													output_folder: e.target.value
												}))
											}
										/>
										<button
											type="button"
											className="settings-btn"
											onClick={() => onBrowseWatchFolder("output_folder")}
										>
											{t.common.browseDots}
										</button>
									</div>
								</div>
							)}

							{watchTargetMode === "custom" && (
								<div className="zn-preset-field full-span">
									<label
										className="zn-preset-field-label"
										htmlFor="zn-watch-out-input-custom"
									>
										{c.history.watchOutputLabel}
									</label>
									<div className="zn-converter-folder-control">
										<input
											id="zn-watch-out-input-custom"
											type="text"
											dir="ltr"
											className="settings-text-input zn-watch-path-input"
											value={watchDraft.output_folder}
											placeholder={c.history.watchOutputPlaceholder}
											onChange={(e) =>
												setWatchDraft((prev) => ({
													...prev,
													output_folder: e.target.value
												}))
											}
										/>
										<button
											type="button"
											className="settings-btn"
											onClick={() => onBrowseWatchFolder("output_folder")}
										>
											{t.common.browseDots}
										</button>
									</div>
								</div>
							)}

							<div className="zn-preset-field full-span">
								<div className="zn-preset-toggles">
									<div className="zn-preset-toggle-row">
										<span className="zn-preset-toggle-title">
											{c.history.watchRecursive}
										</span>
										<label className="toggle-switch">
											<input
												type="checkbox"
												checked={watchDraft.recursive}
												onChange={(e) =>
													setWatchDraft((prev) => ({
														...prev,
														recursive: e.target.checked
													}))
												}
											/>
											<span className="slider" />
										</label>
									</div>
									<div className="zn-preset-toggle-row">
										<span className="zn-preset-toggle-title">
											{c.history.watchMoveOriginals}
										</span>
										<label className="toggle-switch">
											<input
												type="checkbox"
												checked={watchDraft.move_originals}
												onChange={(e) =>
													setWatchDraft((prev) => ({
														...prev,
														move_originals: e.target.checked
													}))
												}
											/>
											<span className="slider" />
										</label>
									</div>
									<div className="zn-preset-toggle-row">
										<span className="zn-preset-toggle-title">
											{c.history.watchKeepDates}
										</span>
										<label className="toggle-switch">
											<input
												type="checkbox"
												checked={watchDraft.keep_dates}
												onChange={(e) =>
													setWatchDraft((prev) => ({
														...prev,
														keep_dates: e.target.checked
													}))
												}
											/>
											<span className="slider" />
										</label>
									</div>
									<div className="zn-preset-toggle-row">
										<span className="zn-preset-toggle-title">
											{c.history.watchEnabledLabel}
										</span>
										<label className="toggle-switch">
											<input
												type="checkbox"
												checked={watchDraft.enabled}
												onChange={(e) =>
													setWatchDraft((prev) => ({
														...prev,
														enabled: e.target.checked
													}))
												}
											/>
											<span className="slider" />
										</label>
									</div>
								</div>
							</div>
						</div>

						<div className="zn-preset-footer">
							<div />
							<div className="zn-preset-footer-group">
								<button
									type="button"
									className="settings-btn"
									disabled={watchSaving}
									onClick={() => {
										setWatchEditorOpen(false);
										setWatchEditingId(null);
										setWatchError(null);
									}}
								>
									<span>{c.history.watchCancel}</span>
								</button>
								<button
									type="button"
									className="settings-btn zn-converter-primary-btn"
									disabled={watchSaving}
									onClick={onSaveWatchDraft}
								>
									{watchSaving ? (
										<Loader2 size={12} className="zn-spin" />
									) : (
										<Save size={12} />
									)}
									<span>{c.history.watchSave}</span>
								</button>
							</div>
						</div>
					</div>
				)}

				{converterState.watch_rules.length === 0 && !watchEditorOpen ? (
					<div className="zn-recent-empty">
						<div className="zn-converter-empty-title">{c.history.watchEmptyTitle}</div>
						<div className="zn-converter-empty-desc">{c.history.watchEmptyDesc}</div>
					</div>
				) : (
					<div className="zn-watch-list">
						{converterState.watch_rules.map((rule) => {
							const st = watchStatuses[rule.id];
							const isRunning = Boolean(st?.running);
							const convertedCount = st?.converted_count ?? 0;
							const targetBadge = rule.preset_id
								? presetsById.get(rule.preset_id)?.name ||
									DEFAULT_PRESET_CATALOG[rule.preset_id]?.label ||
									(rule.target_format
										? rule.target_format.toUpperCase()
										: rule.preset_id)
								: rule.target_format.toUpperCase();

							return (
								<div key={rule.id} className="zn-watch-rule-item">
									<div className="zn-watch-rule-top">
										<div className="zn-watch-rule-info">
											<div className="zn-watch-rule-title-row">
												<span className="zn-watch-rule-folder-name" title={rule.folder}>
													{extractBaseName(rule.folder)}
												</span>
												<span
													className={`zn-watch-status-badge ${
														isRunning ? "is-running" : "is-stopped"
													}`}
												>
													<span className="zn-watch-status-dot" />
													<span>
														{isRunning
															? c.history.watchStatusRunning
															: c.history.watchStatusStopped}
													</span>
												</span>
												{(isRunning || convertedCount > 0) && (
													<span className="zn-conv-slice-count-pill">
														{c.history.watchConvertedCount(convertedCount)}
													</span>
												)}
											</div>
											<div className="zn-watch-rule-path" dir="ltr" title={rule.folder}>
												{rule.folder}
											</div>
										</div>

										<div className="zn-watch-rule-actions">
											<label className="toggle-switch">
												<input
													type="checkbox"
													checked={rule.enabled}
													disabled={watchSaving}
													onChange={() => onToggleWatchRule(rule.id)}
												/>
												<span className="slider" />
											</label>
											<button
												type="button"
												className="zn-icon-action-btn"
												disabled={watchSaving}
												onClick={() => onEditWatchRule(rule)}
												title={c.history.watchEdit}
												aria-label={c.history.watchEdit}
											>
												<Pencil size={12} />
											</button>
											<button
												type="button"
												className="zn-icon-action-btn zn-pack-remove-btn"
												disabled={watchSaving}
												onClick={() => onDeleteWatchRule(rule.id)}
												title={c.history.watchDelete}
												aria-label={c.history.watchDelete}
											>
												<Trash2 size={12} />
											</button>
										</div>
									</div>

									<div className="zn-watch-rule-tags">
										<span className="zn-recent-flow-badge" dir="ltr">
											→ {targetBadge}
										</span>
										<span
											className="zn-watch-rule-tag"
											dir={rule.output_folder ? "ltr" : dir}
										>
											{rule.output_folder || c.history.watchDefaultOutputTag}
										</span>
										{rule.recursive && (
											<span className="zn-watch-rule-tag">
												{c.history.watchRecursiveTag}
											</span>
										)}
										{rule.move_originals && (
											<span className="zn-watch-rule-tag">
												{c.history.watchMoveOriginalsTag}
											</span>
										)}
										{rule.keep_dates && (
											<span className="zn-watch-rule-tag">
												{c.history.watchKeepDatesTag}
											</span>
										)}
									</div>

									{st?.last_error && (
										<div className="zn-converter-error-banner" role="alert">
											<AlertCircle size={13} />
											<span>{cleanErrorMessage(st.last_error)}</span>
										</div>
									)}
								</div>
							);
						})}
					</div>
				)}
			</div>

			{/* Recent Conversions List */}
			<div className="zn-converter-section-card">
				<div className="zn-converter-section-head">
					<div className="zn-converter-section-title-col">
						<div className="zn-converter-section-title">
							<span>{c.history.recentGroupLabel}</span>
							<span className="zn-conv-slice-count-pill">{converterState.recent.length}</span>
						</div>
					</div>
					<div className="zn-converter-section-actions">
						<button
							type="button"
							className="settings-btn zn-pack-remove-btn"
							disabled={clearingHistory || converterState.recent.length === 0}
							onClick={onClearHistory}
						>
							<Trash2 size={12} />
							<span>{c.history.clearHistory}</span>
						</button>
					</div>
				</div>

				{(stateError || historyError) && (
					<div className="zn-converter-error-banner" role="alert">
						<AlertCircle size={13} />
						<span>{historyError || stateError}</span>
					</div>
				)}

				{converterState.recent.length === 0 ? (
					<div className="zn-recent-empty">
						<div className="zn-converter-empty-title">{c.history.emptyTitle}</div>
						<div className="zn-converter-empty-desc">{c.history.emptyDesc}</div>
					</div>
				) : (
					<div className="zn-recent-list">{converterState.recent.map(renderRecentRow)}</div>
				)}
			</div>
		</div>
	);
}
