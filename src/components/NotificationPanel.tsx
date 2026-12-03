import { useState, useCallback, useMemo } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ChevronLeft, ChevronDown, Bell, BellOff, Trash2, X } from "lucide-react";
import { useI18n } from "../i18n";
import { settingsStore, useSetting } from "../settings/settingsStore";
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
	const [collapsedGroups, setCollapsedGroups] = useState<Record<string, boolean>>({});
	const mutedAppsJson = useSetting("zenith-notifications-muted-apps");

	const mutedApps = useMemo(() => {
		try {
			const parsed = JSON.parse(mutedAppsJson);
			return Array.isArray(parsed)
				? parsed.map((s) => String(s).trim().toLowerCase()).filter(Boolean)
				: [];
		} catch {
			return [] as string[];
		}
	}, [mutedAppsJson]);

	const mutedSet = useMemo(() => new Set(mutedApps), [mutedApps]);

	const toggleMuteApp = useCallback(
		(appName: string) => {
			const norm = appName.trim().toLowerCase();
			if (!norm) return;
			const next = mutedSet.has(norm)
				? mutedApps.filter((a) => a !== norm)
				: [...mutedApps, norm];
			const serialized = JSON.stringify(next);
			try {
				localStorage.setItem("zenith-notifications-muted-apps", serialized);
			} catch {}
			settingsStore.setLocal("zenith-notifications-muted-apps", serialized);
			invoke("save_setting", {
				key: "zenith-notifications-muted-apps",
				value: serialized
			}).catch(() => {});
		},
		[mutedApps, mutedSet]
	);

	const groupedNotifications = useMemo(() => {
		const map = new Map<string, WindowsNotificationItem[]>();
		for (const item of notifications) {
			const key = item.appName || "App";
			const list = map.get(key);
			if (list) list.push(item);
			else map.set(key, [item]);
		}
		return Array.from(map.entries()).map(([appName, items]) => ({ appName, items }));
	}, [notifications]);

	const toggleGroup = useCallback((appName: string) => {
		setCollapsedGroups((prev) => ({ ...prev, [appName]: !prev[appName] }));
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
			<div className="qp-body notif-scroll-body" style={{ gap: 6, padding: "2px 0 0" }}>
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

						{mutedApps.length > 0 && (
							<div className="notif-muted-bar">
								{mutedApps.map((app) => (
									<button
										key={app}
										type="button"
										className="notif-muted-chip"
										onClick={() => toggleMuteApp(app)}
										title={n.enableTitle}
									>
										<BellOff size={9} strokeWidth={2.2} />
										<span>{app}</span>
										<X size={9} strokeWidth={2.2} />
									</button>
								))}
							</div>
						)}

						{notifications.length === 0 ? (
							<div className="notif-inbox-empty">{n.noNotifications}</div>
						) : (
							<div className="notif-groups-list">
								{groupedNotifications.map(({ appName, items }) => {
									const isCollapsed = Boolean(collapsedGroups[appName]);
									const isAppMuted = mutedSet.has(appName.trim().toLowerCase());
									return (
										<div key={appName} className="notif-group">
											<div
												className="notif-group-header"
												role="button"
												tabIndex={0}
												onClick={() => items.length > 1 && toggleGroup(appName)}
												onKeyDown={(e) => {
													if (items.length > 1 && (e.key === "Enter" || e.key === " ")) {
														e.preventDefault();
														toggleGroup(appName);
													}
												}}
											>
												<span className="notif-group-name" dir="auto">
													{appName}
												</span>
												<span className="notif-group-count">{items.length}</span>
												<button
													type="button"
													className={`notif-group-mute ${isAppMuted ? "muted" : ""}`}
													onClick={(e) => {
														e.stopPropagation();
														toggleMuteApp(appName);
													}}
													title={isAppMuted ? n.enableTitle : n.disableTitle}
													aria-label={isAppMuted ? n.enableTitle : n.disableTitle}
												>
													{isAppMuted ? (
														<BellOff size={10} strokeWidth={2.2} />
													) : (
														<Bell size={10} strokeWidth={2.2} />
													)}
												</button>
												{items.length > 1 && (
													<ChevronDown
														size={11}
														strokeWidth={2.2}
														className={`notif-group-chevron ${isCollapsed ? "collapsed" : ""}`}
													/>
												)}
											</div>
											{!isCollapsed && (
												<ul className="notif-inbox-list">
													{items.map((item) => (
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
										</div>
									);
								})}
							</div>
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
