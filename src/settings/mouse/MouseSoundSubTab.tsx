import { Compass, Sparkles, Volume2 } from "lucide-react";
import { SettingRow } from "../SettingRow";
import { ZenithSelect } from "../../components/ZenithSelect";
import { useI18n } from "../../i18n";
import {
	isRadialSoundId,
	playRadialSound,
	RADIAL_SOUNDS,
	setRadialSoundVolume,
	type RadialSoundId
} from "../../radial/radialSound";
import { SoundTryWheel } from "../../radial/SoundTryWheel";

export interface MouseSoundSubTabProps {
	mouseSoundEnabled: boolean;
	toggleMouseSound: () => void;
	mouseSoundVolume: number;
	handleMouseSoundVolumeChange: (val: number) => void;
	mouseOpenSound: string;
	handleMouseOpenSoundChange: (val: string) => void;
	mouseHoverSound: string;
	handleMouseHoverSoundChange: (val: string) => void;
	mouseHoverColor: string;
}

export function MouseSoundSubTab({
	mouseSoundEnabled,
	toggleMouseSound,
	mouseSoundVolume,
	handleMouseSoundVolumeChange,
	mouseOpenSound,
	handleMouseOpenSoundChange,
	mouseHoverSound,
	handleMouseHoverSoundChange,
	mouseHoverColor
}: MouseSoundSubTabProps) {
	const { t } = useI18n();
	const m = t.mouse;

	return (
		<div className="setting-group">
			<SettingRow icon={Volume2} label={m.hapticAudio} desc={m.hapticAudioDesc}>
				<label className="toggle-switch">
					<input
						type="checkbox"
						checked={mouseSoundEnabled}
						onChange={toggleMouseSound}
					/>
					<span className="slider"></span>
				</label>
			</SettingRow>

			{mouseSoundEnabled && (
				<>
					<SettingRow
						icon={Volume2}
						label={m.masterVolume}
						desc={m.masterVolumeDesc(mouseSoundVolume)}
					>
						<input
							type="range"
							min="10"
							max="100"
							step="5"
							value={mouseSoundVolume}
							onChange={(e) => {
								const v = parseInt(e.target.value, 10);
								setRadialSoundVolume(v);
								handleMouseSoundVolumeChange(v);
							}}
							className="settings-slider"
						/>
					</SettingRow>

					<SettingRow
						icon={Sparkles}
						label={m.wheelOpenVoice}
						desc={m.wheelOpenVoiceDesc}
					>
						<ZenithSelect
							className="settings-select"
							value={mouseOpenSound}
							onChange={(e) => {
								const val = e.target.value;
								handleMouseOpenSoundChange(val);
								if (isRadialSoundId(val)) playRadialSound(val);
							}}
						>
							<option value="off">{m.silentOff}</option>
							{RADIAL_SOUNDS.map((s) => (
								<option key={s.id} value={s.id}>
									{m.radialSounds[s.id as keyof typeof m.radialSounds] ?? s.name}
								</option>
							))}
						</ZenithSelect>
					</SettingRow>

					<SettingRow
						icon={Compass}
						label={m.sliceHoverVoice}
						desc={m.sliceHoverVoiceDesc}
					>
						<ZenithSelect
							className="settings-select"
							value={mouseHoverSound}
							onChange={(e) => {
								const val = e.target.value;
								handleMouseHoverSoundChange(val);
								if (isRadialSoundId(val)) playRadialSound(val);
							}}
						>
							<option value="off">{m.silentOff}</option>
							{RADIAL_SOUNDS.map((s) => (
								<option key={s.id} value={s.id}>
									{m.radialSounds[s.id as keyof typeof m.radialSounds] ?? s.name}
								</option>
							))}
						</ZenithSelect>
					</SettingRow>

					<div style={{ padding: "12px 14px" }}>
						<SoundTryWheel
							openSoundId={
								(isRadialSoundId(mouseOpenSound) ? mouseOpenSound : "off") as
									| RadialSoundId
									| "off"
							}
							hoverSoundId={
								(isRadialSoundId(mouseHoverSound) ? mouseHoverSound : "off") as
									| RadialSoundId
									| "off"
							}
							soundEnabled={mouseSoundEnabled}
							hoverColor={mouseHoverColor}
						/>
					</div>
				</>
			)}
		</div>
	);
}
