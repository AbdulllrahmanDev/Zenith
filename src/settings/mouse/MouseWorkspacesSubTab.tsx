import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
	AppWindow,
	Check,
	ChevronDown,
	ChevronUp,
	CornerUpLeft,
	Cpu,
	Edit3,
	FileText,
	FolderOpen,
	FolderPlus,
	Globe,
	Image as ImageIcon,
	Palette,
	Plus,
	RotateCcw,
	Search,
	Trash2,
	Upload,
	X
} from "lucide-react";
import { useI18n } from "../../i18n";
import { getRadialIcon, RADIAL_ICON_NAMES } from "../../radial/iconMap";
import { SmartIcon } from "../../radial/SmartIcon";
import {
	DEFAULT_WORKSPACES,
	SYSTEM_ACTION_PRESETS,
	type RadialItem,
	type RadialItemType,
	type RadialWheelConfig,
	type RadialWorkspace
} from "../../radial/types";
import { WheelPreview } from "../../radial/WheelPreview";
import {
	guessIconForName,
	QUICK_FOLDER_PRESETS,
	WEB_URL_PRESETS,
	WS_PRESET_ICONS,
	type AddSourceKind,
	type InstalledAppInfo
} from "./mousePresets";

export interface MouseWorkspacesSubTabProps {
	workspaces: RadialWorkspace[];
	selectedWsIndex: number;
	setSelectedWsIndex: (idx: number) => void;
	currentWs: RadialWorkspace;
	wheelConfig: Partial<RadialWheelConfig>;
	mouseAreaWedges: boolean;
	saveWorkspaces: (updated: RadialWorkspace[]) => void;
}

