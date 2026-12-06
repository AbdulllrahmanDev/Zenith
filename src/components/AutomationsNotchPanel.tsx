import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Check, Play, Settings, Workflow, X } from "lucide-react";
import { useI18n } from "../i18n";
import type { AutomationRun, AutomationsSnapshot } from "../types/automations";
import "./AutomationsNotchPanel.css";

interface AutomationsNotchPanelProps {
	onPinChange: (pinned: boolean) => void;
}

type SubTab = "approvals" | "tasks" | "activity";

export function AutomationsNotchPanel({ onPinChange }: AutomationsNotchPanelProps) {
	const { t, dir } = useI18n();
	const ap = t.automationsPanel;

	const [snapshot, setSnapshot] = useState<AutomationsSnapshot | null>(null);
	const [subTab, setSubTab] = useState<SubTab>("approvals");
	const [edits, setEdits] = useState<
		Record<string, { to: string; subject: string; body: string }>
	>({});

	useEffect(() => {
		invoke<AutomationsSnapshot>("automations_get_snapshot")
			.then((s) => {
				setSnapshot(s);
				if (s.pending_approvals_count === 0 && s.tasks.length > 0) {
					setSubTab("tasks");
				}
			})
			.catch(() => {});

		let unlisten: (() => void) | undefined;
		listen<AutomationsSnapshot>("automations-updated", (ev) => {
			setSnapshot(ev.payload);
		})
			.then((fn) => {
				unlisten = fn;
			})
			.catch(() => {});

		return () => {
			unlisten?.();
			onPinChange(false);
			invoke("set_notch_keyboard_focus", { focused: false }).catch(() => {});
		};
	}, [onPinChange]);

	const handleInputFocus = () => {
		onPinChange(true);
		invoke("set_notch_keyboard_focus", { focused: true }).catch(() => {});
	};

	const handleInputBlur = () => {
		onPinChange(false);
		invoke("set_notch_keyboard_focus", { focused: false }).catch(() => {});
	};

	const getDraft = (run: AutomationRun) =>
		edits[run.id] ?? {
			to: run.email_to ?? "",
			subject: run.email_subject ?? "",
			body: run.email_body ?? run.ai_output
		};

	const setDraftField = (
		run: AutomationRun,
		field: "to" | "subject" | "body",
		val: string
	) => {
		const cur = getDraft(run);
		setEdits((prev) => ({ ...prev, [run.id]: { ...cur, [field]: val } }));
	};

	const approvals = snapshot?.runs.filter((r) => r.status === "pending_approval") ?? [];
	const tasks = snapshot?.tasks ?? [];
	const runs = snapshot?.runs ?? [];

	return (
		<div className="auto-notch-panel" dir={dir} onClick={(e) => e.stopPropagation()}>
			<div className="auto-notch-header">
				<div className="auto-notch-title">
					<Workflow size={14} />
					<span>{ap.title}</span>
				</div>
				<button
					type="button"
					className="auto-notch-gear"
					onClick={() => invoke("automations_open_settings")}
					title={ap.openSettings}
				>
					<Settings size={13} />
				</button>
			</div>

			<div className="auto-notch-tabs">
				<button
					type="button"
					className={subTab === "approvals" ? "active" : ""}
					onClick={() => setSubTab("approvals")}
				>
					{ap.approvalsTab}
					{approvals.length > 0 && <span className="auto-notch-badge">{approvals.length}</span>}
				</button>
				<button
					type="button"
					className={subTab === "tasks" ? "active" : ""}
					onClick={() => setSubTab("tasks")}
				>
					{ap.tasksTab}
				</button>
				<button
					type="button"
					className={subTab === "activity" ? "active" : ""}
					onClick={() => setSubTab("activity")}
				>
					{ap.activityTab}
				</button>
			</div>

			<div className="auto-notch-body">
				{subTab === "approvals" && (
					approvals.length === 0 ? (
						<div className="auto-notch-empty">{ap.noApprovals}</div>
					) : (
						approvals.map((run) => {
							const d = getDraft(run);
							return (
								<div key={run.id} className="auto-notch-approval-card">
									<div className="auto-notch-card-head">{run.task_name}</div>
									<input
										dir="ltr"
										placeholder={ap.toLabel}
										value={d.to}
										onFocus={handleInputFocus}
										onBlur={handleInputBlur}
										onChange={(e) => setDraftField(run, "to", e.target.value)}
									/>
									<input
										placeholder={ap.subjectLabel}
										value={d.subject}
										onFocus={handleInputFocus}
										onBlur={handleInputBlur}
										onChange={(e) => setDraftField(run, "subject", e.target.value)}
									/>
									<textarea
										rows={3}
										placeholder={ap.bodyLabel}
										value={d.body}
										onFocus={handleInputFocus}
										onBlur={handleInputBlur}
										onChange={(e) => setDraftField(run, "body", e.target.value)}
									/>
									<div className="auto-notch-card-actions">
										<button
											type="button"
											className="approve"
											onClick={() =>
												invoke("automations_approve_run", {
													runId: run.id,
													editedTo: d.to,
													editedSubject: d.subject,
													editedBody: d.body
												})
											}
										>
											<Check size={12} />
											{ap.approveSend}
										</button>
										<button
											type="button"
											className="reject"
											onClick={() => invoke("automations_reject_run", { runId: run.id })}
										>
											<X size={12} />
											{ap.reject}
										</button>
									</div>
								</div>
							);
						})
					)
				)}

				{subTab === "tasks" && (
					tasks.length === 0 ? (
						<div className="auto-notch-empty">{ap.noTasks}</div>
					) : (
						tasks.map((tItem) => (
							<div key={tItem.id} className="auto-notch-task-row">
								<div className="auto-notch-task-info">
									<strong>{tItem.name}</strong>
									<span>{tItem.schedule.kind} · {tItem.approval_mode}</span>
								</div>
								<button
									type="button"
									className="auto-notch-run-btn"
									onClick={() => invoke("automations_run_now", { taskId: tItem.id })}
								>
									<Play size={11} />
									{ap.runNow}
								</button>
							</div>
						))
					)
				)}

				{subTab === "activity" && (
					runs.length === 0 ? (
						<div className="auto-notch-empty">{ap.noActivity}</div>
					) : (
						runs.slice(0, 15).map((r) => (
							<div key={r.id} className="auto-notch-run-row">
								<div className="auto-notch-run-top">
									<strong>{r.task_name}</strong>
									<span className={`status-${r.status}`}>{r.status}</span>
								</div>
								<div className="auto-notch-run-summary">
									{r.error || r.email_subject || r.ai_output.slice(0, 90)}
								</div>
							</div>
						))
					)
				)}
			</div>
		</div>
	);
}
