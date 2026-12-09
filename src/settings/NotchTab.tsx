import {
	PanelTop,
	Calendar,
	BellRing,
	ChevronDown,
	Music,
	Minimize2,
	LayoutList,
	Circle,
	CloudSun,
	Timer,
	Archive,
	X,
	Monitor,
	Moon,
	Volume2,
	Square,
	Sparkles,
	MapPin,
	Globe,
	Building2,
	Navigation,
	Compass,
	RotateCcw,
	Bell,
	BellOff,
	EyeOff,
	VolumeX,
	Check,
	Copy,
	Clock,
	Link2,
	Clipboard,
	Image,
	ShieldCheck,
	Trash2,
	Layers
} from "lucide-react";
import { useState, useRef, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useI18n } from "../i18n";
import { triggerTestAthan, stopTestAthan } from "../hooks/usePrayerTimes";
import {
	ATHAN_DEFAULT_SETTING_KEY,
	ATHAN_OVERRIDES_SETTING_KEY,
	ATHAN_SOUNDS,
	getAthanOverrides,
	getDefaultAthanSoundId,
	type AthanSoundId
} from "../utils/athanSounds";
import { PRAYER_KEYS, type PrayerKey } from "../utils/prayerSchedule";
import { PrayerIcon } from "../components/prayer/PrayerArt";
import { detectLocation } from "../utils/locationService";
import { SettingRow } from "./SettingRow";
import { SettingsSlider } from "./SettingsSlider";
import { ZenithSelect } from "../components/ZenithSelect";
import { StatusWidgetConfig } from "../components/StatusWidgetConfig";
import type { WidgetConfig } from "./types";
import type { DisplayInfo } from "../dockApps";
import { POPULAR_PRAYER_COUNTRIES, findCountry } from "../utils/prayerLocations";

interface NotchTabProps {
	notchEnabled: boolean;
	toggleNotch: () => void;
	notchFixedWings: boolean;
	toggleNotchFixedWings: () => void;
	notchWingActiveApp: boolean;
	toggleNotchWingActiveApp: () => void;
	notchWingWindowControls: boolean;
	toggleNotchWingWindowControls: () => void;
	notchWingStatus: boolean;
	toggleNotchWingStatus: () => void;
	notchMode: string;
	setNotchModeValue: (mode: string) => void;
	notchEdgeDelay: number;
	handleNotchEdgeDelayChange: (val: number) => void;
	notchWorkDelay: string;
	toggleNotchWorkNever: () => void;
	handleNotchWorkDelayChange: (ms: number) => void;
	notchPosition: "left" | "center" | "right";
	setNotchPositionValue: (pos: "left" | "center" | "right") => void;
	notchNavPosition: "integrated" | "right" | "left" | "off";
	handleNotchNavPositionChange: (pos: "integrated" | "right" | "left" | "off") => void;
	notchDisplay: string;
	setNotchDisplayValue: (val: string) => void;
	displays: DisplayInfo[];
	calendarEnabled: boolean;
	toggleCalendar: () => void;
	clipboardEnabled: boolean;
	toggleClipboardEnabled: () => void;
	clipboardMaxItems: string;
	handleClipboardMaxItemsChange: (val: string) => void;
	clipboardSaveImages: boolean;
	toggleClipboardSaveImages: () => void;
	clipboardIgnorePasswords: boolean;
	toggleClipboardIgnorePasswords: () => void;
	clipboardClearOnExit: boolean;
	toggleClipboardClearOnExit: () => void;
	notchRememberPanel: boolean;
	toggleNotchRememberPanel: () => void;
	notchDefaultPanel: "calendar" | "command-center" | "prayer" | "tasks" | "ai-chat";
	changeNotchDefaultPanel: (panel: "calendar" | "command-center" | "prayer" | "tasks" | "ai-chat") => void;
	tasksEnabled: boolean;
	aiChatEnabled: boolean;
	prayerEnabled: boolean;
	togglePrayer: () => void;
	prayerLocationMode: "auto" | "manual";
	setPrayerLocationModeValue: (val: "auto" | "manual") => void;
	prayerCity: string;
	setPrayerCityValue: (val: string) => void;
	prayerCountry: string;
	setPrayerCountryValue: (val: string) => void;
	prayerMethod: string;
	setPrayerMethodValue: (val: string) => void;
	prayerTimeOffset: string;
	setPrayerTimeOffsetValue: (val: string) => void;
	prayerAlertType: string;
	setPrayerAlertTypeValue: (val: string) => void;
	prayerPreAlert: boolean;
	togglePrayerPreAlert: () => void;
	setPrayerCoordsValue: (lat: string, lon: string, city?: string, country?: string) => void;
	timerSoundEnabled: boolean;
	toggleTimerSound: () => void;
	musicModeEnabled: boolean;
	toggleMusicMode: () => void;
	musicCompactNotch: boolean;
	toggleMusicCompactNotch: () => void;
	shelfPersist: boolean;
	toggleShelfPersist: () => void;
	mediaLayout: "classic" | "compact";
	toggleMediaLayout: (layout: "classic" | "compact") => void;
	mediaAmbienceEnabled: boolean;
	toggleAmbience: () => void;
	mediaCompactGlowEnabled: boolean;
	toggleCompactGlow: () => void;
	weatherEnabled: boolean;
	toggleWeather: () => void;
	tempUnitFahrenheit: boolean;
	toggleTempUnit: () => void;
	cityName: string;
	setCityName: (name: string) => void;
	citySearchResults: Array<{ name: string; country: string; latitude: number; longitude: number }>;
	showCityDropdown: boolean;
	setShowCityDropdown: (show: boolean) => void;
	selectCity: (city: {
		name: string;
		country: string;
		latitude: number;
		longitude: number;
	}) => void;
	handleCityClear: () => void;
	statusWidgets: WidgetConfig;
	handleWidgetsChange: (config: WidgetConfig) => void;
	notificationsEnabled: boolean;
	toggleNotifications: () => void;
	notificationsSilent: boolean;
	toggleNotificationsSilent: () => void;
	notificationsNotchEnabled: boolean;
	toggleNotificationsNotch: () => void;
	shareProvider: string;
	handleShareProviderChange: (val: string) => void;
	shareTempExpiry: string;
	handleShareTempExpiryChange: (val: string) => void;
	shareCustomUrl: string;
	handleShareCustomUrlChange: (val: string) => void;
	shareCustomField: string;
	handleShareCustomFieldChange: (val: string) => void;
	shareCustomHeaders: string;
	handleShareCustomHeadersChange: (val: string) => void;
	shareCustomJsonPath: string;
	handleShareCustomJsonPathChange: (val: string) => void;
	shareAutoCopy: boolean;
	toggleShareAutoCopy: () => void;
}

