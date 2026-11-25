export interface InstalledAppInfo {
	name: string;
	path: string;
	icon: string | null;
}

export type MouseSubTab = "workspaces" | "trigger" | "appearance" | "sound";
export type AddSourceKind = "app" | "system" | "folder" | "url" | "submenu";

export const QUICK_FOLDER_PRESETS: { label: string; target: string; icon: string }[] = [
	{ label: "Desktop", target: "shell:Desktop", icon: "Monitor" },
	{ label: "Downloads", target: "shell:Downloads", icon: "FolderOpen" },
	{ label: "Documents", target: "shell:Personal", icon: "FileText" },
	{ label: "Pictures", target: "shell:My Pictures", icon: "Image" },
	{ label: "Videos", target: "shell:My Video", icon: "Video" },
	{ label: "Music", target: "shell:My Music", icon: "Music" },
	{ label: "C: Drive", target: "C:\\", icon: "HardDrive" }
];

export const WEB_URL_PRESETS: { label: string; target: string; icon: string; domain: string }[] = [
	{ label: "Google", target: "https://www.google.com", icon: "Search", domain: "google.com" },
	{ label: "YouTube", target: "https://www.youtube.com", icon: "Video", domain: "youtube.com" },
	{ label: "GitHub", target: "https://github.com", icon: "Code", domain: "github.com" },
	{ label: "ChatGPT", target: "https://chatgpt.com", icon: "Sparkles", domain: "chatgpt.com" },
	{ label: "Reddit", target: "https://reddit.com", icon: "MessageCircle", domain: "reddit.com" },
	{ label: "Twitter / X", target: "https://x.com", icon: "Globe", domain: "x.com" },
	{ label: "Notion", target: "https://notion.so", icon: "BookOpen", domain: "notion.so" },
	{ label: "Spotify Web", target: "https://open.spotify.com", icon: "Music", domain: "spotify.com" }
];

export function guessIconForName(name: string): string {
	const n = name.toLowerCase();
	if (
		n.includes("chrome") ||
		n.includes("edge") ||
		n.includes("firefox") ||
		n.includes("brave") ||
		n.includes("browser")
	) {
		return "Globe";
	}
	if (
		n.includes("terminal") ||
		n.includes("powershell") ||
		n.includes("cmd") ||
		n.includes("prompt")
	) {
		return "Terminal";
	}
	if (n.includes("code") || n.includes("studio") || n.includes("ide") || n.includes("git") || n.includes("cursor")) {
		return "Code";
	}
	if (n.includes("calc")) return "Calculator";
	if (n.includes("camera")) return "Camera";
	if (n.includes("music") || n.includes("spotify")) return "Music";
	if (n.includes("video") || n.includes("media") || n.includes("vlc") || n.includes("player")) {
		return "Video";
	}
	if (n.includes("setting") || n.includes("control")) return "Settings";
	if (n.includes("folder") || n.includes("explorer") || n.includes("file")) return "Folder";
	if (n.includes("mail") || n.includes("outlook")) return "Mail";
	if (n.includes("discord") || n.includes("slack") || n.includes("chat") || n.includes("telegram")) {
		return "MessageCircle";
	}
	if (n.includes("paint") || n.includes("photo") || n.includes("image") || n.includes("figma")) {
		return "Image";
	}
	return "AppWindow";
}

export const WS_PRESET_ICONS = [
	"Sparkles",
	"Music",
	"Wrench",
	"Code",
	"Gamepad2",
	"Layers",
	"Folder",
	"Globe",
	"Terminal",
	"Camera",
	"Video",
	"Monitor",
	"Briefcase",
	"Activity",
	"Settings",
	"Bell",
	"Star",
	"Zap",
	"Cpu",
	"FileText",
	"Compass",
	"Scissors",
	"Volume2"
];
