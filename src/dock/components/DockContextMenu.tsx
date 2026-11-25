import { invoke } from "@tauri-apps/api/core";
import type { AppInfo } from "../../dockApps";
import type { DockExtra } from "../../dockExtras";
import { useI18n } from "../../i18n";
import { isBrowserHost, type DockContextMenuState } from "../utils";

export interface DockContextMenuProps {
	contextMenu: DockContextMenuState;
	menuRef: React.RefObject<HTMLDivElement | null>;
	menuPos: { left: number; top: number } | null;
	scale: number;
	setActiveSubmenu: (submenu: string | null) => void;
	customIcons: Record<string, string>;
	iconPickerTargetRef: React.MutableRefObject<string | null>;
	closeMenu: () => void;
	onShowAddPopup: () => void;
	onTogglePin: (app: AppInfo) => void;
	onRemoveCustomIcon: (app: AppInfo) => void;
	onClearIconCache: () => void;
	onOpenTrayMenu: (trayId: string) => void;
	onNewInstance: (app: AppInfo) => void;
	onExtraClick: (extra: DockExtra) => void;
	onEjectExtra: (extra: DockExtra) => void;
	onHideDriveFromDock: (extra: DockExtra) => void;
	onRemoveExtraFromDock: (extra: DockExtra) => void;
	onOpenTaskView: () => void;
	onHideTaskView: () => void;
	onActionError: (error: unknown) => void;
}

