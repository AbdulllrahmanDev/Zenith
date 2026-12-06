import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import {
	Bell,
	Bot,
	Check,
	Copy,
	ExternalLink,
	Play,
	Plus,
	RefreshCw,
	Send,
	Trash2,
	Workflow,
	X
} from "lucide-react";
import { SettingRow } from "./SettingRow";
import { ZenithSelect } from "../components/ZenithSelect";
import { useI18n } from "../i18n";
import type {
	AutomationSchedule,
	AutomationTask,
	AutomationsSnapshot,
	N8nConnectionConfig,
	TelegramConfig,
	TelegramPairingInfo
} from "../types/automations";
import "./AutomationsTab.css";

interface AutomationsTabProps {
	automationsEnabled: boolean;
	toggleAutomationsEnabled: () => void;
}

const DEFAULT_SCHEDULE: AutomationSchedule = {
	kind: "daily",
	interval_minutes: 60,
	time_hhmm: "09:00",
	weekdays: [1, 2, 3, 4, 5],
	once_date: null
};

export function AutomationsTab({
	automationsEnabled,
	toggleAutomationsEnabled
}: AutomationsTabProps) {
	const { t, lang } = useI18n();
	const at = t.automationsTab;
	const isAr = lang === "ar";

	const [snapshot, setSnapshot] = useState<AutomationsSnapshot | null>(null);
	const [n8n, setN8n] = useState<N8nConnectionConfig | null>(null);
	const [tg, setTg] = useState<TelegramConfig | null>(null);
	const [statusMsg, setStatusMsg] = useState<string | null>(null);
	const [pairing, setPairing] = useState<TelegramPairingInfo | null>(null);

	const n8nTimerRef = useRef<number | null>(null);
	const tgTimerRef = useRef<number | null>(null);

	// Task editor state
	const [editingId, setEditingId] = useState<string | null>(null);
	const [showEditor, setShowEditor] = useState(false);
	const [taskName, setTaskName] = useState("");
	const [taskPrompt, setTaskPrompt] = useState("");
	const [taskProvider, setTaskProvider] = useState("inherit");
	const [taskFormat, setTaskFormat] = useState<"text" | "email_json" | "json">("email_json");
	const [taskRecipient, setTaskRecipient] = useState("");
	const [taskWebhook, setTaskWebhook] = useState("");
	const [taskApproval, setTaskApproval] = useState<"auto" | "approve">("approve");
	const [taskScheduleKind, setTaskScheduleKind] = useState<AutomationSchedule["kind"]>("daily");
	const [taskTime, setTaskTime] = useState("09:00");
	const [taskInterval, setTaskInterval] = useState(60);

	useEffect(() => {
		invoke<AutomationsSnapshot>("automations_get_snapshot")
			.then((s) => {
				setSnapshot(s);
				setN8n(s.n8n);
				setTg(s.telegram);
			})
			.catch(() => {});

		let unlisten: (() => void) | undefined;
		listen<AutomationsSnapshot>("automations-updated", (ev) => {
			setSnapshot(ev.payload);
			setN8n((prev) => prev ?? ev.payload.n8n);
			setTg(ev.payload.telegram);
		})
			.then((fn) => {
				unlisten = fn;
			})
			.catch(() => {});

		return () => {
			unlisten?.();
			if (n8nTimerRef.current) window.clearTimeout(n8nTimerRef.current);
			if (tgTimerRef.current) window.clearTimeout(tgTimerRef.current);
		};
	}, []);

	const saveN8n = (next: N8nConnectionConfig, immediate = false) => {
		setN8n(next);
		if (n8nTimerRef.current) window.clearTimeout(n8nTimerRef.current);
		if (immediate) {
			invoke("automations_save_n8n_config", { config: next }).catch(() => {});
		} else {
			n8nTimerRef.current = window.setTimeout(() => {
				invoke("automations_save_n8n_config", { config: next }).catch(() => {});
			}, 350);
		}
	};

	const saveTg = (next: TelegramConfig, immediate = false) => {
		setTg(next);
		if (tgTimerRef.current) window.clearTimeout(tgTimerRef.current);
		if (immediate) {
			invoke("automations_save_telegram_config", { config: next }).catch(() => {});
		} else {
			tgTimerRef.current = window.setTimeout(() => {
				invoke("automations_save_telegram_config", { config: next }).catch(() => {});
			}, 350);
		}
	};

	const handleTestN8n = async () => {
		setStatusMsg(isAr ? "جارٍ اختبار n8n..." : "Testing n8n...");
		try {
			const res = await invoke<string>("automations_test_n8n");
			setStatusMsg(res);
		} catch (e) {
			setStatusMsg(String(e));
		}
	};

	const handleTestWebhook = async (url: string) => {
		setStatusMsg(isAr ? "جارٍ اختبار الـ Webhook..." : "Testing webhook...");
		try {
			const res = await invoke<string>("automations_test_webhook", { webhookUrl: url });
			setStatusMsg(res);
		} catch (e) {
			setStatusMsg(String(e));
		}
	};

	const handleCopyTemplate = async () => {
		try {
			const tpl = await invoke<string>("automations_get_n8n_template");
			await writeText(tpl);
			setStatusMsg(at.templateCopied);
		} catch (e) {
			setStatusMsg(String(e));
		}
	};

	const handleStartPairing = async () => {
		try {
			const info = await invoke<TelegramPairingInfo>("telegram_start_pairing");
			setPairing(info);
		} catch (e) {
			setStatusMsg(String(e));
		}
	};

	const openNewTask = (preset?: "email" | "briefing") => {
		setEditingId(null);
		if (preset === "email") {
			setTaskName(isAr ? "مسودة إيميل يومية" : "Daily AI Email Draft");
			setTaskPrompt(
				isAr
					? "اكتب إيميل متابعة يومي احترافي ومختصر يلخص أهم أولويات اليوم."
					: "Draft a concise, professional daily follow-up email summarizing today's top priorities."
			);
			setTaskFormat("email_json");
			setTaskApproval("approve");
			setTaskScheduleKind("daily");
			setTaskTime("09:00");
		} else {
			setTaskName(preset === "briefing" ? (isAr ? "ملخص صباحي" : "Morning AI Briefing") : "");
			setTaskPrompt(
				preset === "briefing"
					? "Give me a crisp 5-bullet morning briefing and focus plan."
					: ""
			);
			setTaskFormat("text");
			setTaskApproval("auto");
			setTaskScheduleKind("daily");
			setTaskTime("08:30");
		}
		setTaskProvider("inherit");
		setTaskRecipient("");
		setTaskWebhook("");
		setTaskInterval(60);
		setShowEditor(true);
	};

	const openEditTask = (tItem: AutomationTask) => {
		setEditingId(tItem.id);
		setTaskName(tItem.name);
		setTaskPrompt(tItem.prompt);
		setTaskProvider(tItem.ai_provider || "inherit");
		setTaskFormat(tItem.output_format);
		setTaskRecipient(tItem.default_recipient);
		setTaskWebhook(tItem.webhook_url);
		setTaskApproval(tItem.approval_mode);
		setTaskScheduleKind(tItem.schedule.kind);
		setTaskTime(tItem.schedule.time_hhmm || "09:00");
		setTaskInterval(tItem.schedule.interval_minutes || 60);
		setShowEditor(true);
	};

	const handleSaveTask = async () => {
		try {
			await invoke("automations_upsert_task", {
				input: {
					id: editingId,
					name: taskName,
					prompt: taskPrompt,
					ai_provider: taskProvider,
					output_format: taskFormat,
					default_recipient: taskRecipient,
					webhook_url: taskWebhook,
					approval_mode: taskApproval,
					schedule: {
						...DEFAULT_SCHEDULE,
						kind: taskScheduleKind,
						time_hhmm: taskTime,
						interval_minutes: taskInterval
					}
				}
			});
			setShowEditor(false);
		} catch (e) {
			setStatusMsg(String(e));
		}
	};

	if (!snapshot || !n8n || !tg) {
		return <div className="settings-section-loading">{isAr ? "جارٍ التحميل..." : "Loading..."}</div>;
	}

	return (
		<div className="automations-tab">
			<div className="setting-group">
				<SettingRow icon={Workflow} label={at.enableNotch} desc={at.enableNotchDesc}>
					<label className="toggle-switch">
						<input type="checkbox" checked={automationsEnabled} onChange={toggleAutomationsEnabled} />
						<span className="slider" />
					</label>
				</SettingRow>
			</div>

			{statusMsg && (
				<div className="auto-status-banner">
					<span>{statusMsg}</span>
					<button type="button" className="auto-banner-close" onClick={() => setStatusMsg(null)}>
						<X size={14} />
					</button>
				</div>
			)}

			{/* n8n Connection */}
			<div className="setting-group-label setting-group-label--spaced">{at.n8nGroup}</div>
			<div className="setting-group auto-group-pad">
				<div className="auto-grid">
					<label className="auto-field">
						<span>{at.n8nBaseUrl}</span>
						<input
							dir="ltr"
							className="settings-text-input"
							value={n8n.base_url}
							onChange={(e) => saveN8n({ ...n8n, base_url: e.target.value })}
							placeholder="http://127.0.0.1:5678"
						/>
					</label>
					<label className="auto-field">
						<span>{at.n8nApiKey}</span>
						<input
							dir="ltr"
							type="password"
							className="settings-text-input"
							value={n8n.api_key}
							onChange={(e) => saveN8n({ ...n8n, api_key: e.target.value })}
							placeholder="n8n_api_..."
						/>
					</label>
					<label className="auto-field auto-field-full">
						<span>{at.defaultWebhook}</span>
						<input
							dir="ltr"
							className="settings-text-input"
							value={n8n.default_webhook_url}
							onChange={(e) => saveN8n({ ...n8n, default_webhook_url: e.target.value })}
							placeholder="http://127.0.0.1:5678/webhook/zenith-automation"
						/>
					</label>
				</div>

				<div className="auto-actions-row">
					{!snapshot.local_n8n_running ? (
						<button
							type="button"
							className="settings-btn tr-accent-btn"
							onClick={() =>
								invoke<string>("automations_start_local_n8n")
									.then((m) => setStatusMsg(m))
									.catch((e) => setStatusMsg(String(e)))
							}
						>
							<Play size={14} />
							{isAr ? "تشغيل n8n المحلي" : "Start Local n8n"}
						</button>
					) : (
						<>
							<button
								type="button"
								className="settings-btn tr-accent-btn"
								onClick={() => openUrl(n8n.base_url || "http://127.0.0.1:5678")}
							>
								<ExternalLink size={14} />
								{isAr ? "فتح n8n" : "Open n8n"}
							</button>
							<button
								type="button"
								className="settings-btn"
								onClick={() =>
									invoke<string>("automations_stop_local_n8n")
										.then((m) => setStatusMsg(m))
										.catch((e) => setStatusMsg(String(e)))
								}
							>
								{isAr ? "إيقاف n8n" : "Stop n8n"}
							</button>
						</>
					)}
					<button type="button" className="settings-btn" onClick={handleTestN8n}>
						<Workflow size={14} />
						{at.testN8n}
					</button>
					<button type="button" className="settings-btn" onClick={handleCopyTemplate}>
						<Copy size={14} />
						{at.copyTemplate}
					</button>
				</div>

				<div className="auto-callback-box">
					<div className="auto-callback-head">
						<span>{at.callbackEnabled}</span>
						<span className={`auto-pill ${snapshot.callback_running ? "ok" : ""}`}>
							{snapshot.callback_running ? (isAr ? "متصل" : "Listening") : (isAr ? "متوقف" : "Off")}
						</span>
					</div>
					<div className="auto-callback-meta">
						<code dir="ltr">{snapshot.callback_url}</code>
						<div style={{ display: "flex", gap: 6 }}>
							<button
								type="button"
								className="settings-btn"
								onClick={() => writeText(snapshot.callback_url)}
								title={at.callbackUrl}
							>
								<Copy size={12} />
							</button>
							<button
								type="button"
								className="settings-btn"
								onClick={() => invoke("automations_regenerate_callback_secret")}
								title={at.regenSecret}
							>
								<RefreshCw size={12} />
							</button>
						</div>
					</div>
				</div>
			</div>

			{/* Telegram Remote AI */}
			<div className="setting-group-label setting-group-label--spaced">{at.telegramGroup}</div>
			<div className="setting-group auto-group-pad">
				<SettingRow icon={Bot} label={at.telegramEnabled}>
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={tg.enabled}
							onChange={() => saveTg({ ...tg, enabled: !tg.enabled }, true)}
						/>
						<span className="slider" />
					</label>
				</SettingRow>

				<SettingRow icon={Bell} label={at.tgSendApprovals} divider>
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={tg.send_approvals}
							onChange={() => saveTg({ ...tg, send_approvals: !tg.send_approvals }, true)}
						/>
						<span className="slider" />
					</label>
				</SettingRow>

				<div className="auto-grid" style={{ paddingTop: 8 }}>
					<label className="auto-field">
						<span>{at.telegramMode}</span>
						<ZenithSelect
							value={tg.mode}
							onChange={(e) => saveTg({ ...tg, mode: e.target.value as "relay" | "custom" }, true)}
						>
							<option value="custom">{at.telegramModeCustom}</option>
							<option value="relay">{at.telegramModeRelay}</option>
						</ZenithSelect>
					</label>
					<label className="auto-field">
						<span>{at.tgAiProvider}</span>
						<ZenithSelect
							value={tg.ai_provider}
							onChange={(e) =>
								saveTg({ ...tg, ai_provider: e.target.value as TelegramConfig["ai_provider"] }, true)
							}
						>
							<option value="inherit">{isAr ? "افتراضي البرنامج" : "Inherit"}</option>
							<option value="local">{isAr ? "ذكاء اصطناعي محلي" : "Local AI"}</option>
							<option value="gemini">Gemini</option>
							<option value="groq">Groq</option>
							<option value="openai">OpenAI</option>
							<option value="custom">{isAr ? "مخصص" : "Custom"}</option>
						</ZenithSelect>
					</label>

					{tg.mode === "custom" ? (
						<label className="auto-field auto-field-full">
							<span>{at.botToken}</span>
							<input
								dir="ltr"
								type="password"
								className="settings-text-input"
								value={tg.bot_token}
								onChange={(e) => saveTg({ ...tg, bot_token: e.target.value })}
								placeholder="123456789:AAH..."
							/>
						</label>
					) : (
						<>
							<label className="auto-field">
								<span>{at.relayUrl}</span>
								<input
									dir="ltr"
									className="settings-text-input"
									value={tg.relay_url}
									onChange={(e) => saveTg({ ...tg, relay_url: e.target.value })}
									placeholder="https://zenith-tg-relay.workers.dev"
								/>
							</label>
							<label className="auto-field">
								<span>{at.relayBotUser}</span>
								<input
									dir="ltr"
									className="settings-text-input"
									value={tg.relay_bot_username}
									onChange={(e) => saveTg({ ...tg, relay_bot_username: e.target.value })}
									placeholder="@ZenithDesktopBot"
								/>
							</label>
						</>
					)}
				</div>

				<div className="auto-actions-row">
					{tg.linked_chat_id ? (
						<>
							<span className="auto-pill ok">
								{at.linkedAs}: {tg.linked_username || tg.linked_chat_id}
							</span>
							<button
								type="button"
								className="settings-btn"
								onClick={() =>
									invoke("telegram_send_test")
										.then((m) => setStatusMsg(String(m)))
										.catch((e) => setStatusMsg(String(e)))
								}
							>
								<Send size={13} />
								{at.sendTestTg}
							</button>
							<button
								type="button"
								className="settings-btn"
								onClick={() => invoke("telegram_unlink")}
							>
								{at.unlinkTelegram}
							</button>
						</>
					) : (
						<button type="button" className="settings-btn tr-accent-btn" onClick={handleStartPairing}>
							<Bot size={14} />
							{at.linkTelegram}
						</button>
					)}
				</div>

				{pairing && !tg.linked_chat_id && (
					<div className="auto-pairing-box">
						<span>
							{isAr ? "كود الربط:" : "Code:"} <strong dir="ltr">{pairing.code}</strong>
						</span>
						{pairing.bot_url && (
							<button
								type="button"
								className="settings-btn"
								onClick={() => openUrl(pairing.bot_url!)}
							>
								<ExternalLink size={13} />
								{at.openTelegramBot}
							</button>
						)}
					</div>
				)}
			</div>

			{/* Scheduled Tasks */}
			<div className="auto-section-header">
				<span className="setting-group-label">{at.tasksGroup}</span>
				<div style={{ display: "flex", gap: 6 }}>
					<button type="button" className="settings-btn" onClick={() => openNewTask("email")}>
						+ {isAr ? "إيميل" : "Email"}
					</button>
					<button type="button" className="settings-btn tr-accent-btn" onClick={() => openNewTask()}>
						<Plus size={13} />
						{at.newTask}
					</button>
				</div>
			</div>

			{showEditor && (
				<div className="setting-group auto-group-pad">
					<div className="auto-grid">
						<label className="auto-field">
							<span>{isAr ? "اسم المهمة" : "Name"}</span>
							<input
								className="settings-text-input"
								value={taskName}
								onChange={(e) => setTaskName(e.target.value)}
							/>
						</label>
						<label className="auto-field">
							<span>{isAr ? "مزوّد الذكاء الاصطناعي" : "AI Provider"}</span>
							<ZenithSelect value={taskProvider} onChange={(e) => setTaskProvider(e.target.value)}>
								<option value="inherit">{isAr ? "افتراضي" : "Inherit"}</option>
								<option value="local">{isAr ? "محلي" : "Local AI"}</option>
								<option value="gemini">Gemini</option>
								<option value="groq">Groq</option>
								<option value="openai">OpenAI</option>
							</ZenithSelect>
						</label>
						<label className="auto-field auto-field-full">
							<span>{isAr ? "التعليمات (Prompt)" : "Prompt"}</span>
							<textarea
								className="settings-text-input"
								rows={3}
								value={taskPrompt}
								onChange={(e) => setTaskPrompt(e.target.value)}
							/>
						</label>
						<label className="auto-field">
							<span>{isAr ? "صيغة الإخراج" : "Output Format"}</span>
							<ZenithSelect
								value={taskFormat}
								onChange={(e) => setTaskFormat(e.target.value as "text" | "email_json" | "json")}
							>
								<option value="email_json">{isAr ? "إيميل (إلى/موضوع/نص)" : "Email (to/subject/body)"}</option>
								<option value="text">{isAr ? "نص عادي" : "Text"}</option>
								<option value="json">JSON</option>
							</ZenithSelect>
						</label>
						<label className="auto-field">
							<span>{isAr ? "الموافقة" : "Approval"}</span>
							<ZenithSelect
								value={taskApproval}
								onChange={(e) => setTaskApproval(e.target.value as "auto" | "approve")}
							>
								<option value="approve">{isAr ? "طلب موافقة قبل الإرسال" : "Require Approval"}</option>
								<option value="auto">{isAr ? "إرسال تلقائي" : "Auto Send"}</option>
							</ZenithSelect>
						</label>
						{taskFormat === "email_json" && (
							<label className="auto-field">
								<span>{isAr ? "المستلم الافتراضي" : "Default Recipient"}</span>
								<input
									dir="ltr"
									className="settings-text-input"
									value={taskRecipient}
									onChange={(e) => setTaskRecipient(e.target.value)}
									placeholder="team@company.com"
								/>
							</label>
						)}
						<label className="auto-field">
							<span>{isAr ? "رابط Webhook (اختياري)" : "n8n Webhook URL (optional)"}</span>
							<input
								dir="ltr"
								className="settings-text-input"
								value={taskWebhook}
								onChange={(e) => setTaskWebhook(e.target.value)}
								placeholder={isAr ? "يستخدم الافتراضي إذا تُرك فارغاً" : "Uses default if empty"}
							/>
						</label>
						<label className="auto-field">
							<span>{isAr ? "الجدولة" : "Schedule"}</span>
							<ZenithSelect
								value={taskScheduleKind}
								onChange={(e) => setTaskScheduleKind(e.target.value as AutomationSchedule["kind"])}
							>
								<option value="daily">{isAr ? "يومي" : "Daily"}</option>
								<option value="interval">{isAr ? "كل X دقيقة" : "Every X min"}</option>
								<option value="weekly">{isAr ? "أسبوعي" : "Weekly"}</option>
								<option value="manual">{isAr ? "يدوي" : "Manual"}</option>
							</ZenithSelect>
						</label>
						{taskScheduleKind === "interval" ? (
							<label className="auto-field">
								<span>{isAr ? "عدد الدقائق" : "Minutes"}</span>
								<input
									type="number"
									className="settings-text-input"
									value={taskInterval}
									onChange={(e) => setTaskInterval(Number(e.target.value) || 60)}
								/>
							</label>
						) : taskScheduleKind !== "manual" ? (
							<label className="auto-field">
								<span>{isAr ? "الوقت (HH:MM)" : "Time (HH:MM)"}</span>
								<input
									dir="ltr"
									className="settings-text-input"
									value={taskTime}
									onChange={(e) => setTaskTime(e.target.value)}
								/>
							</label>
						) : null}
					</div>
					<div className="auto-actions-row">
						<button type="button" className="settings-btn tr-accent-btn" onClick={handleSaveTask}>
							<Check size={13} />
							{at.saveTask}
						</button>
						<button type="button" className="settings-btn" onClick={() => handleTestWebhook(taskWebhook)}>
							<Send size={13} />
							{isAr ? "اختبار Webhook" : "Test Webhook"}
						</button>
						<button type="button" className="settings-btn" onClick={() => setShowEditor(false)}>
							{at.cancelEdit}
						</button>
					</div>
				</div>
			)}

			<div className="auto-list">
				{snapshot.tasks.map((task) => (
					<div key={task.id} className="auto-task-row">
						<div className="auto-task-main" onClick={() => openEditTask(task)}>
							<strong>{task.name}</strong>
							<span>
								{task.schedule.kind} · {task.approval_mode}
							</span>
						</div>
						<div className="auto-task-btns">
							<button
								type="button"
								className="settings-btn"
								onClick={() => invoke("automations_run_now", { taskId: task.id })}
								title={at.runNow}
							>
								<Play size={13} />
							</button>
							<label className="toggle-switch">
								<input
									type="checkbox"
									checked={task.enabled}
									onChange={() =>
										invoke("automations_toggle_task", { taskId: task.id, enabled: !task.enabled })
									}
								/>
								<span className="slider" />
							</label>
							<button
								type="button"
								className="settings-btn"
								onClick={() => invoke("automations_delete_task", { taskId: task.id })}
							>
								<Trash2 size={13} />
							</button>
						</div>
					</div>
				))}
			</div>

			{/* Recent Runs & Approvals */}
			{snapshot.runs.length > 0 && (
				<>
					<div className="auto-section-header">
						<span className="setting-group-label">{at.runsGroup}</span>
						<button
							type="button"
							className="settings-btn"
							onClick={() => invoke("automations_clear_runs")}
						>
							{at.clearRuns}
						</button>
					</div>
					<div className="auto-list">
						{snapshot.runs.slice(0, 12).map((run) => (
							<div key={run.id} className="auto-run-row">
								<div className="auto-run-top">
									<strong>{run.task_name}</strong>
									<span className={`auto-pill ${run.status === "success" ? "ok" : ""}`}>
										{run.status}
									</span>
								</div>
								<div className="auto-run-summary">
									{run.error || run.email_subject || run.ai_output.slice(0, 140)}
								</div>
								{run.status === "pending_approval" && (
									<div className="auto-actions-row">
										<button
											type="button"
											className="settings-btn tr-accent-btn"
											onClick={() => invoke("automations_approve_run", { runId: run.id })}
										>
											<Check size={13} />
											{at.approveSend}
										</button>
										<button
											type="button"
											className="settings-btn"
											onClick={() => invoke("automations_reject_run", { runId: run.id })}
										>
											<X size={13} />
											{at.reject}
										</button>
									</div>
								)}
							</div>
						))}
					</div>
				</>
			)}
		</div>
	);
}
