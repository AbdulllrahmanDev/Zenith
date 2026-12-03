export interface DockStack {
	id: string;
	name: string;
	appKeys: string[];
}

export function parseDockStacks(raw: string | null | undefined): DockStack[] {
	if (!raw) return [];
	try {
		const parsed = JSON.parse(raw);
		if (!Array.isArray(parsed)) return [];
		return parsed
			.filter(
				(s): s is DockStack =>
					Boolean(s) &&
					typeof s.id === "string" &&
					typeof s.name === "string" &&
					Array.isArray(s.appKeys)
			)
			.map((s) => ({
				id: s.id,
				name: s.name,
				appKeys: Array.from(
					new Set(s.appKeys.filter((k): k is string => typeof k === "string" && k.length > 0))
				)
			}))
			.filter((s) => s.appKeys.length > 0);
	} catch {
		return [];
	}
}

export function serializeDockStacks(stacks: DockStack[]): string {
	return JSON.stringify(stacks.filter((s) => s.appKeys.length > 0));
}

export function parseDockSpacers(raw: string | null | undefined): string[] {
	if (!raw) return [];
	try {
		const parsed = JSON.parse(raw);
		if (!Array.isArray(parsed)) return [];
		return Array.from(
			new Set(parsed.filter((k): k is string => typeof k === "string" && k.length > 0))
		);
	} catch {
		return [];
	}
}

export function serializeDockSpacers(spacers: string[]): string {
	return JSON.stringify(Array.from(new Set(spacers.filter((k) => k.length > 0))));
}

export function toggleDockSpacer(spacers: string[], appKey: string): string[] {
	if (!appKey) return spacers;
	return spacers.includes(appKey) ? spacers.filter((k) => k !== appKey) : [...spacers, appKey];
}

export function addAppToStack(
	stacks: DockStack[],
	appKey: string,
	targetStackId: string | null,
	defaultName: string
): DockStack[] {
	const cleaned = stacks
		.map((s) => ({ ...s, appKeys: s.appKeys.filter((k) => k !== appKey) }))
		.filter((s) => s.appKeys.length > 0);
	if (targetStackId) {
		return cleaned.map((s) =>
			s.id === targetStackId ? { ...s, appKeys: [...s.appKeys, appKey] } : s
		);
	}
	const nextNum = cleaned.length + 1;
	return [
		...cleaned,
		{
			id: `stack-${Date.now()}`,
			name: `${defaultName} ${nextNum}`,
			appKeys: [appKey]
		}
	];
}

export function removeAppFromStack(stacks: DockStack[], appKey: string): DockStack[] {
	return stacks
		.map((s) => ({ ...s, appKeys: s.appKeys.filter((k) => k !== appKey) }))
		.filter((s) => s.appKeys.length > 0);
}

export function deleteDockStack(stacks: DockStack[], stackId: string): DockStack[] {
	return stacks.filter((s) => s.id !== stackId);
}
