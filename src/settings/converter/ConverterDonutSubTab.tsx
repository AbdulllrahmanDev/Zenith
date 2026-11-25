import { useRef, useState } from "react";
import {
	AlertCircle,
	ChevronDown,
	ChevronUp,
	GripVertical,
	Plus,
	RotateCcw,
	Save,
	Sliders,
	Trash2,
	X
} from "lucide-react";
import { ZenithSelect } from "../../components/ZenithSelect";
import {
	DEFAULT_PRESET_CATALOG,
	getCompatibleCatalogIdsForCategory
} from "../../converter/formats";
import type {
	ConflictPolicy,
	ConverterPresetConfig,
	ConverterState,
	FileCategory,
	IsoFilesystem,
	TargetOption,
	ToolbarProfileState
} from "../../converter/types";
import { useI18n } from "../../i18n";

export interface ConverterDonutSubTabProps {
	converterState: ConverterState;
	stateError: string | null;
	profileSaveStatus: "idle" | "saving" | "saved";
	mergedProfiles: ToolbarProfileState[];
	customizedProfileIds: Set<string>;
	activeProfile: ToolbarProfileState | undefined;
	selectedProfileId: string;
	setSelectedProfileId: (id: string) => void;
	addSliceSelection: { primary: string; secondary: string };
	extraPresets: Record<string, TargetOption> | undefined;
	selectedPresetId: string;
	isCreatingPreset: boolean;
	presetDraft: ConverterPresetConfig;
	setPresetDraft: React.Dispatch<React.SetStateAction<ConverterPresetConfig>>;
	presetSplitMode: "none" | "every" | "parts";
	setPresetSplitMode: React.Dispatch<React.SetStateAction<"none" | "every" | "parts">>;
	presetSplitInput: string;
	setPresetSplitInput: React.Dispatch<React.SetStateAction<string>>;
	presetError: string | null;
	presetSavedFlash: boolean;
	onMoveSlice: (face: "primary" | "secondary", fromIdx: number, toIdx: number) => void;
	onRemoveSlice: (face: "primary" | "secondary", index: number) => void;
	onAddSlice: (face: "primary" | "secondary", sliceIdOverride?: string) => void;
	onResetCategoryProfile: () => void;
	onResetAllProfiles: () => void;
	onSelectPresetForEdit: (id: string) => void;
	onNewPreset: () => void;
	onSavePreset: () => Promise<ConverterPresetConfig | null>;
	onDeleteOrResetPreset: () => Promise<void>;
	onAddPresetToFace: (face: "primary" | "secondary") => Promise<void>;
}

