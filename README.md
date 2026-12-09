<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./assets/zenith-logo-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="./assets/zenith-logo-light.svg" />
  <img alt="Zenith Logo" src="./assets/zenith-logo-dark.svg" width="76" />
</picture>

# Zenith

<br/>

<!-- HERO SHOWCASE — full-width cinematic shot or video -->
<!-- ![Hero](your-hero-url) -->
<img width="1920" height="1080" alt="Zenith Hero" src="./assets/zenith-hero.jpg" />

<video width="1920" height="1080" src="https://github.com/user-attachments/assets/fa7f949b-d9c3-4a92-b00d-e1132c0f3ff1">

</div>

---

Zenith makes your Windows desktop feel alive.

Every transition is a physics simulation.
Every element responds to touch.
Every pixel is in motion.

Your desktop has been asleep for years.
This wakes it up.

---

## The Island

<!-- SHOWCASE: GIF or short clip — Island expanding, cycling through modes (3-5s) -->
<!-- ![Island Demo](your-island-gif-url) -->

<p align="center">
  <img width="430" height="70" alt="Zenith Island" src="./assets/zenith-island.png" />
</p>

A notch at the top of your screen that adapts to what you're doing.

Scroll or swipe to switch modes.
Watch it transform.

**Music** — album art, track info, playback controls. A visualizer that reacts to five frequency bands with spring physics. It moves when the music plays.

<!-- SHOWCASE: GIF — music mode reacting to a song -->
<!-- ![Music Visualizer](your-music-gif-url) -->

**Command Center** — WiFi, Bluetooth, Do Not Disturb, Keep Awake, Dock & Notch mode toggles, volume, and brightness. Everything you usually dig through settings for.

<p align="center">
  <img width="540" alt="Command Center" src="./assets/command-center.png" />
</p>

**Calendar & Pomodoro** — A month view with a built-in Pomodoro focus timer. Focus without switching apps.

<p align="center">
  <img width="540" alt="Calendar and Pomodoro" src="./assets/calendar-pomodoro.jpg" />
</p>

**Prayer Times** — Live Hijri date, full daily prayer schedule, and a real-time countdown to the next prayer with Athan support.

<p align="center">
  <img width="540" alt="Prayer Times" src="./assets/prayer-times.jpg" />
</p>

**Tasks & Notes** — Manage local tasks, Google Tasks, and Notion databases alongside quick Markdown notes right inside the Island.

<p align="center">
  <img width="540" alt="Tasks" src="./assets/tasks.jpg" />
  <br/>
  <img width="540" alt="Notes" src="./assets/notes.png" />
</p>

**AI Assistant** — Chat with Local AI (Qwen 2.5, Google Gemma 3 & 4 via `llama.cpp`) or Cloud AI (Gemini, Groq, OpenAI, Custom). Supports voice dictation, drag-and-drop PDFs, images, and code analysis.

<p align="center">
  <img width="540" alt="AI Assistant" src="./assets/ai-chat.jpg" />
</p>

**Automations, n8n & Telegram** — Schedule recurring AI tasks, trigger local or cloud n8n workflows, review/approve email drafts in the Notch, and control your desktop remotely via Telegram.

<p align="center">
  <img width="540" alt="Automations" src="./assets/automations.jpg" />
</p>

**Smart Clipboard** — Searchable clipboard history with pinned items, link/image filters, instant translation, and one-click AI actions.

<p align="center">
  <img width="540" alt="Smart Clipboard" src="./assets/clipboard.jpg" />
</p>

**Fixed Top Bar Mode** — Switch from a floating Island to a full-width menu bar with live CPU, RAM, network speed telemetry, and docked side panels.

<p align="center">
  <img width="820" alt="Fixed Top Bar Mode" src="./assets/fixed-topbar.jpg" />
</p>

Each transition is spring-loaded.
Width, height, border-radius, position — all animate independently.
It feels mechanical. In a good way.

---

## The Dock

<!-- SHOWCASE: GIF — dock appearing on hover, drag-reorder, window previews -->
<!-- ![Dock Demo](your-dock-gif-url) -->

<p align="center">
  <img width="576" height="102" alt="Zenith Dock" src="./assets/zenith-dock.png" />
</p>

A taskbar that actually moves.

Zenith replaces your native Windows taskbar.
It sits at the bottom of your screen, always there when you need it.

Drag to reorder.
Hover for window previews.
Right-click for context menus.

It's not an overlay.
It _is_ your taskbar.

<!-- SHOWCASE: GIF — dock hover previews in action -->
<!-- ![Window Previews](your-preview-gif-url) -->

---

## Radial Mouse Compass

Hold your mouse trigger anywhere on the screen to summon a cursor-centered radial launcher wheel for instant app and workspace switching (`Main`, `Design`, `Work`). Selecting a folder or group opens a **nested radial sub-menu** (a menu inside a menu) with a center back button.

<p align="center">
  <img width="360" alt="Radial Mouse Compass" src="./assets/radial-compass.jpg" />
  <br/>
  <img width="480" alt="Radial Mouse Compass Apps and Workspaces" src="./assets/radial-compass-apps.jpg" />
</p>

---

## Under the Hood

<!-- SHOWCASE: Optional — architecture diagram or visual of the 5-window system -->
<!-- ![Architecture](your-arch-url) -->

A Rust backend that speaks directly to the Windows shell.

Global hooks intercepting keys before Windows sees them.
WASAPI capturing system audio in real-time.
COM controlling your media sessions.
WMI monitoring your hardware.

The whole thing sleeps when you don't need it.
The audio visualizer pauses when nothing's playing.
The cursor monitor hides when the dock is gone.
Thumbnails only refresh on focus.

It's fast because it has to be.

---

<!-- SHOWCASE: Full-width cinematic video or GIF montage -->
<!-- ![Zenith Montage](your-montage-url) -->

---

## 🛡️ Microsoft Defender

Some users may see a Microsoft Defender warning when installing Zenith.

The executable was submitted directly to Microsoft for analysis. Microsoft reviewed the file and confirmed that it **does not meet their criteria for malware or potentially unwanted applications**, and **the detection has been removed**.

<p align="center">
  <img width="800" alt="Microsoft Security Intelligence" src="https://github.com/user-attachments/assets/67ddddde-9c68-4338-a0f2-c5645e416514" />
</p>

<details>
<summary>Still seeing the detection?</summary>

Your system may still have the previous Defender signature cached. Microsoft recommends updating your Defender security intelligence.

Open **Command Prompt as Administrator** and run:

```cmd
cd "C:\Program Files\Windows Defender"
MpCmdRun.exe -removedefinitions -dynamicsignatures
MpCmdRun.exe -SignatureUpdate
```

</details>

## Get It Running

**Download** the latest build from [Releases](https://github.com/AbdulllrahmanDev/Zenith/releases/latest).

Or build from source:

```bash
git clone https://github.com/AbdulllrahmanDev/Zenith.git
cd zenith
bun install
bun run tauri dev
```

You'll need [Rust](https://rustup.rs/) and [Bun](https://bun.sh/). That's it.

---

## Contributing

Zenith is open source.
Found a bug? Open an issue.
Have an idea? Open a feature request first — we'll agree on the approach before you write code. See [CONTRIBUTING.md](CONTRIBUTING.md).
Want to just say it's cool? A star goes a long way.

Licensed under [GPLv3](LICENSE).

---

<div align="center">

**Your desktop is waiting.**

</div>
