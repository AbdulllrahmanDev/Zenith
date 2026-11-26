import { useState, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ChevronLeft, Bell, BellOff, Check, Trash2, X } from "lucide-react";
import { useI18n } from "../i18n";
import type {
	WindowsNotificationAction,
	WindowsNotificationItem
} from "../notch/hooks/useWindowsNotifications";
import { formatNotificationRelativeTime } from "../notch/components/NotchNotificationBanner";
import "./QuickPanel.css";

interface NotificationPanelProps {
	onBack: () => void;
	openSettingsWindow: () => void;
	notificationsEnabled: boolean;
	onToggleNotifications: () => void;
	notificationsSilent: boolean;
	onToggleSilent: () => void;
	notificationsNotchEnabled: boolean;
	onToggleNotchDelivery: () => void;
	notifications: WindowsNotificationItem[];
	onDismissNotification: (id: number) => void;
	onClearAllNotifications: () => void;
	onActivateNotification: (item: WindowsNotificationItem, action?: WindowsNotificationAction) => void;
}

export function NotificationPanel({
	onBack,
	openSettingsWindow,
	notificationsEnabled,
	onToggleNotifications,
	notificationsSilent,
	onToggleSilent,
	notificationsNotchEnabled,
	onToggleNotchDelivery,
	notifications,
	onDismissNotification,
	onClearAllNotifications,
	onActivateNotification
}: NotificationPanelProps) {
	const { t, dir } = useI18n();
	const n = t.quickPanels.notifications;
	const [testSent, setTestSent] = useState(false);

	const handleTest = useCallback(() => {
		invoke("trigger_test_windows_notification", {}).catch(() => {});
		setTestSent(true);
		setTimeout(() => setTestSent(false), 2500);
	}, []);

	return (
		<div className="qp" dir={dir} onClick={(e) => e.stopPropagation()}>
			{/* Header */}
			<div className="qp-header">
				<button
					className="qp-icon-btn"
					onClick={onBack}
					aria-label={t.quickPanels.backToControls}
					title={n.backTitle}
				>
					<ChevronLeft />
				</button>
				<span className="qp-title">{n.title}</span>
				<button
					className={`qp-switch ${notificationsEnabled ? "on" : ""}`}
					role="switch"
					aria-checked={notificationsEnabled}
					aria-label={n.masterAria}
					onClick={onToggleNotifications}
					title={notificationsEnabled ? n.disableTitle : n.enableTitle}
				>
					<span />
				</button>
			</div>

			{/* Body */}
			<div className="qp-body" style={{ gap: 6, padding: "2px 0 0" }}>
				{!notificationsEnabled ? (
					<div className="qp-empty">
						<BellOff size={22} strokeWidth={1.5} />
						<span>{n.offState}</span>
					</div>
				) : (
					<>
						{/* Compact Delivery + Sound Controls */}
						<div className="notif-controls-card">
							<div className="notif-control-row">
								<div className="notif-control-copy">
									<span className="notif-control-label">{n.showInNotch}</span>
									<span className="notif-control-sub">
										{notificationsNotchEnabled ? n.showInNotchOn : n.showInNotchOff}
									</span>
								</div>
								<button
									className={`qp-switch ${notificationsNotchEnabled ? "on" : ""}`}
									role="switch"
									aria-checked={notificationsNotchEnabled}
									onClick={onToggleNotchDelivery}
									title={n.toggleDeliveryTitle}
								>
									<span />
								</button>
							</div>

							<div className="notif-control-row">
								<div className="notif-control-copy">
									<span className="notif-control-label">{n.silentMode}</span>
									<span className="notif-control-sub">
										{notificationsSilent ? n.soundMuted : n.soundEnabled}
									</span>
								</div>
								<button
									className={`qp-switch ${notificationsSilent ? "on" : ""}`}
									role="switch"
									aria-checked={notificationsSilent}
									onClick={onToggleSilent}
									title={n.toggleSilentTitle}
								>
									<span />
								</button>
							</div>

							<button
								className={`qp-btn ${testSent ? "" : "primary"}`}
								onClick={handleTest}
								style={{
									width: "100%",
									height: 22,
									gap: 5,
									fontSize: 10,
									background: testSent ? "rgba(16, 185, 129, 0.25)" : undefined,
									color: testSent ? "#34d399" : undefined,
									borderColor: testSent ? "rgba(16, 185, 129, 0.4)" : undefined
								}}
							>
								{testSent ? (
									<>
										<Check size={12} strokeWidth={2.5} />
										<span>{n.testSent}</span>
									</>
								) : (
									<>
										<Bell size={12} strokeWidth={2} />
										<span>{n.testBtn}</span>
									</>
								)}
							</button>
						</div>

						{/* Windows Notifications Inbox */}
						<div className="notif-inbox-header">
							<span className="notif-inbox-heading">
								{n.recentTitle}
								{notifications.length > 0 && (
									<span className="notif-inbox-count">{notifications.length}</span>
								)}
							</span>
							{notifications.length > 0 && (
								<button
									type="button"
									className="notif-clear-btn"
									onClick={onClearAllNotifications}
								>
									<Trash2 size={10} strokeWidth={2.2} />
									<span>{n.clearAll}</span>
								</button>
							)}
						</div>

						{notifications.length === 0 ? (
							<div className="notif-inbox-empty">{n.noNotifications}</div>
						) : (
							<ul className="notif-inbox-list">
								{notifications.map((item) => (
									<li key={item.id} className="notif-inbox-item">
										<div
											className="notif-inbox-card"
											role="button"
											tabIndex={0}
											onClick={() => onActivateNotification(item)}
											onKeyDown={(e) => {
												if (e.key === "Enter" || e.key === " ") {
													e.preventDefault();
													onActivateNotification(item);
												}
											}}
											title={n.openApp}
										>
											<div className="notif-inbox-meta">
												<span className="notif-inbox-app" dir="auto">
													{item.appName}
												</span>
												<span className="notif-inbox-time">
													{formatNotificationRelativeTime(item.arrivalTimeMs, n)}
												</span>
												<button
													type="button"
													className="notif-inbox-dismiss"
													onClick={(e) => {
														e.stopPropagation();
														onDismissNotification(item.id);
													}}
													aria-label={n.dismiss}
													title={n.dismiss}
												>
													<X size={11} strokeWidth={2.2} />
												</button>
											</div>
											<div className="notif-inbox-title" dir="auto">
												{item.title}
											</div>
											{item.body && (
												<div className="notif-inbox-body" dir="auto">
													{item.body}
												</div>
											)}
											{item.actions.length > 0 && (
												<div className="notif-inbox-actions">
													{item.actions.slice(0, 3).map((action, idx) => (
														<button
															key={`${item.id}-act-${idx}`}
															type="button"
															className="notif-inbox-action-btn"
															onClick={(e) => {
																e.stopPropagation();
																onActivateNotification(item, action);
															}}
															dir="auto"
														>
															{action.label}
														</button>
													))}
												</div>
											)}
										</div>
									</li>
								))}
							</ul>
						)}
					</>
				)}
			</div>

			{/* Footer: Link to full Settings */}
			<button className="qp-footer" onClick={openSettingsWindow}>
				{n.moreSettings}
			</button>
		</div>
	);
}