export function ConverterDonutSubTab({
	converterState,
	stateError,
	profileSaveStatus,
	mergedProfiles,
	customizedProfileIds,
	activeProfile,
	setSelectedProfileId,
	addSliceSelection,
	extraPresets,
	selectedPresetId,
	isCreatingPreset,
	presetDraft,
	setPresetDraft,
	presetSplitMode,
	setPresetSplitMode,
	presetSplitInput,
	setPresetSplitInput,
	presetError,
	presetSavedFlash,
	onMoveSlice,
	onRemoveSlice,
	onAddSlice,
	onResetCategoryProfile,
	onResetAllProfiles,
	onSelectPresetForEdit,
	onNewPreset,
	onSavePreset,
	onDeleteOrResetPreset,
	onAddPresetToFace
}: ConverterDonutSubTabProps) {
	const { t } = useI18n();
	const c = t.converter;

	const [dragSlice, setDragSlice] = useState<{
		face: "primary" | "secondary";
		index: number;
	} | null>(null);
	const [dragOverSlice, setDragOverSlice] = useState<{
		face: "primary" | "secondary";
		index: number;
	} | null>(null);
	const presetEditorRef = useRef<HTMLDivElement | null>(null);

	const handleJumpToPresetFromSlice = (id: string) => {
		onSelectPresetForEdit(id);
		presetEditorRef.current?.scrollIntoView({ behavior: "smooth", block: "nearest" });
	};

	const resolveCatalogEntry = (id: string): TargetOption | undefined =>
		extraPresets?.[id] ?? DEFAULT_PRESET_CATALOG[id];

	const renderFaceColumn = (face: "primary" | "secondary", ids: string[]) => {
		const faceTitle = face === "primary" ? c.donutEditor.face1Title : c.donutEditor.face2Title;
		const existingSet = new Set(ids);
		const activeCat = (activeProfile?.category as FileCategory) || "mixed";
		const compatibleIds = getCompatibleCatalogIdsForCategory(activeCat).filter(
			(id) => !existingSet.has(id)
		);
		const compatSet = new Set(compatibleIds);
		const customPresetEntries = converterState.presets.filter(
			(p) => !existingSet.has(p.id) && !(p.id in DEFAULT_PRESET_CATALOG)
		);
		const remainingCatalogIds = Object.keys(DEFAULT_PRESET_CATALOG).filter(
			(id) => !existingSet.has(id) && !compatSet.has(id)
		);

		return (
			<div className="zn-conv-slice-face-card">
				<div className="zn-conv-slice-face-header">
					<span className="zn-conv-slice-face-title">{faceTitle}</span>
					<span className="zn-conv-slice-count-pill">{ids.length}</span>
				</div>

				<div className="zn-conv-slice-list">
					{ids.length === 0 ? (
						<div className="zn-conv-slice-empty">{c.donutEditor.emptyFace}</div>
					) : (
						ids.map((sliceId, index) => {
							const opt = resolveCatalogEntry(sliceId);
							const fmtBadge =
								opt && opt.format !== "*" && opt.format !== "*audio"
									? opt.format.toUpperCase()
									: sliceId;
							const isDragTarget =
								dragOverSlice?.face === face && dragOverSlice?.index === index;

							return (
								<div
									key={`${face}-${sliceId}-${index}`}
									className={`zn-conv-slice-row ${isDragTarget ? "is-drag-target" : ""}`}
									draggable
									onDragStart={(e) => {
										e.dataTransfer.effectAllowed = "move";
										e.dataTransfer.setData("text/plain", String(index));
										setDragSlice({ face, index });
									}}
									onDragOver={(e) => {
										if (dragSlice && dragSlice.face === face) {
											e.preventDefault();
											if (
												dragOverSlice?.index !== index ||
												dragOverSlice?.face !== face
											) {
												setDragOverSlice({ face, index });
											}
										}
									}}
									onDrop={(e) => {
										e.preventDefault();
										if (dragSlice && dragSlice.face === face) {
											onMoveSlice(face, dragSlice.index, index);
										}
										setDragSlice(null);
										setDragOverSlice(null);
									}}
									onDragEnd={() => {
										setDragSlice(null);
										setDragOverSlice(null);
									}}
								>
									<span className="zn-conv-slice-drag-grip" aria-hidden>
										<GripVertical size={12} />
									</span>
									<div className="zn-conv-slice-info">
										<span className="zn-conv-slice-label">{opt?.label ?? sliceId}</span>
										<span className="zn-conv-slice-fmt">{fmtBadge}</span>
										{opt?.requiredEngine && (
											<span className="zn-conv-slice-engine">+{opt.requiredEngine}</span>
										)}
									</div>
									<div className="zn-conv-slice-row-actions">
										<button
											type="button"
											className="zn-icon-action-btn"
											disabled={index === 0}
											onClick={() => onMoveSlice(face, index, index - 1)}
											title={c.donutEditor.moveUp}
											aria-label={c.donutEditor.moveUp}
										>
											<ChevronUp size={12} />
										</button>
										<button
											type="button"
											className="zn-icon-action-btn"
											disabled={index === ids.length - 1}
											onClick={() => onMoveSlice(face, index, index + 1)}
											title={c.donutEditor.moveDown}
											aria-label={c.donutEditor.moveDown}
										>
											<ChevronDown size={12} />
										</button>
										<button
											type="button"
											className="zn-icon-action-btn"
											onClick={() => handleJumpToPresetFromSlice(sliceId)}
											title={c.donutEditor.editPreset}
											aria-label={c.donutEditor.editPreset}
										>
											<Sliders size={11} />
										</button>
										<button
											type="button"
											className="zn-icon-action-btn danger"
											onClick={() => onRemoveSlice(face, index)}
											title={c.donutEditor.removeSlice}
											aria-label={c.donutEditor.removeSlice}
										>
											<X size={12} />
										</button>
									</div>
								</div>
							);
						})
					)}
				</div>

				<div className="zn-conv-slice-add-row">
					<ZenithSelect
						className="settings-select zn-conv-slice-add-select"
						value={addSliceSelection[face]}
						onChange={(e) => {
							const val = e.target.value;
							if (val) {
								onAddSlice(face, val);
							}
						}}
						aria-label={c.donutEditor.addSlicePlaceholder}
					>
						<option value="" disabled>
							{c.donutEditor.addSlicePlaceholder}
						</option>
						{customPresetEntries.length > 0 && (
							<option value={`__hdr_custom_${face}`} disabled>
								— {c.donutEditor.customPresetsGroup} —
							</option>
						)}
						{customPresetEntries.map((p) => (
							<option key={p.id} value={p.id}>
								{p.name || p.id} ({p.target_format.toUpperCase()})
							</option>
						))}
						{compatibleIds.length > 0 && (
							<option value={`__hdr_compat_${face}`} disabled>
								— {c.donutEditor.compatibleGroup} —
							</option>
						)}
						{compatibleIds.map((id) => {
							const opt = resolveCatalogEntry(id);
							return (
								<option key={id} value={id}>
									{opt?.label ?? id}
								</option>
							);
						})}
						{remainingCatalogIds.length > 0 && (
							<option value={`__hdr_all_${face}`} disabled>
								— {c.donutEditor.allCatalogGroup} —
							</option>
						)}
						{remainingCatalogIds.map((id) => {
							const opt = resolveCatalogEntry(id);
							return (
								<option key={id} value={id}>
									{opt?.label ?? id}
								</option>
							);
						})}
					</ZenithSelect>
				</div>
			</div>
		);
	};

	const isBuiltInPreset = Boolean(DEFAULT_PRESET_CATALOG[presetDraft.id]);
	const isSavedInState = converterState.presets.some((p) => p.id === presetDraft.id);
	const isIsoTarget = presetDraft.target_format.trim().toLowerCase() === "iso";
	const builtInIds = Object.keys(DEFAULT_PRESET_CATALOG);

	return (
		<div key="donut" className="zn-converter-panel">
			{stateError && (
				<div className="zn-converter-error-banner" role="alert">
					<AlertCircle size={13} />
					<span>{stateError}</span>
				</div>
			)}

			{/* Donut Slice Layout Editor */}
			<div className="zn-converter-section-card">
				<div className="zn-converter-section-head">
					<div className="zn-converter-section-title-col">
						<div className="zn-converter-section-title">
							<span>{c.donutEditor.profilesLabel}</span>
							{profileSaveStatus === "saving" && (
								<span className="zn-conv-slice-count-pill">{c.donutEditor.saving}</span>
							)}
							{profileSaveStatus === "saved" && (
								<span className="zn-converter-save-pill">{c.donutEditor.saved}</span>
							)}
						</div>
						<div className="zn-converter-section-desc">{c.donutEditor.profilesDesc}</div>
					</div>

					<div className="zn-converter-section-actions">
						<button
							type="button"
							className="settings-btn"
							onClick={onResetCategoryProfile}
							disabled={!activeProfile || !customizedProfileIds.has(activeProfile.id)}
						>
							<RotateCcw size={11} />
							<span>{c.donutEditor.resetCategory}</span>
						</button>
						<button
							type="button"
							className="settings-btn"
							onClick={onResetAllProfiles}
							disabled={customizedProfileIds.size === 0}
						>
							<span>{c.donutEditor.resetAll}</span>
						</button>
					</div>
				</div>

				<div className="zn-converter-category-pills">
					{mergedProfiles.map((profile) => {
						const label = c.donut.categories[profile.category] ?? profile.label;
						const isActive = profile.id === activeProfile?.id;
						const isEdited = customizedProfileIds.has(profile.id);
						return (
							<button
								key={profile.id}
								type="button"
								className={`zn-conv-cat-pill ${isActive ? "active" : ""}`}
								onClick={() => setSelectedProfileId(profile.id)}
							>
								<span>{label}</span>
								{isEdited && (
									<span
										className="zn-conv-cat-dot"
										title={c.donutEditor.customizedBadge}
										aria-label={c.donutEditor.customizedBadge}
									/>
								)}
							</button>
						);
					})}
				</div>

				{activeProfile && (
					<div className="zn-conv-slice-faces-grid">
						{renderFaceColumn("primary", activeProfile.primary_ids)}
						{renderFaceColumn("secondary", activeProfile.secondary_ids)}
					</div>
				)}
			</div>

			{/* Preset & CLI Options Editor */}
			<div ref={presetEditorRef} className="zn-converter-section-card">
				<div className="zn-converter-section-head">
					<div className="zn-converter-section-title-col">
						<div className="zn-converter-section-title">
							<span>{c.presets.groupLabel}</span>
							<span className={`zn-preset-kind-badge ${!isBuiltInPreset ? "is-custom" : ""}`}>
								{isBuiltInPreset ? c.presets.builtInTag : c.presets.customTag}
							</span>
							{presetSavedFlash && (
								<span className="zn-converter-save-pill">{c.donutEditor.saved}</span>
							)}
						</div>
						<div className="zn-converter-section-desc">{c.presets.groupDesc}</div>
					</div>

					<div className="zn-converter-section-actions">
						<button type="button" className="settings-btn" onClick={onNewPreset}>
							<Plus size={12} />
							<span>{c.presets.newPreset}</span>
						</button>
					</div>
				</div>

				<div className="zn-preset-toolbar">
					<ZenithSelect
						className="settings-select zn-preset-select"
						value={isCreatingPreset ? "__creating__" : selectedPresetId}
						onChange={(e) => {
							if (e.target.value !== "__creating__") {
								onSelectPresetForEdit(e.target.value);
							}
						}}
						aria-label={c.presets.selectLabel}
					>
						{isCreatingPreset && (
							<option value="__creating__">
								{presetDraft.name.trim() || c.presets.newPreset}
							</option>
						)}
						{converterState.presets.length > 0 && (
							<option value="__hdr_saved_presets" disabled>
								— {c.presets.customGroup} —
							</option>
						)}
						{converterState.presets.map((p) => (
							<option key={`saved-${p.id}`} value={p.id}>
								{p.name} ({p.target_format.toUpperCase()})
							</option>
						))}
						<option value="__hdr_builtin_presets" disabled>
							— {c.presets.builtInGroup} —
						</option>
						{builtInIds
							.filter((id) => !converterState.presets.some((sp) => sp.id === id))
							.map((id) => {
								const opt = DEFAULT_PRESET_CATALOG[id];
								return (
									<option key={`bi-${id}`} value={id}>
										{opt.label} ({opt.format.toUpperCase()})
									</option>
								);
							})}
					</ZenithSelect>
				</div>

				<div className="zn-preset-form-grid">
					<div className="zn-preset-field">
						<label className="zn-preset-field-label" htmlFor="zn-preset-name">
							{c.presets.nameLabel}
						</label>
						<input
							id="zn-preset-name"
							type="text"
							className="settings-text-input"
							value={presetDraft.name}
							placeholder={c.presets.namePlaceholder}
							onChange={(e) =>
								setPresetDraft((prev) => ({ ...prev, name: e.target.value }))
							}
						/>
					</div>

					<div className="zn-preset-field">
						<label className="zn-preset-field-label" htmlFor="zn-preset-format">
							{c.presets.targetFormatLabel}
						</label>
						<input
							id="zn-preset-format"
							type="text"
							className="settings-text-input"
							dir="ltr"
							disabled={isBuiltInPreset}
							value={presetDraft.target_format}
							placeholder={c.presets.targetFormatPlaceholder}
							onChange={(e) =>
								setPresetDraft((prev) => ({ ...prev, target_format: e.target.value }))
							}
						/>
					</div>

					<div className="zn-preset-field full-span">
						<div className="zn-preset-field-label-row">
							<span className="zn-preset-field-label">{c.presets.qualityLabel}</span>
							<label className="zn-preset-inline-check">
								<input
									type="checkbox"
									checked={presetDraft.quality !== null && presetDraft.quality !== undefined}
									onChange={(e) =>
										setPresetDraft((prev) => ({
											...prev,
											quality: e.target.checked ? prev.quality ?? 85 : null
										}))
									}
								/>
								<span>
									{presetDraft.quality !== null && presetDraft.quality !== undefined
										? c.presets.qualityUseCustom
										: c.presets.qualityDefault}
								</span>
							</label>
						</div>
						{presetDraft.quality !== null && presetDraft.quality !== undefined && (
							<div className="zn-preset-quality-row">
								<input
									type="range"
									min={1}
									max={100}
									className="settings-slider zn-preset-quality-slider"
									value={presetDraft.quality}
									onChange={(e) =>
										setPresetDraft((prev) => ({
											...prev,
											quality: Number(e.target.value)
										}))
									}
								/>
								<span className="zn-preset-quality-val">{presetDraft.quality}</span>
							</div>
						)}
					</div>

					<div className="zn-preset-field">
						<label className="zn-preset-field-label" htmlFor="zn-preset-pages">
							{c.presets.pagesLabel}
						</label>
						<input
							id="zn-preset-pages"
							type="text"
							className="settings-text-input"
							dir="ltr"
							value={presetDraft.pages ?? ""}
							placeholder={c.presets.pagesPlaceholder}
							onChange={(e) =>
								setPresetDraft((prev) => ({
									...prev,
									pages: e.target.value || null
								}))
							}
						/>
					</div>

					<div className="zn-preset-field">
						<span className="zn-preset-field-label">{c.presets.conflictLabel}</span>
						<ZenithSelect
							className="settings-select"
							value={(presetDraft.conflict as ConflictPolicy) || "rename"}
							onChange={(e) =>
								setPresetDraft((prev) => ({
									...prev,
									conflict: e.target.value as ConflictPolicy
								}))
							}
						>
							<option value="rename">{c.presets.conflictRename}</option>
							<option value="overwrite">{c.presets.conflictOverwrite}</option>
							<option value="skip">{c.presets.conflictSkip}</option>
						</ZenithSelect>
					</div>

					<div className="zn-preset-field">
						<span className="zn-preset-field-label">{c.presets.splitModeLabel}</span>
						<ZenithSelect
							className="settings-select"
							value={presetSplitMode}
							onChange={(e) => {
								const next = e.target.value as "none" | "every" | "parts";
								setPresetSplitMode(next);
								if (next === "every") {
									const val = presetDraft.split_every || 5;
									setPresetSplitInput(String(val));
									setPresetDraft((prev) => ({
										...prev,
										split_every: val,
										split_parts: null
									}));
								} else if (next === "parts") {
									const val = presetDraft.split_parts || 2;
									setPresetSplitInput(String(val));
									setPresetDraft((prev) => ({
										...prev,
										split_every: null,
										split_parts: val
									}));
								} else {
									setPresetDraft((prev) => ({
										...prev,
										split_every: null,
										split_parts: null
									}));
								}
							}}
						>
							<option value="none">{c.presets.splitNone}</option>
							<option value="every">{c.presets.splitEvery}</option>
							<option value="parts">{c.presets.splitParts}</option>
						</ZenithSelect>
					</div>

					{presetSplitMode !== "none" && (
						<div className="zn-preset-field">
							<label className="zn-preset-field-label" htmlFor="zn-preset-split-val">
								{presetSplitMode === "every"
									? c.presets.splitEveryLabel
									: c.presets.splitPartsLabel}
							</label>
							<input
								id="zn-preset-split-val"
								type="number"
								min={presetSplitMode === "every" ? 1 : 2}
								max={9999}
								className="settings-text-input"
								dir="ltr"
								value={presetSplitInput}
								onChange={(e) => {
									const raw = e.target.value;
									setPresetSplitInput(raw);
									const num = Number.parseInt(raw, 10);
									if (Number.isFinite(num)) {
										setPresetDraft((prev) =>
											presetSplitMode === "every"
												? { ...prev, split_every: Math.max(1, num), split_parts: null }
												: { ...prev, split_parts: Math.max(2, num), split_every: null }
										);
									}
								}}
							/>
						</div>
					)}

					{isIsoTarget && (
						<>
							<div className="zn-preset-field">
								<span className="zn-preset-field-label">{c.presets.isoFsLabel}</span>
								<ZenithSelect
									className="settings-select"
									value={(presetDraft.iso_filesystem as IsoFilesystem) || ""}
									onChange={(e) =>
										setPresetDraft((prev) => ({
											...prev,
											iso_filesystem: e.target.value || null
										}))
									}
								>
									<option value="">{c.presets.isoFsDefault}</option>
									<option value="joliet">{c.presets.isoFsJoliet}</option>
									<option value="udf201">{c.presets.isoFsUdf}</option>
								</ZenithSelect>
							</div>

							<div className="zn-preset-field">
								<label className="zn-preset-field-label" htmlFor="zn-preset-iso-label">
									{c.presets.isoLabelField}
								</label>
								<input
									id="zn-preset-iso-label"
									type="text"
									className="settings-text-input"
									dir="ltr"
									value={presetDraft.iso_label ?? ""}
									placeholder={c.presets.isoLabelPlaceholder}
									onChange={(e) =>
										setPresetDraft((prev) => ({
											...prev,
											iso_label: e.target.value || null
										}))
									}
								/>
							</div>
						</>
					)}

					<div className="zn-preset-field full-span">
						<div className="zn-preset-toggles">
							<div className="zn-preset-toggle-row">
								<div className="zn-preset-toggle-info">
									<span className="zn-preset-toggle-title">{c.presets.keepDatesLabel}</span>
									<span className="zn-preset-toggle-desc">{c.presets.keepDatesDesc}</span>
								</div>
								<label className="toggle-switch">
									<input
										type="checkbox"
										checked={Boolean(presetDraft.keep_dates)}
										onChange={(e) =>
											setPresetDraft((prev) => ({
												...prev,
												keep_dates: e.target.checked
											}))
										}
									/>
									<span className="slider" />
								</label>
							</div>

							<div className="zn-preset-toggle-row">
								<div className="zn-preset-toggle-info">
									<span className="zn-preset-toggle-title">{c.presets.zipLabel}</span>
									<span className="zn-preset-toggle-desc">{c.presets.zipDesc}</span>
								</div>
								<label className="toggle-switch">
									<input
										type="checkbox"
										checked={Boolean(presetDraft.zip)}
										onChange={(e) =>
											setPresetDraft((prev) => ({
												...prev,
												zip: e.target.checked
											}))
										}
									/>
									<span className="slider" />
								</label>
							</div>
						</div>
					</div>
				</div>

				{presetError && (
					<div className="zn-converter-error-banner" role="alert">
						<AlertCircle size={13} />
						<span>{presetError}</span>
					</div>
				)}

				<div className="zn-preset-footer">
					<div className="zn-preset-footer-group">
						{activeProfile && (
							<>
								<button
									type="button"
									className="settings-btn"
									onClick={() => void onAddPresetToFace("primary")}
								>
									<span>{c.presets.addToFace1}</span>
								</button>
								<button
									type="button"
									className="settings-btn"
									onClick={() => void onAddPresetToFace("secondary")}
								>
									<span>{c.presets.addToFace2}</span>
								</button>
							</>
						)}
					</div>

					<div className="zn-preset-footer-group">
						{isSavedInState && (
							<button
								type="button"
								className="settings-btn zn-pack-remove-btn"
								onClick={() => void onDeleteOrResetPreset()}
							>
								<Trash2 size={12} />
								<span>
									{isBuiltInPreset ? c.presets.resetOverride : c.presets.deletePreset}
								</span>
							</button>
						)}
						<button
							type="button"
							className="settings-btn zn-converter-primary-btn"
							onClick={() => void onSavePreset()}
						>
							<Save size={12} />
							<span>{c.presets.savePreset}</span>
						</button>
					</div>
				</div>
			</div>
		</div>
	);
}