export function MouseWorkspacesSubTab({
	workspaces,
	selectedWsIndex,
	setSelectedWsIndex,
	currentWs,
	wheelConfig,
	mouseAreaWedges,
	saveWorkspaces
}: MouseWorkspacesSubTabProps) {
	const { t } = useI18n();
	const m = t.mouse;

	const [editingSubmenuId, setEditingSubmenuId] = useState<string | null>(null);
	const [renamingWs, setRenamingWs] = useState(false);
	const [wsNameDraft, setWsNameDraft] = useState("");

	const [showAddForm, setShowAddForm] = useState(false);
	const [addKind, setAddKind] = useState<AddSourceKind>("app");
	const [newItemLabel, setNewItemLabel] = useState("");
	const [newItemTarget, setNewItemTarget] = useState("");
	const [newItemType, setNewItemType] = useState<RadialItemType>("command");
	const [newItemIcon, setNewItemIcon] = useState("Sparkles");
	const [newItemCustomIconUrl, setNewItemCustomIconUrl] = useState("");
	const [editingItemId, setEditingItemId] = useState<string | null>(null);
	const customIconFileRef = useRef<HTMLInputElement | null>(null);
	const wsIconFileInputRef = useRef<HTMLInputElement | null>(null);
	const [showWsIconPicker, setShowWsIconPicker] = useState(false);
	const [showIconDropdown, setShowIconDropdown] = useState(false);
	const iconDropdownRef = useRef<HTMLDivElement | null>(null);

	const [installedApps, setInstalledApps] = useState<InstalledAppInfo[]>([]);
	const [appIcons, setAppIcons] = useState<Record<string, string>>({});
	const [loadingApps, setLoadingApps] = useState(false);
	const loadingAppsRef = useRef(false);
	const [appSearch, setAppSearch] = useState("");

	useEffect(() => {
		if (!showIconDropdown) return;
		const handleClickOutside = (e: MouseEvent) => {
			if (iconDropdownRef.current && !iconDropdownRef.current.contains(e.target as Node)) {
				setShowIconDropdown(false);
			}
		};
		window.addEventListener("mousedown", handleClickOutside);
		return () => window.removeEventListener("mousedown", handleClickOutside);
	}, [showIconDropdown]);

	useEffect(() => {
		if (!showAddForm || addKind !== "app" || installedApps.length > 0 || loadingAppsRef.current) return;
		let disposed = false;
		loadingAppsRef.current = true;
		setLoadingApps(true);
		invoke<InstalledAppInfo[]>("get_installed_apps")
			.then((apps) => {
				if (!disposed && Array.isArray(apps)) {
					const sorted = [...apps].sort((a, b) => a.name.localeCompare(b.name));
					setInstalledApps(sorted);
				}
			})
			.catch(() => {})
			.finally(() => {
				if (!disposed) {
					loadingAppsRef.current = false;
					setLoadingApps(false);
				}
			});
		return () => {
			disposed = true;
			loadingAppsRef.current = false;
			setLoadingApps(false);
		};
	}, [showAddForm, addKind, installedApps.length]);

	const filteredApps = useMemo(() => {
		const q = appSearch.trim().toLowerCase();
		if (!q) return installedApps.slice(0, 80);
		return installedApps.filter((a) => a.name.toLowerCase().includes(q)).slice(0, 80);
	}, [installedApps, appSearch]);

	useEffect(() => {
		if (filteredApps.length === 0) return;
		let active = true;
		const targets = filteredApps.filter((a) => !appIcons[a.path]);
		if (targets.length === 0) return;

		Promise.all(
			targets.map(async (app) => {
				try {
					const icon = await invoke<string | null>("get_app_icon", {
						path: app.path,
						name: app.name,
						hwnd: null
					});
					return [app.path, icon] as const;
				} catch {
					return [app.path, null] as const;
				}
			})
		).then((pairs) => {
			if (!active) return;
			const batch: Record<string, string> = {};
			for (const [path, icon] of pairs) {
				if (icon) batch[path] = icon;
			}
			if (Object.keys(batch).length > 0) {
				setAppIcons((prev) => ({ ...prev, ...batch }));
			}
		});

		return () => {
			active = false;
		};
	}, [filteredApps, appIcons]);

	const activeSubmenuItem = useMemo(() => {
		if (!editingSubmenuId) return null;
		return currentWs.items.find((it) => it.id === editingSubmenuId && it.type === "submenu") || null;
	}, [currentWs.items, editingSubmenuId]);

	const displayedItems = activeSubmenuItem ? activeSubmenuItem.children || [] : currentWs.items;

	const updateDisplayedItems = (updater: (items: RadialItem[]) => RadialItem[]) => {
		const updated = workspaces.map((ws, idx) => {
			if (idx !== selectedWsIndex) return ws;
			if (activeSubmenuItem) {
				return {
					...ws,
					items: ws.items.map((it) =>
						it.id === activeSubmenuItem.id
							? { ...it, children: updater(it.children || []) }
							: it
					)
				};
			}
			return {
				...ws,
				items: updater(ws.items)
			};
		});
		saveWorkspaces(updated);
	};

	const handleCustomIconFileSelect = (e: React.ChangeEvent<HTMLInputElement>) => {
		const file = e.target.files?.[0];
		if (!file) return;

		const reader = new FileReader();
		reader.onload = async () => {
			const dataUri = reader.result as string;
			try {
				const cacheKey = `radial_${Date.now()}_${file.name.replace(/[^a-zA-Z0-9_-]/g, "_")}`;
				const optimized = await invoke<string>("set_custom_icon", {
					cacheKey,
					iconData: dataUri
				});
				setNewItemCustomIconUrl(optimized);
			} catch {
				setNewItemCustomIconUrl(dataUri);
			}
		};
		reader.readAsDataURL(file);
		e.target.value = "";
	};

	const handleWsCustomIconFileSelect = (e: React.ChangeEvent<HTMLInputElement>) => {
		const file = e.target.files?.[0];
		if (!file) return;

		const reader = new FileReader();
		reader.onload = async () => {
			const dataUri = reader.result as string;
			try {
				const cacheKey = `ws_${Date.now()}_${file.name.replace(/[^a-zA-Z0-9_-]/g, "_")}`;
				const optimized = await invoke<string>("set_custom_icon", {
					cacheKey,
					iconData: dataUri
				});
				const updated = workspaces.map((ws, idx) =>
					idx === selectedWsIndex ? { ...ws, customIconUrl: optimized } : ws
				);
				saveWorkspaces(updated);
			} catch {
				const updated = workspaces.map((ws, idx) =>
					idx === selectedWsIndex ? { ...ws, customIconUrl: dataUri } : ws
				);
				saveWorkspaces(updated);
			}
		};
		reader.readAsDataURL(file);
		e.target.value = "";
	};

	const handleSelectWsIcon = (iconName: string) => {
		const updated = workspaces.map((ws, idx) =>
			idx === selectedWsIndex ? { ...ws, icon: iconName, customIconUrl: undefined } : ws
		);
		saveWorkspaces(updated);
	};

	const handleClearWsCustomIcon = () => {
		const updated = workspaces.map((ws, idx) =>
			idx === selectedWsIndex ? { ...ws, customIconUrl: undefined } : ws
		);
		saveWorkspaces(updated);
	};

	const handleDeleteItem = (itemId: string) => {
		updateDisplayedItems((items) => items.filter((it) => it.id !== itemId));
	};

	const handleMoveItem = (index: number, direction: -1 | 1) => {
		const targetIndex = index + direction;
		if (targetIndex < 0 || targetIndex >= displayedItems.length) return;
		updateDisplayedItems((items) => {
			const next = [...items];
			const [moved] = next.splice(index, 1);
			next.splice(targetIndex, 0, moved);
			return next;
		});
	};

	const openAddDrawer = (kind: AddSourceKind = "app") => {
		setEditingItemId(null);
		setAddKind(kind);
		setNewItemLabel("");
		setNewItemTarget("");
		setNewItemCustomIconUrl("");
		if (kind === "app") {
			setNewItemType("app");
			setNewItemIcon("AppWindow");
		} else if (kind === "system") {
			const first = SYSTEM_ACTION_PRESETS[0];
			const sysLabel = m.systemActions[first.target as keyof typeof m.systemActions] ?? first.label;
			setNewItemType("system");
			setNewItemLabel(sysLabel);
			setNewItemTarget(first.target);
			setNewItemIcon(first.icon);
		} else if (kind === "folder") {
			setNewItemType("folder");
			setNewItemIcon("Folder");
		} else if (kind === "url") {
			setNewItemType("url");
			setNewItemTarget("https://");
			setNewItemIcon("Globe");
		} else if (kind === "submenu") {
			setNewItemType("submenu");
			setNewItemTarget("submenu");
			setNewItemIcon("Layers");
		}
		setShowAddForm(true);
	};

	const openEditDrawer = (item: RadialItem) => {
		setEditingItemId(item.id);
		setNewItemLabel(item.label);
		setNewItemTarget(item.target || "");
		setNewItemType(item.type);
		setNewItemIcon(item.icon || "Sparkles");
		setNewItemCustomIconUrl(item.customIconUrl || "");
		if (item.type === "system") setAddKind("system");
		else if (item.type === "url") setAddKind("url");
		else if (item.type === "folder" || item.type === "file") setAddKind("folder");
		else if (item.type === "submenu") setAddKind("submenu");
		else setAddKind("app");
		setShowAddForm(true);
	};

	const handleSaveItem = () => {
		const label = newItemLabel.trim();
		const target = addKind === "submenu" ? "submenu" : newItemTarget.trim();
		if (!label || (!target && addKind !== "submenu")) return;

		if (editingItemId) {
			updateDisplayedItems((items) =>
				items.map((it) =>
					it.id === editingItemId
						? {
								...it,
								label,
								target,
								type: newItemType,
								icon: newItemIcon,
								customIconUrl: newItemCustomIconUrl.trim() || undefined,
								useNativeIcon:
									newItemType === "command" ||
									newItemType === "app" ||
									newItemType === "file" ||
									newItemType === "folder"
							}
						: it
				)
			);
		} else {
			const newItem: RadialItem = {
				id: `item_${Date.now()}`,
				label,
				target,
				type: newItemType,
				icon: newItemIcon,
				...(newItemCustomIconUrl.trim() ? { customIconUrl: newItemCustomIconUrl.trim() } : null),
				useNativeIcon:
					newItemType === "command" ||
					newItemType === "app" ||
					newItemType === "file" ||
					newItemType === "folder",
				...(newItemType === "submenu" ? { children: [] } : null)
			};
			updateDisplayedItems((items) => [...items, newItem]);
		}

		setNewItemLabel("");
		setNewItemTarget("");
		setNewItemCustomIconUrl("");
		setEditingItemId(null);
		setShowAddForm(false);
	};

	const handlePickInstalledApp = (app: InstalledAppInfo) => {
		setNewItemLabel(app.name);
		setNewItemTarget(app.path);
		setNewItemType("app");
		setNewItemIcon(guessIconForName(app.name));
	};

	const handleBrowseExecutable = async () => {
		try {
			const { open: openDialog } = await import("@tauri-apps/plugin-dialog");
			const selected = await openDialog({
				title: m.dialogSelectApp,
				directory: false,
				multiple: false,
				filters: [{ name: m.dialogApplicationsFilter, extensions: ["exe", "lnk", "bat", "cmd"] }]
			});
			if (typeof selected === "string") {
				const base = selected.split(/[\\/]/).pop() || selected;
				const cleanName = base.replace(/\.(exe|lnk|bat|cmd)$/i, "");
				setNewItemTarget(selected);
				if (!newItemLabel.trim()) setNewItemLabel(cleanName);
				setNewItemType("app");
				setNewItemIcon(guessIconForName(cleanName));
			}
		} catch {}
	};

	const handleBrowseFolderOrFile = async (directory: boolean) => {
		try {
			const { open: openDialog } = await import("@tauri-apps/plugin-dialog");
			const selected = await openDialog({
				title: directory ? m.dialogSelectFolder : m.dialogSelectFile,
				directory,
				multiple: false
			});
			if (typeof selected === "string") {
				const base = selected.split(/[\\/]/).filter(Boolean).pop() || selected;
				setNewItemTarget(selected);
				if (!newItemLabel.trim()) setNewItemLabel(base);
				setNewItemType(directory ? "folder" : "file");
				setNewItemIcon(directory ? "Folder" : "FileText");
			}
		} catch {}
	};

	const handleAddWorkspace = () => {
		const newWs: RadialWorkspace = {
			id: `ws_${Date.now()}`,
			name: m.newWorkspaceName(workspaces.length + 1),
			icon: "Layers",
			enabled: true,
			items: [
				{ id: `it_${Date.now()}_1`, label: m.demoItems.files, target: "explorer.exe", type: "command", icon: "Folder" },
				{ id: `it_${Date.now()}_2`, label: m.demoItems.browser, target: "https://google.com", type: "url", icon: "Globe" },
				{ id: `it_${Date.now()}_3`, label: m.demoItems.settings, target: "open_settings", type: "system", icon: "Settings" }
			]
		};
		const updated = [...workspaces, newWs];
		saveWorkspaces(updated);
		setSelectedWsIndex(updated.length - 1);
		setEditingSubmenuId(null);
	};

	const handleDeleteWorkspace = () => {
		if (workspaces.length <= 1) return;
		const updated = workspaces.filter((_, idx) => idx !== selectedWsIndex);
		saveWorkspaces(updated);
		setSelectedWsIndex(Math.max(0, selectedWsIndex - 1));
		setEditingSubmenuId(null);
	};

	const handleCommitRenameWs = () => {
		const trimmed = wsNameDraft.trim();
		setRenamingWs(false);
		if (!trimmed) return;
		const updated = workspaces.map((ws, idx) =>
			idx === selectedWsIndex ? { ...ws, name: trimmed } : ws
		);
		saveWorkspaces(updated);
	};

	const handleResetWorkspaces = () => {
		saveWorkspaces(DEFAULT_WORKSPACES);
		setSelectedWsIndex(0);
		setEditingSubmenuId(null);
	};

	return (
		<div className="setting-group">
			<div className="zn-ws-manager-top">
				<div className="zn-ws-pills-scroll">
					{workspaces.map((ws, idx) => {
						const WsIcon = getRadialIcon(ws.icon);
						return (
							<button
								key={ws.id || idx}
								type="button"
								className={`zn-ws-pill-btn ${selectedWsIndex === idx ? "active" : ""}`}
								onClick={() => {
									setSelectedWsIndex(idx);
									setEditingSubmenuId(null);
									setShowAddForm(false);
									localStorage.setItem("zenith-mouse-active-workspace", ws.id);
									invoke("save_setting", {
										key: "zenith-mouse-active-workspace",
										value: ws.id
									}).catch(() => {});
								}}
							>
								{ws.customIconUrl ? (
									<img
										src={ws.customIconUrl}
										alt=""
										style={{ width: 13, height: 13, objectFit: "contain", borderRadius: 2 }}
									/>
								) : (
									<WsIcon size={12} strokeWidth={1.9} />
								)}
								<span>{ws.name}</span>
								<span className="zn-ws-pill-count">{ws.items.length}</span>
							</button>
						);
					})}
					<button
						type="button"
						className="zn-ws-pill-add"
						onClick={handleAddWorkspace}
						title={m.addNewWorkspaceTitle}
					>
						<Plus size={12} />
						<span>{m.newWorkspaceBtn}</span>
					</button>
				</div>

				<div className="zn-ws-toolbar-right">
					<input
						type="file"
						ref={wsIconFileInputRef}
						accept="image/png,image/jpeg,image/webp,image/svg+xml,image/x-icon,.ico,.png,.jpg,.jpeg,.svg,.webp"
						style={{ display: "none" }}
						onChange={handleWsCustomIconFileSelect}
					/>
					<button
						type="button"
						className={`zn-icon-action-btn ${showWsIconPicker ? "active" : ""}`}
						onClick={() => setShowWsIconPicker((prev) => !prev)}
						title={m.changeWsIconTitle}
					>
						<Palette size={12} />
					</button>
					{renamingWs ? (
						<div style={{ display: "flex", gap: 4, alignItems: "center" }}>
							<input
								type="text"
								className="settings-text-input"
								value={wsNameDraft}
								onChange={(e) => setWsNameDraft(e.target.value)}
								onKeyDown={(e) => {
									if (e.key === "Enter") handleCommitRenameWs();
									if (e.key === "Escape") setRenamingWs(false);
								}}
								style={{ width: 110, padding: "3px 7px", fontSize: 11 }}
								autoFocus
							/>
							<button
								type="button"
								className="settings-btn primary"
								onClick={handleCommitRenameWs}
								style={{ padding: "3px 7px" }}
							>
								<Check size={11} />
							</button>
						</div>
					) : (
						<button
							type="button"
							className="zn-icon-action-btn"
							onClick={() => {
								setWsNameDraft(currentWs.name);
								setRenamingWs(true);
							}}
							title={m.renameWorkspaceTitle}
						>
							<Edit3 size={12} />
						</button>
					)}
					{workspaces.length > 1 && (
						<button
							type="button"
							className="zn-icon-action-btn danger"
							onClick={handleDeleteWorkspace}
							title={m.deleteWorkspaceTitle}
						>
							<Trash2 size={12} />
						</button>
					)}
					<button
						type="button"
						className="zn-icon-action-btn"
						onClick={handleResetWorkspaces}
						title={m.resetWorkspacesTitle}
					>
						<RotateCcw size={12} />
					</button>
				</div>
			</div>

			{/* Workspace Icon Customizer Modal */}
			{showWsIconPicker && (
				<div
					className="zn-ws-icon-modal-backdrop"
					onClick={() => setShowWsIconPicker(false)}
				>
					<div className="zn-ws-icon-modal" onClick={(e) => e.stopPropagation()}>
						<div className="zn-ws-icon-modal-header">
							<div className="zn-ws-icon-modal-title">
								<span>{m.wsIconModalTitle(currentWs.name)}</span>
							</div>
							<button
								type="button"
								className="zn-search-clear-btn"
								onClick={() => setShowWsIconPicker(false)}
							>
								<X size={14} />
							</button>
						</div>
						<div className="zn-ws-icon-modal-body">
							<div className="zn-ws-custom-img-row">
								<div
									className="zn-ws-preview-disc"
									onClick={() => wsIconFileInputRef.current?.click()}
									title={m.chooseImageTitle}
								>
									{currentWs.customIconUrl ? (
										<img src={currentWs.customIconUrl} alt="" />
									) : (
										(() => {
											const CurIcon = getRadialIcon(currentWs.icon);
											return <CurIcon size={20} strokeWidth={2} />;
										})()
									)}
									<div className="zn-preview-disc-hover-overlay">
										<Upload size={13} />
									</div>
								</div>
								<div className="zn-ws-custom-img-info">
									<span className="zn-ws-custom-img-title">
										{currentWs.customIconUrl ? m.customImageActive : m.uploadCustomImage}
									</span>
									<span className="zn-ws-custom-img-desc">{m.wsCustomImgDesc}</span>
								</div>
								<div className="zn-ws-custom-img-actions">
									<button
										type="button"
										className="zn-custom-icon-pick-btn"
										onClick={() => wsIconFileInputRef.current?.click()}
									>
										<Upload size={12} />
										<span>
											{currentWs.customIconUrl ? t.common.change : t.common.browseDots}
										</span>
									</button>
									{currentWs.customIconUrl && (
										<button
											type="button"
											className="zn-custom-icon-remove-btn"
											onClick={handleClearWsCustomIcon}
											title={m.resetVectorTitle}
										>
											<RotateCcw size={11} />
											<span>{t.common.reset}</span>
										</button>
									)}
								</div>
							</div>

							<div className="zn-picker-subtitle" style={{ marginTop: 4 }}>
								{m.orSelectVector}
							</div>
							<div className="zn-ws-icons-grid">
								{WS_PRESET_ICONS.map((iconName) => {
									const Ic = getRadialIcon(iconName);
									const isSelected = !currentWs.customIconUrl && currentWs.icon === iconName;
									return (
										<button
											key={iconName}
											type="button"
											className={`zn-ws-icon-btn ${isSelected ? "selected" : ""}`}
											onClick={() => handleSelectWsIcon(iconName)}
											title={iconName}
										>
											<Ic size={16} strokeWidth={isSelected ? 2.2 : 1.8} />
										</button>
									);
								})}
							</div>
						</div>
					</div>
				</div>
			)}

			{/* Interactive Wheel Preview + Slice List Split */}
			<div className="zn-ws-split-layout">
				<div className="zn-ws-preview-col">
					<WheelPreview
						items={displayedItems}
						config={wheelConfig}
						areaWedges={mouseAreaWedges}
						workspaceName={activeSubmenuItem ? activeSubmenuItem.label : currentWs.name}
						size={226}
					/>
				</div>

				<div className="zn-ws-list-col">
					{activeSubmenuItem && (
						<div className="zn-submenu-breadcrumb">
							<button
								type="button"
								className="zn-submenu-back-btn"
								onClick={() => setEditingSubmenuId(null)}
							>
								<CornerUpLeft size={12} />
								<span>{m.backToWs(currentWs.name)}</span>
							</button>
							<span className="zn-submenu-title">
								{m.folderPrefix} <strong>{activeSubmenuItem.label}</strong>
							</span>
						</div>
					)}

					<div className="zn-slice-list">
						{displayedItems.length === 0 ? (
							<div className="zn-slice-empty">{m.emptySlices}</div>
						) : (
							displayedItems.map((item, index) => {
								const isSubmenu = item.type === "submenu";
								return (
									<div key={item.id || index} className="zn-slice-row">
										<div className="zn-slice-row-left">
											<span className="zn-slice-index">{index + 1}</span>
											<div className="zn-slice-icon-plate">
												<SmartIcon item={item} size={28} />
											</div>
											<div className="zn-slice-meta">
												<span className="zn-slice-name">{item.label}</span>
												<span className="zn-slice-target">
													{isSubmenu
														? m.nestedItems((item.children || []).length)
														: item.target}
												</span>
											</div>
										</div>

										<div className="zn-slice-row-actions">
											{isSubmenu && (
												<button
													type="button"
													className="zn-slice-open-folder-btn"
													onClick={() => setEditingSubmenuId(item.id)}
													title={m.editFolderContents}
												>
													<span>{m.itemsCount((item.children || []).length)}</span>
												</button>
											)}
											<button
												type="button"
												className="zn-icon-action-btn"
												onClick={() => handleMoveItem(index, -1)}
												disabled={index === 0}
												title={m.moveUp}
											>
												<ChevronUp size={12} />
											</button>
											<button
												type="button"
												className="zn-icon-action-btn"
												onClick={() => handleMoveItem(index, 1)}
												disabled={index === displayedItems.length - 1}
												title={m.moveDown}
											>
												<ChevronDown size={12} />
											</button>
											<button
												type="button"
												className="zn-icon-action-btn"
												onClick={() => openEditDrawer(item)}
												title={m.editShortcut}
											>
												<Edit3 size={12} />
											</button>
											<button
												type="button"
												className="zn-icon-action-btn danger"
												onClick={() => handleDeleteItem(item.id)}
												title={m.removeShortcut}
											>
												<Trash2 size={12} />
											</button>
										</div>
									</div>
								);
							})
						)}
					</div>

					{/* Quick Add Bar */}
					{!showAddForm && (
						<div className="zn-quick-add-bar">
							<button
								type="button"
								className="zn-quick-add-btn primary"
								onClick={() => openAddDrawer("app")}
							>
								<AppWindow size={12} />
								<span>{m.quickAddApp}</span>
							</button>
							<button
								type="button"
								className="zn-quick-add-btn"
								onClick={() => openAddDrawer("system")}
							>
								<Cpu size={12} />
								<span>{m.quickAddSystem}</span>
							</button>
							<button
								type="button"
								className="zn-quick-add-btn"
								onClick={() => openAddDrawer("folder")}
							>
								<FolderOpen size={12} />
								<span>{m.quickAddFolder}</span>
							</button>
							<button
								type="button"
								className="zn-quick-add-btn"
								onClick={() => openAddDrawer("url")}
							>
								<Globe size={12} />
								<span>{m.quickAddUrl}</span>
							</button>
							{!activeSubmenuItem && (
								<button
									type="button"
									className="zn-quick-add-btn"
									onClick={() => openAddDrawer("submenu")}
								>
									<FolderPlus size={12} />
									<span>{m.quickAddSubmenu}</span>
								</button>
							)}
						</div>
					)}
				</div>
			</div>

			{/* Add / Edit Shortcut Drawer */}
			{showAddForm && (
				<div className="zn-add-drawer">
					<div className="zn-add-drawer-tabs">
						{(
							[
								{ id: "app", label: m.kindApp, icon: AppWindow },
								{ id: "system", label: m.kindSystem, icon: Cpu },
								{ id: "folder", label: m.kindFolder, icon: FolderOpen },
								{ id: "url", label: m.kindUrl, icon: Globe },
								...(!activeSubmenuItem
									? [{ id: "submenu", label: m.kindSubmenu, icon: FolderPlus }]
									: [])
							] as { id: AddSourceKind; label: string; icon: typeof AppWindow }[]
						).map(({ id, label, icon: Icon }) => (
							<button
								key={id}
								type="button"
								className={`zn-add-kind-btn ${addKind === id ? "active" : ""}`}
								onClick={() => {
									setAddKind(id);
									if (id === "app") {
										setNewItemType("app");
										setNewItemIcon("AppWindow");
									} else if (id === "system") {
										setNewItemType("system");
										if (!newItemTarget) {
											const firstSys = SYSTEM_ACTION_PRESETS[0];
											setNewItemLabel(
												m.systemActions[firstSys.target as keyof typeof m.systemActions] ??
													firstSys.label
											);
											setNewItemTarget(firstSys.target);
											setNewItemIcon(firstSys.icon);
										}
									} else if (id === "folder") {
										setNewItemType("folder");
										setNewItemIcon("Folder");
									} else if (id === "url") {
										setNewItemType("url");
										setNewItemIcon("Globe");
									} else if (id === "submenu") {
										setNewItemType("submenu");
										setNewItemTarget("submenu");
										setNewItemIcon("Layers");
									}
								}}
							>
								<Icon size={13} />
								<span>{label}</span>
							</button>
						))}
					</div>

					{/* Source-Specific Picker */}
					{addKind === "app" && (
						<div className="zn-app-picker-section">
							<div className="zn-app-picker-search-row">
								<div className="zn-app-search-box">
									<Search size={13} />
									<input
										type="text"
										placeholder={m.searchAppsPlaceholder}
										value={appSearch}
										onChange={(e) => setAppSearch(e.target.value)}
									/>
									{appSearch && (
										<button
											type="button"
											className="zn-search-clear-btn"
											onClick={() => setAppSearch("")}
											title={m.clearSearchTitle}
										>
											<X size={12} />
										</button>
									)}
									<span className="zn-app-search-count">
										{loadingApps ? m.scanning : m.appsCount(filteredApps.length)}
									</span>
								</div>
								<button
									type="button"
									className="settings-btn"
									onClick={handleBrowseExecutable}
									title={m.browseExeTitle}
								>
									<FolderOpen size={13} />
									<span>{m.browseExe}</span>
								</button>
							</div>

							<div className="zn-installed-apps-grid">
								{loadingApps ? (
									<div className="zn-apps-loading">
										<AppWindow size={16} />
										<span>{m.scanningApps}</span>
									</div>
								) : filteredApps.length === 0 ? (
									<div className="zn-apps-loading">
										<span>{m.noMatchingApps}</span>
									</div>
								) : (
									filteredApps.map((app) => {
										const isSelected = newItemTarget === app.path;
										const exeName = app.path.split(/[\\/]/).pop() || "";
										return (
											<button
												key={app.path}
												type="button"
												className={`zn-installed-app-chip ${isSelected ? "selected" : ""}`}
												onClick={() => handlePickInstalledApp(app)}
												title={app.path}
											>
												<div className="zn-app-chip-icon-box">
													{appIcons[app.path] ? (
														<img src={appIcons[app.path]} alt={app.name} />
													) : (
														<SmartIcon
															item={{
																id: app.path,
																label: app.name,
																target: app.path,
																type: "app",
																icon: guessIconForName(app.name)
															}}
															size={22}
															displayScale={0.88}
														/>
													)}
												</div>
												<div className="zn-app-chip-info">
													<span className="zn-app-chip-title">{app.name}</span>
													<span className="zn-app-chip-path">{exeName}</span>
												</div>
												{isSelected && (
													<div className="zn-app-chip-check">
														<Check size={10} strokeWidth={3} />
													</div>
												)}
											</button>
										);
									})
								)}
							</div>
						</div>
					)}

					{addKind === "system" && (
						<div className="zn-system-presets-section">
							<div className="zn-picker-subtitle">{m.standardActionsTitle}</div>
							<div className="zn-system-presets-grid">
								{SYSTEM_ACTION_PRESETS.map((preset) => {
									const PIcon = getRadialIcon(preset.icon);
									const selected = newItemTarget === preset.target;
									const presetLabel =
										m.systemActions[preset.target as keyof typeof m.systemActions] ??
										preset.label;
									return (
										<button
											key={preset.target}
											type="button"
											className={`zn-system-preset-chip ${selected ? "selected" : ""}`}
											onClick={() => {
												setNewItemLabel(presetLabel);
												setNewItemTarget(preset.target);
												setNewItemType("system");
												setNewItemIcon(preset.icon);
											}}
										>
											<div className="zn-system-preset-icon">
												<PIcon size={14} />
											</div>
											<span className="zn-system-preset-label">{presetLabel}</span>
											{selected && (
												<Check size={11} strokeWidth={2.5} style={{ marginInlineStart: "auto" }} />
											)}
										</button>
									);
								})}
							</div>
						</div>
					)}

					{addKind === "folder" && (
						<div className="zn-folder-picker-section">
							<div className="zn-folder-actions-row">
								<button
									type="button"
									className="zn-folder-action-card"
									onClick={() => handleBrowseFolderOrFile(true)}
								>
									<div className="zn-folder-action-icon folder">
										<FolderOpen size={20} />
									</div>
									<div className="zn-folder-action-text">
										<span className="zn-folder-action-title">{m.browseFolderTitle}</span>
										<span className="zn-folder-action-desc">{m.browseFolderDesc}</span>
									</div>
								</button>
								<button
									type="button"
									className="zn-folder-action-card"
									onClick={() => handleBrowseFolderOrFile(false)}
								>
									<div className="zn-folder-action-icon file">
										<FileText size={20} />
									</div>
									<div className="zn-folder-action-text">
										<span className="zn-folder-action-title">{m.browseFileTitle}</span>
										<span className="zn-folder-action-desc">{m.browseFileDesc}</span>
									</div>
								</button>
							</div>

							<div className="zn-picker-subtitle">{m.quickFoldersTitle}</div>
							<div className="zn-quick-folders-grid">
								{QUICK_FOLDER_PRESETS.map((qf) => {
									const QIcon = getRadialIcon(qf.icon);
									const isSelected = newItemTarget === qf.target;
									const folderLabel =
										m.quickFolders[qf.target as keyof typeof m.quickFolders] ?? qf.label;
									return (
										<button
											key={qf.target}
											type="button"
											className={`zn-quick-folder-chip ${isSelected ? "selected" : ""}`}
											onClick={() => {
												setNewItemLabel(folderLabel);
												setNewItemTarget(qf.target);
												setNewItemType("folder");
												setNewItemIcon(qf.icon);
											}}
										>
											<div className="zn-quick-folder-icon">
												<QIcon size={14} />
											</div>
											<span className="zn-quick-folder-title">{folderLabel}</span>
										</button>
									);
								})}
							</div>
						</div>
					)}

					{addKind === "url" && (
						<div className="zn-url-picker-section">
							<div className="zn-picker-subtitle">{m.popularSitesTitle}</div>
							<div className="zn-quick-urls-grid">
								{WEB_URL_PRESETS.map((site) => {
									const SIcon = getRadialIcon(site.icon);
									const isSelected = newItemTarget === site.target;
									return (
										<button
											key={site.target}
											type="button"
											className={`zn-quick-url-chip ${isSelected ? "selected" : ""}`}
											onClick={() => {
												setNewItemLabel(site.label);
												setNewItemTarget(site.target);
												setNewItemType("url");
												setNewItemIcon(site.icon);
											}}
										>
											<div className="zn-quick-url-icon">
												<SIcon size={14} />
											</div>
											<div className="zn-quick-url-info">
												<span className="zn-quick-url-title">{site.label}</span>
												<span className="zn-quick-url-domain">{site.domain}</span>
											</div>
										</button>
									);
								})}
							</div>
						</div>
					)}

					{addKind === "submenu" && (
						<div className="zn-submenu-intro-card">
							<div className="zn-submenu-intro-icon">
								<FolderPlus size={24} />
							</div>
							<div className="zn-submenu-intro-body">
								<span className="zn-submenu-intro-title">{m.submenuIntroTitle}</span>
								<span className="zn-submenu-intro-desc">{m.submenuIntroDesc}</span>
							</div>
						</div>
					)}

					{/* Item Configuration & Live Radial Slice Preview */}
					<div className="zn-drawer-config-panel">
						<input
							type="file"
							ref={customIconFileRef}
							accept="image/png,image/jpeg,image/webp,image/svg+xml,image/x-icon,.ico,.png,.jpg,.jpeg,.svg,.webp"
							style={{ display: "none" }}
							onChange={handleCustomIconFileSelect}
						/>

						<div className="zn-drawer-preview-box">
							<div
								className="zn-drawer-preview-disc"
								onClick={() => customIconFileRef.current?.click()}
								title={m.chooseImageTitle}
							>
								<SmartIcon
									item={{
										id: "preview_slice",
										label: newItemLabel || m.previewShortcutFallback,
										target: newItemTarget || "app",
										type: newItemType,
										icon: newItemIcon,
										customIconUrl: newItemCustomIconUrl || undefined,
										useNativeIcon:
											!newItemCustomIconUrl &&
											(newItemType === "app" ||
												newItemType === "command" ||
												newItemType === "file" ||
												newItemType === "folder")
									}}
									size={36}
									displayScale={0.82}
								/>
								<div className="zn-preview-disc-hover-overlay">
									<Upload size={14} />
								</div>
							</div>

							<div className="zn-drawer-preview-details">
								<div className="zn-drawer-preview-top">
									<span className="zn-drawer-preview-label">
										{newItemLabel || m.previewNewShortcut}
									</span>
									<span className="zn-drawer-badge">{newItemType.toUpperCase()}</span>
									{newItemCustomIconUrl && (
										<span className="zn-custom-icon-active-badge">
											<ImageIcon size={10} /> {m.customImageBadge}
										</span>
									)}
								</div>
								<span className="zn-drawer-preview-target" title={newItemTarget}>
									{newItemTarget || m.previewSelectHint}
								</span>
							</div>

							<div className="zn-custom-icon-actions">
								<button
									type="button"
									className="zn-custom-icon-pick-btn"
									onClick={() => customIconFileRef.current?.click()}
									title={m.uploadCustomImgTitle}
								>
									<Upload size={12} />
									<span>{newItemCustomIconUrl ? m.changeImage : m.customImage}</span>
								</button>
								{newItemCustomIconUrl && (
									<button
										type="button"
										className="zn-custom-icon-remove-btn"
										onClick={() => setNewItemCustomIconUrl("")}
										title={m.revertIconTitle}
									>
										<RotateCcw size={11} />
										<span>{t.common.reset}</span>
									</button>
								)}
							</div>
						</div>

						<div className="zn-add-fields-grid">
							<div className="zn-field-group">
								<label className="zn-field-label">{m.labelOnWheel}</label>
								<input
									type="text"
									className="settings-text-input zn-input-styled"
									placeholder={m.labelPlaceholder}
									value={newItemLabel}
									onChange={(e) => setNewItemLabel(e.target.value)}
								/>
							</div>

							{addKind !== "submenu" && (
								<div className="zn-field-group zn-field-flex2">
									<label className="zn-field-label">
										{addKind === "url" ? m.targetWebAddress : m.targetPathCommand}
									</label>
									<input
										type="text"
										className="settings-text-input zn-input-styled"
										placeholder={
											addKind === "url" ? m.targetUrlPlaceholder : m.targetPathPlaceholder
										}
										value={newItemTarget}
										onChange={(e) => setNewItemTarget(e.target.value)}
									/>
								</div>
							)}

							<div className="zn-field-group zn-custom-select-container" ref={iconDropdownRef}>
								<label className="zn-field-label">{m.fallbackIcon}</label>
								<button
									type="button"
									className={`zn-custom-select-trigger ${showIconDropdown ? "active" : ""}`}
									onClick={() => setShowIconDropdown((v) => !v)}
									title={m.fallbackIconTitle}
								>
									<div className="zn-custom-select-value">
										{(() => {
											const SelectedIcon = getRadialIcon(newItemIcon);
											return <SelectedIcon size={14} strokeWidth={2} />;
										})()}
										<span>{newItemIcon}</span>
									</div>
									<ChevronDown
										size={13}
										className={`zn-custom-select-chevron ${showIconDropdown ? "open" : ""}`}
									/>
								</button>

								{showIconDropdown && (
									<div className="zn-custom-select-dropdown">
										{RADIAL_ICON_NAMES.map((ic) => {
											const Ic = getRadialIcon(ic);
											const isSelected = newItemIcon === ic;
											return (
												<div
													key={ic}
													className={`zn-custom-select-option ${isSelected ? "selected" : ""}`}
													onClick={() => {
														setNewItemIcon(ic);
														setShowIconDropdown(false);
													}}
												>
													<Ic size={14} strokeWidth={isSelected ? 2.2 : 1.8} />
													<span>{ic}</span>
												</div>
											);
										})}
									</div>
								)}
							</div>
						</div>
					</div>

					<div className="zn-add-drawer-footer">
						<button
							type="button"
							className="zn-drawer-cancel-btn"
							onClick={() => {
								setShowAddForm(false);
								setEditingItemId(null);
							}}
						>
							{t.common.cancel}
						</button>
						<button
							type="button"
							className="zn-mouse-save-btn"
							onClick={handleSaveItem}
							disabled={!newItemLabel.trim() || (!newItemTarget.trim() && addKind !== "submenu")}
						>
							<Check size={13} strokeWidth={2.4} />
							<span>{editingItemId ? m.saveChanges : m.addToWheel}</span>
						</button>
					</div>
				</div>
			)}
		</div>
	);
}
