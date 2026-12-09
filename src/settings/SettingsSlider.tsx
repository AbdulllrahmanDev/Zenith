import { useState, type CSSProperties } from "react";

interface SettingsSliderProps {
	min: number;
	max: number;
	step: number;
	value: number;
	onChange: (value: number) => void;
	formatValue?: (value: number) => string;
	ariaLabel?: string;
}

export function SettingsSlider({
	min,
	max,
	step,
	value,
	onChange,
	formatValue,
	ariaLabel
}: SettingsSliderProps) {
	const [draft, setDraft] = useState<number | null>(null);
	const [isDragging, setIsDragging] = useState(false);

	const current = isDragging && draft !== null ? draft : value;
	const pct = max > min ? Math.max(0, Math.min(100, ((current - min) / (max - min)) * 100)) : 0;

	return (
		<div className={`settings-slider-wrap${isDragging ? " is-dragging" : ""}`}>
			<input
				type="range"
				min={min}
				max={max}
				step={step}
				value={current}
				aria-label={ariaLabel}
				onPointerDown={() => {
					setIsDragging(true);
					setDraft(value);
				}}
				onPointerUp={() => {
					setIsDragging(false);
					setDraft(null);
				}}
				onPointerCancel={() => {
					setIsDragging(false);
					setDraft(null);
				}}
				onBlur={() => {
					setIsDragging(false);
					setDraft(null);
				}}
				onChange={(e) => {
					const next = parseFloat(e.target.value);
					if (Number.isFinite(next)) {
						if (isDragging) setDraft(next);
						onChange(next);
					}
				}}
				className="settings-slider"
				style={{ "--slider-pct": `${pct}%` } as CSSProperties}
			/>
			{formatValue && <span className="settings-slider-value">{formatValue(current)}</span>}
		</div>
	);
}
