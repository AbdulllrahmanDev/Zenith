import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
	AlertCircle,
	CheckCircle2,
	CheckSquare,
	ClipboardPaste,
	Clock,
	Cpu,
	Download,
	Eye,
	EyeOff,
	FileText,
	Globe,
	Inbox,
	Keyboard,
	Languages,
	MessageSquare,
	Mic,
	Play,
	Power,
	Trash2,
	X
} from "lucide-react";
import { SettingRow } from "./SettingRow";
import { HotkeyRecorder } from "./HotkeyRecorder";
import { ZenithSelect } from "../components/ZenithSelect";
import { ZenithAiIcon } from "../icons/ZenithAiIcon";
import { useI18n } from "../i18n";
import type { LocalModelCatalogEntry } from "../types/automations";

export interface LocalDownloadStatus {
	model_downloaded: boolean;
	runtime_ready: boolean;
	ready: boolean;
	downloading: boolean;
	percent: number;
	downloaded_mb: number;
	total_mb: number;
	phase: string;
	error: string | null;
}

export interface VoiceDownloadStatus {
	model_id: string;
	model_downloaded: boolean;
	runtime_ready: boolean;
	ready: boolean;
	downloading: boolean;
	percent: number;
	downloaded_mb: number;
	total_mb: number;
	phase: string;
	error: string | null;
}

export interface AiTabProps {
	translatorEngine: "cloud" | "local";
	handleTranslatorEngineChange: (v: "cloud" | "local") => void;
	translatorProvider: "gemini" | "groq" | "openai" | "custom";
	handleTranslatorProviderChange: (v: "gemini" | "groq" | "openai" | "custom") => void;
	translatorApiKey: string;
	handleTranslatorApiKeyChange: (v: string) => void;
	translatorGroqApiKey: string;
	handleTranslatorGroqApiKeyChange: (v: string) => void;
	translatorOpenaiApiKey: string;
	handleTranslatorOpenaiApiKeyChange: (v: string) => void;
	translatorCustomApiUrl: string;
	handleTranslatorCustomApiUrlChange: (v: string) => void;
	translatorCustomApiKey: string;
	handleTranslatorCustomApiKeyChange: (v: string) => void;
	translatorCustomModel: string;
	handleTranslatorCustomModelChange: (v: string) => void;
	translatorCustomApiFormat: "auto" | "openai" | "anthropic" | "gemini";
	handleTranslatorCustomApiFormatChange: (v: "auto" | "openai" | "anthropic" | "gemini") => void;
	aiChatEnabled: boolean;
	toggleAiChatEnabled: () => void;
	aiChatProvider: "inherit" | "gemini" | "groq" | "openai" | "custom" | "local";
	handleAiChatProviderChange: (
		v: "inherit" | "gemini" | "groq" | "openai" | "custom" | "local"
	) => void;
	aiChatSystemPrompt: string;
	handleAiChatSystemPromptChange: (v: string) => void;
	localAiIdleTimeout: "0" | "60" | "300" | "600" | "900";
	handleLocalAiIdleTimeoutChange: (v: "0" | "60" | "300" | "600" | "900") => void;
	voiceEnabled: boolean;
	toggleVoiceEnabled: () => void;
	voiceEngine: "local" | "groq";
	handleVoiceEngineChange: (v: "local" | "groq") => void;
	voiceModel: "base" | "small" | "turbo";
	handleVoiceModelChange: (v: "base" | "small" | "turbo") => void;
	voiceLanguage: "auto" | "ar" | "en" | "ar-en";
	handleVoiceLanguageChange: (v: "auto" | "ar" | "en" | "ar-en") => void;
	voiceHotkey: string;
	handleVoiceHotkeyChange: (v: string) => void;
	voiceAutoPaste: boolean;
	toggleVoiceAutoPaste: () => void;
	voiceOutputMode: "paste" | "shelf" | "note" | "task";
	handleVoiceOutputModeChange: (v: "paste" | "shelf" | "note" | "task") => void;
	voiceMultiHotkeys: boolean;
	toggleVoiceMultiHotkeys: () => void;
	voiceHotkeyPaste: string;
	handleVoiceHotkeyPasteChange: (v: string) => void;
	voiceHotkeyShelf: string;
	handleVoiceHotkeyShelfChange: (v: string) => void;
	voiceHotkeyNote: string;
	handleVoiceHotkeyNoteChange: (v: string) => void;
	voiceHotkeyTask: string;
	handleVoiceHotkeyTaskChange: (v: string) => void;
	voiceTriggerMode: "toggle" | "hold";
	handleVoiceTriggerModeChange: (v: "toggle" | "hold") => void;
}

type SpeedTier = "fast" | "good" | "moderate" | "slow";

