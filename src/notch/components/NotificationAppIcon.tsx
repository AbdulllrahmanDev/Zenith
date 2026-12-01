import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

const iconCache = new Map<string, string | null>();
const pendingRequests = new Map<string, Promise<string | null>>();

function extractInitial(appName: string): string {
	const trimmed = appName.trim();
	if (!trimmed) return "A";
	const match = trimmed.match(/[\p{L}\p{N}]/u);
	return (match ? match[0] : trimmed[0]).toUpperCase();
}

export function NotificationAppIcon({
	appId,
	appName
}: {
	appId: string;
	appName: string;
}) {
	const key = `${appId}::${appName}`;
	const [iconSrc, setIconSrc] = useState<string | null>(() =>
		iconCache.has(key) ? (iconCache.get(key) ?? null) : null
	);

	useEffect(() => {
		if (iconCache.has(key)) {
			setIconSrc(iconCache.get(key) ?? null);
			return;
		}
		let cancelled = false;
		let req = pendingRequests.get(key);
		if (!req) {
			req = invoke<string | null>("get_app_icon", {
				path: appId || appName,
				name: appName
			})
				.then((res) => (typeof res === "string" && res.length > 0 ? res : null))
				.catch(() => null)
				.finally(() => {
					pendingRequests.delete(key);
				});
			pendingRequests.set(key, req);
		}
		void req.then((res) => {
			iconCache.set(key, res);
			if (!cancelled) {
				setIconSrc(res);
			}
		});
		return () => {
			cancelled = true;
		};
	}, [key, appId, appName]);

	if (iconSrc) {
		return (
			<img
				className="notification-app-icon-img"
				src={iconSrc}
				alt=""
				draggable={false}
			/>
		);
	}

	return (
		<span className="notification-app-icon-fallback" aria-hidden="true">
			{extractInitial(appName)}
		</span>
	);
}
