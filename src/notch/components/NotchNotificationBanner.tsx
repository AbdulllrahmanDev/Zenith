import { motion } from "framer-motion";
import { X } from "lucide-react";
import { useI18n } from "../../i18n";
import { NotificationAppIcon } from "./NotificationAppIcon";
import type {
	WindowsNotificationAction,
	WindowsNotificationItem
} from "../hooks/useWindowsNotifications";

export function formatNotificationRelativeTime(
	arrivalTimeMs: number,
	labels: {
		justNow: string;
		minutesAgo: (n: number) => string;
		hoursAgo: (n: number) => string;
	}
): string {
	if (!arrivalTimeMs || arrivalTimeMs <= 0) return labels.justNow;
	const diffSec = Math.max(0, Math.floor((Date.now() - arrivalTimeMs) / 1000));
	if (diffSec < 60) return labels.justNow;
	const diffMin = Math.floor(diffSec / 60);
	if (diffMin < 60) return labels.minutesAgo(diffMin);
	const diffHours = Math.floor(diffMin / 60);
	if (diffHours < 24) return labels.hoursAgo(diffHours);
	return new Date(arrivalTimeMs).toLocaleDateString([], { month: "short", day: "numeric" });
}

export interface NotchNotificationBannerProps {
	item: WindowsNotificationItem;
	durationMs?: number;
	remainingMs?: number;
	isPaused: boolean;
	onDismiss: () => void;
	onActivate: (item: WindowsNotificationItem, action?: WindowsNotificationAction) => void;
}

export function NotchNotificationBanner({
	item,
	durationMs = 5000,
	remainingMs,
	isPaused,
	onDismiss,
	onActivate
}: NotchNotificationBannerProps) {
	const { t, dir } = useI18n();
	const n = t.quickPanels.notifications;
	const relTime = formatNotificationRelativeTime(item.arrivalTimeMs, n);
	const effectiveRemainingMs = remainingMs ?? durationMs;
	const countdownLabel =
		durationMs <= 2000
			? `${Math.max(0.1, effectiveRemainingMs / 1000).toFixed(1)}s`
			: `${Math.max(1, Math.ceil(effectiveRemainingMs / 1000))}s`;

	return (
		<motion.div
			key={`notif-banner-${item.id}`}
			className="notification-notch-content"
			dir={dir}
			onClick={(e) => {
				e.stopPropagation();
				onActivate(item);
			}}
			title={n.openApp}
			initial={{ opacity: 0, y: -4 }}
			animate={{ opacity: 1, y: 0 }}
			exit={{
				opacity: 0,
				filter: "blur(4px)",
				transition: { duration: 0.12 }
			}}
			transition={{ type: "spring", stiffness: 420, damping: 32 }}
		>
			<div className="notification-notch-header">
				<div className="notification-notch-app">
					<span className="notification-notch-badge">
						<NotificationAppIcon appId={item.appId} appName={item.appName} />
					</span>
					<span className="notification-notch-app-name" dir="auto">
						{item.appName}
					</span>
					{item.attribution && (
						<span className="notification-notch-attribution" dir="auto">
							{item.attribution}
						</span>
					)}
				</div>
				<div className="notification-notch-header-right">
					<span className={`notification-notch-countdown ${isPaused ? "is-paused" : ""}`}>
						{countdownLabel}
					</span>
					<span className="notification-notch-time">{relTime}</span>
					<button
						type="button"
						className="notification-notch-close"
						onClick={(e) => {
							e.stopPropagation();
							onDismiss();
						}}
						title={n.dismiss}
						aria-label={n.dismiss}
					>
						<X size={13} strokeWidth={2.2} />
					</button>
				</div>
			</div>

			<div className="notification-notch-main">
				<div className="notification-notch-title" dir="auto">
					{item.title}
				</div>
				{item.body && (
					<div className="notification-notch-body" dir="auto">
						{item.body}
					</div>
				)}
			</div>

			{item.actions.length > 0 && (
				<div className="notification-notch-actions">
					{item.actions.slice(0, 3).map((action, idx) => {
						const isDismissAction =
							action.activationType === "dismiss" || action.arguments === "zenith:dismiss";
						return (
							<button
								key={`${action.label}-${idx}`}
								type="button"
								className={`notification-notch-action-btn ${
									idx === 0 && !isDismissAction ? "primary" : ""
								}`}
								onClick={(e) => {
									e.stopPropagation();
									onActivate(item, action);
								}}
								dir="auto"
							>
								{action.label}
							</button>
						);
					})}
				</div>
			)}

		</motion.div>
	);
}
