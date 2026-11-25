import { motion } from "framer-motion";
import { useI18n } from "../../i18n";

export interface UpdateSplashProps {
	status: string;
	progress: number;
}

export function UpdateSplash({ status, progress }: UpdateSplashProps) {
	const { t, dir } = useI18n();

	return (
		<motion.div
			className="update-splash"
			dir={dir}
			initial={{ opacity: 0 }}
			animate={{ opacity: 1 }}
			exit={{ opacity: 0 }}
			transition={{ duration: 0.25 }}
		>
			<div className="update-splash-card">
				<img
					src="/zenith-white-no-bg-nosmile.svg"
					className="update-splash-logo"
					alt="Zenith"
					draggable={false}
				/>
				<p className="update-splash-text">
					{status === "checking" && t.overlayUi.checkingUpdates}
					{status === "downloading" && t.overlayUi.downloadingUpdate(progress)}
					{status === "installing" && t.overlayUi.installingUpdate}
				</p>
				{status === "downloading" && (
					<div className="update-progress-bar">
						<div className="update-progress-fill" style={{ width: `${progress}%` }} />
					</div>
				)}
			</div>
		</motion.div>
	);
}
