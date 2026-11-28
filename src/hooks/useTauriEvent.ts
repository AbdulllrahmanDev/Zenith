import { useEffect, useRef } from "react";
import { listen } from "@tauri-apps/api/event";

/**
 * Subscribe to a Tauri event with race-free cleanup on unmount or disable.
 * Uses a ref for `handler` so listeners are registered once per `(event, enabled)`.
 */
export function useTauriEvent<T>(
	event: string,
	handler: (payload: T) => void,
	enabled = true
): void {
	const handlerRef = useRef(handler);
	handlerRef.current = handler;

	useEffect(() => {
		if (!enabled) return;

		let cancelled = false;
		let unlisten: (() => void) | undefined;

		listen<T>(event, (ev) => {
			if (!cancelled) {
				handlerRef.current(ev.payload);
			}
		})
			.then((fn) => {
				if (cancelled) {
					fn();
				} else {
					unlisten = fn;
				}
			})
			.catch(() => {});

		return () => {
			cancelled = true;
			unlisten?.();
		};
	}, [event, enabled]);
}
