import { motion } from "framer-motion";

export interface SplashScreenProps {
	onComplete: () => void;
}

export function SplashScreen({ onComplete }: SplashScreenProps) {
	return (
		<motion.div
			className="splash-screen"
			initial={{ opacity: 1 }}
			exit={{ opacity: 0 }}
			transition={{ duration: 0.3 }}
		>
			<motion.img
				src="/zenith-white-no-bg-nosmile.svg"
				className="splash-logo"
				draggable={false}
				initial={{ scale: 0, opacity: 0, rotate: 0 }}
				animate={{
					scale: [0, 1.1, 1, 1.2, 1, 1, 0.2],
					opacity: [0, 1, 1, 1, 1, 1, 0],
					rotate: [0, 0, 0, 0, 0, 540, 1080]
				}}
				transition={{
					duration: 3.2,
					times: [0, 0.17, 0.3, 0.43, 0.56, 0.78, 1],
					ease: ["easeOut", "easeInOut", "easeInOut", "easeInOut", "linear", "linear"]
				}}
				onAnimationComplete={onComplete}
			/>
		</motion.div>
	);
}