export function DockContextMenu({
	contextMenu,
	menuRef,
	menuPos,
	scale,
	setActiveSubmenu,
	customIcons,
	iconPickerTargetRef,
	closeMenu,
	onShowAddPopup,
	onTogglePin,
	onRemoveCustomIcon,
	onClearIconCache,
	onOpenTrayMenu,
	onNewInstance,
	onExtraClick,
	onEjectExtra,
	onHideDriveFromDock,
	onRemoveExtraFromDock,
	onOpenTaskView,
	onHideTaskView,
	onActionError
}: DockContextMenuProps) {
	const { t, dir } = useI18n();

	const renderZenithOptionsSubmenu = () => (
		<div
			className="menu-item has-submenu"
			onMouseEnter={() => setActiveSubmenu("zenith")}
			onMouseLeave={() => setActiveSubmenu(null)}
		>
			{t.dockUi.menu.zenithOptions}
			<span className="submenu-arrow">▶</span>
			<div className="submenu">
				<div
					className="menu-item"
					onClick={() => {
						invoke("open_settings_window");
						closeMenu();
					}}
				>
					{t.dockUi.menu.openSettings}
				</div>
				<div className="menu-item" onClick={() => invoke("restart_zenith")}>
					{t.dockUi.menu.restartZenith}
				</div>
				<div
					className="menu-item"
					onClick={() => {
						onClearIconCache();
						closeMenu();
					}}
				>
					{t.dockUi.menu.clearIconCache}
				</div>
				<div className="menu-divider" />
				<div className="menu-item quit" onClick={() => invoke("quit_zenith")}>
					{t.dockUi.menu.quitZenith}
				</div>
			</div>
		</div>
	);

	return (
		<div
			ref={menuRef}
			className="context-menu"
			dir={dir}
			style={{
				left: (menuPos?.left ?? contextMenu.x) / scale,
				top: (menuPos?.top ?? contextMenu.y) / scale,
				visibility: menuPos ? "visible" : "hidden",
				zoom: scale
			}}
			onClick={(e) => e.stopPropagation()}
		>
			{!contextMenu.extra &&
				!contextMenu.taskView &&
				(!contextMenu.app || contextMenu.app.path === "start") && (
					<div
						style={{
							maxHeight: Math.max(64, window.innerHeight / scale - 200),
							overflowY: "auto"
						}}
					>
						{(contextMenu.app
							? [
									["installed-apps", t.dockUi.startMenu.installedApps],
									["power-options", t.dockUi.startMenu.powerOptions],
									["device-manager", t.dockUi.startMenu.deviceManager],
									["network-connections", t.dockUi.startMenu.networkConnections],
									["disk-management", t.dockUi.startMenu.diskManagement],
									["computer-management", t.dockUi.startMenu.computerManagement],
									["task-manager", t.dockUi.startMenu.taskManager],
									["settings", t.dockUi.startMenu.settings]
								]
							: [
									["task-manager", t.dockUi.startMenu.taskManager],
									["taskbar-settings", t.dockUi.startMenu.taskbarSettings]
								]
						).map(([action, label]) => (
							<div
								key={action}
								className="menu-item"
								onClick={() => {
									closeMenu();
									invoke("open_system_action", { action }).catch(onActionError);
								}}
							>
								{label}
							</div>
						))}
						<div className="menu-divider" />
					</div>
				)}
			{contextMenu.extra ? (
				<>
					<div
						className="menu-item"
						onClick={() => {
							const extra = contextMenu.extra!;
							closeMenu();
							onExtraClick(extra);
						}}
					>
						{t.dockUi.menu.open}
					</div>
					{contextMenu.extra.kind === "drive" && contextMenu.extra.removable && (
						<div className="menu-item" onClick={() => onEjectExtra(contextMenu.extra!)}>
							{t.dockUi.menu.eject}
						</div>
					)}
					{contextMenu.extra.kind === "drive" && (
						<>
							<div className="menu-divider" />
							<div
								className="menu-item quit"
								onClick={() => onHideDriveFromDock(contextMenu.extra!)}
							>
								{t.dockUi.menu.removeFromDock}
							</div>
						</>
					)}
					{contextMenu.extra.kind === "custom" && (
						<>
							<div className="menu-divider" />
							<div
								className="menu-item quit"
								onClick={() => onRemoveExtraFromDock(contextMenu.extra!)}
							>
								{t.dockUi.menu.removeFromDock}
							</div>
						</>
					)}
				</>
			) : contextMenu.taskView ? (
				<>
					<div
						className="menu-item"
						onClick={() => {
							closeMenu();
							onOpenTaskView();
						}}
					>
						{t.dockUi.menu.openTaskView}
					</div>
					<div className="menu-divider" />
					<div className="menu-item" onClick={onHideTaskView}>
						{t.dockUi.menu.hideTaskView}
					</div>
				</>
			) : contextMenu.app ? (
				<>
					<div className="menu-item" onClick={() => onTogglePin(contextMenu.app!)}>
						{contextMenu.app.is_pinned ? t.dockUi.menu.unpinFromDock : t.dockUi.menu.pinToDock}
					</div>
					{contextMenu.app.is_pinned && contextMenu.app.path !== "start" && (
						<>
							<div className="menu-divider" />
							<div
								className="menu-item"
								onClick={() => {
									const isHost = isBrowserHost(contextMenu.app!.path);
									const ck = isHost
										? `${contextMenu.app!.path}:${contextMenu.app!.name.toLowerCase()}`
										: contextMenu.app!.path;
									iconPickerTargetRef.current = ck;
									closeMenu();
									setTimeout(() => {
										document.getElementById("icon-file-input")?.click();
									}, 50);
								}}
							>
								{t.dockUi.menu.changeIcon}
							</div>
							{(() => {
								const isHost = isBrowserHost(contextMenu.app!.path);
								const ck = isHost
									? `${contextMenu.app!.path}:${contextMenu.app!.name.toLowerCase()}`
									: contextMenu.app!.path;
								return customIcons[ck] ? (
									<div
										className="menu-item"
										onClick={() => {
											onRemoveCustomIcon(contextMenu.app!);
											closeMenu();
										}}
									>
										{t.dockUi.menu.resetIcon}
									</div>
								) : null;
							})()}
						</>
					)}
					<div className="menu-divider" />
					<div
						className="menu-item"
						onClick={() => {
							onShowAddPopup();
							closeMenu();
						}}
					>
						{t.dockUi.menu.addAppToDock}
					</div>
					{renderZenithOptionsSubmenu()}
					{(() => {
						// App actions sit together just above Close, like the taskbar's
						// jump list: the app's tray menus, then a new instance.
						const app = contextMenu.app!;
						const canOpenNew = app.is_running && app.path !== "start";
						if (!app.tray_ids?.length && !canOpenNew) return null;
						return (
							<>
								<div className="menu-divider" />
								{app.tray_ids?.map((id, index, ids) => (
									<div key={id} className="menu-item" onClick={() => void onOpenTrayMenu(id)}>
										{t.dockUi.menu.trayMenuCount(index, ids.length)}
									</div>
								))}
								{canOpenNew && (
									<div
										className="menu-item"
										onClick={() => {
											onNewInstance(app);
											closeMenu();
										}}
									>
										{t.dockUi.menu.openNewInstance}
									</div>
								)}
							</>
						);
					})()}
					{contextMenu.app.is_running && !contextMenu.app.is_background && (
						<>
							{contextMenu.app.path === "start" && !contextMenu.app.tray_ids?.length && (
								<div className="menu-divider" />
							)}
							<div
								className="menu-item quit"
								onClick={async () => {
									// Close every window of the item, like the taskbar's
									// "Close all windows", not just the first one.
									const app = contextMenu.app;
									const hwnds =
										app?.all_hwnds?.map(([hwnd]) => hwnd) ?? (app?.hwnd ? [app.hwnd] : []);
									await Promise.all(hwnds.map((hwnd) => invoke("close_window", { hwnd })));
									closeMenu();
								}}
							>
								{contextMenu.app.all_hwnds && contextMenu.app.all_hwnds.length > 1
									? t.dockUi.menu.closeAllWindows(contextMenu.app.all_hwnds.length)
									: t.dockUi.menu.closeWindow}
							</div>
						</>
					)}
				</>
			) : (
				<>
					<div
						className="menu-item"
						onClick={() => {
							onShowAddPopup();
							closeMenu();
						}}
					>
						{t.dockUi.menu.addAppToDock}
					</div>
					{renderZenithOptionsSubmenu()}
				</>
			)}
		</div>
	);
}
