import { motion } from "framer-motion";
import { useI18n } from "../../i18n";
import type { DockPreviewItem } from "../utils";

export interface DockPreviewTooltipProps {
	previews: DockPreviewItem[];
	appName: string;
	isPreviewHoveredRef: React.MutableRefObject<boolean>;
	onHoverLeave: () => void;
	onFocusWindow: (hwnd: number) => void;
	onClosePreview: (e: React.MouseEvent, hwnd: number) => void;
}

export function DockPreviewTooltip({
	previews,
	appName,
	isPreviewHoveredRef,
	onHoverLeave,
	onFocusWindow,
	onClosePreview
}: DockPreviewTooltipProps) {
	const { t } = useI18n();

	return (
		<motion.div
			className={`preview-tooltip ${previews.length > 1 ? "multi" : ""}`}
			initial={{ opacity: 0, y: 10, scale: 0.95 }}
			animate={{ opacity: 1, y: 0, scale: 1 }}
			exit={{ opacity: 0, scale: 0.95 }}
			transition={{ duration: 0.15 }}
			onMouseEnter={() => {
				isPreviewHoveredRef.current = true;
			}}
			onMouseLeave={() => {
				isPreviewHoveredRef.current = false;
				onHoverLeave();
			}}
		>
			<div className="preview-items">
				{previews.map((prev, idx) => (
					<div
						key={prev.hwnd}
						className="preview-item"
						onClick={() => onFocusWindow(prev.hwnd)}
					>
						<img src={prev.image} alt={`Preview ${idx}`} />
						<div className="preview-label">{prev.title || appName}</div>
						<button
							className="preview-close-btn"
							onClick={(e) => onClosePreview(e, prev.hwnd)}
							title={t.dockUi.closeWindow}
						>
							<svg
								width="10"
								height="10"
								viewBox="0 0 24 24"
								fill="none"
								stroke="currentColor"
								strokeWidth="3"
								strokeLinecap="round"
							>
								<line x1="18" y1="6" x2="6" y2="18"></line>
								<line x1="6" y1="6" x2="18" y2="18"></line>
							</svg>
						</button>
					</div>
				))}
			</div>
		</motion.div>
	);
}
