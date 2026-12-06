export interface LocalModelCatalogEntry {
	id: string;
	name: string;
	filename: string;
	approx_mb: number;
	min_ram_gb: number;
	recommended_ram_gb: number;
	tier: "light" | "balanced" | "smart" | "pro";
	arabic_quality: string;
	summary_en: string;
	summary_ar: string;
	downloaded: boolean;
	active: boolean;
}

export interface N8nConnectionConfig {
	base_url: string;
	api_key: string;
	default_webhook_url: string;
	webhook_auth_header: string;
	webhook_auth_value: string;
	callback_enabled: boolean;
	callback_port: number;
	callback_secret: string;
}

export interface TelegramConfig {
	enabled: boolean;
	mode: "relay" | "custom";
	relay_url: string;
	relay_bot_username: string;
	bot_token: string;
	ai_provider: "inherit" | "local" | "gemini" | "groq" | "openai" | "custom";
	system_prompt: string;
	send_approvals: boolean;
	device_id: string;
	device_secret: string;
	linked_chat_id: number | null;
	linked_username: string | null;
	pairing_code: string | null;
	pairing_expires_at: number | null;
	last_update_id: number;
}

export interface AutomationSchedule {
	kind: "manual" | "interval" | "daily" | "weekly" | "once";
	interval_minutes: number;
	time_hhmm: string;
	weekdays: number[];
	once_date: string | null;
}

export interface AutomationTask {
	id: string;
	name: string;
	description: string;
	enabled: boolean;
	prompt: string;
	system_prompt: string;
	ai_provider: string;
	output_format: "text" | "email_json" | "json";
	webhook_url: string;
	webhook_method: string;
	default_recipient: string;
	extra_payload_json: string;
	schedule: AutomationSchedule;
	approval_mode: "auto" | "approve";
	notify_in_notch: boolean;
	created_at: number;
	updated_at: number;
	last_run_at: number | null;
	last_run_status: string | null;
	last_run_summary: string | null;
}

export interface AutomationRun {
	id: string;
	task_id: string;
	task_name: string;
	trigger: string;
	status: "running" | "pending_approval" | "success" | "error" | "rejected";
	created_at: number;
	finished_at: number | null;
	ai_output: string;
	email_to: string | null;
	email_subject: string | null;
	email_body: string | null;
	webhook_url: string | null;
	webhook_status: number | null;
	webhook_response: string | null;
	error: string | null;
}

export interface AutomationsSnapshot {
	n8n: N8nConnectionConfig;
	telegram: TelegramConfig;
	tasks: AutomationTask[];
	runs: AutomationRun[];
	callback_running: boolean;
	callback_url: string;
	telegram_connected: boolean;
	telegram_last_error: string | null;
	pending_approvals_count: number;
	local_n8n_running: boolean;
}

export interface TelegramPairingInfo {
	code: string;
	bot_url: string | null;
	expires_at: number;
}
