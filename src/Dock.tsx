import { memo, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { AnimatePresence, motion, Reorder } from "framer-motion";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./Dock.css";
import { EdgeSurface } from "./components/EdgeSurface";
import type { AppInfo } from "./dockApps";
import { driveLetter, hideDrive, removeCustomFolder, type DockExtra } from "./dockExtras";
import { useI18n } from "./i18n";
import { initTheme } from "./theme";
import { AddAppPopup } from "./dock/components/AddAppPopup";
import { DockContextMenu } from "./dock/components/DockContextMenu";
import { DockItem } from "./dock/components/DockItem";
import { useDockApps } from "./dock/hooks/useDockApps";
import { useDockIcons } from "./dock/hooks/useDockIcons";
import { useDockPreviews } from "./dock/hooks/useDockPreviews";
import { useDockRegion } from "./dock/hooks/useDockRegion";
import { useDockVisibility } from "./dock/hooks/useDockVisibility";
import {
	ICON_VARIANTS,
	appIdentity,
	isBrowserHost,
	isSameApp,
	itemKey,
	resolveStartIcon,
	type DockContextMenuState
} from "./dock/utils";

export { appIdentity, isBrowserHost, isSameApp };

// Task View's glyph: a window in front of another, as on the taskbar.
function TaskViewIcon() {
	return (
		<svg viewBox="0 0 24 24" fill="none" strokeWidth="1.8" strokeLinecap="round">
			<rect x="3.5" y="7.5" width="13" height="13" rx="3" />
			<path d="M8 3.5h9.5a3 3 0 0 1 3 3V16" />
		</svg>
	);
}

const Dock = memo(function Dock() {
	const { t, dir } = useI18n();
	useEffect(() => {
		return initTheme();
	}, []);

	const [showAddPopup, setShowAddPopup] = useState(false);
	const [nativeMenuOpen, setNativeMenuOpen] = useState(false);
	const [contextMenu, setContextMenu] = useState<DockContextMenuState | null>(null);
	const [activeSubmenu, setActiveSubmenu] = useState<string | null>(null);
	const [isDragging, setIsDragging] = useState(false);
	const [hoveredApp, setHoveredApp] = useState<string | null>(null);
	const [pressedApp, setPressedApp] = useState<string | null>(null);
	const [toast, setToast] = useState<string | null>(null);
	const [popupBottom, setPopupBottom] = useState(56);
	const [menuPos, setMenuPos] = useState<{ left: number; top: number } | null>(null);

	const toastTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
	const dockRef = useRef<HTMLDivElement>(null);
	const menuRef = useRef<HTMLDivElement>(null);
	const popupRef = useRef<HTMLDivElement>(null);
	const pinnedItemsRef = useRef<AppInfo[]>([]);
	const handleAppClickRef = useRef<(app: AppInfo) => void>(() => {});

	useEffect(() => {
		return () => {
			if (toastTimerRef.current) clearTimeout(toastTimerRef.current);
		};
	}, []);

	const showTimedToast = useCallback((msg: string, durationMs: number) => {
		if (toastTimerRef.current) clearTimeout(toastTimerRef.current);
		setToast(msg);
		toastTimerRef.current = setTimeout(() => setToast(null), durationMs);
	}, []);

	const showActionError = useCallback(
		(error: unknown) => {
			showTimedToast(typeof error === "string" ? error : t.dockUi.actionError, 5000);
		},
		[showTimedToast, t.dockUi.actionError]
	);

	const closeMenu = useCallback(() => {
		setContextMenu(null);
		setActiveSubmenu(null);
		invoke("set_menu_open", { open: false, rect: null }).catch(() => {});
	}, []);

	const closePopup = useCallback(() => {
		setShowAddPopup(false);
		invoke("set_menu_open", { open: false, rect: null }).catch(() => {});
	}, []);

	const visibility = useDockVisibility({
		hasContextMenu: !!contextMenu,
		showAddPopup,
		nativeMenuOpen
	});

	const {
		iconsRef,
		customIcons,
		iconPickerTargetRef,
		fetchIcon,
		handleClearIconCache,
		handleIconFileSelect,
		handleRemoveCustomIcon
	} = useDockIcons({
		onErrorToast: (msg) => showTimedToast(msg, 4000),
		failedSetIconMessage: t.dockUi.failedSetIcon
	});

	const {
		pinnedApps,
		activeApps,
		activeOrder,
		dockExtras,
		dockItems,
		startItem,
		pinnedItems,
		unpinnedItems,
		handleReorder,
		togglePin
	} = useDockApps({
		isReady: visibility.isReady,
		isVisible: visibility.isVisible,
		isDragging,
		dockIsolation: visibility.dockIsolation,
		currentMonitorId: visibility.currentMonitorId,
		dockExtrasPosition: visibility.dockExtrasPosition,
		dockExtrasRevision: visibility.dockExtrasRevision,
		startLabel: t.dockUi.start,
		fetchIcon
	});

	const { previewData, setPreviewData, isPreviewHoveredRef, handleClosePreview } = useDockPreviews({
		hoveredApp,
		setHoveredApp,
		dockItems,
		dockPreviewEnabled: visibility.dockPreviewEnabled,
		isDragging
	});

	// Measure the dock pill when the popup opens; the card tucks ~14px
	// behind the pill (which paints above it), so the seam stays fused even
	// if the measurement is off by a few px at some scale.
	useEffect(() => {
		if (showAddPopup) {
			const h = dockRef.current?.getBoundingClientRect().height ?? 0;
			if (h > 0) setPopupBottom(h / (visibility.scale || 1) - 14);
		}
	}, [showAddPopup, visibility.scale]);

	// Measured before paint: the menu's height depends on which items it shows,
	// so it opens just above the cursor and stays inside the dock window.
	// Positions are in visual pixels; the menu's CSS zoom scales left/top.
	useLayoutEffect(() => {
		if (!contextMenu || !menuRef.current) {
			setMenuPos(null);
			return;
		}
		const margin = 8;
		const r = menuRef.current.getBoundingClientRect();
		setMenuPos({
			left: Math.max(margin, Math.min(contextMenu.x, window.innerWidth - r.width - margin)),
			top: Math.max(margin, contextMenu.y - r.height - margin)
		});
	}, [contextMenu, visibility.scale]);

	useDockRegion({
		dockRef,
		menuRef,
		popupRef,
		isExpanded: visibility.isExpanded,
		isHidden: visibility.isHidden,
		isVisible: visibility.isVisible,
		isAdaptive: visibility.isAdaptive,
		isDragging,
		scale: visibility.scale,
		viewportWidth: visibility.viewportWidth,
		hoveredApp,
		previewData,
		contextMenu,
		menuPos,
		activeSubmenu,
		toast,
		showAddPopup,
		popupBottom,
		pinnedApps,
		activeApps,
		activeOrder,
		dockExtras,
		dockExtrasPosition: visibility.dockExtrasPosition,
		dockIconOnly: visibility.dockIconOnly,
		dockSeparatorEnabled: visibility.dockSeparatorEnabled,
		dockTaskView: visibility.dockTaskView
	});

	const handleAppClick = useCallback(
		async (app: AppInfo) => {
			try {
				if (app.path === "start") {
					await invoke("open_app", { appName: "start" });
				} else if (app.is_background && app.tray_ids?.length === 1) {
					await invoke("activate_tray_icon", { trayId: app.tray_ids[0] });
				} else if (app.all_hwnds && app.all_hwnds.length > 1) {
					// Several windows: bring the most recent forward, then cycle.
					await invoke("focus_app_windows", { hwnds: app.all_hwnds.map(([hwnd]) => hwnd) });
				} else if (app.hwnd) {
					await invoke("focus_window", { hwnd: app.hwnd });
				} else {
					await invoke("open_app", { appName: app.path });
				}
			} catch (e) {
				console.error(`Failed to interact with ${app.name}:`, e);
				showActionError(e);
			}
		},
		[showActionError]
	);

	// Latest state for the Win+Number listener, which subscribes only once.
	useEffect(() => {
		pinnedItemsRef.current = pinnedItems;
		handleAppClickRef.current = handleAppClick;
	});

	useEffect(() => {
		let disposed = false;
		let unlistenFn: (() => void) | undefined;

		// The backend claims Win+1-9 while the native taskbar is hidden and reports
		// which pinned slot was pressed; behaviour matches a click on that icon.
		listen<number>("dock-win-number", (event) => {
			const app = pinnedItemsRef.current[event.payload];
			if (app) handleAppClickRef.current(app);
		})
			.then((fn) => {
				if (disposed) fn();
				else unlistenFn = fn;
			})
			.catch(() => {});

		return () => {
			disposed = true;
			unlistenFn?.();
		};
	}, []);

	// A press outside the dock while a menu or the Add App popup is open. The
	// click itself goes to whatever is under it (the window region keeps the
	// dock out of the way), so the backend's mouse hook reports it instead.
	useEffect(() => {
		let disposed = false;
		let unlistenFn: (() => void) | undefined;

		listen("dock-dismiss-menu", () => {
			setContextMenu(null);
			setActiveSubmenu(null);
			setShowAddPopup(false);
		})
			.then((fn) => {
				if (disposed) fn();
				else unlistenFn = fn;
			})
			.catch(() => {});

		return () => {
			disposed = true;
			unlistenFn?.();
		};
	}, []);

	useEffect(() => {
		const handleBlur = () => {
			closeMenu();
			closePopup();
		};
		window.addEventListener("blur", handleBlur);
		return () => window.removeEventListener("blur", handleBlur);
	}, [closeMenu, closePopup]);

	const handleNewInstance = async (app: AppInfo) => {
		if (!app || app.path === "start") return;
		try {
			await invoke("launch_new_instance", { appPath: app.path, appName: app.name });
		} catch (e) {
			console.error(`Failed to launch a new instance of ${app.name}:`, e);
		}
	};

	// Middle-click opens a new instance, matching the native taskbar. The
	// mousedown preventDefault suppresses Chromium's autoscroll cursor.
	const handleMiddleClick = (e: React.MouseEvent, app: AppInfo) => {
		if (e.button !== 1) return;
		e.preventDefault();
		e.stopPropagation();
		void handleNewInstance(app);
	};

	const handleDragEnd = () => {
		setIsDragging(false);
		setPressedApp(null);
		invoke("save_pinned_apps", { apps: pinnedApps }).catch(console.error);
	};

	const openTrayMenu = async (trayId: string) => {
		setNativeMenuOpen(true);
		closeMenu();
		setPreviewData(null);
		try {
			// DOCK_RECT can still include the preview's padded hit area until
			// the next render. Publish the actual bar before placing its menu.
			const bar = dockRef.current?.getBoundingClientRect();
			if (bar) {
				await invoke("update_dock_rect", {
					rect: {
						x: Math.round(bar.x),
						y: Math.round(bar.y),
						width: Math.round(bar.width),
						height: Math.round(bar.height)
					}
				});
			}
			await invoke("show_tray_context_menu", { trayId });
		} catch (error) {
			showActionError(error);
		} finally {
			setNativeMenuOpen(false);
		}
	};

	const handleContextMenu = (e: React.MouseEvent, app: AppInfo | null) => {
		e.stopPropagation();
		e.preventDefault();
		setContextMenu({ x: e.clientX, y: e.clientY, app });
	};

	const handleExtraClick = (extra: DockExtra) => {
		invoke("open_dock_extra", { kind: extra.kind, path: extra.path }).catch(showActionError);
	};

	const handleExtraContextMenu = (e: React.MouseEvent, extra: DockExtra) => {
		e.stopPropagation();
		e.preventDefault();
		setContextMenu({ x: e.clientX, y: e.clientY, app: null, extra });
	};

	const ejectExtra = (extra: DockExtra) => {
		closeMenu();
		invoke("eject_dock_extra", { path: extra.path }).catch(showActionError);
	};

	const removeExtraFromDock = (extra: DockExtra) => {
		const next = removeCustomFolder(
			localStorage.getItem("zenith-dock-extras-custom-folders"),
			extra.path
		);
		localStorage.setItem("zenith-dock-extras-custom-folders", next);
		invoke("save_setting", {
			key: "zenith-dock-extras-custom-folders",
			value: next
		}).catch(console.error);
		closeMenu();
	};

	// Settings > Dock > Drives shows it again.
	const hideDriveFromDock = (extra: DockExtra) => {
		const letter = driveLetter(extra);
		if (!letter) return;
		const next = hideDrive(localStorage.getItem("zenith-dock-extras-hidden-drives"), letter);
		localStorage.setItem("zenith-dock-extras-hidden-drives", next);
		invoke("save_setting", { key: "zenith-dock-extras-hidden-drives", value: next }).catch(
			showActionError
		);
		closeMenu();
	};

	const openTaskView = () => {
		invoke("open_system_action", { action: "task-view" }).catch(showActionError);
	};

	// Like the taskbar's "Hide Task View button"; Settings turns it back on.
	const hideTaskView = () => {
		visibility.setDockTaskView(false);
		localStorage.setItem("zenith-dock-task-view", "false");
		invoke("save_setting", { key: "zenith-dock-task-view", value: "false" }).catch(
			showActionError
		);
		closeMenu();
	};

	const renderExtra = (extra: DockExtra) => (
		<motion.div
			key={extra.id}
			layout
			initial={{ opacity: 0, scale: 0 }}
			animate={{ opacity: 1, scale: 1 }}
			exit={{ opacity: 0, scale: 0, transition: { duration: 0.12 } }}
			className="dock-icon-wrapper"
			onContextMenu={(e) => handleExtraContextMenu(e, extra)}
			onMouseEnter={() => setHoveredApp(extra.id)}
			onMouseLeave={() => {
				setHoveredApp(null);
				setPressedApp(null);
			}}
			onMouseDown={(e) => {
				if (e.button === 1) e.preventDefault();
			}}
			onClick={(e) => {
				e.stopPropagation();
				handleExtraClick(extra);
			}}
		>
			{hoveredApp === extra.id && <div className="tooltip">{extra.name}</div>}
			<motion.div
				className="dock-icon"
				variants={ICON_VARIANTS}
				animate={pressedApp === extra.id ? "tap" : hoveredApp === extra.id ? "hover" : "idle"}
				onPointerDown={() => setPressedApp(extra.id)}
				onPointerUp={() => setPressedApp(null)}
				onPointerCancel={() => setPressedApp(null)}
			>
				{extra.icon ? (
					<img src={extra.icon} alt={extra.name} draggable={false} />
				) : (
					<div className="fallback-icon">{extra.name[0]}</div>
				)}
			</motion.div>
		</motion.div>
	);

	return (
		<div className={`dock-container ${isDragging ? "dragging" : ""}`} onClick={closeMenu}>
			<div
				style={{
					width: "100%",
					height: "100%",
					display: "flex",
					justifyContent: "center",
					alignItems: "flex-end"
				}}
			>
				<motion.div
					ref={dockRef}
					layout
					className={`dock ${visibility.isExpanded && !visibility.isHidden ? "dock-expanded" : ""} ${visibility.isImpacted && !visibility.isExpanded && !visibility.isHidden ? "dock-impacted" : ""} ${visibility.dockIconOnly ? "dock-icon-only" : ""} ${visibility.isAdaptive ? "dock-adaptive" : ""}`}
					onMouseEnter={() => visibility.setIsDockHovered(true)}
					onMouseLeave={() => {
						visibility.setIsDockHovered(false);
						setHoveredApp(null);
						setPressedApp(null);
					}}
					initial={{
						y: -800,
						opacity: 1,
						width: 34,
						height: 34,
						borderTopLeftRadius: 17,
						borderTopRightRadius: 17,
						borderBottomLeftRadius: 17,
						borderBottomRightRadius: 17
					}}
					animate={{
						y: !visibility.isReady ? -800 : visibility.isVisible ? (visibility.isHidden ? 100 : 0) : 150,
						width:
							visibility.isExpanded && !visibility.isHidden && visibility.isVisible
								? visibility.isAdaptive
									? visibility.adaptiveWidth
									: "auto"
								: 34,
						height: visibility.isExpanded && !visibility.isHidden && visibility.isVisible ? "auto" : 34,
						borderTopLeftRadius:
							(visibility.isImpacted || visibility.isExpanded) && !visibility.isHidden && visibility.isVisible
								? 18
								: 17,
						borderTopRightRadius:
							(visibility.isImpacted || visibility.isExpanded) && !visibility.isHidden && visibility.isVisible
								? 18
								: 17,
						borderBottomLeftRadius:
							(visibility.isImpacted || visibility.isExpanded) && !visibility.isHidden && visibility.isVisible
								? 0
								: 17,
						borderBottomRightRadius:
							(visibility.isImpacted || visibility.isExpanded) && !visibility.isHidden && visibility.isVisible
								? 0
								: 17,
						opacity: visibility.isVisible ? 1 : 0,
						scale: visibility.scale
					}}
					transition={{
						y: { type: "spring", stiffness: 400, damping: 35, mass: 0.8 },
						width: { type: "spring", stiffness: 250, damping: 22, mass: 0.8 },
						height: { type: "spring", stiffness: 250, damping: 22, mass: 0.8 },
						layout: isDragging ? { duration: 0 } : { type: "spring", stiffness: 300, damping: 25 },
						borderTopLeftRadius: { type: "spring", stiffness: 500, damping: 30 },
						borderTopRightRadius: { type: "spring", stiffness: 500, damping: 30 },
						borderBottomLeftRadius: { type: "spring", stiffness: 500, damping: 30 },
						borderBottomRightRadius: { type: "spring", stiffness: 500, damping: 30 },
						opacity: { type: "tween", duration: 0.2 },
						scale: { duration: 0 }
					}}
					style={{ originX: 0.5, originY: 1, minWidth: 34 }}
					onContextMenu={(e) => handleContextMenu(e, null)}
				>
					<EdgeSurface edge="bottom" flares={visibility.isExpanded && !visibility.isHidden} />
					<AnimatePresence>
						{visibility.isExpanded && (
							<motion.div
								key="dock-content"
								initial={{ opacity: 0 }}
								animate={{ opacity: 1 }}
								exit={{ opacity: 0 }}
								transition={{ duration: 0.15 }}
								className="dock-reorder-container"
							>
								{startItem && (
									<motion.div
										initial={{ opacity: 0, scale: 0 }}
										animate={{ opacity: 1, scale: 1 }}
										transition={{
											opacity: { duration: 0.15, delay: 0.15 },
											scale: { type: "spring", stiffness: 400, damping: 25, delay: 0.15 }
										}}
										className="dock-icon-wrapper"
										onContextMenu={(e) => handleContextMenu(e, startItem)}
										onMouseEnter={() => setHoveredApp(itemKey(startItem))}
										onMouseLeave={() => {
											setHoveredApp(null);
											setPressedApp(null);
										}}
									>
										{(!visibility.dockPreviewEnabled ||
											(visibility.dockPreviewEnabled && hoveredApp === itemKey(startItem))) && (
											<div className="tooltip">{startItem.name}</div>
										)}
										<motion.div
											className="dock-icon"
											variants={ICON_VARIANTS}
											animate={
												pressedApp === itemKey(startItem)
													? "tap"
													: hoveredApp === itemKey(startItem)
														? "hover"
														: "idle"
											}
											onPointerDown={() => setPressedApp(itemKey(startItem))}
											onPointerUp={() => setPressedApp(null)}
											onPointerCancel={() => setPressedApp(null)}
											onClick={(e) => {
												e.stopPropagation();
												void handleAppClick(startItem);
											}}
										>
											<img
												src={resolveStartIcon(visibility.startIcon)}
												alt={t.dockUi.start}
												className="zenith-icon-img"
												style={
													visibility.startIcon.startsWith("custom:")
														? { borderRadius: "8px" }
														: undefined
												}
												draggable={false}
											/>
										</motion.div>
									</motion.div>
								)}

								{visibility.dockTaskView && (
									<motion.div
										key="task-view"
										initial={{ opacity: 0, scale: 0 }}
										animate={{ opacity: 1, scale: 1 }}
										exit={{ opacity: 0, scale: 0, transition: { duration: 0.12 } }}
										className="dock-icon-wrapper"
										onContextMenu={(e) => {
											e.stopPropagation();
											e.preventDefault();
											setContextMenu({ x: e.clientX, y: e.clientY, app: null, taskView: true });
										}}
										onMouseEnter={() => setHoveredApp("task-view")}
										onMouseLeave={() => {
											setHoveredApp(null);
											setPressedApp(null);
										}}
									>
										{(!visibility.dockPreviewEnabled || hoveredApp === "task-view") && (
											<div className="tooltip">{t.dockUi.taskView}</div>
										)}
										<motion.div
											className="dock-icon"
											variants={ICON_VARIANTS}
											animate={
												pressedApp === "task-view"
													? "tap"
													: hoveredApp === "task-view"
														? "hover"
														: "idle"
											}
											onPointerDown={() => setPressedApp("task-view")}
											onPointerUp={() => setPressedApp(null)}
											onPointerCancel={() => setPressedApp(null)}
											onClick={(e) => {
												e.stopPropagation();
												openTaskView();
											}}
										>
											<TaskViewIcon />
										</motion.div>
									</motion.div>
								)}

								{visibility.dockExtrasPosition === "left" && dockExtras.length > 0 && (
									<>
										{dockExtras.map((extra) => renderExtra(extra))}
										<div
											className="dock-app-divider"
											role="separator"
											aria-orientation="vertical"
										/>
									</>
								)}

								<Reorder.Group
									as="div"
									axis="x"
									values={pinnedItems.map(itemKey)}
									onReorder={handleReorder}
									className="dock-reorder-group"
								>
									{pinnedItems.map((app) => (
										<DockItem
											key={itemKey(app)}
											app={app}
											pinned
											isDragging={isDragging}
											hoveredApp={hoveredApp}
											pressedApp={pressedApp}
											dockPreviewEnabled={visibility.dockPreviewEnabled}
											previewData={previewData}
											isPreviewHoveredRef={isPreviewHoveredRef}
											customIcons={customIcons}
											iconsMap={iconsRef.current}
											startIcon={visibility.startIcon}
											setHoveredApp={setHoveredApp}
											setPressedApp={setPressedApp}
											onDragStart={() => {
												setIsDragging(true);
												setHoveredApp(null);
												setPressedApp(null);
											}}
											onDragEnd={handleDragEnd}
											onContextMenu={handleContextMenu}
											onMiddleClick={handleMiddleClick}
											onAppClick={(a) => void handleAppClick(a)}
											onFocusWindow={(hwnd) => void invoke("focus_window", { hwnd })}
											onClosePreview={(e, hwnd) => void handleClosePreview(e, hwnd)}
										/>
									))}
								</Reorder.Group>

								{visibility.dockSeparatorEnabled &&
									unpinnedItems.length > 0 &&
									(pinnedItems.length > 0 || startItem) && (
										<div
											className="dock-app-divider"
											role="separator"
											aria-orientation="vertical"
										/>
									)}

								{unpinnedItems.map((app) => (
									<DockItem
										key={itemKey(app)}
										app={app}
										pinned={false}
										isDragging={isDragging}
										hoveredApp={hoveredApp}
										pressedApp={pressedApp}
										dockPreviewEnabled={visibility.dockPreviewEnabled}
										previewData={previewData}
										isPreviewHoveredRef={isPreviewHoveredRef}
										customIcons={customIcons}
										iconsMap={iconsRef.current}
										startIcon={visibility.startIcon}
										setHoveredApp={setHoveredApp}
										setPressedApp={setPressedApp}
										onContextMenu={handleContextMenu}
										onMiddleClick={handleMiddleClick}
										onAppClick={(a) => void handleAppClick(a)}
										onFocusWindow={(hwnd) => void invoke("focus_window", { hwnd })}
										onClosePreview={(e, hwnd) => void handleClosePreview(e, hwnd)}
									/>
								))}

								{visibility.dockExtrasPosition === "right" && dockExtras.length > 0 && (
									<>
										<div
											className="dock-app-divider"
											role="separator"
											aria-orientation="vertical"
										/>
										{dockExtras.map((extra) => renderExtra(extra))}
									</>
								)}
							</motion.div>
						)}
					</AnimatePresence>
				</motion.div>
			</div>

			{contextMenu && (
				<DockContextMenu
					contextMenu={contextMenu}
					menuRef={menuRef}
					menuPos={menuPos}
					scale={visibility.scale}
					setActiveSubmenu={setActiveSubmenu}
					customIcons={customIcons}
					iconPickerTargetRef={iconPickerTargetRef}
					closeMenu={closeMenu}
					onShowAddPopup={() => setShowAddPopup(true)}
					onTogglePin={async (app) => {
						await togglePin(app);
						closeMenu();
					}}
					onRemoveCustomIcon={(app) => void handleRemoveCustomIcon(app)}
					onClearIconCache={() => void handleClearIconCache(pinnedApps)}
					onOpenTrayMenu={(trayId) => void openTrayMenu(trayId)}
					onNewInstance={(app) => void handleNewInstance(app)}
					onExtraClick={handleExtraClick}
					onEjectExtra={ejectExtra}
					onHideDriveFromDock={hideDriveFromDock}
					onRemoveExtraFromDock={removeExtraFromDock}
					onOpenTaskView={openTaskView}
					onHideTaskView={hideTaskView}
					onActionError={showActionError}
				/>
			)}

			<input
				id="icon-file-input"
				type="file"
				accept=".png,.ico,.jpg,.jpeg,.svg,.bmp"
				style={{ display: "none" }}
				onChange={handleIconFileSelect}
			/>

			<AnimatePresence>
				{showAddPopup && (
					<AddAppPopup
						key="add-app-popup"
						containerRef={popupRef}
						onClose={closePopup}
						onAdd={async (app: AppInfo) => {
							await togglePin(app);
							closePopup();
						}}
						scale={visibility.scale}
						runningApps={activeApps}
						pinned={pinnedApps}
						bottom={popupBottom}
					/>
				)}
			</AnimatePresence>

			<AnimatePresence>
				{toast && (
					<motion.div
						key="dock-toast"
						className="dock-toast"
						dir={dir}
						initial={{ opacity: 0, y: 10 }}
						animate={{ opacity: 1, y: 0 }}
						exit={{ opacity: 0, y: 10 }}
						transition={{ duration: 0.2 }}
						style={{ zoom: visibility.scale }}
					>
						{toast}
					</motion.div>
				)}
			</AnimatePresence>
		</div>
	);
});

export default Dock;
