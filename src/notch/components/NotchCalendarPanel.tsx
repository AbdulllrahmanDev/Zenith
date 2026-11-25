import { memo, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Pause, Play, RotateCcw } from "lucide-react";
import { useI18n } from "../../i18n";
import { formatTimerDigits } from "../hooks/useNotchTimer";

// Number of week rows the current month occupies. Calendar mode sizes the
// notch to the month so five-row months stay compact and six-row months never
// clip the last row.
export const calendarMonthRows = (() => {
	const now = new Date();
	const firstWeekday = new Date(now.getFullYear(), now.getMonth(), 1).getDay();
	const daysInMonth = new Date(now.getFullYear(), now.getMonth() + 1, 0).getDate();
	return Math.ceil((firstWeekday + daysInMonth) / 7);
})();

// Odometer-style digit for the timer clock. When the value changes the old
// digit rolls up and out while the new one rolls in from below with a slight
// 3D tilt — no card chrome, just the numerals.
const RollDigit = memo(function RollDigit({
	value,
	compact = false
}: {
	value: string;
	compact?: boolean;
}) {
	return (
		<span className={`roll-digit ${compact ? "compact" : ""}`}>
			<AnimatePresence initial={false}>
				<motion.span
					key={value}
					className="roll-num"
					initial={{ y: "72%", rotateX: -50, opacity: 0 }}
					animate={{ y: "0%", rotateX: 0, opacity: 1 }}
					exit={{ y: "-72%", rotateX: 50, opacity: 0 }}
					transition={{ duration: 0.4, ease: [0.22, 1, 0.36, 1] }}
				>
					{value}
				</motion.span>
			</AnimatePresence>
		</span>
	);
});

function Calendar() {
	const { t, lang } = useI18n();
	const [date] = useState(new Date());

	const daysInMonth = (year: number, month: number) => new Date(year, month + 1, 0).getDate();
	const firstDayOfMonth = (year: number, month: number) => new Date(year, month, 1).getDay();

	const currentMonth = date.getMonth();
	const currentYear = date.getFullYear();
	const monthName = date.toLocaleString(lang === "ar" ? "ar-EG" : "en-US", { month: "long" });

	const totalDays = daysInMonth(currentYear, currentMonth);
	const startDay = firstDayOfMonth(currentYear, currentMonth);
	const days = [];

	for (let i = 0; i < startDay; i++) {
		days.push(<div key={`empty-${i}`} className="calendar-day empty" />);
	}

	const today = new Date().getDate();
	const isCurrentMonth =
		new Date().getMonth() === currentMonth && new Date().getFullYear() === currentYear;

	for (let i = 1; i <= totalDays; i++) {
		days.push(
			<div key={i} className={`calendar-day ${isCurrentMonth && i === today ? "today" : ""}`}>
				{i}
			</div>
		);
	}

	return (
		<div className="calendar-container">
			<div className="calendar-header">
				<span className="month-year">
					{monthName} {currentYear}
				</span>
			</div>
			<div className="calendar-grid">
				{t.notchUi.calendarWeekdays.map((d, i) => (
					<div key={`${d}-${i}`} className="day-name">
						{d}
					</div>
				))}
				{days}
			</div>
		</div>
	);
}

export interface NotchCalendarPanelProps {
	timer: {
		timerSeconds: number;
		isTimerRunning: boolean;
		isTimerFinished: boolean;
		isEditingTimer: boolean;
		timerEditDigits: string;
		setTimerEditDigits: (digits: string) => void;
		lastDurationSeconds: number;
		timerInputRef: React.RefObject<HTMLInputElement | null>;
		timerEditValid: boolean;
		timerState: "idle" | "running" | "paused" | "finished";
		timerEndTime: string | null;
		clockCompact: boolean;
		minuteDigitItems: { digit: string; key: string }[];
		secondDigitItems: { digit: string; key: string }[];
		startTimer: (seconds: number) => void;
		resetTimer: () => void;
		handlePrimaryTimerAction: () => void;
		beginTimerEdit: () => void;
		commitTimerEdit: (start: boolean) => void;
	};
}

