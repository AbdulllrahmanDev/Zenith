import { useCallback, useState } from "react";
import {
	applySetting,
	parseCustomApiFormat,
	type CustomApiFormat,
	type SettingPersistence
} from "./useSettingPersistence";

export function useTranslatorAiSettingsState(persistence: Pick<SettingPersistence, "saveSetting">) {
	const { saveSetting } = persistence;

	// ── Translator state ──
	const [translatorEnabled, setTranslatorEnabled] = useState(
		() => localStorage.getItem("zenith-translator-enabled") !== "false"
	);
	const [translatorEngine, setTranslatorEngine] = useState<"cloud" | "local">(() =>
		localStorage.getItem("zenith-translator-engine") === "local" ? "local" : "cloud"
	);
	const [translatorProvider, setTranslatorProvider] = useState<
		"gemini" | "groq" | "openai" | "custom"
	>(() => {
		const p = localStorage.getItem("zenith-translator-provider");
		return p === "groq" || p === "openai" || p === "custom" ? p : "gemini";
	});
	const [translatorApiKey, setTranslatorApiKey] = useState(
		() => localStorage.getItem("zenith-translator-api-key") || ""
	);
	const [translatorGroqApiKey, setTranslatorGroqApiKey] = useState(
		() => localStorage.getItem("zenith-translator-groq-api-key") || ""
	);
	const [translatorOpenaiApiKey, setTranslatorOpenaiApiKey] = useState(
		() => localStorage.getItem("zenith-translator-openai-api-key") || ""
	);
	const [translatorCustomApiUrl, setTranslatorCustomApiUrl] = useState(
		() => localStorage.getItem("zenith-translator-custom-api-url") || ""
	);
	const [translatorCustomApiKey, setTranslatorCustomApiKey] = useState(
		() => localStorage.getItem("zenith-translator-custom-api-key") || ""
	);
	const [translatorCustomModel, setTranslatorCustomModel] = useState(
		() => localStorage.getItem("zenith-translator-custom-model") || ""
	);
	const [translatorCustomApiFormat, setTranslatorCustomApiFormat] = useState<CustomApiFormat>(() =>
		parseCustomApiFormat(localStorage.getItem("zenith-translator-custom-api-format"))
	);
	const [translatorTargetLanguage, setTranslatorTargetLanguage] = useState(
		() => localStorage.getItem("zenith-translator-target-language") || "Arabic"
	);
	const [translatorOutputMode, setTranslatorOutputMode] = useState<
		"full" | "explain" | "summarize"
	>(() => {
		const m = localStorage.getItem("zenith-translator-output-mode");
		return m === "explain" || m === "summarize" ? m : "full";
	});
	const [translatorDisplayTarget, setTranslatorDisplayTarget] = useState<"floating" | "notch">(() =>
		localStorage.getItem("zenith-translator-display-target") === "notch" ? "notch" : "floating"
	);
	const [translatorSelectAllFallback, setTranslatorSelectAllFallback] = useState(
		() => localStorage.getItem("zenith-translator-select-all-fallback") !== "false"
	);
	const [translatorAutoPasteArToEn, setTranslatorAutoPasteArToEn] = useState(
		() => localStorage.getItem("zenith-translator-auto-paste-ar-to-en") !== "false"
	);
	const [translatorHotkeyArToEn, setTranslatorHotkeyArToEn] = useState(
		() => localStorage.getItem("zenith-translator-hotkey-ar-to-en") || "Ctrl+Alt+A"
	);
	const [translatorHotkeyAnyToAr, setTranslatorHotkeyAnyToAr] = useState(
		() => localStorage.getItem("zenith-translator-hotkey-any-to-ar") || "Ctrl+Alt+X"
	);
	const [translatorHotkeyScreen, setTranslatorHotkeyScreen] = useState(
		() => localStorage.getItem("zenith-translator-hotkey-screen") || "Ctrl+Alt+S"
	);
	const [translatorHotkeyFullpage, setTranslatorHotkeyFullpage] = useState(
		() => localStorage.getItem("zenith-translator-hotkey-fullpage") || "Ctrl+Alt+W"
	);
	const [translatorHotkeyToggle, setTranslatorHotkeyToggle] = useState(
		() => localStorage.getItem("zenith-translator-hotkey-toggle") || "Ctrl+Alt+Space"
	);
	const [translatorFontSize, setTranslatorFontSize] = useState(
		() => parseInt(localStorage.getItem("zenith-translator-font-size") || "15", 10)
	);
	const [translatorCardTimeoutSec, setTranslatorCardTimeoutSec] = useState(
		() => parseInt(localStorage.getItem("zenith-translator-card-timeout-sec") || "12", 10)
	);
	const [translatorOverlayOpacity, setTranslatorOverlayOpacity] = useState(
		() => parseInt(localStorage.getItem("zenith-translator-overlay-opacity") || "88", 10)
	);
	const [translatorCustomPromptInplace, setTranslatorCustomPromptInplace] = useState(
		() => localStorage.getItem("zenith-translator-custom-prompt-inplace") || ""
	);
	const [translatorCustomPromptQuick, setTranslatorCustomPromptQuick] = useState(
		() => localStorage.getItem("zenith-translator-custom-prompt-quick") || ""
	);

	// ── AI Chat state ──
	const [aiChatEnabled, setAiChatEnabled] = useState(
		() => localStorage.getItem("zenith-ai-chat-enabled") !== "false"
	);
	const [aiChatProvider, setAiChatProvider] = useState<
		"inherit" | "gemini" | "groq" | "openai" | "custom" | "local"
	>(() => {
		const s = localStorage.getItem("zenith-ai-chat-provider");
		return s === "gemini" || s === "groq" || s === "openai" || s === "custom" || s === "local"
			? s
			: "inherit";
	});
	const [aiChatSystemPrompt, setAiChatSystemPrompt] = useState(
		() => localStorage.getItem("zenith-ai-chat-system-prompt") || ""
	);

	// ── Tasks & Notes state ──
	const [tasksEnabled, setTasksEnabled] = useState(
		() => localStorage.getItem("zenith-tasks-enabled") !== "false"
	);
	const [tasksDefaultTab, setTasksDefaultTab] = useState<"tasks" | "notes" | "remember">(() => {
		const v = localStorage.getItem("zenith-tasks-default-tab");
		return v === "notes" || v === "remember" ? v : "tasks";
	});
	const [tasksShowTasksTab, setTasksShowTasksTab] = useState(
		() => localStorage.getItem("zenith-tasks-show-tasks") !== "false"
	);
	const [tasksShowNotesTab, setTasksShowNotesTab] = useState(
		() => localStorage.getItem("zenith-tasks-show-notes") !== "false"
	);
	const [tasksShowQuickAdd, setTasksShowQuickAdd] = useState(
		() => localStorage.getItem("zenith-tasks-show-quick-add") !== "false"
	);
	const [tasksShowCompleted, setTasksShowCompleted] = useState(
		() => localStorage.getItem("zenith-tasks-show-completed") !== "false"
	);
	const [tasksShowTaskNotes, setTasksShowTaskNotes] = useState(
		() => localStorage.getItem("zenith-tasks-show-task-notes") !== "false"
	);
	const [tasksShowSourceBadge, setTasksShowSourceBadge] = useState(
		() => localStorage.getItem("zenith-tasks-show-source-badge") !== "false"
	);
	const [tasksDensity, setTasksDensity] = useState<"comfortable" | "compact">(() =>
		localStorage.getItem("zenith-tasks-density") === "compact" ? "compact" : "comfortable"
	);
	const [tasksDefaultSource, setTasksDefaultSource] = useState<
		"auto" | "local" | "google" | "notion"
	>(() => {
		const v = localStorage.getItem("zenith-tasks-default-source");
		return v === "local" || v === "google" || v === "notion" ? v : "auto";
	});
	const [tasksAutoSync, setTasksAutoSync] = useState(
		() => localStorage.getItem("zenith-tasks-auto-sync") !== "false"
	);
	const [tasksSyncIntervalSec, setTasksSyncIntervalSec] = useState(
		() => parseInt(localStorage.getItem("zenith-tasks-sync-interval") || "120", 10) || 120
	);
	const [tasksNotionToken, setTasksNotionToken] = useState(
		() => localStorage.getItem("zenith-tasks-notion-token") || ""
	);
	const [tasksNotionTasksDb, setTasksNotionTasksDb] = useState(
		() => localStorage.getItem("zenith-tasks-notion-tasks-db") || ""
	);
	const [tasksNotionNotesDb, setTasksNotionNotesDb] = useState(
		() => localStorage.getItem("zenith-tasks-notion-notes-db") || ""
	);
	const [tasksGoogleClientId, setTasksGoogleClientId] = useState(
		() => localStorage.getItem("zenith-tasks-google-client-id") || ""
	);
	const [tasksGoogleClientSecret, setTasksGoogleClientSecret] = useState(
		() => localStorage.getItem("zenith-tasks-google-client-secret") || ""
	);
	const [tasksGoogleListId, setTasksGoogleListId] = useState(
		() => localStorage.getItem("zenith-tasks-google-list-id") || "@default"
	);

	// ── Translator handlers ──
	const toggleTranslatorEnabled = () => {
		const next = !translatorEnabled;
		setTranslatorEnabled(next);
		saveSetting("zenith-translator-enabled", String(next));
	};
	const handleTranslatorEngineChange = (v: "cloud" | "local") => {
		setTranslatorEngine(v);
		saveSetting("zenith-translator-engine", v);
	};
	const handleTranslatorProviderChange = (v: "gemini" | "groq" | "openai" | "custom") => {
		setTranslatorProvider(v);
		saveSetting("zenith-translator-provider", v);
	};
	const handleTranslatorApiKeyChange = (v: string) => {
		setTranslatorApiKey(v);
		saveSetting("zenith-translator-api-key", v);
	};
	const handleTranslatorGroqApiKeyChange = (v: string) => {
		setTranslatorGroqApiKey(v);
		saveSetting("zenith-translator-groq-api-key", v);
	};
	const handleTranslatorOpenaiApiKeyChange = (v: string) => {
		setTranslatorOpenaiApiKey(v);
		saveSetting("zenith-translator-openai-api-key", v);
	};
	const handleTranslatorCustomApiUrlChange = (v: string) => {
		setTranslatorCustomApiUrl(v);
		saveSetting("zenith-translator-custom-api-url", v);
	};
	const handleTranslatorCustomApiKeyChange = (v: string) => {
		setTranslatorCustomApiKey(v);
		saveSetting("zenith-translator-custom-api-key", v);
	};
	const handleTranslatorCustomModelChange = (v: string) => {
		setTranslatorCustomModel(v);
		saveSetting("zenith-translator-custom-model", v);
	};
	const handleTranslatorCustomApiFormatChange = (v: CustomApiFormat) => {
		setTranslatorCustomApiFormat(v);
		saveSetting("zenith-translator-custom-api-format", v);
	};
	const handleTranslatorTargetLanguageChange = (v: string) => {
		setTranslatorTargetLanguage(v);
		saveSetting("zenith-translator-target-language", v);
	};
	const handleTranslatorOutputModeChange = (v: "full" | "explain" | "summarize") => {
		setTranslatorOutputMode(v);
		saveSetting("zenith-translator-output-mode", v);
	};
	const handleTranslatorDisplayTargetChange = (v: "floating" | "notch") => {
		setTranslatorDisplayTarget(v);
		saveSetting("zenith-translator-display-target", v);
	};
	const toggleTranslatorSelectAllFallback = () => {
		const next = !translatorSelectAllFallback;
		setTranslatorSelectAllFallback(next);
		saveSetting("zenith-translator-select-all-fallback", String(next));
	};
	const toggleTranslatorAutoPasteArToEn = () => {
		const next = !translatorAutoPasteArToEn;
		setTranslatorAutoPasteArToEn(next);
		saveSetting("zenith-translator-auto-paste-ar-to-en", String(next));
	};
	const handleTranslatorHotkeyChange = (key: string, val: string) => {
		if (key === "zenith-translator-hotkey-ar-to-en") setTranslatorHotkeyArToEn(val);
		else if (key === "zenith-translator-hotkey-any-to-ar") setTranslatorHotkeyAnyToAr(val);
		else if (key === "zenith-translator-hotkey-screen") setTranslatorHotkeyScreen(val);
		else if (key === "zenith-translator-hotkey-fullpage") setTranslatorHotkeyFullpage(val);
		else if (key === "zenith-translator-hotkey-toggle") setTranslatorHotkeyToggle(val);
		saveSetting(key, val);
	};
	const handleTranslatorFontSizeChange = (v: number) => {
		setTranslatorFontSize(v);
		saveSetting("zenith-translator-font-size", String(v));
	};
	const handleTranslatorCardTimeoutSecChange = (v: number) => {
		setTranslatorCardTimeoutSec(v);
		saveSetting("zenith-translator-card-timeout-sec", String(v));
	};
	const handleTranslatorOverlayOpacityChange = (v: number) => {
		setTranslatorOverlayOpacity(v);
		saveSetting("zenith-translator-overlay-opacity", String(v));
	};
	const handleTranslatorCustomPromptInplaceChange = (v: string) => {
		setTranslatorCustomPromptInplace(v);
		saveSetting("zenith-translator-custom-prompt-inplace", v);
	};
	const handleTranslatorCustomPromptQuickChange = (v: string) => {
		setTranslatorCustomPromptQuick(v);
		saveSetting("zenith-translator-custom-prompt-quick", v);
	};

	// ── AI Chat handlers ──
	const toggleAiChatEnabled = () => {
		const next = !aiChatEnabled;
		setAiChatEnabled(next);
		saveSetting("zenith-ai-chat-enabled", String(next));
	};
	const handleAiChatProviderChange = (
		v: "inherit" | "gemini" | "groq" | "openai" | "custom" | "local"
	) => {
		setAiChatProvider(v);
		saveSetting("zenith-ai-chat-provider", v);
	};
	const handleAiChatSystemPromptChange = (v: string) => {
		setAiChatSystemPrompt(v);
		saveSetting("zenith-ai-chat-system-prompt", v);
	};

	// ── Tasks & Notes handlers ──
	const toggleTasksEnabled = () => {
		const next = !tasksEnabled;
		setTasksEnabled(next);
		saveSetting("zenith-tasks-enabled", String(next));
	};
	const handleTasksDefaultTabChange = (v: "tasks" | "notes" | "remember") => {
		setTasksDefaultTab(v);
		saveSetting("zenith-tasks-default-tab", v);
	};
	const toggleTasksShowTasksTab = () => {
		const next = !tasksShowTasksTab;
		setTasksShowTasksTab(next);
		saveSetting("zenith-tasks-show-tasks", String(next));
	};
	const toggleTasksShowNotesTab = () => {
		const next = !tasksShowNotesTab;
		setTasksShowNotesTab(next);
		saveSetting("zenith-tasks-show-notes", String(next));
	};
	const toggleTasksShowQuickAdd = () => {
		const next = !tasksShowQuickAdd;
		setTasksShowQuickAdd(next);
		saveSetting("zenith-tasks-show-quick-add", String(next));
	};
	const toggleTasksShowCompleted = () => {
		const next = !tasksShowCompleted;
		setTasksShowCompleted(next);
		saveSetting("zenith-tasks-show-completed", String(next));
	};
	const toggleTasksShowTaskNotes = () => {
		const next = !tasksShowTaskNotes;
		setTasksShowTaskNotes(next);
		saveSetting("zenith-tasks-show-task-notes", String(next));
	};
	const toggleTasksShowSourceBadge = () => {
		const next = !tasksShowSourceBadge;
		setTasksShowSourceBadge(next);
		saveSetting("zenith-tasks-show-source-badge", String(next));
	};
	const handleTasksDensityChange = (v: "comfortable" | "compact") => {
		setTasksDensity(v);
		saveSetting("zenith-tasks-density", v);
	};
	const handleTasksDefaultSourceChange = (v: "auto" | "local" | "google" | "notion") => {
		setTasksDefaultSource(v);
		saveSetting("zenith-tasks-default-source", v);
	};
	const toggleTasksAutoSync = () => {
		const next = !tasksAutoSync;
		setTasksAutoSync(next);
		saveSetting("zenith-tasks-auto-sync", String(next));
	};
	const handleTasksSyncIntervalSecChange = (v: number) => {
		setTasksSyncIntervalSec(v);
		saveSetting("zenith-tasks-sync-interval", String(v));
	};
	const handleTasksNotionTokenChange = (v: string) => {
		setTasksNotionToken(v);
		saveSetting("zenith-tasks-notion-token", v);
	};
	const handleTasksNotionTasksDbChange = (v: string) => {
		setTasksNotionTasksDb(v);
		saveSetting("zenith-tasks-notion-tasks-db", v);
	};
	const handleTasksNotionNotesDbChange = (v: string) => {
		setTasksNotionNotesDb(v);
		saveSetting("zenith-tasks-notion-notes-db", v);
	};
	const handleTasksGoogleClientIdChange = (v: string) => {
		setTasksGoogleClientId(v);
		saveSetting("zenith-tasks-google-client-id", v);
	};
	const handleTasksGoogleClientSecretChange = (v: string) => {
		setTasksGoogleClientSecret(v);
		saveSetting("zenith-tasks-google-client-secret", v);
	};
	const handleTasksGoogleListIdChange = (v: string) => {
		setTasksGoogleListId(v);
		saveSetting("zenith-tasks-google-list-id", v);
	};

	const applyLoaded = useCallback((getVal: (key: string) => string | null) => {
		applySetting(getVal("zenith-translator-enabled"), setTranslatorEnabled, (v) => v !== "false");
		applySetting(getVal("zenith-translator-engine"), setTranslatorEngine, (v) =>
			v === "local" ? "local" : "cloud"
		);
		applySetting(getVal("zenith-translator-provider"), setTranslatorProvider, (v) =>
			v === "groq" || v === "openai" || v === "custom" ? v : "gemini"
		);
		applySetting(getVal("zenith-translator-api-key"), setTranslatorApiKey, (v) => v);
		applySetting(getVal("zenith-translator-groq-api-key"), setTranslatorGroqApiKey, (v) => v);
		applySetting(getVal("zenith-translator-openai-api-key"), setTranslatorOpenaiApiKey, (v) => v);
		applySetting(getVal("zenith-translator-custom-api-url"), setTranslatorCustomApiUrl, (v) => v);
		applySetting(getVal("zenith-translator-custom-api-key"), setTranslatorCustomApiKey, (v) => v);
		applySetting(getVal("zenith-translator-custom-model"), setTranslatorCustomModel, (v) => v);
		applySetting(
			getVal("zenith-translator-custom-api-format"),
			setTranslatorCustomApiFormat,
			parseCustomApiFormat
		);
		applySetting(getVal("zenith-translator-target-language"), setTranslatorTargetLanguage, (v) => v);
		applySetting(getVal("zenith-translator-output-mode"), setTranslatorOutputMode, (v) =>
			v === "explain" || v === "summarize" ? v : "full"
		);
		applySetting(getVal("zenith-translator-display-target"), setTranslatorDisplayTarget, (v) =>
			v === "notch" ? "notch" : "floating"
		);
		applySetting(
			getVal("zenith-translator-select-all-fallback"),
			setTranslatorSelectAllFallback,
			(v) => v !== "false"
		);
		applySetting(
			getVal("zenith-translator-auto-paste-ar-to-en"),
			setTranslatorAutoPasteArToEn,
			(v) => v !== "false"
		);
		applySetting(getVal("zenith-translator-hotkey-ar-to-en"), setTranslatorHotkeyArToEn, (v) => v);
		applySetting(getVal("zenith-translator-hotkey-any-to-ar"), setTranslatorHotkeyAnyToAr, (v) => v);
		applySetting(getVal("zenith-translator-hotkey-screen"), setTranslatorHotkeyScreen, (v) => v);
		applySetting(getVal("zenith-translator-hotkey-fullpage"), setTranslatorHotkeyFullpage, (v) => v);
		applySetting(getVal("zenith-translator-hotkey-toggle"), setTranslatorHotkeyToggle, (v) => v);
		applySetting(
			getVal("zenith-translator-font-size"),
			setTranslatorFontSize,
			(v) => parseInt(v, 10) || 15
		);
		applySetting(
			getVal("zenith-translator-card-timeout-sec"),
			setTranslatorCardTimeoutSec,
			(v) => parseInt(v, 10) || 12
		);
		applySetting(
			getVal("zenith-translator-overlay-opacity"),
			setTranslatorOverlayOpacity,
			(v) => parseInt(v, 10) || 88
		);
		applySetting(
			getVal("zenith-translator-custom-prompt-inplace"),
			setTranslatorCustomPromptInplace,
			(v) => v
		);
		applySetting(
			getVal("zenith-translator-custom-prompt-quick"),
			setTranslatorCustomPromptQuick,
			(v) => v
		);

		applySetting(getVal("zenith-ai-chat-enabled"), setAiChatEnabled, (v) => v !== "false");
		applySetting(getVal("zenith-ai-chat-provider"), setAiChatProvider, (v) =>
			v === "gemini" || v === "groq" || v === "openai" || v === "custom" || v === "local"
				? v
				: "inherit"
		);
		applySetting(getVal("zenith-ai-chat-system-prompt"), setAiChatSystemPrompt, (v) => v);

		applySetting(getVal("zenith-tasks-enabled"), setTasksEnabled, (v) => v !== "false");
		applySetting(getVal("zenith-tasks-default-tab"), setTasksDefaultTab, (v) =>
			v === "notes" || v === "remember" ? v : "tasks"
		);
		applySetting(getVal("zenith-tasks-show-tasks"), setTasksShowTasksTab, (v) => v !== "false");
		applySetting(getVal("zenith-tasks-show-notes"), setTasksShowNotesTab, (v) => v !== "false");
		applySetting(getVal("zenith-tasks-show-quick-add"), setTasksShowQuickAdd, (v) => v !== "false");
		applySetting(getVal("zenith-tasks-show-completed"), setTasksShowCompleted, (v) => v !== "false");
		applySetting(
			getVal("zenith-tasks-show-task-notes"),
			setTasksShowTaskNotes,
			(v) => v !== "false"
		);
		applySetting(
			getVal("zenith-tasks-show-source-badge"),
			setTasksShowSourceBadge,
			(v) => v !== "false"
		);
		applySetting(getVal("zenith-tasks-density"), setTasksDensity, (v) =>
			v === "compact" ? "compact" : "comfortable"
		);
		applySetting(getVal("zenith-tasks-default-source"), setTasksDefaultSource, (v) =>
			v === "local" || v === "google" || v === "notion" ? v : "auto"
		);
		applySetting(getVal("zenith-tasks-auto-sync"), setTasksAutoSync, (v) => v !== "false");
		applySetting(
			getVal("zenith-tasks-sync-interval"),
			setTasksSyncIntervalSec,
			(v) => parseInt(v, 10) || 120
		);
		applySetting(getVal("zenith-tasks-notion-token"), setTasksNotionToken, (v) => v);
		applySetting(getVal("zenith-tasks-notion-tasks-db"), setTasksNotionTasksDb, (v) => v);
		applySetting(getVal("zenith-tasks-notion-notes-db"), setTasksNotionNotesDb, (v) => v);
		applySetting(getVal("zenith-tasks-google-client-id"), setTasksGoogleClientId, (v) => v);
		applySetting(getVal("zenith-tasks-google-client-secret"), setTasksGoogleClientSecret, (v) => v);
		applySetting(getVal("zenith-tasks-google-list-id"), setTasksGoogleListId, (v) => v || "@default");
	}, []);

	const syncHandlers: Record<string, (value: any) => void> = {
		"zenith-translator-enabled": setTranslatorEnabled,
		"zenith-translator-engine": (v: unknown) =>
			setTranslatorEngine(v === "local" ? "local" : "cloud"),
		"zenith-translator-provider": (v: unknown) =>
			setTranslatorProvider(v === "groq" || v === "openai" || v === "custom" ? v : "gemini"),
		"zenith-translator-api-key": setTranslatorApiKey,
		"zenith-translator-groq-api-key": setTranslatorGroqApiKey,
		"zenith-translator-openai-api-key": setTranslatorOpenaiApiKey,
		"zenith-translator-custom-api-url": setTranslatorCustomApiUrl,
		"zenith-translator-custom-api-key": setTranslatorCustomApiKey,
		"zenith-translator-custom-model": setTranslatorCustomModel,
		"zenith-translator-custom-api-format": (v: unknown) =>
			setTranslatorCustomApiFormat(parseCustomApiFormat(v)),
		"zenith-translator-target-language": setTranslatorTargetLanguage,
		"zenith-translator-output-mode": (v: unknown) =>
			setTranslatorOutputMode(v === "explain" || v === "summarize" ? v : "full"),
		"zenith-translator-display-target": (v: unknown) =>
			setTranslatorDisplayTarget(v === "notch" ? "notch" : "floating"),
		"zenith-translator-select-all-fallback": setTranslatorSelectAllFallback,
		"zenith-translator-auto-paste-ar-to-en": setTranslatorAutoPasteArToEn,
		"zenith-translator-hotkey-ar-to-en": setTranslatorHotkeyArToEn,
		"zenith-translator-hotkey-any-to-ar": setTranslatorHotkeyAnyToAr,
		"zenith-translator-hotkey-screen": setTranslatorHotkeyScreen,
		"zenith-translator-hotkey-fullpage": setTranslatorHotkeyFullpage,
		"zenith-translator-hotkey-toggle": setTranslatorHotkeyToggle,
		"zenith-translator-font-size": setTranslatorFontSize,
		"zenith-translator-card-timeout-sec": setTranslatorCardTimeoutSec,
		"zenith-translator-overlay-opacity": setTranslatorOverlayOpacity,
		"zenith-translator-custom-prompt-inplace": setTranslatorCustomPromptInplace,
		"zenith-translator-custom-prompt-quick": setTranslatorCustomPromptQuick,
		"zenith-ai-chat-enabled": (v: unknown) => setAiChatEnabled(v !== false && v !== "false"),
		"zenith-ai-chat-provider": (v: unknown) =>
			setAiChatProvider(
				v === "gemini" || v === "groq" || v === "openai" || v === "custom" || v === "local"
					? v
					: "inherit"
			),
		"zenith-ai-chat-system-prompt": (v: unknown) => setAiChatSystemPrompt(String(v ?? "")),
		"zenith-tasks-enabled": (v: unknown) => setTasksEnabled(v !== false && v !== "false"),
		"zenith-tasks-default-tab": (v: unknown) =>
			setTasksDefaultTab(v === "notes" || v === "remember" ? v : "tasks"),
		"zenith-tasks-show-tasks": (v: unknown) => setTasksShowTasksTab(v !== false && v !== "false"),
		"zenith-tasks-show-notes": (v: unknown) => setTasksShowNotesTab(v !== false && v !== "false"),
		"zenith-tasks-show-quick-add": (v: unknown) =>
			setTasksShowQuickAdd(v !== false && v !== "false"),
		"zenith-tasks-show-completed": (v: unknown) =>
			setTasksShowCompleted(v !== false && v !== "false"),
		"zenith-tasks-show-task-notes": (v: unknown) =>
			setTasksShowTaskNotes(v !== false && v !== "false"),
		"zenith-tasks-show-source-badge": (v: unknown) =>
			setTasksShowSourceBadge(v !== false && v !== "false"),
		"zenith-tasks-density": (v: unknown) =>
			setTasksDensity(v === "compact" ? "compact" : "comfortable"),
		"zenith-tasks-default-source": (v: unknown) =>
			setTasksDefaultSource(v === "local" || v === "google" || v === "notion" ? v : "auto"),
		"zenith-tasks-auto-sync": (v: unknown) => setTasksAutoSync(v !== false && v !== "false"),
		"zenith-tasks-sync-interval": (v: unknown) => setTasksSyncIntervalSec(Number(v) || 120),
		"zenith-tasks-notion-token": (v: unknown) => setTasksNotionToken(String(v ?? "")),
		"zenith-tasks-notion-tasks-db": (v: unknown) => setTasksNotionTasksDb(String(v ?? "")),
		"zenith-tasks-notion-notes-db": (v: unknown) => setTasksNotionNotesDb(String(v ?? "")),
		"zenith-tasks-google-client-id": (v: unknown) => setTasksGoogleClientId(String(v ?? "")),
		"zenith-tasks-google-client-secret": (v: unknown) =>
			setTasksGoogleClientSecret(String(v ?? "")),
		"zenith-tasks-google-list-id": (v: unknown) => setTasksGoogleListId(String(v || "@default"))
	};

	return {
		translatorEnabled,
		toggleTranslatorEnabled,
		translatorEngine,
		handleTranslatorEngineChange,
		translatorProvider,
		handleTranslatorProviderChange,
		translatorApiKey,
		handleTranslatorApiKeyChange,
		translatorGroqApiKey,
		handleTranslatorGroqApiKeyChange,
		translatorOpenaiApiKey,
		handleTranslatorOpenaiApiKeyChange,
		translatorCustomApiUrl,
		handleTranslatorCustomApiUrlChange,
		translatorCustomApiKey,
		handleTranslatorCustomApiKeyChange,
		translatorCustomModel,
		handleTranslatorCustomModelChange,
		translatorCustomApiFormat,
		handleTranslatorCustomApiFormatChange,
		translatorTargetLanguage,
		handleTranslatorTargetLanguageChange,
		translatorOutputMode,
		handleTranslatorOutputModeChange,
		translatorDisplayTarget,
		handleTranslatorDisplayTargetChange,
		translatorSelectAllFallback,
		toggleTranslatorSelectAllFallback,
		translatorAutoPasteArToEn,
		toggleTranslatorAutoPasteArToEn,
		translatorHotkeyArToEn,
		translatorHotkeyAnyToAr,
		translatorHotkeyScreen,
		translatorHotkeyFullpage,
		translatorHotkeyToggle,
		handleTranslatorHotkeyChange,
		translatorFontSize,
		handleTranslatorFontSizeChange,
		translatorCardTimeoutSec,
		handleTranslatorCardTimeoutSecChange,
		translatorOverlayOpacity,
		handleTranslatorOverlayOpacityChange,
		translatorCustomPromptInplace,
		handleTranslatorCustomPromptInplaceChange,
		translatorCustomPromptQuick,
		handleTranslatorCustomPromptQuickChange,
		aiChatEnabled,
		toggleAiChatEnabled,
		aiChatProvider,
		handleAiChatProviderChange,
		aiChatSystemPrompt,
		handleAiChatSystemPromptChange,
		tasksEnabled,
		toggleTasksEnabled,
		tasksDefaultTab,
		handleTasksDefaultTabChange,
		tasksShowTasksTab,
		toggleTasksShowTasksTab,
		tasksShowNotesTab,
		toggleTasksShowNotesTab,
		tasksShowQuickAdd,
		toggleTasksShowQuickAdd,
		tasksShowCompleted,
		toggleTasksShowCompleted,
		tasksShowTaskNotes,
		toggleTasksShowTaskNotes,
		tasksShowSourceBadge,
		toggleTasksShowSourceBadge,
		tasksDensity,
		handleTasksDensityChange,
		tasksDefaultSource,
		handleTasksDefaultSourceChange,
		tasksAutoSync,
		toggleTasksAutoSync,
		tasksSyncIntervalSec,
		handleTasksSyncIntervalSecChange,
		tasksNotionToken,
		handleTasksNotionTokenChange,
		tasksNotionTasksDb,
		handleTasksNotionTasksDbChange,
		tasksNotionNotesDb,
		handleTasksNotionNotesDbChange,
		tasksGoogleClientId,
		handleTasksGoogleClientIdChange,
		tasksGoogleClientSecret,
		handleTasksGoogleClientSecretChange,
		tasksGoogleListId,
		handleTasksGoogleListIdChange,
		applyLoaded,
		syncHandlers
	};
}
