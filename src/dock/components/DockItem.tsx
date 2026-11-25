import { AnimatePresence, motion, Reorder } from "framer-motion";
import type { AppInfo } from "../../dockApps";
import { useI18n } from "../../i18n";
import {
	ICON_VARIANTS,
	isBrowserHost,
	itemKey,
	resolveStartIcon,
	type DockPreviewData
} from "../utils";
import { DockPreviewTooltip } from "./DockPreviewTooltip";

// Stable module-level constants so object references never change between renders,
// preventing Framer Motion from re-triggering animations on every re-render.
const ITEM_ENTRY_TRANSITION = {
	opacity: { duration: 0.15, delay: 0.15 },
	scale: { type: "spring" as const, stiffness: 400, damping: 25, delay: 0.15 }
};
const ITEM_INITIAL = { opacity: 0, scale: 0 };
const ITEM_ANIMATE = { opacity: 1, scale: 1 };
const ITEM_EXIT = { opacity: 0, scale: 0 };

// One dot per open window, capped at three.
function WindowDots({ count, background }: { count: number; background?: boolean }) {
	const { t } = useI18n();
	return (
		<div
			className="window-dots"
			role="img"
			aria-label={background ? t.dockUi.runningInBg : t.dockUi.openWindowsCount(count)}
		>
			{Array.from({ length: background ? 1 : Math.min(Math.max(count, 1), 3) }, (_, i) => (
				<div key={i} className={`active-indicator${background ? " background-indicator" : ""}`} />
			))}
		</div>
	);
}

export interface DockItemProps {
	app: AppInfo;
	pinned: boolean;
	isDragging: boolean;
	hoveredApp: string | null;
	pressedApp: string | null;
	dockPreviewEnabled: boolean;
	previewData: DockPreviewData | null;
	isPreviewHoveredRef: React.MutableRefObject<boolean>;
	customIcons: Record<string, string>;
	iconsMap: Record<string, string>;
	startIcon: string;
	setHoveredApp: (id: string | null) => void;
	setPressedApp: (id: string | null) => void;
	onDragStart?: () => void;
	onDragEnd?: () => void;
	onContextMenu: (e: React.MouseEvent, app: AppInfo) => void;
	onMiddleClick: (e: React.MouseEvent, app: AppInfo) => void;
	onAppClick: (app: AppInfo) => void;
	onFocusWindow: (hwnd: number) => void;
	onClosePreview: (e: React.MouseEvent, hwnd: number) => void;
}

export function DockItem({
	app,
	pinned,
	isDragging,
	hoveredApp,
	pressedApp,
	dockPreviewEnabled,
	previewData,
	isPreviewHoveredRef,
	customIcons,
	iconsMap,
	startIcon,
	setHoveredApp,
	setPressedApp,
	onDragStart,
	onDragEnd,
	onContextMenu,
	onMiddleClick,
	onAppClick,
	onFocusWindow,
	onClosePreview
}: DockItemProps) {
	const key = itemKey(app);
	const isHost = isBrowserHost(app.path);
	const cacheKey = isHost
		? `${app.path}:${app.name.toLowerCase()}`
		: app.hwnd
			? `${app.path}-${app.hwnd}`
			: app.path;
	// Running host items must not use the shared path fallback: the
	// browser and its PWAs share one path, so it would leak one item's
	// icon onto the others.
	const allowPathFallback = !isHost || !app.is_running;
	const isZenithOrSettings =
		app.name.toLowerCase() === "settings" ||
		app.name.toLowerCase() === "zenith" ||
		app.path.toLowerCase().includes("zenith.exe");

	const icon = isZenithOrSettings
		? customIcons[cacheKey] || resolveStartIcon(startIcon)
		: customIcons[cacheKey] ||
			(allowPathFallback && customIcons[app.path]) ||
			iconsMap[cacheKey] ||
			(allowPathFallback && iconsMap[app.path]) ||
			app.icon;

	const showPreview =
		dockPreviewEnabled &&
		previewData !== null &&
		previewData.id === key &&
		hoveredApp === key;

	const handleHoverLeave = () => {
		setHoveredApp(null);
		setPressedApp(null);
	};

	const content = (
		<>
			<AnimatePresence>
				{showPreview && previewData && (
					<DockPreviewTooltip
						key="preview-tooltip"
						previews={previewData.previews}
						appName={app.name}
						isPreviewHoveredRef={isPreviewHoveredRef}
						onHoverLeave={handleHoverLeave}
						onFocusWindow={onFocusWindow}
						onClosePreview={onClosePreview}
					/>
				)}
			</AnimatePresence>

			{/* Fallback to text tooltip if previews are disabled, app isn't running, or preview failed to load */}
			{(!dockPreviewEnabled ||
				(dockPreviewEnabled && hoveredApp === key && !previewData)) && (
				<div className="tooltip">{app.name}</div>
			)}

			<motion.div
				className="dock-icon"
				variants={ICON_VARIANTS}
				animate={
					pressedApp === key
						? "tap"
						: hoveredApp === key && !isDragging
							? "hover"
							: "idle"
				}
				whileDrag={pinned ? "drag" : undefined}
				onPointerDown={() => setPressedApp(key)}
				onPointerUp={() => setPressedApp(null)}
				onPointerCancel={() => setPressedApp(null)}
			>
				{icon ? (
					<img
						src={icon}
						alt={app.name}
						className={isZenithOrSettings ? "zenith-icon-img" : ""}
						draggable={false}
					/>
				) : (
					<div className="fallback-icon">{app.name[0]}</div>
				)}
			</motion.div>

			{app.is_running && (
				<WindowDots
					count={app.all_hwnds?.length ?? 1}
					background={app.is_background}
				/>
			)}
		</>
	);

	if (pinned) {
		return (
			<Reorder.Item
				as="div"
				value={key}
				style={{ position: "relative" }}
				onDragStart={onDragStart}
				onDragEnd={onDragEnd}
				onContextMenu={(e) => onContextMenu(e, app)}
				onMouseDown={(e) => {
					if (e.button === 1) e.preventDefault();
				}}
				onAuxClick={(e) => onMiddleClick(e, app)}
				onClick={(e) => {
					e.stopPropagation();
					if (!isDragging) onAppClick(app);
				}}
			>
				<motion.div
					className="dock-icon-wrapper"
					initial={ITEM_INITIAL}
					animate={ITEM_ANIMATE}
					exit={ITEM_EXIT}
					transition={ITEM_ENTRY_TRANSITION}
					onMouseEnter={() => setHoveredApp(key)}
					onMouseLeave={() => {
						if (!isPreviewHoveredRef.current) {
							handleHoverLeave();
						}
					}}
				>
					{content}
				</motion.div>
			</Reorder.Item>
		);
	}

	return (
		<motion.div
			layout
			initial={ITEM_INITIAL}
			animate={{ ...ITEM_ANIMATE, transition: ITEM_ENTRY_TRANSITION }}
			exit={{ opacity: 0, scale: 0, transition: { duration: 0.12 } }}
			className="dock-icon-wrapper"
			onContextMenu={(e) => onContextMenu(e, app)}
			onMouseEnter={() => setHoveredApp(key)}
			onMouseLeave={() => {
				if (!isPreviewHoveredRef.current) {
					handleHoverLeave();
				}
			}}
			onMouseDown={(e) => {
				if (e.button === 1) e.preventDefault();
			}}
			onAuxClick={(e) => onMiddleClick(e, app)}
			onClick={(e) => {
				e.stopPropagation();
				onAppClick(app);
			}}
		>
			{content}
		</motion.div>
	);
}
