<p align="center">
  <img src="resources/info-en.png" width="380" alt="RustWinIsland Logo">
</p>

# RustWinIsland

**RustWinIsland** brings the fluid, modern **Dynamic Island** experience to Windows 10/11, built purely from the ground up in **Rust** with high-performance **DirectX 12 / DirectComposition** hardware-accelerated rendering.

It seamlessly integrates with Windows System Media Transport Controls (SMTC), real-time synchronized lyrics, audio spectrum visualization, interactive desktop widgets, an extensible plugin ecosystem, and a built-in voice & AI assistant.

---

## 🌟 Key Features

### 🎵 Media & Audio Experience
- **SMTC Integration**: Native support for Spotify, Apple Music, Tidal, NetEase Cloud Music, web browsers (Chrome, Edge, Firefox), and local media players.
- **Synchronized Lyrics**: Real-time floating & compact lyrics display with fuzzy match algorithms, multi-language support (including CJK & RTL scripts), and romanized/secondary line display.
- **Audio Spectrum Visualizer**: Dynamic multi-band real-time audio FFT spectrum with adaptive color schemes extracted directly from currently playing album art.
- **Audio Output & Volume Controls**: Switch output devices on the fly, adjust volume with smooth mouse-wheel interaction, or drag through progress bars.

### 💎 Next-Gen Visuals & Aesthetics
- **Liquid Glass Shader**: Hyper-realistic fluid glass simulation with optical refraction, chromatic dispersion, edge specular highlights, and adjustable dark tinting.
- **Capture-Safe / Stream-Friendly**: Employs `WDA_EXCLUDEFROMCAPTURE` ensuring the island stays invisible to screen captures, screen sharing, and streaming software without visual disruption.
- **Frosted Acrylic & Glass**: Lightweight alternative translucent blur options with customizable blur radius.
- **Multi-Monitor & Mixed DPI Support**: Smooth scaling and positioning across displays with distinct DPI scales and resolutions.

### 🤖 LingoSoul AI Assistant (v2.0+)
- **Built-in Assistant**: Intelligent voice and text assistant right from the island.
- **Custom AI Backends**: Connect your preferred LLM endpoints (OpenAI, Claude, Ollama, custom OpenAI-compatible APIs).
- **Speech & Wake Word**: Offline wake-word detection and local speech model integration powered by ONNX/Sherpa runtime.
- **Interactive Action Cards**: Set timers, check weather, launch applications, search the web, and execute system commands directly.

### 🧩 Extensible Plugins & System Widgets
- **ABI v2 Plugin Architecture**: Isolated, memory-safe plugin ecosystem (`winisland-plugin-api`) allowing extensions without altering core code.
- **Resource Monitor**: Real-time CPU, RAM, per-GPU utilization (GPU 0, GPU 1, etc.), and network upload/download bandwidth counters.
- **System Utilities**: Integrated Calendar with regional holidays, customizable multi-interval timers, clipboard prompts, and camera/mic usage indicators.

---

## 🚀 What's New in v2.0+

- **LingoSoul AI Integration**: Native AI chat assistant built directly into the island with customizable endpoints, hotkey/gesture trigger, and interactive responses.
- **Speech & Wake Model Downloads**: Direct in-app retrieval and management of local speech recognition models.
- **Fuzzy Lyric Matching**: Intelligent title/artist matching allowing slight differences without strict duration rejection.
- **Enhanced Liquid Glass Rendering**: Dramatically reduced idle CPU/GPU consumption and instantaneous background updates.
- **Expanded Plugin API v2**: New host capabilities for interactive pages, media controls, and live activity pills.
- **Independent Fullscreen & Inactivity Auto-Hide**: Island automatically yields to exclusive fullscreen games while preserving quick HUD peeks for volume/brightness changes.

---

## 📦 Getting Started

### Prerequisites

- **Windows 10 (version 1903+)** or **Windows 11** (64-bit recommended).
- **Visual Studio C++ Build Tools** (MSVC toolchain).
- **Rust Toolchain** (latest stable with Cargo).

### Installation & Build

Clone the repository and build in release mode:

```bash
git clone https://github.com/sandri-kun/RustWinIsland.git
cd RustWinIsland

# Run development build
cargo run

# Build optimized release binary
cargo build --release
```

The compiled binary and runtime DLLs will be generated in `target/release/WinIsland.exe`.

---

## ⌨️ Shortcuts & Gestures

| Gesture / Shortcut | Action |
| --- | --- |
| **Click Compact Island** | Expand / Collapse the island view |
| **Horizontal Swipe (Compact)** | Temporarily toggle media & widget visibility |
| **Swipe Down** | Open LingoSoul AI Chat |
| **Scroll on Expanded Dot Indicator** | Switch between active pages (Music, Widgets, Calendar, etc.) |
| `Ctrl + Alt + H` | Manually show / hide the island |

---

## 🛡️ Privacy & Performance

- **Zero Telemetry**: RustWinIsland collects no telemetry, tracking data, or personal metrics.
- **Resource Conscious**: Idle CPU wakeups are kept to an absolute minimum; frame rendering is strictly event-driven or tied to active audio output.
- **Review Privacy Policy**: See [PRIVACY.md](PRIVACY.md) for full network transparency details.

---

## 🛠️ Project Structure

```text
RustWinIsland/
├── crates/
│   ├── winisland-core/              # Core business logic & state
│   ├── winisland-render/            # D3D12, shaders, and hardware rendering pipeline
│   ├── winisland-platform-windows/  # Win32, SMTC, COM, and Windows APIs
│   ├── winisland-plugin-api/        # Public C ABI v2 plugin definitions
│   ├── winisland-builtin-plugins/   # Native plugins (Calendar, Timer, Widgets, etc.)
│   ├── winisland-lingosoul/         # Voice & AI assistant backend
│   └── winisland-utils/             # Shared helpers, math, and macros
├── src/                             # App orchestration, UI composition & main loop
└── resources/                       # Icons, manifests, and assets
```

---

## 📄 License

This project is licensed under the [GNU General Public License v3.0](LICENSE).