function formatResponseSpeed(
	ms: number,
	labels: {
		speedSeconds: (sec: string) => string;
		speedFast: string;
		speedGood: string;
		speedModerate: string;
		speedSlow: string;
	}
): { timeLabel: string; ratingLabel: string; tier: SpeedTier } {
	const timeLabel = ms < 1000 ? `${ms} ms` : labels.speedSeconds((ms / 1000).toFixed(2));
	if (ms < 800) {
		return { timeLabel, ratingLabel: labels.speedFast, tier: "fast" };
	}
	if (ms < 2500) {
		return { timeLabel, ratingLabel: labels.speedGood, tier: "good" };
	}
	if (ms < 5000) {
		return { timeLabel, ratingLabel: labels.speedModerate, tier: "moderate" };
	}
	return { timeLabel, ratingLabel: labels.speedSlow, tier: "slow" };
}

export function AiTab(props: AiTabProps) {
	const { t, dir, lang } = useI18n();
	const tr = t.translatorSettings;
	const ai = t.aiSettings;
	const [showKey, setShowKey] = useState(false);
	const [showVoiceGroqKey, setShowVoiceGroqKey] = useState(false);
	const [recordingVoiceHotkey, setRecordingVoiceHotkey] = useState(false);
	const [recordingMultiHotkey, setRecordingMultiHotkey] = useState<
		"paste" | "shelf" | "note" | "task" | null
	>(null);
	const [testState, setTestState] = useState<{
		status: "idle" | "testing" | "ok" | "error";
		text: string;
		elapsedMs?: number;
	}>({
		status: "idle",
		text: ""
	});
	const [voiceTestState, setVoiceTestState] = useState<{
		status: "idle" | "testing" | "ok" | "error";
		text: string;
		elapsedMs?: number;
	}>({
		status: "idle",
		text: ""
	});
	const [localStatus, setLocalStatus] = useState<LocalDownloadStatus>({
		model_downloaded: false,
		runtime_ready: false,
		ready: false,
		downloading: false,
		percent: 0,
		downloaded_mb: 0,
		total_mb: 1010,
		phase: "idle",
		error: null
	});
	const [voiceStatus, setVoiceStatus] = useState<VoiceDownloadStatus>({
		model_id: props.voiceModel,
		model_downloaded: false,
		runtime_ready: false,
		ready: false,
		downloading: false,
		percent: 0,
		downloaded_mb: 0,
		total_mb: 556,
		phase: "idle",
		error: null
	});

	const [localModels, setLocalModels] = useState<LocalModelCatalogEntry[]>([]);

	const refreshLocalModels = () => {
		invoke<LocalModelCatalogEntry[]>("translator_list_local_models")
			.then(setLocalModels)
			.catch(() => {});
		invoke<LocalDownloadStatus>("translator_get_local_status")
			.then(setLocalStatus)
			.catch(() => {});
	};

	const selectLocalModel = async (id: string) => {
		try {
			localStorage.setItem("zenith-translator-local-model-id", id);
			await invoke("save_setting", { key: "zenith-translator-local-model-id", value: id });
			refreshLocalModels();
		} catch {}
	};

	useEffect(() => {
		refreshLocalModels();

		let unlisten: (() => void) | undefined;
		listen<LocalDownloadStatus>("translator-download-progress", (ev) => {
			setLocalStatus(ev.payload);
			if (!ev.payload.downloading) {
				refreshLocalModels();
			}
		})
			.then((fn) => {
				unlisten = fn;
			})
			.catch(() => {});

		return () => {
			unlisten?.();
		};
	}, []);

	useEffect(() => {
		invoke<VoiceDownloadStatus>("voice_get_status", { model: props.voiceModel })
			.then(setVoiceStatus)
			.catch(() => {});

		let unlisten: (() => void) | undefined;
		listen<VoiceDownloadStatus>("voice-download-progress", (ev) => {
			setVoiceStatus(ev.payload);
		})
			.then((fn) => {
				unlisten = fn;
			})
			.catch(() => {});

		return () => {
			unlisten?.();
		};
	}, [props.voiceModel]);

	const currentApiKey =
		props.translatorProvider === "groq"
			? props.translatorGroqApiKey
			: props.translatorProvider === "openai"
				? props.translatorOpenaiApiKey
				: props.translatorProvider === "custom"
					? props.translatorCustomApiKey
					: props.translatorApiKey;

	const handleApiKeyInput = (val: string) => {
		if (props.translatorProvider === "groq") {
			props.handleTranslatorGroqApiKeyChange(val);
		} else if (props.translatorProvider === "openai") {
			props.handleTranslatorOpenaiApiKeyChange(val);
		} else if (props.translatorProvider === "custom") {
			props.handleTranslatorCustomApiKeyChange(val);
		} else {
			props.handleTranslatorApiKeyChange(val);
		}
	};

	useEffect(() => {
		if (testState.status !== "ok") return;
		const timer = window.setTimeout(() => {
			setTestState((prev) => (prev.status === "ok" ? { status: "idle", text: "" } : prev));
		}, 5000);
		return () => window.clearTimeout(timer);
	}, [testState]);

	const renderLocalIdleTimeoutRow = () => (
		<>
			{localModels.length > 0 && (
				<div className="tr-local-models-catalog" style={{ display: "flex", flexDirection: "column", gap: 8, marginBottom: 10 }}>
					{localModels.map((m) => (
						<div
							key={m.id}
							onClick={() => selectLocalModel(m.id)}
							style={{
								display: "flex",
								flexDirection: "column",
								gap: 10,
								padding: "10px 12px",
								borderRadius: 10,
								cursor: "pointer",
								border: m.active ? "1px solid var(--accent)" : "1px solid rgba(255,255,255,0.08)",
								background: m.active ? "rgba(var(--accent-rgb, 120, 140, 255), 0.12)" : "rgba(255,255,255,0.03)"
							}}
						>
							<div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
								<div style={{ display: "flex", flexDirection: "column", gap: 2 }}>
									<div style={{ display: "flex", alignItems: "center", gap: 6, fontSize: 13, fontWeight: 600 }}>
										<span>{m.name}</span>
										<span style={{ fontSize: 10, padding: "1px 6px", borderRadius: 999, background: "rgba(255,255,255,0.08)" }}>
											{m.approx_mb >= 1024 ? `${(m.approx_mb / 1024).toFixed(1)} GB` : `${Math.round(m.approx_mb)} MB`} · {m.min_ram_gb}GB+ RAM
										</span>
										{m.downloaded && (
											<span style={{ fontSize: 10, padding: "1px 6px", borderRadius: 999, background: "rgba(52, 211, 153, 0.18)", color: "#34d399" }}>
												{lang === "ar" ? "محمّل" : "Downloaded"}
											</span>
										)}
									</div>
									<div style={{ fontSize: 11.5, opacity: 0.72 }}>
										{lang === "ar" ? m.summary_ar : m.summary_en}
									</div>
								</div>
								<span style={{ fontSize: 11, fontWeight: 600, opacity: m.active ? 1 : 0.6 }}>
									{m.active ? (lang === "ar" ? "مُفعّل" : "Active") : (lang === "ar" ? "اختيار" : "Select")}
								</span>
							</div>
							{m.active && (
								<div
									onClick={(e) => e.stopPropagation()}
									style={{
										display: "flex",
										flexDirection: "column",
										gap: 8,
										paddingTop: 8,
										borderTop: "1px solid rgba(255,255,255,0.08)"
									}}
								>
									<div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10, flexWrap: "wrap" }}>
										<div className="tr-local-sub">
											{localStatus.ready
												? tr.localReadyDesc
												: localStatus.downloading
													? `${localStatus.downloaded_mb.toFixed(0)} MB / ${localStatus.total_mb.toFixed(0)} MB`
													: tr.localIdleDesc}
										</div>
										<div className="tr-local-actions">
											{localStatus.ready && !localStatus.downloading ? (
												<button
													type="button"
													className="settings-btn tr-accent-btn"
													onClick={runTest}
													disabled={testState.status === "testing"}
												>
													<Play size={14} />
													<span>{tr.testReply}</span>
												</button>
											) : (
												<>
													<button
														type="button"
														className={`tr-download-progress-btn ${localStatus.downloading ? "downloading" : ""}`}
														style={
															localStatus.downloading
																? {
																		backgroundImage: `linear-gradient(${dir === "rtl" ? "to left" : "to right"}, var(--zenith-text, #ffffff) ${progressPct}%, rgba(255, 255, 255, 0.08) ${progressPct}%)`
																	}
																: undefined
														}
														onClick={localStatus.downloading ? undefined : startDownload}
														disabled={localStatus.downloading}
													>
														{!localStatus.downloading && <Download size={14} />}
														<span>{downloadButtonLabel}</span>
													</button>
													{localStatus.downloading && (
														<button type="button" className="settings-btn" onClick={cancelDownload}>
															{tr.cancel}
														</button>
													)}
												</>
											)}
										</div>
									</div>
									{localStatus.error && (
										<div className="tr-test-banner error">
											<AlertCircle size={14} />
											<span className="tr-test-banner-text">{localStatus.error}</span>
										</div>
									)}
									{renderTestBanner()}
								</div>
							)}
						</div>
					))}
				</div>
			)}
			<SettingRow icon={Clock} label={ai.localIdleTimeout} desc={ai.localIdleTimeoutDesc}>
			<ZenithSelect
				className="settings-select"
				value={props.localAiIdleTimeout}
				onChange={(e) =>
					props.handleLocalAiIdleTimeoutChange(
						e.target.value as "0" | "60" | "300" | "600" | "900"
					)
				}
			>
				<option value="0">{ai.localIdleNever}</option>
				<option value="60">{ai.localIdle1m}</option>
				<option value="300">{ai.localIdle5m}</option>
				<option value="600">{ai.localIdle10m}</option>
				<option value="900">{ai.localIdle15m}</option>
			</ZenithSelect>
		</SettingRow>
		</>
	);

	const startVoiceDownload = async () => {
		try {
			await invoke("voice_download_runtime_and_model", { model: props.voiceModel });
		} catch (e) {
			setVoiceStatus((prev) => ({
				...prev,
				downloading: false,
				phase: "error",
				error: String(e)
			}));
		}
	};

	const cancelVoiceDownload = async () => {
		await invoke("voice_cancel_download").catch(() => {});
		setVoiceStatus((prev) => ({ ...prev, downloading: false, phase: "idle", error: null }));
	};

	const deleteVoiceModel = async () => {
		await invoke("voice_delete_model", { model: props.voiceModel }).catch(() => {});
		setVoiceTestState({ status: "idle", text: "" });
	};

	const runVoiceTest = async () => {
		setVoiceTestState({ status: "testing", text: tr.testing });
		const startedAt = performance.now();
		try {
			const reply = await invoke<string>("voice_test_engine");
			const elapsedMs = Math.max(1, Math.round(performance.now() - startedAt));
			setVoiceTestState({ status: "ok", text: reply, elapsedMs });
		} catch (e) {
			setVoiceTestState({ status: "error", text: String(e) });
		}
	};

	const voiceProgressPct = Math.max(0, Math.min(100, voiceStatus.percent));
	const voiceDownloadLabel = (() => {
		if (!voiceStatus.downloading) return ai.voiceDownloadBtn;
		if (voiceStatus.phase === "extract") return ai.voiceExtracting(voiceStatus.percent);
		if (voiceStatus.phase === "runtime") return ai.voiceDownloadingRuntime(voiceStatus.percent);
		return ai.voiceDownloadingModel(voiceStatus.percent);
	})();

	const runTest = async () => {
		setTestState({ status: "testing", text: tr.testing });
		const startedAt = performance.now();
		try {
			const reply = await invoke<string>("translator_test_connection");
			const elapsedMs = Math.max(1, Math.round(performance.now() - startedAt));
			setTestState({ status: "ok", text: reply, elapsedMs });
		} catch (e) {
			setTestState({ status: "error", text: String(e) });
		}
	};

	const renderTestBanner = () => {
		if (testState.status === "idle") return null;
		const speed =
			testState.status === "ok" && testState.elapsedMs !== undefined
				? formatResponseSpeed(testState.elapsedMs, tr)
				: null;
		return (
			<div className={`tr-test-banner ${testState.status}`}>
				{testState.status === "ok" && <CheckCircle2 size={14} />}
				{testState.status === "error" && <AlertCircle size={14} />}
				<span className="tr-test-banner-text">{testState.text}</span>
				{speed && (
					<span className={`tr-speed-badge tier-${speed.tier}`}>
						{speed.timeLabel} · {speed.ratingLabel}
					</span>
				)}
			</div>
		);
	};

	const startDownload = () => {
		setTestState({ status: "idle", text: "" });
		invoke("translator_start_download").catch((e) => {
			setLocalStatus((prev) => ({
				...prev,
				downloading: false,
				phase: "error",
				error: String(e)
			}));
		});
	};

	const cancelDownload = () => {
		invoke("translator_cancel_download").catch(() => {});
	};

	const downloadButtonLabel = (() => {
		if (!localStatus.downloading) {
			const activeMb = localModels.find((m) => m.active)?.approx_mb ?? 986;
			const fmtMb = (mb: number) => (mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${Math.round(mb)} MB`);
			if (!localStatus.model_downloaded && !localStatus.runtime_ready) {
				return `${tr.dlBoth} (~${fmtMb(activeMb + 24)})`;
			}
			if (!localStatus.runtime_ready) {
				return tr.dlRuntime;
			}
			return `${tr.dlModel} (~${fmtMb(activeMb)})`;
		}
		if (localStatus.phase === "extract") {
			return tr.dlExtracting(localStatus.percent);
		}
		if (localStatus.phase === "runtime") {
			return tr.dlDownloadingRuntime(localStatus.percent);
		}
		return tr.dlDownloadingModel(localStatus.percent);
	})();

	const progressPct = Math.max(0, Math.min(100, localStatus.percent));

	return (
		<div className="tab-content translator-tab" dir={dir}>
			<div className="translator-intro">{ai.intro}</div>

			{/* 1. Shared AI Provider & Engine */}
			<div className="setting-group-label">{ai.engineGroup}</div>
			<div className="setting-group">
				<SettingRow icon={Cpu} label={tr.aiEngine} desc={tr.aiEngineDesc}>
					<div className="tr-segmented">
						<button
							type="button"
							className={`tr-seg-btn ${props.translatorEngine === "cloud" ? "active" : ""}`}
							onClick={() => props.handleTranslatorEngineChange("cloud")}
						>
							{tr.engineCloud}
						</button>
						<button
							type="button"
							className={`tr-seg-btn ${props.translatorEngine === "local" ? "active" : ""}`}
							onClick={() => props.handleTranslatorEngineChange("local")}
						>
							{tr.engineLocal}
						</button>
					</div>
				</SettingRow>

				{props.translatorEngine === "cloud" ? (
					<>
						<SettingRow icon={Globe} label={tr.cloudProvider} desc={tr.cloudProviderDesc}>
							<ZenithSelect
								className="settings-select"
								value={props.translatorProvider}
								onChange={(e) => {
									setTestState({ status: "idle", text: "" });
									props.handleTranslatorProviderChange(
										e.target.value as "gemini" | "groq" | "openai" | "custom"
									);
								}}
							>
								<option value="gemini">{ai.providerGemini}</option>
								<option value="groq">{ai.providerGroq}</option>
								<option value="openai">{ai.providerOpenai}</option>
								<option value="custom">{tr.providerCustom}</option>
							</ZenithSelect>
						</SettingRow>

						<div className="tr-api-block">
							{props.translatorProvider === "custom" && (
								<div className="tr-custom-grid">
									<div className="tr-custom-row">
										<div className="tr-custom-field tr-custom-field-grow">
											<label className="tr-custom-label">{tr.customUrlLabel}</label>
											<input
												type="url"
												dir="ltr"
												className="settings-text-input tr-api-input"
												placeholder={
													props.translatorCustomApiFormat === "anthropic"
														? "https://api.anthropic.com"
														: props.translatorCustomApiFormat === "gemini"
															? "https://generativelanguage.googleapis.com"
															: "https://apinex.bond"
												}
												value={props.translatorCustomApiUrl}
												onChange={(e) => props.handleTranslatorCustomApiUrlChange(e.target.value)}
											/>
										</div>
										<div className="tr-custom-field">
											<label className="tr-custom-label">{tr.customFormatLabel}</label>
											<ZenithSelect
												dir="ltr"
												className="settings-select tr-custom-format-select"
												value={props.translatorCustomApiFormat}
												onChange={(e) =>
													props.handleTranslatorCustomApiFormatChange(
														e.target.value as "auto" | "openai" | "anthropic" | "gemini"
													)
												}
											>
												<option value="auto">{tr.customFormatAuto}</option>
												<option value="openai">OpenAI-Compatible</option>
												<option value="anthropic">Anthropic (Claude)</option>
												<option value="gemini">Google Gemini</option>
											</ZenithSelect>
										</div>
									</div>

									<div className="tr-custom-field">
										<label className="tr-custom-label">{tr.customModelLabel}</label>
										<input
											type="text"
											dir="ltr"
											className="settings-text-input tr-api-input"
											placeholder={
												props.translatorCustomApiFormat === "anthropic"
													? "claude-3-5-haiku-latest"
													: props.translatorCustomApiFormat === "gemini"
														? "gemini-2.5-flash-lite"
														: "gpt-4o-mini / deepseek-chat / qwen2.5:7b"
											}
											value={props.translatorCustomModel}
											onChange={(e) => props.handleTranslatorCustomModelChange(e.target.value)}
										/>
									</div>
								</div>
							)}

							<div className="tr-api-row">
								<input
									type={showKey ? "text" : "password"}
									dir="ltr"
									className="settings-text-input tr-api-input"
									placeholder={
										props.translatorProvider === "groq"
											? "gsk_..."
											: props.translatorProvider === "openai"
												? "sk-..."
												: props.translatorProvider === "custom"
													? tr.customKeyPlaceholder
													: "AIza... / AQ..."
									}
									value={currentApiKey}
									onChange={(e) => handleApiKeyInput(e.target.value)}
								/>
								<button
									type="button"
									className="settings-btn tr-icon-btn"
									onClick={() => setShowKey((s) => !s)}
									title={showKey ? tr.hideKey : tr.showKey}
								>
									{showKey ? <EyeOff size={15} /> : <Eye size={15} />}
								</button>
								<button
									type="button"
									className="settings-btn tr-accent-btn"
									onClick={runTest}
									disabled={testState.status === "testing"}
								>
									<Play size={14} />
									<span>{tr.testConnection}</span>
								</button>
							</div>
							{props.translatorProvider === "custom" && (
								<div className="tr-api-hint">{tr.customHint}</div>
							)}
							{renderTestBanner()}
						</div>
					</>
				) : (
					renderLocalIdleTimeoutRow()
				)}
			</div>

			{/* 2. Notch AI Chat */}
			<div className="setting-group-label">{ai.chatGroup}</div>
			<div className="setting-group">
				<SettingRow icon={Power} label={ai.enableAiChat} desc={ai.enableAiChatDesc}>
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={props.aiChatEnabled}
							onChange={props.toggleAiChatEnabled}
						/>
						<span className="slider" />
					</label>
				</SettingRow>

				<SettingRow
					icon={ZenithAiIcon}
					label={ai.chatDefaultProvider}
					desc={ai.chatDefaultProviderDesc}
				>
					<ZenithSelect
						className="settings-select"
						value={props.aiChatProvider}
						onChange={(e) =>
							props.handleAiChatProviderChange(
								e.target.value as
									| "inherit"
									| "gemini"
									| "groq"
									| "openai"
									| "custom"
									| "local"
							)
						}
					>
						<option value="inherit">{ai.providerInherit}</option>
						<option value="gemini">{ai.providerGemini}</option>
						<option value="groq">{ai.providerGroq}</option>
						<option value="openai">{ai.providerOpenai}</option>
						<option value="custom">{ai.providerCustom}</option>
						<option value="local">{ai.providerLocal}</option>
					</ZenithSelect>
				</SettingRow>

				{props.translatorEngine !== "local" && props.aiChatProvider === "local" && renderLocalIdleTimeoutRow()}

				<div className="tr-prompts-block">
					<div className="tr-prompt-field">
						<label className="tr-prompt-label" style={{ display: "flex", alignItems: "center", gap: 6 }}>
							<MessageSquare size={12} />
							<span>{ai.chatSystemPrompt}</span>
						</label>
						<div className="tr-api-hint">{ai.chatSystemPromptDesc}</div>
						<textarea
							className="tr-prompt-textarea"
							rows={3}
							dir={props.aiChatSystemPrompt ? "auto" : dir}
							placeholder={ai.chatSystemPromptPlaceholder}
							value={props.aiChatSystemPrompt}
							onChange={(e) => props.handleAiChatSystemPromptChange(e.target.value)}
						/>
					</div>
				</div>
			</div>

			{/* 3. Offline Voice-to-Text (Whisper) */}
			<div className="setting-group-label">{ai.voiceGroup}</div>
			<div className="setting-group">
				<SettingRow icon={Mic} label={ai.voiceEnabled} desc={ai.voiceEnabledDesc}>
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={props.voiceEnabled}
							onChange={props.toggleVoiceEnabled}
						/>
						<span className="slider" />
					</label>
				</SettingRow>

				<SettingRow icon={Globe} label={ai.voiceEngine} desc={ai.voiceEngineDesc}>
					<div className="tr-segmented">
						<button
							type="button"
							className={`tr-seg-btn ${props.voiceEngine === "local" ? "active" : ""}`}
							onClick={() => {
								props.handleVoiceEngineChange("local");
								setVoiceTestState({ status: "idle", text: "" });
							}}
						>
							{ai.voiceEngineLocal}
						</button>
						<button
							type="button"
							className={`tr-seg-btn ${props.voiceEngine === "groq" ? "active" : ""}`}
							onClick={() => {
								props.handleVoiceEngineChange("groq");
								setVoiceTestState({ status: "idle", text: "" });
							}}
						>
							{ai.voiceEngineGroq}
						</button>
					</div>
				</SettingRow>

				{props.voiceEngine === "groq" ? (
					<div className="tr-local-box">
						<div className="tr-local-header">
							<div>
								<div className="tr-local-title">Groq Whisper (large-v3-turbo)</div>
								<div className="tr-local-sub">{ai.voiceGroqReadyDesc}</div>
							</div>
							{props.translatorGroqApiKey.trim().length > 0 && (
								<span
									className="tr-speed-pill fast"
									style={{ display: "inline-flex", alignItems: "center", gap: 4 }}
								>
									<CheckCircle2 size={12} />
									<span>Groq API</span>
								</span>
							)}
						</div>
						<div className="tr-api-row" style={{ marginTop: 10 }}>
							<input
								type={showVoiceGroqKey ? "text" : "password"}
								className="settings-text-input tr-api-input"
								dir="ltr"
								placeholder="gsk_..."
								value={props.translatorGroqApiKey}
								onChange={(e) => props.handleTranslatorGroqApiKeyChange(e.target.value)}
							/>
							<button
								type="button"
								className="settings-btn tr-icon-btn"
								onClick={() => setShowVoiceGroqKey((v) => !v)}
								title={showVoiceGroqKey ? tr.hideKey : tr.showKey}
								aria-label={showVoiceGroqKey ? tr.hideKey : tr.showKey}
							>
								{showVoiceGroqKey ? <EyeOff size={15} /> : <Eye size={15} />}
							</button>
							<button
								type="button"
								className="settings-btn tr-accent-btn"
								onClick={() => void runVoiceTest()}
								disabled={voiceTestState.status === "testing"}
							>
								<Play size={14} />
								<span>{ai.voiceTestBtn}</span>
							</button>
						</div>
						{voiceTestState.status !== "idle" && (
							<div className={`tr-test-banner ${voiceTestState.status}`}>
								{voiceTestState.status === "ok" && <CheckCircle2 size={14} />}
								{voiceTestState.status === "error" && <AlertCircle size={14} />}
								<span className="tr-test-banner-text">{voiceTestState.text}</span>
								{voiceTestState.status === "ok" && voiceTestState.elapsedMs !== undefined && (() => {
									const sp = formatResponseSpeed(voiceTestState.elapsedMs, tr);
									return (
										<span className={`tr-speed-pill ${sp.tier}`} dir="ltr">
											{sp.timeLabel} · {sp.ratingLabel}
										</span>
									);
								})()}
							</div>
						)}
					</div>
				) : (
					<>
				<SettingRow icon={Cpu} label={ai.voiceModel} desc={ai.voiceModelDesc}>
					<ZenithSelect
						className="settings-select"
						value={props.voiceModel}
						onChange={(e) =>
							props.handleVoiceModelChange(e.target.value as "base" | "small" | "turbo")
						}
					>
						<option value="base">{ai.voiceModelBase}</option>
						<option value="small">{ai.voiceModelSmall}</option>
						<option value="turbo">{ai.voiceModelTurbo}</option>
					</ZenithSelect>
				</SettingRow>

				<div className="tr-local-box">
					<div className="tr-local-header">
						<div>
							<div className="tr-local-title">
								Whisper.cpp (
								{props.voiceModel === "base"
									? "Base"
									: props.voiceModel === "small"
										? "Small"
										: "Large-v3 Turbo"}
								)
							</div>
							<div className="tr-local-sub">
								{voiceStatus.ready
									? ai.voiceReadyDesc
									: voiceStatus.downloading
										? `${voiceStatus.downloaded_mb.toFixed(0)} MB / ${voiceStatus.total_mb.toFixed(0)} MB`
										: ai.voiceIdleDesc}
							</div>
						</div>
						<div className="tr-local-actions">
							{voiceStatus.ready && !voiceStatus.downloading ? (
								<>
									<button
										type="button"
										className="settings-btn tr-accent-btn"
										onClick={() => void runVoiceTest()}
										disabled={voiceTestState.status === "testing"}
									>
										<Play size={14} />
										<span>{ai.voiceTestBtn}</span>
									</button>
									<button
										type="button"
										className="settings-btn"
										onClick={() => void deleteVoiceModel()}
										title={ai.voiceDeleteModel}
									>
										<Trash2 size={14} />
										<span>{ai.voiceDeleteModel}</span>
									</button>
								</>
							) : (
								<>
									<button
										type="button"
										className={`tr-download-progress-btn ${voiceStatus.downloading ? "downloading" : ""}`}
										style={
											voiceStatus.downloading
												? {
														backgroundImage: `linear-gradient(${dir === "rtl" ? "to left" : "to right"}, var(--zenith-text, #ffffff) ${voiceProgressPct}%, rgba(255, 255, 255, 0.08) ${voiceProgressPct}%)`
													}
												: undefined
										}
										onClick={voiceStatus.downloading ? undefined : () => void startVoiceDownload()}
										disabled={voiceStatus.downloading}
									>
										{!voiceStatus.downloading && <Download size={14} />}
										<span>{voiceDownloadLabel}</span>
									</button>
									{voiceStatus.downloading && (
										<button
											type="button"
											className="settings-btn"
											onClick={() => void cancelVoiceDownload()}
										>
											{tr.cancel}
										</button>
									)}
								</>
							)}
						</div>
					</div>
					{voiceStatus.error && (
						<div className="tr-test-banner error">
							<AlertCircle size={14} />
							<span className="tr-test-banner-text">{voiceStatus.error}</span>
						</div>
					)}
					{voiceTestState.status !== "idle" && (
						<div className={`tr-test-banner ${voiceTestState.status}`}>
							{voiceTestState.status === "ok" && <CheckCircle2 size={14} />}
							{voiceTestState.status === "error" && <AlertCircle size={14} />}
							<span className="tr-test-banner-text">{voiceTestState.text}</span>
							{voiceTestState.status === "ok" && voiceTestState.elapsedMs !== undefined && (() => {
								const sp = formatResponseSpeed(voiceTestState.elapsedMs, tr);
								return (
									<span className={`tr-speed-pill ${sp.tier}`} dir="ltr">
										{sp.timeLabel} · {sp.ratingLabel}
									</span>
								);
							})()}
						</div>
					)}
				</div>
					</>
				)}

				<SettingRow icon={Languages} label={ai.voiceLanguage} desc={ai.voiceLanguageDesc}>
					<ZenithSelect
						className="settings-select"
						value={props.voiceLanguage}
						onChange={(e) =>
							props.handleVoiceLanguageChange(
								e.target.value as "auto" | "ar" | "en" | "ar-en"
							)
						}
					>
						<option value="ar">{ai.voiceLangAr}</option>
						<option value="en">{ai.voiceLangEn}</option>
						<option value="ar-en">{ai.voiceLangArEn}</option>
						<option value="auto">{ai.voiceLangAuto}</option>
					</ZenithSelect>
				</SettingRow>

				<SettingRow icon={Keyboard} label={ai.voiceHotkey} desc={ai.voiceHotkeyDesc}>
					<HotkeyRecorder
						value={props.voiceHotkey}
						recording={recordingVoiceHotkey}
						allowModifierChord
						onStart={() => setRecordingVoiceHotkey(true)}
						onSave={(combo) => {
							props.handleVoiceHotkeyChange(combo);
							setRecordingVoiceHotkey(false);
						}}
						onCancel={() => setRecordingVoiceHotkey(false)}
					/>
				</SettingRow>

				<SettingRow
					icon={Mic}
					label={ai.voiceTriggerMode}
					desc={ai.voiceTriggerModeDesc}
				>
					<div className="tr-segmented">
						<button
							type="button"
							className={`tr-seg-btn ${props.voiceTriggerMode === "toggle" ? "active" : ""}`}
							onClick={() => props.handleVoiceTriggerModeChange("toggle")}
						>
							{ai.voiceModeToggle}
						</button>
						<button
							type="button"
							className={`tr-seg-btn ${props.voiceTriggerMode === "hold" ? "active" : ""}`}
							onClick={() => props.handleVoiceTriggerModeChange("hold")}
						>
							{ai.voiceModeHold}
						</button>
					</div>
				</SettingRow>

				<SettingRow
					icon={ClipboardPaste}
					label={ai.voiceOutputMode}
					desc={ai.voiceOutputModeDesc}
				>
					<ZenithSelect
						className="settings-select"
						value={props.voiceOutputMode}
						onChange={(e) =>
							props.handleVoiceOutputModeChange(
								e.target.value as "paste" | "shelf" | "note" | "task"
							)
						}
					>
						<option value="paste">{ai.voiceOutputPaste}</option>
						<option value="shelf">{ai.voiceOutputShelf}</option>
						<option value="note">{ai.voiceOutputNote}</option>
						<option value="task">{ai.voiceOutputTask}</option>
					</ZenithSelect>
				</SettingRow>

				<SettingRow
					icon={Keyboard}
					label={ai.voiceMultiHotkeys}
					desc={ai.voiceMultiHotkeysDesc}
				>
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={props.voiceMultiHotkeys}
							onChange={props.toggleVoiceMultiHotkeys}
						/>
						<span className="slider" />
					</label>
				</SettingRow>

				{props.voiceMultiHotkeys && (
					<>
						{(
							[
								{
									id: "paste" as const,
									icon: ClipboardPaste,
									label: ai.voiceHotkeyPasteLabel,
									desc: ai.voiceHotkeyPasteDesc,
									value: props.voiceHotkeyPaste,
									onChange: props.handleVoiceHotkeyPasteChange
								},
								{
									id: "shelf" as const,
									icon: Inbox,
									label: ai.voiceHotkeyShelfLabel,
									desc: ai.voiceHotkeyShelfDesc,
									value: props.voiceHotkeyShelf,
									onChange: props.handleVoiceHotkeyShelfChange
								},
								{
									id: "note" as const,
									icon: FileText,
									label: ai.voiceHotkeyNoteLabel,
									desc: ai.voiceHotkeyNoteDesc,
									value: props.voiceHotkeyNote,
									onChange: props.handleVoiceHotkeyNoteChange
								},
								{
									id: "task" as const,
									icon: CheckSquare,
									label: ai.voiceHotkeyTaskLabel,
									desc: ai.voiceHotkeyTaskDesc,
									value: props.voiceHotkeyTask,
									onChange: props.handleVoiceHotkeyTaskChange
								}
							] as const
						).map((item) => (
							<SettingRow key={item.id} icon={item.icon} label={item.label} desc={item.desc}>
								<div style={{ display: "flex", alignItems: "center", gap: 6 }}>
									<HotkeyRecorder
										value={item.value}
										recording={recordingMultiHotkey === item.id}
										allowModifierChord
										onStart={() => setRecordingMultiHotkey(item.id)}
										onSave={(combo) => {
											item.onChange(combo);
											setRecordingMultiHotkey(null);
										}}
										onCancel={() => setRecordingMultiHotkey(null)}
									/>
									{item.value && (
										<button
											type="button"
											className="settings-btn"
											title={ai.voiceHotkeyClear}
											onClick={() => item.onChange("")}
											style={{ padding: "5px 7px" }}
										>
											<X size={13} />
										</button>
									)}
								</div>
							</SettingRow>
						))}
					</>
				)}
			</div>
		</div>
	);
}