export function NotchCalendarPanel({ timer }: NotchCalendarPanelProps) {
	const {
		timerSeconds,
		isTimerRunning,
		isTimerFinished,
		isEditingTimer,
		timerEditDigits,
		setTimerEditDigits: onTimerEditDigitsChange,
		lastDurationSeconds,
		timerInputRef,
		timerEditValid,
		timerState,
		timerEndTime,
		clockCompact,
		minuteDigitItems,
		secondDigitItems,
		startTimer: onStartTimer,
		resetTimer: onResetTimer,
		handlePrimaryTimerAction: onPrimaryTimerAction,
		beginTimerEdit: onBeginTimerEdit,
		commitTimerEdit: onCommitTimerEdit
	} = timer;
	const { t, dir } = useI18n();
	const nu = t.notchUi;

	const primaryTimerLabel = isTimerRunning
		? nu.timerPause
		: timerSeconds > 0
			? nu.timerResume
			: isTimerFinished
				? nu.timerRestart
				: nu.timerStart;

	return (
		<motion.div
			className="calendar-timer-content split-view"
			dir={dir}
			onClick={(e) => e.stopPropagation()}
			initial={{ opacity: 0 }}
			animate={{ opacity: 1 }}
			exit={{ opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } }}
			transition={{ type: "spring", stiffness: 400, damping: 30 }}
		>
			<div className="calendar-column">
				<Calendar />
			</div>

			<div className="timer-column">
				<div className={`timer-section-new state-${timerState}`}>
					<div className="timer-main">
						<div className="timer-status">
							{isEditingTimer
								? nu.timerSetDuration
								: isTimerFinished
									? nu.timerTimesUp
									: timerEndTime
										? timerState === "paused"
											? nu.timerPausedEnds(timerEndTime)
											: nu.timerEnds(timerEndTime)
										: nu.timerClickToEdit}
						</div>

						<div className={`timer-clock-row ${isEditingTimer ? "editing" : ""}`}>
							<div
								className={`timer-clock ${isEditingTimer && !timerEditValid ? "invalid" : ""}`}
								onClick={onBeginTimerEdit}
								title={isTimerRunning ? undefined : nu.timerClickToEdit}
							>
								{minuteDigitItems.map(({ digit, key }) => (
									<RollDigit key={key} value={digit} compact={clockCompact} />
								))}
								<span className="timer-colon">:</span>
								{secondDigitItems.map(({ digit, key }) => (
									<RollDigit key={key} value={digit} compact={clockCompact} />
								))}
							</div>
							<span className="timer-edit-underline" aria-hidden="true" />
							{isEditingTimer && (
								<input
									ref={timerInputRef}
									className="timer-edit-input"
									type="text"
									inputMode="numeric"
									aria-label={nu.timerAriaLabel}
									value={formatTimerDigits(timerEditDigits)}
									onChange={(e) =>
										onTimerEditDigitsChange(e.target.value.replace(/\D/g, "").slice(0, 5))
									}
									onKeyDown={(e) => {
										if (e.key === "Enter") onCommitTimerEdit(true);
									}}
									onBlur={() => onCommitTimerEdit(false)}
									onWheel={(e) => e.stopPropagation()}
								/>
							)}
						</div>
					</div>

					<div className="timer-controls-row">
						<span className="timer-controls-spacer" aria-hidden="true" />
						<button
							onClick={onPrimaryTimerAction}
							onMouseDown={(e) => e.preventDefault()}
							className="timer-btn-play"
							title={primaryTimerLabel}
						>
							{isTimerRunning ? (
								<Pause size={14} strokeWidth={2} fill="currentColor" />
							) : (
								<Play size={14} strokeWidth={2} fill="currentColor" />
							)}
							<span>{primaryTimerLabel}</span>
						</button>
						<button
							onClick={onResetTimer}
							className="timer-btn-reset"
							disabled={timerSeconds === 0 && !isTimerFinished}
							title={nu.timerReset}
						>
							<RotateCcw size={14} strokeWidth={2.5} />
						</button>
					</div>

					<div className="timer-preset-group">
						{[5, 15, 25, 50].map((mins) => (
							<button
								key={mins}
								onClick={() => onStartTimer(mins * 60)}
								className={`timer-preset-segment ${lastDurationSeconds === mins * 60 && !isTimerFinished ? "active" : ""}`}
							>
								{mins}m
							</button>
						))}
					</div>
				</div>
			</div>
		</motion.div>
	);
}
