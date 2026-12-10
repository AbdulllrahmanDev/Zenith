import type { CSSProperties, RefObject } from "react";
import {
	CalendarClock,
	CheckSquare,
	ClipboardList,
	Home,
	Moon,
	Share2,
	Workflow
} from "lucide-react";
import "./NotchNavBar.css";

export type NotchNavTabId =
	| "command-center"
	| "calendar"
	| "prayer"
	| "tasks"
	| "ai-chat"
	| "automations"
	| "clipboard"
	| "shelf";

export interface NotchNavItem {
	id: NotchNavTabId;
	label: string;
}

interface NotchNavBarProps {
	position: "integrated" | "right" | "left";
	activeMode: string;
	items: NotchNavItem[];
	onSelect: (id: NotchNavTabId) => void;
	dir: "rtl" | "ltr";
	railRef?: RefObject<HTMLDivElement | null>;
	onMouseEnter?: () => void;
	onMouseLeave?: () => void;
	style?: CSSProperties;
}

function renderNavIcon(id: NotchNavTabId) {
	switch (id) {
		case "command-center":
			return <Home size={14} strokeWidth={1.8} />;
		case "calendar":
			return <CalendarClock size={14} strokeWidth={1.8} />;
		case "prayer":
			return <Moon size={14} strokeWidth={1.8} />;
		case "tasks":
			return <CheckSquare size={14} strokeWidth={1.8} />;
		case "ai-chat":
			return <span className="notch-nav-ai-mark">Ai</span>;
		case "automations":
			return <Workflow size={14} strokeWidth={1.8} />;
		case "clipboard":
			return <ClipboardList size={14} strokeWidth={1.8} />;
		case "shelf":
			return <Share2 size={14} strokeWidth={1.8} />;
	}
}

export function NotchNavBar({
	position,
	activeMode,
	items,
	onSelect,
	dir,
	railRef,
	onMouseEnter,
	onMouseLeave,
	style
}: NotchNavBarProps) {
	const normalizedActive =
		activeMode === "wifi" || activeMode === "bluetooth" || activeMode === "notifications"
			? "command-center"
			: activeMode;

	const className =
		position === "integrated"
			? "notch-nav-integrated"
			: `notch-nav-rail notch-nav-rail--${position}`;

	return (
		<div
			ref={railRef}
			className={className}
			dir={dir}
			style={style}
			onMouseEnter={onMouseEnter}
			onMouseLeave={onMouseLeave}
			onClick={(e) => e.stopPropagation()}
			onWheel={(e) => e.stopPropagation()}
		>
			{items.map((item) => {
				const isActive = normalizedActive === item.id;
				return (
					<button
						key={item.id}
						type="button"
						className={`notch-nav-btn${isActive ? " active" : ""}`}
						onClick={(e) => {
							e.stopPropagation();
							onSelect(item.id);
						}}
						title={item.label}
						aria-label={item.label}
						aria-current={isActive ? "page" : undefined}
					>
						{renderNavIcon(item.id)}
					</button>
				);
			})}
		</div>
	);
}