export function NotchTab({
	notchEnabled,
	toggleNotch,
	notchFixedWings,
	toggleNotchFixedWings,
	notchWingActiveApp,
	toggleNotchWingActiveApp,
	notchWingWindowControls,
	toggleNotchWingWindowControls,
	notchWingStatus,
	toggleNotchWingStatus,
	notchMode,
	setNotchModeValue,
	notchEdgeDelay,
	handleNotchEdgeDelayChange,
	notchWorkDelay,
	toggleNotchWorkNever,
	handleNotchWorkDelayChange,
	notchPosition,
	setNotchPositionValue,
	notchNavPosition,
	handleNotchNavPositionChange,
	notchDisplay,
	setNotchDisplayValue,
	displays,
	calendarEnabled,
	toggleCalendar,
	clipboardEnabled,
	toggleClipboardEnabled,
	clipboardMaxItems,
	handleClipboardMaxItemsChange,
	clipboardSaveImages,
	toggleClipboardSaveImages,
	clipboardIgnorePasswords,
	toggleClipboardIgnorePasswords,
	clipboardClearOnExit,
	toggleClipboardClearOnExit,
	notchRememberPanel,
	toggleNotchRememberPanel,
	notchDefaultPanel,
	changeNotchDefaultPanel,
	tasksEnabled,
	aiChatEnabled,
	prayerEnabled,
	togglePrayer,
	prayerLocationMode,
	setPrayerLocationModeValue,
	prayerCity,
	setPrayerCityValue,
	prayerCountry,
	setPrayerCountryValue,
	prayerMethod,
	setPrayerMethodValue,
	prayerTimeOffset,
	setPrayerTimeOffsetValue,
	prayerAlertType,
	setPrayerAlertTypeValue,
	prayerPreAlert,
	togglePrayerPreAlert,
	setPrayerCoordsValue,
	timerSoundEnabled,
	toggleTimerSound,
	musicModeEnabled,
	toggleMusicMode,
	musicCompactNotch,
	toggleMusicCompactNotch,
	shelfPersist,
	toggleShelfPersist,
	mediaLayout,
	toggleMediaLayout,
	mediaAmbienceEnabled,
	toggleAmbience,
	mediaCompactGlowEnabled,
	toggleCompactGlow,
	weatherEnabled,
	toggleWeather,
	tempUnitFahrenheit,
	toggleTempUnit,
	cityName,
	setCityName,
	citySearchResults,
	showCityDropdown,
	setShowCityDropdown,
	selectCity,
	handleCityClear,
	statusWidgets,
	handleWidgetsChange,
	notificationsEnabled,
	toggleNotifications,
	notificationsSilent,
	toggleNotificationsSilent,
	notificationsNotchEnabled,
	toggleNotificationsNotch,
	shareProvider,
	handleShareProviderChange,
	shareTempExpiry,
	handleShareTempExpiryChange,
	shareCustomUrl,
	handleShareCustomUrlChange,
	shareCustomField,
	handleShareCustomFieldChange,
	shareCustomHeaders,
	handleShareCustomHeadersChange,
	shareCustomJsonPath,
	handleShareCustomJsonPathChange,
	shareAutoCopy,
	toggleShareAutoCopy
}: NotchTabProps) {
	const { t, lang } = useI18n();
	const n = t.notch;
	const [testNotificationSent, setTestNotificationSent] = useState(false);
	const [clipboardCleared, setClipboardCleared] = useState(false);
	const [testingAthan, setTestingAthan] = useState(false);
	const [defaultAthanSound, setDefaultAthanSound] = useState<AthanSoundId>(getDefaultAthanSoundId);
	const [athanOverrides, setAthanOverrides] =
		useState<Partial<Record<PrayerKey, AthanSoundId>>>(getAthanOverrides);
	const [prayerSoundsExpanded, setPrayerSoundsExpanded] = useState(false);

	const handleDefaultAthanChange = (id: AthanSoundId) => {
		setDefaultAthanSound(id);
		localStorage.setItem(ATHAN_DEFAULT_SETTING_KEY, id);
		invoke("save_setting", { key: ATHAN_DEFAULT_SETTING_KEY, value: id }).catch(() => {});
	};

	const handlePrayerAthanOverride = (key: PrayerKey, val: string) => {
		const next: Partial<Record<PrayerKey, AthanSoundId>> = { ...athanOverrides };
		if (val) {
			next[key] = val as AthanSoundId;
		} else {
			delete next[key];
		}
		setAthanOverrides(next);
		const serialized = JSON.stringify(next);
		localStorage.setItem(ATHAN_OVERRIDES_SETTING_KEY, serialized);
		invoke("save_setting", { key: ATHAN_OVERRIDES_SETTING_KEY, value: serialized }).catch(() => {});
	};
	const testingAthanRef = useRef(false);
	testingAthanRef.current = testingAthan;

	useEffect(() => {
		let cancelled = false;
		let unlisten: (() => void) | undefined;
		listen<{ playing?: boolean }>("zenith-athan-state", (event) => {
			setTestingAthan(Boolean(event.payload?.playing));
		})
			.then((fn) => {
				if (cancelled) fn();
				else unlisten = fn;
			})
			.catch(() => {});

		return () => {
			cancelled = true;
			unlisten?.();
			if (testingAthanRef.current) {
				stopTestAthan();
			}
		};
	}, []);

	const [detectingGps, setDetectingGps] = useState(false);
	const [gpsStatusMsg, setGpsStatusMsg] = useState<string | null>(null);
	const [customCountryMode, setCustomCountryMode] = useState(() => {
		return Boolean(prayerCountry && !findCountry(prayerCountry));
	});
	const [customCityMode, setCustomCityMode] = useState(() => {
		const matched = findCountry(prayerCountry);
		return Boolean(
			prayerCity &&
				(!matched || !matched.cities.some((c) => c.name.toLowerCase() === prayerCity.toLowerCase()))
		);
	});

	const matchedCountry = findCountry(prayerCountry);

	const handleCountryChange = (countryName: string) => {
		if (countryName === "custom") {
			setCustomCountryMode(true);
			setCustomCityMode(true);
			return;
		}
		setCustomCountryMode(false);
		setPrayerCountryValue(countryName);
		const cObj = POPULAR_PRAYER_COUNTRIES.find((c) => c.country === countryName);
		if (cObj && cObj.cities.length > 0) {
			const currentCityValid = cObj.cities.some(
				(c) => c.name.toLowerCase() === prayerCity.toLowerCase()
			);
			if (!currentCityValid) {
				setPrayerCityValue(cObj.cities[0].name);
				setCustomCityMode(false);
			}
		} else {
			setPrayerCityValue("");
		}
	};

	const handleCityChange = (cityName: string) => {
		if (cityName === "custom") {
			setCustomCityMode(true);
			return;
		}
		setCustomCityMode(false);
		setPrayerCityValue(cityName);
	};

	const handleDetectDeviceLocation = async () => {
		setDetectingGps(true);
		setGpsStatusMsg(null);

		try {
			const detected = await detectLocation({ allowGps: true, forceRefresh: true });
			if (detected) {
				const city = detected.city || "";
				const country = detected.country || "";
				setPrayerCoordsValue(String(detected.latitude), String(detected.longitude), city, country);
				setGpsStatusMsg(n.locationAcquired(detected.label));
			} else {
				setGpsStatusMsg(n.locationFailed);
			}
		} catch {
			setGpsStatusMsg(n.locationError);
		} finally {
			setDetectingGps(false);
		}
	};

	const handleToggleTestAthan = () => {
		if (testingAthan) {
			stopTestAthan();
			setTestingAthan(false);
		} else {
			triggerTestAthan("Asr");
			setTestingAthan(true);
		}
	};

	const handleTestNotification = () => {
		invoke("trigger_test_windows_notification", {}).catch(() => {});
		setTestNotificationSent(true);
		setTimeout(() => setTestNotificationSent(false), 3000);
	};
	return (
		<>
			<div className="setting-group-label">{n.notchGroup}</div>
			<div className="setting-group">
				<SettingRow icon={PanelTop} label={n.enableNotch} desc={n.enableNotchDesc}>
					<label className="toggle-switch">
						<input type="checkbox" checked={notchEnabled} onChange={toggleNotch} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				{notchEnabled && (
					<>
						<SettingRow
							icon={Monitor}
					label={n.display}
					desc={displays.length > 1 ? n.displayMultiDesc : n.displaySingleDesc}
				>
					<ZenithSelect
						className="settings-select"
						value={displays.length <= 1 ? "primary" : notchDisplay}
						disabled={displays.length <= 1}
						onChange={(e) => setNotchDisplayValue(e.target.value)}
					>
						<option value="primary">{n.primaryDisplay}</option>
						<option value="all">{n.allDisplays}</option>
						{displays.length > 1 &&
							displays.map((disp) => (
								<option key={disp.id} value={disp.id}>
									{disp.name.includes(`${disp.width}x${disp.height}`)
										? disp.name
										: `${disp.name} (${disp.width}x${disp.height})`}
								</option>
							))}
					</ZenithSelect>
				</SettingRow>

				<SettingRow icon={PanelTop} label={n.notchBehavior} desc={n.notchBehaviorDesc}>
					<ZenithSelect
						className="settings-select"
						value={notchMode}
						onChange={(e) => setNotchModeValue(e.target.value)}
					>
						<option value="fixed">{n.modeFixed}</option>
						<option value="smart">{n.modeSmart}</option>
						<option value="work">{n.modeWork}</option>
						<option value="peek">{n.modePeek}</option>
					</ZenithSelect>
				</SettingRow>

				{notchMode === "fixed" && (
					<>
						<SettingRow icon={Layers} label={n.fixedWings} desc={n.fixedWingsDesc}>
							<label className="toggle-switch">
								<input
									type="checkbox"
									checked={notchFixedWings}
									onChange={toggleNotchFixedWings}
								/>
								<span className="slider"></span>
							</label>
						</SettingRow>

						{notchFixedWings && (
							<>
								<SettingRow icon={Monitor} label={n.wingActiveApp} desc={n.wingActiveAppDesc}>
									<label className="toggle-switch">
										<input
											type="checkbox"
											checked={notchWingActiveApp}
											onChange={toggleNotchWingActiveApp}
										/>
										<span className="slider"></span>
									</label>
								</SettingRow>

								{notchWingActiveApp && (
									<SettingRow
										icon={Square}
										label={n.wingWindowControls}
										desc={n.wingWindowControlsDesc}
									>
										<label className="toggle-switch">
											<input
												type="checkbox"
												checked={notchWingWindowControls}
												onChange={toggleNotchWingWindowControls}
											/>
											<span className="slider"></span>
										</label>
									</SettingRow>
								)}

								<SettingRow icon={Sparkles} label={n.wingStatus} desc={n.wingStatusDesc}>
									<label className="toggle-switch">
										<input
											type="checkbox"
											checked={notchWingStatus}
											onChange={toggleNotchWingStatus}
										/>
										<span className="slider"></span>
									</label>
								</SettingRow>
							</>
						)}
					</>
				)}

				{(notchMode === "smart" || notchMode === "peek") && (
					<SettingRow
						icon={Timer}
						label={n.peekDelay}
						desc={notchEdgeDelay === 0 ? n.peekDelayInstant : n.peekDelayMs(notchEdgeDelay)}
					>
						<SettingsSlider
							min={0}
							max={800}
							step={50}
							value={notchEdgeDelay}
							onChange={handleNotchEdgeDelayChange}
							formatValue={(v) => `${Math.round(v)}ms`}
							ariaLabel={n.peekDelay}
						/>
					</SettingRow>
				)}

				{notchMode === "work" && (
					<>
						<div
							style={{
								margin: "4px 0 16px",
								padding: "12px 16px",
								background: "rgba(255, 255, 255, 0.05)",
								border: "1px solid rgba(255, 255, 255, 0.08)",
								borderRadius: "8px",
								fontSize: "13px",
								lineHeight: "1.6",
								color: "var(--text-secondary, #a1a1aa)"
							}}
						>
							{n.workModeNote}
						</div>

						<SettingRow
							icon={EyeOff}
							label={n.workNeverReveal}
							desc={n.workNeverRevealDesc}
						>
							<label className="toggle-switch">
								<input
									type="checkbox"
									checked={notchWorkDelay === "never"}
									onChange={toggleNotchWorkNever}
								/>
								<span className="slider"></span>
							</label>
						</SettingRow>

						{notchWorkDelay !== "never" && (() => {
							const parsed = parseInt(notchWorkDelay, 10);
							const numericWorkDelay = Number.isFinite(parsed)
								? Math.min(5000, Math.max(0, parsed))
								: 0;
							const secText =
								numericWorkDelay % 1000 === 0
									? String(numericWorkDelay / 1000)
									: (numericWorkDelay / 1000).toFixed(1);
							return (
								<SettingRow
									icon={Timer}
									label={n.workDelay}
									desc={numericWorkDelay === 0 ? n.workDelayInstant : n.workDelaySec(secText)}
								>
									<SettingsSlider
										min={0}
										max={5000}
										step={500}
										value={numericWorkDelay}
										onChange={handleNotchWorkDelayChange}
										formatValue={(v) => `${v % 1000 === 0 ? v / 1000 : (v / 1000).toFixed(1)}s`}
										ariaLabel={n.workDelay}
									/>
								</SettingRow>
							);
						})()}
					</>
				)}

				<SettingRow icon={PanelTop} label={n.notchPosition} desc={n.notchPositionDesc}>
					<ZenithSelect
						className="settings-select"
						value={notchPosition}
						onChange={(e) =>
							setNotchPositionValue(e.target.value as "left" | "center" | "right")
						}
					>
						<option value="center">{n.positionCenter}</option>
						<option value="left">{n.positionLeft}</option>
						<option value="right">{n.positionRight}</option>
					</ZenithSelect>
				</SettingRow>

				<SettingRow icon={PanelTop} label={n.navBarPosition} desc={n.navBarPositionDesc}>
					<ZenithSelect
						className="settings-select"
						value={notchNavPosition}
						onChange={(e) =>
							handleNotchNavPositionChange(
								e.target.value as "integrated" | "right" | "left" | "off"
							)
						}
					>
						<option value="integrated">{n.navIntegrated}</option>
						<option value="right">{n.navRight}</option>
						<option value="left">{n.navLeft}</option>
						<option value="off">{n.navOff}</option>
					</ZenithSelect>
				</SettingRow>

				<SettingRow
					icon={PanelTop}
					label={n.rememberLastPanel}
					desc={n.rememberLastPanelDesc}
				>
					<label className="toggle-switch">
						<input type="checkbox" checked={notchRememberPanel} onChange={toggleNotchRememberPanel} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				{!notchRememberPanel && (
					<SettingRow icon={PanelTop} label={n.defaultPanel} desc={n.defaultPanelDesc}>
						<ZenithSelect
							className="settings-select"
							value={notchDefaultPanel}
							onChange={(e) =>
								changeNotchDefaultPanel(
									e.target.value as "calendar" | "command-center" | "prayer" | "tasks" | "ai-chat"
								)
							}
						>
							<option value="calendar" disabled={!calendarEnabled}>{n.panelCalendar}</option>
							<option value="command-center">{n.panelCommandCenter}</option>
							<option value="prayer" disabled={!prayerEnabled}>{n.panelPrayer}</option>
							<option value="tasks" disabled={!tasksEnabled}>{n.panelTasks}</option>
							<option value="ai-chat" disabled={!aiChatEnabled}>{n.panelAiChat}</option>
						</ZenithSelect>
					</SettingRow>
				)}

				<SettingRow icon={Calendar} label={n.calendarTimer} desc={n.calendarTimerDesc}>
					<label className="toggle-switch">
						<input type="checkbox" checked={calendarEnabled} onChange={toggleCalendar} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				{calendarEnabled && (
					<SettingRow
						icon={BellRing}
						label={n.timerSound}
						desc={n.timerSoundDesc}
					>
						<label className="toggle-switch">
							<input type="checkbox" checked={timerSoundEnabled} onChange={toggleTimerSound} />
							<span className="slider"></span>
						</label>
					</SettingRow>
				)}

				<SettingRow icon={Music} label={n.musicMode} desc={n.musicModeDesc}>
					<label className="toggle-switch">
						<input type="checkbox" checked={musicModeEnabled} onChange={toggleMusicMode} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				{musicModeEnabled && (
					<>
						<SettingRow
							icon={Minimize2}
							label={n.compactMode}
							desc={n.compactModeDesc}
						>
							<label className="toggle-switch">
								<input
									type="checkbox"
									checked={musicCompactNotch}
									onChange={toggleMusicCompactNotch}
								/>
								<span className="slider"></span>
							</label>
						</SettingRow>

						<SettingRow icon={LayoutList} label={n.mediaLayout} desc={n.mediaLayoutDesc}>
							<div className="unit-toggle-minimal wide">
								<span
									className={mediaLayout === "classic" ? "active" : ""}
									onClick={() => toggleMediaLayout("classic")}
								>
									{n.layoutClassic}
								</span>
								<span
									className={mediaLayout === "compact" ? "active" : ""}
									onClick={() => toggleMediaLayout("compact")}
								>
									{n.layoutCompact}
								</span>
							</div>
						</SettingRow>

						<SettingRow
							icon={Sparkles}
							label={n.ambientGlow}
							desc={n.ambientGlowDesc}
						>
							<label className="toggle-switch">
								<input type="checkbox" checked={mediaAmbienceEnabled} onChange={toggleAmbience} />
								<span className="slider"></span>
							</label>
						</SettingRow>

						<SettingRow
							icon={Circle}
							label={n.compactGlow}
							desc={n.compactGlowDesc}
							divider={false}
						>
							<label className="toggle-switch">
								<input
									type="checkbox"
									checked={mediaCompactGlowEnabled}
									onChange={toggleCompactGlow}
								/>
								<span className="slider"></span>
							</label>
						</SettingRow>
					</>
				)}
					</>
				)}
			</div>

			{notchEnabled && (
				<>
					<div className="setting-group-label">{n.notificationsGroup}</div>
			<div className="setting-group">
				<SettingRow
					icon={notificationsEnabled ? Bell : BellOff}
					label={n.enableNotifications}
					desc={n.enableNotificationsDesc}
				>
					<label className="toggle-switch">
						<input
							type="checkbox"
							checked={notificationsEnabled}
							onChange={toggleNotifications}
						/>
						<span className="slider"></span>
					</label>
				</SettingRow>

				<SettingRow
					icon={VolumeX}
					label={n.silentMode}
					desc={n.silentModeDesc}
				>
					<label className="toggle-switch">
						<input
							type="checkbox"
							disabled={!notificationsEnabled}
							checked={notificationsSilent}
							onChange={toggleNotificationsSilent}
						/>
						<span className="slider"></span>
					</label>
				</SettingRow>

				<SettingRow
					icon={PanelTop}
					label={n.showInNotch}
					desc={notificationsNotchEnabled ? n.showInNotchOnDesc : n.showInNotchOffDesc}
				>
					<label className="toggle-switch">
						<input
							type="checkbox"
							disabled={!notificationsEnabled}
							checked={notificationsNotchEnabled}
							onChange={toggleNotificationsNotch}
						/>
						<span className="slider"></span>
					</label>
				</SettingRow>

				<SettingRow
					icon={testNotificationSent ? Check : BellRing}
					label={n.testNotification}
					desc={
						testNotificationSent
							? n.testNotificationSentDesc
							: notificationsNotchEnabled
							? n.testNotificationNotchDesc
							: n.testNotificationWinDesc
					}
					action
					divider={false}
					onClick={handleTestNotification}
				>
					<button
						type="button"
						className="settings-btn-detect"
						onClick={(e) => {
							e.stopPropagation();
							handleTestNotification();
						}}
						style={{
							padding: "5px 12px",
							background: testNotificationSent ? "rgba(16, 185, 129, 0.2)" : "rgba(255, 255, 255, 0.08)",
							borderColor: testNotificationSent ? "rgba(16, 185, 129, 0.4)" : "rgba(255, 255, 255, 0.15)",
							color: testNotificationSent ? "#34d399" : "#ffffff",
							borderRadius: 6,
							fontSize: 11,
							fontWeight: 500,
							display: "flex",
							alignItems: "center",
							gap: 6,
							transition: "all 0.2s ease"
						}}
					>
						{testNotificationSent ? (
							<>
								<Check size={12} strokeWidth={2.5} />
								<span>{n.sent}</span>
							</>
						) : (
							<>
								<Bell size={12} strokeWidth={2} />
								<span>{n.testNotification}</span>
							</>
						)}
					</button>
				</SettingRow>
			</div>

			<div className="setting-group-label">{n.shelfGroup}</div>
			<div className="setting-group">
				<SettingRow
					icon={Archive}
					label={n.keepItems}
					desc={n.keepItemsDesc}
					divider={false}
				>
					<label className="toggle-switch">
						<input type="checkbox" checked={shelfPersist} onChange={toggleShelfPersist} />
						<span className="slider"></span>
					</label>
				</SettingRow>
			</div>

			<div className="setting-group-label">{n.prayerGroup}</div>
			<div className="setting-group">
				<SettingRow
					icon={Moon}
					label={n.prayerEnable}
					desc={n.prayerEnableDesc}
				>
					<label className="toggle-switch">
						<input type="checkbox" checked={prayerEnabled} onChange={togglePrayer} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				{prayerEnabled && (
					<>
						{/* Location Mode: Auto vs Manual */}
						<SettingRow
							icon={MapPin}
							label={n.locationMode}
							desc={
								prayerLocationMode === "auto"
									? n.locationModeAutoDesc
									: n.locationModeManualDesc
							}
						>
							<ZenithSelect
								className="settings-select"
								value={prayerLocationMode}
								onChange={(e) =>
									setPrayerLocationModeValue(e.target.value as "auto" | "manual")
								}
							>
								<option value="auto">{n.locationAutoOpt}</option>
								<option value="manual">{n.locationManualOpt}</option>
							</ZenithSelect>
						</SettingRow>

						{/* AUTO MODE: GPS detect button and status (City/Country completely hidden) */}
						{prayerLocationMode === "auto" && (
							<SettingRow
								icon={Navigation}
								label={n.deviceLocation}
								desc={gpsStatusMsg ? gpsStatusMsg : n.deviceLocationDefaultDesc}
							>
								<button
									type="button"
									className="settings-btn-detect"
									onClick={handleDetectDeviceLocation}
									disabled={detectingGps}
									title={n.detectLocationTitle}
								>
									<RotateCcw size={11} className={detectingGps ? "animate-spin" : ""} />
									<span>{detectingGps ? n.detecting : n.autoDetectBtn}</span>
								</button>
							</SettingRow>
						)}

						{/* MANUAL MODE: Country first, then dependent City dropdown */}
						{prayerLocationMode === "manual" && (
							<>
								<SettingRow
									icon={Globe}
									label={n.country}
									desc={customCountryMode ? n.countryCustomDesc : n.countryListDesc}
								>
									{customCountryMode ? (
										<div style={{ display: "flex", alignItems: "center", gap: "6px" }}>
											<input
												type="text"
												className="settings-text-input"
												placeholder={n.countryPlaceholder}
												value={prayerCountry}
												onChange={(e) => setPrayerCountryValue(e.target.value)}
												style={{ width: "135px" }}
											/>
											<button
												type="button"
												className="settings-btn-detect"
												onClick={() => {
													setCustomCountryMode(false);
													if (POPULAR_PRAYER_COUNTRIES.length > 0) {
														handleCountryChange(POPULAR_PRAYER_COUNTRIES[0].country);
													}
												}}
												style={{ padding: "4px 8px" }}
											>
												{t.common.list}
											</button>
										</div>
									) : (
										<ZenithSelect
											className="settings-select"
											value={matchedCountry ? matchedCountry.country : ""}
											onChange={(e) => handleCountryChange(e.target.value)}
											style={{ maxWidth: "190px" }}
										>
											<option value="" disabled>
												{n.selectCountry}
											</option>
											{POPULAR_PRAYER_COUNTRIES.map((c) => (
												<option key={c.country} value={c.country}>
													{lang === "ar" ? `${c.countryAr} (${c.country})` : `${c.country} (${c.countryAr})`}
												</option>
											))}
											<option value="custom">{n.otherCustomCountry}</option>
										</ZenithSelect>
									)}
								</SettingRow>

								<SettingRow
									icon={Building2}
									label={n.city}
									desc={
										!prayerCountry && !customCountryMode
											? n.cityChooseCountryFirst
											: customCityMode
												? n.cityCustomDesc
												: n.citySelectInCountry(
														lang === "ar" && matchedCountry
															? matchedCountry.countryAr
															: prayerCountry
													)
									}
								>
									{customCityMode || customCountryMode ? (
										<div style={{ display: "flex", alignItems: "center", gap: "6px" }}>
											<input
												type="text"
												className="settings-text-input"
												placeholder={n.cityPlaceholder}
												value={prayerCity}
												onChange={(e) => setPrayerCityValue(e.target.value)}
												style={{ width: "135px" }}
											/>
											{!customCountryMode && matchedCountry && (
												<button
													type="button"
													className="settings-btn-detect"
													onClick={() => {
														setCustomCityMode(false);
														if (matchedCountry.cities.length > 0) {
															setPrayerCityValue(matchedCountry.cities[0].name);
														}
													}}
													style={{ padding: "4px 8px" }}
												>
													{t.common.list}
												</button>
											)}
										</div>
									) : (
										<ZenithSelect
											className="settings-select"
											value={prayerCity}
											onChange={(e) => handleCityChange(e.target.value)}
											disabled={!matchedCountry || matchedCountry.cities.length === 0}
											style={{ maxWidth: "190px" }}
										>
											<option value="" disabled>
												{matchedCountry ? n.selectCity : n.selectCountryFirst}
											</option>
											{matchedCountry?.cities.map((city) => (
												<option key={city.name} value={city.name}>
													{lang === "ar" ? `${city.nameAr} (${city.name})` : `${city.name} (${city.nameAr})`}
												</option>
											))}
											<option value="custom">{n.otherCity}</option>
										</ZenithSelect>
									)}
								</SettingRow>
							</>
						)}

						{/* Calculation Method */}
						<SettingRow
							icon={Compass}
							label={n.calcMethod}
							desc={n.calcMethodDesc}
						>
							<ZenithSelect
								className="settings-select"
								value={prayerMethod}
								onChange={(e) => setPrayerMethodValue(e.target.value)}
								style={{ maxWidth: "190px" }}
							>
								<option value="4">{n.calcMethods["4"]}</option>
								<option value="5">{n.calcMethods["5"]}</option>
								<option value="3">{n.calcMethods["3"]}</option>
								<option value="2">{n.calcMethods["2"]}</option>
								<option value="1">{n.calcMethods["1"]}</option>
								<option value="13">{n.calcMethods["13"]}</option>
								<option value="8">{n.calcMethods["8"]}</option>
								<option value="9">{n.calcMethods["9"]}</option>
								<option value="10">{n.calcMethods["10"]}</option>
							</ZenithSelect>
						</SettingRow>

						{/* Time Offset */}
						<SettingRow
							icon={Timer}
							label={n.timeOffset}
							desc={n.timeOffsetDesc}
						>
							<ZenithSelect
								className="settings-select"
								value={prayerTimeOffset}
								onChange={(e) => setPrayerTimeOffsetValue(e.target.value)}
							>
								<option value="-120">{n.offsetNeg2}</option>
								<option value="-60">{n.offsetNeg1}</option>
								<option value="0">{n.offsetZero}</option>
								<option value="60">{n.offsetPos1}</option>
								<option value="120">{n.offsetPos2}</option>
							</ZenithSelect>
						</SettingRow>

						{/* Athan Alert */}
						<SettingRow
							icon={Volume2}
							label={n.athanAlert}
							desc={n.athanAlertDesc}
						>
							<ZenithSelect
								className="settings-select"
								value={prayerAlertType}
								onChange={(e) => setPrayerAlertTypeValue(e.target.value)}
							>
								<option value="sound_notification">{n.alertSoundNotification}</option>
								<option value="notification_only">{n.alertNotificationOnly}</option>
								<option value="off">{n.alertOff}</option>
							</ZenithSelect>
						</SettingRow>

						{/* Default Athan Sound */}
						<SettingRow
							icon={Volume2}
							label={lang === "ar" ? "صوت الأذان الافتراضي" : "Default Athan Sound"}
							desc={
								lang === "ar"
									? "الصوت العام المستخدم لجميع الصلوات تلقائياً"
									: "General reciter used for all prayers by default"
							}
						>
							<ZenithSelect
								className="settings-select"
								value={defaultAthanSound}
								onChange={(e) => handleDefaultAthanChange(e.target.value as AthanSoundId)}
							>
								{ATHAN_SOUNDS.map((opt) => (
									<option key={opt.id} value={opt.id}>
										{lang === "ar" ? opt.labelAr : opt.labelEn}
									</option>
								))}
							</ZenithSelect>
						</SettingRow>

						{/* Per-Prayer Athan Overrides (Collapsible) */}
						<SettingRow
							icon={Volume2}
							label={lang === "ar" ? "تخصيص صوت لكل صلاة" : "Customize per prayer"}
							desc={
								lang === "ar"
									? "اضغط لاختيار قارئ مختلف لصلاة محددة"
									: "Expand to assign a custom reciter per prayer"
							}
							action
							onClick={() => setPrayerSoundsExpanded((v) => !v)}
						>
							<div style={{ display: "inline-flex", alignItems: "center", gap: 6, color: "var(--text-secondary)", fontSize: 12 }}>
								<span>
									{Object.keys(athanOverrides).length > 0
										? lang === "ar"
											? `${Object.keys(athanOverrides).length} مخصّص`
											: `${Object.keys(athanOverrides).length} custom`
										: lang === "ar"
											? "الكل تلقائي"
											: "All Auto"}
								</span>
								<ChevronDown
									size={14}
									style={{
										transform: prayerSoundsExpanded ? "rotate(180deg)" : "rotate(0deg)",
										transition: "transform 160ms ease"
									}}
								/>
							</div>
						</SettingRow>

						{prayerSoundsExpanded && (
							<div
								style={{
									marginTop: 6,
									marginBottom: 10,
									marginInlineStart: 44,
									marginInlineEnd: 14,
									padding: "4px 12px",
									borderRadius: 10,
									background: "rgba(255, 255, 255, 0.035)",
									border: "1px solid var(--border-subtle)",
									display: "flex",
									flexDirection: "column"
								}}
							>
								{PRAYER_KEYS.map((key, idx) => (
									<div
										key={key}
										style={{
											display: "flex",
											alignItems: "center",
											justifyContent: "space-between",
											gap: 12,
											padding: "7px 2px",
											borderBottom:
												idx < PRAYER_KEYS.length - 1
													? "1px solid var(--border-subtle)"
													: "none"
										}}
									>
										<span
											style={{
												display: "inline-flex",
												alignItems: "center",
												gap: 8,
												fontSize: 12.5,
												fontWeight: 600,
												color: "var(--text-primary)"
											}}
										>
											<PrayerIcon prayer={key} size={14} />
											<span>{t.prayer.names[key]}</span>
										</span>
										<ZenithSelect
											className="settings-select"
											value={athanOverrides[key] ?? ""}
											onChange={(e) => handlePrayerAthanOverride(key, e.target.value)}
										>
											<option value="">
												{lang === "ar" ? "تلقائي (الافتراضي)" : "Auto (Default)"}
											</option>
											{ATHAN_SOUNDS.map((opt) => (
												<option key={opt.id} value={opt.id}>
													{lang === "ar" ? opt.labelAr : opt.labelEn}
												</option>
											))}
										</ZenithSelect>
									</div>
								))}
							</div>
						)}

						{/* 15-Minute Pre-Alert */}
						<SettingRow
							icon={BellRing}
							label={n.preAlert}
							desc={n.preAlertDesc}
						>
							<label className="toggle-switch">
								<input
									type="checkbox"
									checked={prayerPreAlert}
									onChange={togglePrayerPreAlert}
								/>
								<span className="slider"></span>
							</label>
						</SettingRow>

						{/* Test Athan Audio */}
						<SettingRow
							icon={Volume2}
							label={n.testAthan}
							desc={n.testAthanDesc}
							action
							divider={false}
							onClick={handleToggleTestAthan}
						>
							<button
								type="button"
								className="settings-btn-detect"
								onClick={(e) => {
									e.stopPropagation();
									handleToggleTestAthan();
								}}
								style={{
									padding: "5px 12px",
									background: testingAthan ? "#ef4444" : undefined,
									color: "#fff"
								}}
							>
								{testingAthan ? (
									<>
										<Square size={10} fill="currentColor" />
										<span>{n.stopPreview}</span>
									</>
								) : (
									<>
										<Volume2 size={12} />
										<span>{n.playAudio}</span>
									</>
								)}
							</button>
						</SettingRow>
					</>
				)}
			</div>

			<div className="setting-group-label">{n.weatherGroup}</div>
			<div className="setting-group">
				<SettingRow
					icon={CloudSun}
					label={n.weatherStatus}
					desc={cityName || n.weatherAutoDetect}
				>
					<div className="weather-controls">
						<div className="unit-toggle-minimal" onClick={toggleTempUnit}>
							<span className={!tempUnitFahrenheit ? "active" : ""}>C</span>
							<span className={tempUnitFahrenheit ? "active" : ""}>F</span>
						</div>
						<label className="toggle-switch">
							<input type="checkbox" checked={weatherEnabled} onChange={toggleWeather} />
							<span className="slider"></span>
						</label>
					</div>
				</SettingRow>

				{weatherEnabled && (
					<div className="manual-city-input">
						<div className="city-input-row">
							<input
								type="text"
								placeholder={n.searchCityPlaceholder}
								value={cityName}
								onChange={(e) => setCityName(e.target.value)}
								onFocus={() => citySearchResults.length > 0 && setShowCityDropdown(true)}
								onKeyDown={(e) => {
									if (e.key === "Enter" && citySearchResults.length > 0) {
										e.preventDefault();
										selectCity(citySearchResults[0]);
									}
									if (e.key === "Escape") {
										setShowCityDropdown(false);
									}
								}}
								onBlur={() => setTimeout(() => setShowCityDropdown(false), 150)}
							/>
							{cityName && (
								<button
									className="city-clear-btn"
									onMouseDown={(e) => {
										e.preventDefault();
										handleCityClear();
									}}
									title={n.clearCityTitle}
								>
									<X size={10} strokeWidth={2.5} />
								</button>
							)}
						</div>
						{showCityDropdown && citySearchResults.length > 0 && (
							<div className="city-dropdown">
								{citySearchResults.map((city) => (
									<button
										key={`${city.name}-${city.latitude}`}
										className="city-dropdown-item"
										onMouseDown={(e) => {
											e.preventDefault();
											selectCity(city);
										}}
									>
										<span className="city-dropdown-name">{city.name}</span>
										<span className="city-dropdown-country">{city.country}</span>
									</button>
								))}
							</div>
						)}
					</div>
				)}
			</div>

			<div className="setting-group-label">{n.clipboardGroup}</div>
			<div className="setting-group">
				<SettingRow
					icon={Clipboard}
					label={n.clipboardHistory}
					desc={n.clipboardHistoryDesc}
					divider={clipboardEnabled}
				>
					<label className="toggle-switch">
						<input type="checkbox" checked={clipboardEnabled} onChange={toggleClipboardEnabled} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				{clipboardEnabled && (
					<>
						<SettingRow
							icon={Layers}
							label={n.clipboardMaxItems}
							desc={n.clipboardMaxItemsDesc}
						>
							<ZenithSelect
								value={clipboardMaxItems}
								onChange={(e) => handleClipboardMaxItemsChange(e.target.value)}
							>
								<option value="20">20</option>
								<option value="40">40</option>
								<option value="80">80</option>
								<option value="100">100</option>
							</ZenithSelect>
						</SettingRow>

						<SettingRow
							icon={Image}
							label={n.clipboardSaveImages}
							desc={n.clipboardSaveImagesDesc}
						>
							<label className="toggle-switch">
								<input
									type="checkbox"
									checked={clipboardSaveImages}
									onChange={toggleClipboardSaveImages}
								/>
								<span className="slider"></span>
							</label>
						</SettingRow>

						<SettingRow
							icon={ShieldCheck}
							label={n.clipboardIgnorePasswords}
							desc={n.clipboardIgnorePasswordsDesc}
						>
							<label className="toggle-switch">
								<input
									type="checkbox"
									checked={clipboardIgnorePasswords}
									onChange={toggleClipboardIgnorePasswords}
								/>
								<span className="slider"></span>
							</label>
						</SettingRow>

						<SettingRow
							icon={Clock}
							label={n.clipboardClearOnExit}
							desc={n.clipboardClearOnExitDesc}
						>
							<label className="toggle-switch">
								<input
									type="checkbox"
									checked={clipboardClearOnExit}
									onChange={toggleClipboardClearOnExit}
								/>
								<span className="slider"></span>
							</label>
						</SettingRow>

						<SettingRow
							icon={Trash2}
							label={n.clipboardClearNow}
							desc={n.clipboardClearNowDesc}
							action
							divider={false}
						>
							<button
								type="button"
								className="settings-btn-detect"
								onClick={() => {
									void invoke("clipboard_clear_history").then(() => {
										setClipboardCleared(true);
										window.setTimeout(() => setClipboardCleared(false), 1800);
									});
								}}
							>
								{clipboardCleared ? <Check size={13} /> : <Trash2 size={13} />}
								<span>{clipboardCleared ? n.clipboardCleared : n.clipboardClearNowBtn}</span>
							</button>
						</SettingRow>
					</>
				)}
			</div>

			<div className="setting-group-label">{n.onlineShareGroup}</div>
			<div className="setting-group">
				<SettingRow
					icon={Globe}
					label={n.onlineShareProvider}
					desc={
						shareProvider === "tunnel"
							? n.onlineShareTunnelDesc
							: shareProvider === "temp"
								? n.onlineShareTempDesc
								: n.onlineShareCustomDesc
					}
				>
					<ZenithSelect
						value={shareProvider}
						onChange={(e) => handleShareProviderChange(e.target.value)}
					>
						<option value="tunnel">{n.onlineShareProviderTunnel}</option>
						<option value="temp">{n.onlineShareProviderTemp}</option>
						<option value="custom">{n.onlineShareProviderCustom}</option>
					</ZenithSelect>
				</SettingRow>

				<SettingRow
					icon={Copy}
					label={n.onlineShareAutoCopy}
					desc={n.onlineShareAutoCopyDesc}
					divider={shareProvider !== "tunnel"}
				>
					<label className="toggle-switch">
						<input type="checkbox" checked={shareAutoCopy} onChange={toggleShareAutoCopy} />
						<span className="slider"></span>
					</label>
				</SettingRow>

				{shareProvider === "temp" && (
					<SettingRow
						icon={Clock}
						label={n.onlineShareTempExpiry}
						desc={n.onlineShareTempExpiryDesc}
						divider={false}
					>
						<ZenithSelect
							value={shareTempExpiry}
							onChange={(e) => handleShareTempExpiryChange(e.target.value)}
						>
							<option value="1h">1h</option>
							<option value="12h">12h</option>
							<option value="24h">24h</option>
							<option value="72h">72h</option>
						</ZenithSelect>
					</SettingRow>
				)}

				{shareProvider === "custom" && (
					<div className="manual-city-input" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
						<div className="city-input-row">
							<Link2 size={12} style={{ opacity: 0.6, flexShrink: 0 }} />
							<input
								type="text"
								placeholder={n.onlineShareCustomUrlPlaceholder}
								value={shareCustomUrl}
								onChange={(e) => handleShareCustomUrlChange(e.target.value)}
							/>
						</div>
						<div style={{ display: "flex", gap: 8 }}>
							<div className="city-input-row" style={{ flex: 1 }}>
								<input
									type="text"
									placeholder={n.onlineShareCustomFieldPlaceholder}
									value={shareCustomField}
									onChange={(e) => handleShareCustomFieldChange(e.target.value)}
								/>
							</div>
							<div className="city-input-row" style={{ flex: 1 }}>
								<input
									type="text"
									placeholder={n.onlineShareCustomJsonPathPlaceholder}
									value={shareCustomJsonPath}
									onChange={(e) => handleShareCustomJsonPathChange(e.target.value)}
								/>
							</div>
						</div>
						<div className="city-input-row">
							<input
								type="text"
								placeholder={n.onlineShareCustomHeadersPlaceholder}
								value={shareCustomHeaders}
								onChange={(e) => handleShareCustomHeadersChange(e.target.value)}
							/>
						</div>
					</div>
				)}
			</div>

			<div className="setting-group-label">{n.widgetsGroup}</div>
			<div className="setting-group">
				<StatusWidgetConfig value={statusWidgets} onChange={handleWidgetsChange} />
			</div>
				</>
			)}
		</>
	);
}
