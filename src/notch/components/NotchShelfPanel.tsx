import { AnimatePresence, motion } from "framer-motion";
import { Type, X } from "lucide-react";
import { useI18n } from "../../i18n";
import { ShelfTypeIcon } from "../../components/ShelfTypeIcon";
import type { ShelfItem, ShelfPreview } from "../types";

export interface NotchShelfPanelProps {
	shelf: {
		shelfItems: ShelfItem[];
		shelfThumbs: Record<string, ShelfPreview>;
		shelfNotice: string | null;
		shelfOverflowing: boolean;
		shelfGridRef: React.RefObject<HTMLDivElement | null>;
		shelfNewIdsRef: React.MutableRefObject<Set<string>>;
		handleShelfWheel: (e: React.WheelEvent<HTMLDivElement>) => void;
		measureShelfOverflow: () => void;
		handleShelfPointerDown: (e: React.PointerEvent<HTMLDivElement>, item: ShelfItem) => void;
		handleShelfPointerMove: (e: React.PointerEvent<HTMLDivElement>, item: ShelfItem) => void;
		handleShelfTileClick: (e: React.MouseEvent<HTMLDivElement>, item: ShelfItem) => void;
		removeShelfItem: (id: string) => void;
	};
}

export function NotchShelfPanel({ shelf }: NotchShelfPanelProps) {
	const {
		shelfItems,
		shelfThumbs,
		shelfNotice,
		shelfOverflowing,
		shelfGridRef,
		shelfNewIdsRef,
		handleShelfWheel: onWheel,
		measureShelfOverflow: onMeasureOverflow,
		handleShelfPointerDown: onPointerDown,
		handleShelfPointerMove: onPointerMove,
		handleShelfTileClick: onTileClick,
		removeShelfItem: onRemoveItem
	} = shelf;
	const { t, dir } = useI18n();
	const nu = t.notchUi;

	return (
		<motion.div
			className="shelf-content"
			dir={dir}
			onClick={(e) => e.stopPropagation()}
			onWheel={onWheel}
			initial={{ opacity: 0 }}
			animate={{ opacity: 1 }}
			exit={{ opacity: 0, filter: "blur(4px)", transition: { duration: 0.1 } }}
			transition={{ type: "spring", stiffness: 400, damping: 30 }}
		>
			{shelfNotice && <div className="shelf-notice">{shelfNotice}</div>}
			{shelfItems.length === 0 ? (
				<div className="shelf-empty">
					<span>{nu.shelfEmpty}</span>
				</div>
			) : (
				<div
					className={`shelf-items-grid ${shelfOverflowing ? "overflowing" : ""}`}
					ref={shelfGridRef}
				>
					<AnimatePresence mode="popLayout" onExitComplete={onMeasureOverflow}>
						{shelfItems.map((item) => {
							const preview = item.path ? shelfThumbs[item.path] : undefined;
							const thumb = preview?.thumb;
							return (
								<motion.div
									key={item.id}
									layout
									initial={
										shelfNewIdsRef.current.has(item.id)
											? { opacity: 0, scale: 0.82 }
											: false
									}
									animate={{ opacity: 1, scale: 1 }}
									exit={{
										opacity: 0,
										scale: 0.82,
										transition: { duration: 0.16, ease: "easeOut" }
									}}
									transition={{
										type: "spring",
										stiffness: 520,
										damping: 38,
										mass: 0.7
									}}
									className={`shelf-tile ${item.type === "text" || (!thumb && preview?.text) ? "is-text" : ""}`}
									title={item.type === "text" ? item.text?.slice(0, 1000) : item.path}
									onPointerDown={(e) => onPointerDown(e, item)}
									onPointerMove={(e) => onPointerMove(e, item)}
									onClick={(e) => onTileClick(e, item)}
								>
									<div className="shelf-tile-preview">
										{item.type === "text" ? (
											<div className="shelf-tile-text">
												<Type
													size={11}
													strokeWidth={2}
													className="shelf-tile-text-icon"
												/>
												<span className="shelf-tile-text-body">{item.text}</span>
											</div>
										) : !thumb && preview?.text ? (
											<div className="shelf-tile-text">
												<ShelfTypeIcon
													name={item.name}
													folder={false}
													size={11}
													className="shelf-tile-text-icon"
												/>
												<span className="shelf-tile-text-body">{preview.text}</span>
											</div>
										) : (
											<>
												<div className="shelf-tile-placeholder">
													{preview && !thumb ? (
														<ShelfTypeIcon name={item.name} folder={preview.folder} />
													) : null}
												</div>
												{thumb ? <img src={thumb} alt="" draggable={false} /> : null}
											</>
										)}
									</div>
									<span className="shelf-tile-name">
										{item.type === "text"
											? nu.shelfTextChars(item.text?.length ?? 0)
											: item.name}
									</span>
									<button
										className="shelf-tile-remove"
										title={nu.shelfRemoveTitle}
										onClick={(e) => {
											e.stopPropagation();
											onRemoveItem(item.id);
										}}
									>
										<X size={11} strokeWidth={2.5} />
									</button>
								</motion.div>
							);
						})}
					</AnimatePresence>
				</div>
			)}
		</motion.div>
	);
}
